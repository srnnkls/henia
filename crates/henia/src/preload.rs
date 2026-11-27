//! Preloads: discovery, settings, the refusal policy and run outcomes.

pub mod wire;

use std::num::{NonZeroI32, NonZeroUsize};
use std::ops::Range;
use std::path::PathBuf;
use std::time::Duration;

use regex::Regex;

use crate::library::{Miss, SkillRef};
use crate::name::{CommandLine, NonEmpty, SlotName};
use crate::slots::Presentation;

/// A `[preload]` setting henia refuses; preloads do not run while it stands.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum PreloadConfigError {
    /// A timeout that is not a positive Go duration.
    #[error("preload.{key} {value:?} is not a positive duration")]
    Duration {
        /// `timeout` or `policy_timeout`.
        key: &'static str,
        /// The written value.
        value: String,
    },
    /// A negative output limit.
    #[error("preload.output must be positive, got {0}")]
    Output(i64),
    /// `unsandboxed = "run"` outside the user file.
    #[error(r#"preload.unsandboxed = "run" is honoured only in the user henia.toml"#)]
    UnsandboxedOutsideUser,
    /// An unknown `unsandboxed` value.
    #[error(r#"preload.unsandboxed must be "skip" or "run", got {0:?}"#)]
    Unsandboxed(String),
    /// A policy outside the user file.
    #[error("preload.policy is honoured only in the user henia.toml")]
    PolicyOutsideUser,
    /// A policy with no words.
    #[error("preload.policy {0:?} is not a command")]
    Policy(String),
    /// A refuse rule with neither or both of command and pattern.
    #[error("a preload.refuse rule needs either a command or a pattern")]
    RefuseShape,
    /// A refuse pattern that is not a regular expression.
    #[error("invalid preload.refuse pattern {pattern:?}")]
    RefusePattern {
        /// The written pattern.
        pattern: String,
        /// Why it does not compile.
        source: regex::Error,
    },
}

/// A preload found in a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Discovered {
    command: CommandLine,
    shape: Shape,
    span: Range<usize>,
}

/// How a preload is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shape {
    /// `` !`cmd` `` in a line.
    Inline {
        /// Where in the line.
        placement: Placement,
        /// The line's indent.
        indent: Indent,
    },
    /// A fenced preload block.
    Block {
        /// The block's indent.
        indent: Indent,
    },
}

/// Where an inline preload sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// Alone on its line.
    OwnLine,
    /// Inside a sentence.
    MidSentence,
}

/// The whitespace before a preload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Indent(String);

/// What a preload command runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// A henia command answered in-process.
    Own(OwnCommand),
    /// Any other command.
    Foreign(CommandLine),
}

/// The henia commands a preload answers in-process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OwnCommand {
    /// `henia slots --markdown|--inline …`.
    Slots {
        /// How the providers render.
        presentation: Presentation,
        /// The slots.
        slots: NonEmpty<SlotName>,
    },
    /// `henia show --toc`.
    ShowToc(SkillRef),
    /// `henia show --head`.
    ShowHead(SkillRef),
    /// `henia context`.
    Context(SkillRef),
}

/// A positive duration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PositiveDuration(Duration);

impl PositiveDuration {
    /// Reads a Go duration such as `10s`, `1m30s` or `1.5h`.
    fn parse(key: &'static str, text: &str) -> Result<Self, PreloadConfigError> {
        go_duration(text)
            .filter(|duration| !duration.is_zero())
            .map(Self)
            .ok_or_else(|| PreloadConfigError::Duration {
                key,
                value: text.to_owned(),
            })
    }
}

fn go_duration(text: &str) -> Option<Duration> {
    const UNITS: [(&str, u64); 8] = [
        ("ns", 1),
        ("us", 1_000),
        ("µs", 1_000),
        ("μs", 1_000),
        ("ms", 1_000_000),
        ("s", 1_000_000_000),
        ("m", 60_000_000_000),
        ("h", 3_600_000_000_000),
    ];
    let mut rest = text.strip_prefix('+').unwrap_or(text);
    if rest.is_empty() {
        return None;
    }
    let mut nanos: u64 = 0;
    while !rest.is_empty() {
        let digits = rest.find(|c: char| !c.is_ascii_digit() && c != '.')?;
        let (number, after) = rest.split_at(digits);
        let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
        if (whole.is_empty() && fraction.is_empty()) || fraction.contains('.') {
            return None;
        }
        let unit_len = after
            .find(|c: char| c.is_ascii_digit() || c == '.')
            .unwrap_or(after.len());
        let (unit, next) = after.split_at(unit_len);
        let scale = UNITS.iter().find(|(name, _)| *name == unit)?.1;
        let whole: u64 = if whole.is_empty() {
            0
        } else {
            whole.parse().ok()?
        };
        let mut part = whole.checked_mul(scale)?;
        let mut divisor = 1;
        for digit in fraction.bytes().take(18) {
            divisor *= 10;
            part = part.checked_add(u64::from(digit - b'0') * scale / divisor)?;
        }
        nanos = nanos.checked_add(part)?;
        rest = next;
    }
    Some(Duration::from_nanos(nanos))
}

