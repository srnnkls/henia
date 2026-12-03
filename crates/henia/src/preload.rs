//! Preloads: discovery, settings, the refusal policy and run outcomes.

mod discover;
mod graphql;
mod policy;
pub mod sandbox;
mod shell;
pub mod wire;

use std::fmt;
use std::num::{NonZeroI32, NonZeroUsize};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Duration;

use regex::Regex;

pub use discover::find;

use crate::host::{Host, HostError};
use crate::library::{Miss, SkillRef, Tier};
use crate::name::{CommandLine, NonEmpty, PackageName, SkillName, SlotName};
use crate::runtime::Caller;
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
    #[error(r#"preload.unsandboxed = "run" is honoured only in the user config.toml"#)]
    UnsandboxedOutsideUser,
    /// An unknown `unsandboxed` value.
    #[error(r#"preload.unsandboxed must be "skip" or "run", got {0:?}"#)]
    Unsandboxed(String),
    /// A policy outside the user file.
    #[error("preload.policy is honoured only in the user config.toml")]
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

impl Discovered {
    /// The command it runs.
    #[must_use]
    pub fn command(&self) -> &CommandLine {
        &self.command
    }

    /// How it is written.
    #[must_use]
    pub fn shape(&self) -> &Shape {
        &self.shape
    }

    /// Where it is written in the body.
    #[must_use]
    pub fn span(&self) -> Range<usize> {
        self.span.clone()
    }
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

impl Indent {
    /// The whitespace.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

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
                let argv = shell::fields(&policy).ok().and_then(NonEmpty::new);
                settings.user.policy = Some(Policy {
                    argv: argv.ok_or(PreloadConfigError::Policy(policy))?,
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

impl SkillDir {
    pub(crate) fn new(dir: PathBuf) -> Self {
        Self(dir)
    }
}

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

impl Refusal {
    /// A refusal of text that is not one of the skill's preloads.
    pub(crate) fn not_a_preload(reason: String) -> Self {
        Self {
            rule: Rule::NotAPreload,
            reason,
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "blocked by {}: {}", self.rule, self.reason)
    }
}

impl fmt::Display for Rule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Builtin(rule) => write!(f, "henia/{rule}"),
            Self::Config => f.write_str("henia.toml"),
            Self::Policy { name, rule: None } => f.write_str(name),
            Self::Policy {
                name,
                rule: Some(rule),
            } => write!(f, "{name}/{rule}"),
            Self::NotAPreload => f.write_str("henia/not-a-preload"),
        }
    }
}

impl fmt::Display for BuiltinRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Redirect => "redirect",
            Self::DynamicCommand => "dynamic-command",
            Self::Privilege => "privilege",
            Self::Uninspectable => "uninspectable",
            Self::Unparseable => "unparseable",
            Self::FileWrite => "file-write",
            Self::HttpMethod => "http-method",
            Self::Remote => "remote",
            Self::ProcessControl => "process-control",
            Self::Daemon => "daemon",
            Self::Git => "git",
            Self::Package => "package",
            Self::Gh => "gh",
            Self::Graphql => "graphql",
            Self::SkillPath => "skill-path",
        })
    }
}

impl fmt::Display for PolicyFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TimedOut(after) => write!(f, "timed out after {}", go_duration_text(*after)),
            Self::Failed(cause) => f.write_str(cause),
            Self::Unreadable(answer) => write!(f, "unreadable response {answer:?}"),
            Self::UnknownDecision(decision) => write!(f, "unknown decision {decision:?}"),
        }
    }
}

impl fmt::Display for RunNote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated(bytes) => write!(f, "henia: output truncated at {bytes} bytes"),
            Self::TimedOut(after) => {
                write!(f, "henia: timed out after {}", go_duration_text(*after))
            }
            Self::Exit(status) => write!(f, "henia: exit status {status}"),
            Self::Error(error) => write!(f, "henia: {error}"),
        }
    }
}

/// `duration` as Go's `time.Duration.String` prints it, such as `1.5s`,
/// `1m30s` or `250ms`.
fn go_duration_text(duration: Duration) -> String {
    fn fraction(value: u128, digits: u32) -> (String, u128) {
        let scale = 10_u128.pow(digits);
        let written = format!("{:0width$}", value % scale, width = digits as usize);
        let written = written.trim_end_matches('0');
        let text = if written.is_empty() {
            String::new()
        } else {
            format!(".{written}")
        };
        (text, value / scale)
    }
    let nanos = duration.as_nanos();
    if nanos == 0 {
        return "0s".to_owned();
    }
    if nanos < 1_000_000_000 {
        let (unit, digits) = if nanos < 1_000 {
            ("ns", 0)
        } else if nanos < 1_000_000 {
            ("µs", 3)
        } else {
            ("ms", 6)
        };
        let (fraction, whole) = fraction(nanos, digits);
        return format!("{whole}{fraction}{unit}");
    }
    let (fraction, seconds) = fraction(nanos, 9);
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match (hours, minutes) {
        (0, 0) => format!("{seconds}{fraction}s"),
        (0, _) => format!("{minutes}m{seconds}{fraction}s"),
        _ => format!("{hours}h{minutes}m{seconds}{fraction}s"),
    }
}

impl fmt::Display for OwnCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Slots {
                presentation,
                slots,
            } => {
                let flag = match presentation {
                    Presentation::Markdown => "markdown",
                    Presentation::Inline => "inline",
                };
                write!(f, "henia slots --{flag}")?;
                slots.iter().try_for_each(|slot| write!(f, " {slot}"))
            }
            Self::ShowToc(skill) => write!(f, "henia show {skill} --toc"),
            Self::ShowHead(skill) => write!(f, "henia show {skill} --head"),
            Self::Context(skill) => write!(f, "henia context {skill}"),
        }
    }
}

/// Who asks the policy about a preload: the policy request's fields besides
/// the command and the working directory.
#[derive(Debug, Clone)]
pub struct Asker {
    /// The skill.
    pub skill: SkillName,
    /// The skill's package.
    pub package: PackageName,
    /// The package tier.
    pub tier: Tier,
    /// The caller harness.
    pub caller: Caller,
}

/// Tells henia's own commands from foreign ones.
#[must_use]
pub fn classify(command: &CommandLine) -> Command {
    own(command.as_str()).map_or_else(|| Command::Foreign(command.clone()), Command::Own)
}

fn own(text: &str) -> Option<OwnCommand> {
    fn word(text: &str) -> Option<&str> {
        (!text.is_empty() && !text.contains(|c: char| c.is_ascii_whitespace())).then_some(text)
    }
    if let Some(rest) = text.strip_prefix("henia slots --") {
        let (presentation, names) = match rest.strip_prefix("markdown ") {
            Some(names) => (Presentation::Markdown, names),
            None => (Presentation::Inline, rest.strip_prefix("inline ")?),
        };
        let slots = names
            .split(' ')
            .map(|name| {
                let valid = !name.is_empty()
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b));
                valid.then(|| name.parse().ok()).flatten()
            })
            .collect::<Option<Vec<_>>>()?;
        return Some(OwnCommand::Slots {
            presentation,
            slots: NonEmpty::new(slots)?,
        });
    }
    if let Some(rest) = text.strip_prefix("henia show ") {
        let (address, flag) = rest.rsplit_once(' ')?;
        let skill = word(address)?.parse().ok()?;
        return match flag {
            "--toc" => Some(OwnCommand::ShowToc(skill)),
            "--head" => Some(OwnCommand::ShowHead(skill)),
            _ => None,
        };
    }
    let skill = word(text.strip_prefix("henia context ")?)?;
    skill.parse().ok().map(OwnCommand::Context)
}

/// Whether the preload `declared` in a skill declares `command`: the same
/// text, or the text with each harness placeholder (`${CLAUDE_…}`,
/// `$ARGUMENTS`, `$ARGUMENTS[n]`, `$n`) standing for a word.
#[must_use]
pub fn declares(declared: &CommandLine, command: &CommandLine) -> bool {
    let (declared, command) = (declared.as_str(), command.as_str());
    if declared == command {
        return true;
    }
    let Ok(placeholder) = Regex::new(r"\$\{CLAUDE_[A-Z_]+\}|\$ARGUMENTS(?:\[\d+\])?|\$\d+") else {
        return false;
    };
    let mut pattern = String::from("^");
    let mut last = 0;
    for found in placeholder.find_iter(declared) {
        pattern.push_str(&regex::escape(&declared[last..found.start()]));
        pattern.push_str(if found.as_str().starts_with("${") {
            r#"[^\t\n\x0C\r ;&|$`'"()<>\\]*"#
        } else {
            r#"[^\n;&|$`'"()<>\\]*"#
        });
        last = found.end();
    }
    if last == 0 {
        return false;
    }
    pattern.push_str(&regex::escape(&declared[last..]));
    pattern.push('$');
    Regex::new(&pattern).is_ok_and(|pattern| pattern.is_match(command))
}

/// Applies the refusal policy to a command, reading the files it reads
/// relative to `project`, and rewrites a first word naming a file in the
/// skill's directory to that file's absolute path.
///
/// # Errors
///
/// The refusal when a rule refuses the command.
pub fn check(
    host: &impl Host,
    command: &Command,
    settings: &Settings,
    dir: &SkillDir,
    project: &Path,
) -> Result<CommandLine, Refusal> {
    let text = command_text(command);
    match policy::check(host, &text, project, &settings.refuse) {
        Some(refusal) => Err(refusal),
        None => skill_file(host, &text, &dir.0),
    }
}

fn command_text(command: &Command) -> String {
    match command {
        Command::Own(own) => own.to_string(),
        Command::Foreign(line) => line.as_str().to_owned(),
    }
}

fn line(text: &str) -> Result<CommandLine, Refusal> {
    text.parse().map_err(|_| Refusal {
        rule: Rule::NotAPreload,
        reason: "the command is empty".to_owned(),
    })
}