/// The preload runner's settings from the user and project files.
#[derive(Debug, Clone)]
pub struct Settings {
    timeout: PositiveDuration,
    policy_timeout: PositiveDuration,
    output: NonZeroUsize,
    refuse: Vec<RefuseRule>,
    user: UserOnly,
}

/// Settings honoured only from the user file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserOnly {
    policy: Option<Policy>,
    unsandboxed: Unsandboxed,
}

/// Whether preloads run where no sandbox is available.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unsandboxed {
    /// They do not run.
    Skip,
    /// They run unsandboxed.
    Run,
}

/// The policy command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    argv: NonEmpty<String>,
}

/// A `[[preload.refuse]]` rule.
#[derive(Debug, Clone)]
pub enum RefuseRule {
    /// Refuses a command by basename.
    Command {
        /// The basename.
        name: String,
        /// The refused subcommands.
        subcommands: Subcommands,
        /// The refusal reason.
        reason: Option<String>,
    },
    /// Refuses command lines a regular expression matches.
    Pattern {
        /// The expression.
        regex: Regex,
        /// The refusal reason.
        reason: Option<String>,
    },
}

/// Which subcommands a command rule refuses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Subcommands {
    /// Every subcommand.
    All,
    /// Only these.
    Only(NonEmpty<String>),
}

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);
const DEFAULT_OUTPUT: NonZeroUsize = NonZeroUsize::new(8000).expect("8000 is not zero");

impl Settings {
    /// How long a preload may run.
    #[must_use]
    pub fn timeout(&self) -> Duration {
        self.timeout.0
    }

    /// How long the policy command may run.
    #[must_use]
    pub fn policy_timeout(&self) -> Duration {
        self.policy_timeout.0
    }

    /// The refuse rules, user rules first.
    #[must_use]
    pub fn refuse(&self) -> &[RefuseRule] {
        &self.refuse
    }

    /// Settings from the raw user and project `[preload]` tables; project
    /// scalars override user scalars and refuse rules concatenate.
    ///
    /// # Errors
    ///
    /// The first setting henia refuses, in user-then-project order.
    pub fn from_layers(
        user: Option<wire::PreloadToml>,
        project: Option<wire::PreloadToml>,
    ) -> Result<Self, PreloadConfigError> {
        let mut settings = Self {
            timeout: PositiveDuration(DEFAULT_TIMEOUT),
            policy_timeout: PositiveDuration(DEFAULT_TIMEOUT),
            output: DEFAULT_OUTPUT,
            refuse: Vec::new(),
            user: UserOnly {
                policy: None,
                unsandboxed: Unsandboxed::Skip,
            },
        };
        let set = |value: Option<String>| value.filter(|text| !text.is_empty());
        for (layer, from_user) in [(user, true), (project, false)] {
            let Some(layer) = layer else { continue };
            if let Some(timeout) = set(layer.timeout) {
                settings.timeout = PositiveDuration::parse("timeout", &timeout)?;
            }
            if let Some(timeout) = set(layer.policy_timeout) {
                settings.policy_timeout = PositiveDuration::parse("policy_timeout", &timeout)?;
            }
            match layer.output.unwrap_or(0) {
                0 => {}
                negative if negative < 0 => return Err(PreloadConfigError::Output(negative)),
                output => {
                    settings.output = usize::try_from(output)
                        .ok()
                        .and_then(NonZeroUsize::new)
                        .ok_or(PreloadConfigError::Output(output))?;
                }
            }
            match set(layer.unsandboxed).as_deref() {
                None | Some("skip") => {}
                Some("run") if from_user => settings.user.unsandboxed = Unsandboxed::Run,
                Some("run") => return Err(PreloadConfigError::UnsandboxedOutsideUser),
                Some(other) => return Err(PreloadConfigError::Unsandboxed(other.to_owned())),
            }
            if let Some(policy) = set(layer.policy) {
                if !from_user {
                    return Err(PreloadConfigError::PolicyOutsideUser);
                }
                // shortcut: whitespace splitting, not shell.Fields; HRS-034 picks the shell parser.
                let argv = policy.split_whitespace().map(str::to_owned).collect();
                settings.user.policy = Some(Policy {
                    argv: NonEmpty::new(argv).ok_or(PreloadConfigError::Policy(policy))?,
                });
            }
            for rule in layer.refuse.unwrap_or_default() {
                settings.refuse.push(RefuseRule::try_from(rule)?);
            }
        }
        Ok(settings)
    }
}

impl TryFrom<wire::RefuseToml> for RefuseRule {
    type Error = PreloadConfigError;

    fn try_from(rule: wire::RefuseToml) -> Result<Self, PreloadConfigError> {
        let set = |value: Option<String>| value.filter(|text| !text.is_empty());
        let reason = set(rule.reason);
        match (set(rule.command), set(rule.pattern)) {
            (Some(name), None) => Ok(Self::Command {
                name,
                subcommands: NonEmpty::new(rule.subcommands.unwrap_or_default())
                    .map_or(Subcommands::All, Subcommands::Only),
                reason,
            }),
            (None, Some(pattern)) => match Regex::new(&pattern) {
                Ok(regex) => Ok(Self::Pattern { regex, reason }),
                Err(source) => Err(PreloadConfigError::RefusePattern { pattern, source }),
            },
            _ => Err(PreloadConfigError::RefuseShape),
        }
    }
}

/// The rule behind a refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rule {
    /// A built-in rule.
    Builtin(BuiltinRule),
    /// A `[[preload.refuse]]` rule.
    Config,
    /// The policy command.
    Policy {
        /// The policy's basename.
        name: String,
        /// The policy's rule.
        rule: Option<String>,
    },
    /// The text is not a preload.
    NotAPreload,
}

/// henia's built-in refusal rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuiltinRule {
    /// `redirect`.
    Redirect,
    /// `dynamic-command`.
    DynamicCommand,
    /// `privilege`.
    Privilege,
    /// `uninspectable`.
    Uninspectable,
    /// `unparseable`.
    Unparseable,
    /// `file-write`.
    FileWrite,
    /// `http-method`.
    HttpMethod,
    /// `remote`.
    Remote,
    /// `process-control`.
    ProcessControl,
    /// `daemon`.
    Daemon,
    /// `git`.
    Git,
    /// `package`.
    Package,
    /// `gh`.
    Gh,
    /// `graphql`.
    Graphql,
    /// `skill-path`.
    SkillPath,
}

/// Why a preload does not run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    rule: Rule,
    reason: String,
}

/// The sandboxes preloads run in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sandbox {
    /// macOS seatbelt.
    Seatbelt,
    /// Linux landlock.
    Landlock,
    /// bubblewrap.
    Bwrap,
}

/// A skill's directory, where a preload's script lives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillDir(PathBuf);

/// What running a checked command produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunResult {
    output: Vec<u8>,
    notes: Vec<RunNote>,
}

/// Why the policy command failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyFailure {
    /// It ran out of time.
    TimedOut(Duration),
    /// It exited with an error.
    Failed(String),
    /// Its answer is not JSON henia reads.
    Unreadable(String),
    /// Its decision is neither allow nor deny.
    UnknownDecision(String),
}

/// What a preload yields.
#[derive(Debug, Clone)]
pub enum Outcome {
    /// The command ran.
    Ran {
        /// Its output.
        output: Vec<u8>,
        /// Notes on the run.
        notes: Vec<RunNote>,
    },
    /// The command was refused.
    Refused(Refusal),
    /// The policy's rewrite was refused.
    RefusedAfterRewrite {
        /// The refusal.
        refusal: Refusal,
        /// The policy.
        policy: String,
    },
    /// The policy command failed.
    PolicyFailed {
        /// The policy.
        policy: String,
        /// How it failed.
        cause: PolicyFailure,
    },
    /// No bash to run the command.
    NoBash,
    /// No sandbox, and unsandboxed runs are off.
    Unsandboxable,
    /// The skill is not in the library.
    MissingSkill(Miss),
    /// The skill does not declare the preload.
    Undeclared {
        /// The skill.
        skill: SkillRef,
    },
    /// The preload settings are refused.
    ConfigError(PreloadConfigError),
}

/// A note on a command run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunNote {
    /// Output cut at this many bytes.
    Truncated(NonZeroUsize),
    /// Killed after this long.
    TimedOut(Duration),
    /// Exited with this status.
    Exit(NonZeroI32),
    /// Failed to run.
    Error(String),
}

/// Tells henia's own commands from foreign ones.
#[must_use]
#[expect(clippy::todo, reason = "ported in HRS-019")]
pub fn classify(command: &CommandLine) -> Command {
    let _ = command;
    todo!()
}

/// Applies the refusal policy to a command.
///
/// # Errors
///
/// The refusal when a rule refuses the command.
#[expect(clippy::todo, reason = "ported in HRS-019")]
pub fn check(
    command: &Command,
    settings: &Settings,
    dir: &SkillDir,
) -> Result<CommandLine, Refusal> {
    let _ = (command, settings, dir);
    todo!()
}

/// The outcome of a checked command and its run.
#[must_use]
#[expect(clippy::todo, reason = "ported in HRS-019")]
pub fn outcome(checked: Result<CommandLine, Refusal>, run: RunResult) -> Outcome {
    let _ = (checked, run);
    todo!()
}