/// Go's `filepath.IsLocal`.
fn is_local(path: &str) -> bool {
    if path.is_empty() || path.starts_with('/') {
        return false;
    }
    let mut depth = 0_usize;
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => match depth.checked_sub(1) {
                Some(up) => depth = up,
                None => return false,
            },
            _ => depth += 1,
        }
    }
    true
}

fn skill_file(host: &impl Host, command: &str, skill_dir: &Path) -> Result<CommandLine, Refusal> {
    let unchanged = || line(command);
    let Some((name, span)) = shell::first_word(command) else {
        return unchanged();
    };
    if !name.literal || !name.text.contains('/') || name.text.starts_with('/') {
        return unchanged();
    }
    let escapes = || {
        Err(Refusal {
            rule: Rule::Builtin(BuiltinRule::SkillPath),
            reason: format!("{} leaves the skill directory", name.text),
        })
    };
    if !is_local(&name.text) {
        return escapes();
    }
    let Ok(root) = host.canonicalize(skill_dir) else {
        return unchanged();
    };
    let Ok(target) = host.canonicalize(&root.join(&name.text)) else {
        return unchanged();
    };
    if !target.starts_with(&root) {
        return escapes();
    }
    if !host
        .tree(&target)
        .is_ok_and(|files| files.as_slice() == [target.as_path()])
    {
        return unchanged();
    }
    let Some(quoted) = target.to_str().and_then(shell::quote) else {
        return unchanged();
    };
    line(&format!(
        "{}{quoted}{}",
        &command[..span.start],
        &command[span.end..]
    ))
}

/// Checks a command, asks the user's policy command about it when one is
/// configured, and checks the policy's rewrite again.
///
/// # Errors
///
/// [`Outcome::Refused`], [`Outcome::RefusedAfterRewrite`] or
/// [`Outcome::PolicyFailed`].
pub fn consult(
    host: &impl Host,
    command: &Command,
    settings: &Settings,
    dir: &SkillDir,
    project: &Path,
    asker: &Asker,
) -> Result<CommandLine, Outcome> {
    let checked = check(host, command, settings, dir, project).map_err(Outcome::Refused)?;
    let Some(gate) = &settings.user.policy else {
        return Ok(checked);
    };
    let name = policy::base(gate.argv.first()).to_owned();
    let failed = |cause| Outcome::PolicyFailed {
        policy: name.clone(),
        cause,
    };
    let request = wire::PolicyRequest {
        command: command_text(command),
        skill: asker.skill.to_string(),
        package: asker.package.to_string(),
        tier: asker.tier.as_str().to_owned(),
        caller: match &asker.caller {
            Caller::Neutral => String::new(),
            Caller::Harness(harness) => harness.to_string(),
        },
        cwd: project.display().to_string(),
    };
    let request = serde_json::to_vec(&request)
        .map_err(|error| failed(PolicyFailure::Failed(error.to_string())))?;
    let answer = host
        .policy(project, &gate.argv, &request, settings.policy_timeout())
        .map_err(|error| {
            failed(match error {
                HostError::TimedOut { .. } => PolicyFailure::TimedOut(settings.policy_timeout()),
                HostError::Status { status, stderr, .. } => {
                    PolicyFailure::Failed(format!("{status}: {stderr}"))
                }
                HostError::Spawn { program, source } => {
                    PolicyFailure::Failed(format!("{program}: {source}"))
                }
                other => PolicyFailure::Failed(other.to_string()),
            })
        })?;
    let unreadable = || {
        failed(PolicyFailure::Unreadable(
            String::from_utf8_lossy(&answer).trim().to_owned(),
        ))
    };
    let response: wire::PolicyResponse =
        serde_json::from_slice(&answer).map_err(|_| unreadable())?;
    match response.decision.as_str() {
        "allow" => match response.command.filter(|command| !command.is_empty()) {
            None => Ok(checked),
            Some(rewritten) => {
                let rewritten = Command::Foreign(rewritten.parse().map_err(|_| unreadable())?);
                check(host, &rewritten, settings, dir, project).map_err(|refusal| {
                    Outcome::RefusedAfterRewrite {
                        refusal,
                        policy: name.clone(),
                    }
                })
            }
        },
        "deny" => Err(Outcome::Refused(Refusal {
            rule: Rule::Policy {
                name: name.clone(),
                rule: response.rule.filter(|rule| !rule.is_empty()),
            },
            reason: response.reason.unwrap_or_default(),
        })),
        other => Err(failed(PolicyFailure::UnknownDecision(other.to_owned()))),
    }
}

/// The outcome of a checked command and its run.
#[must_use]
pub fn outcome(checked: Result<CommandLine, Refusal>, run: RunResult) -> Outcome {
    match checked {
        Err(refusal) => Outcome::Refused(refusal),
        Ok(_) => Outcome::Ran {
            output: run.output,
            notes: run.notes,
        },
    }
}

#[cfg(test)]
mod tests;
