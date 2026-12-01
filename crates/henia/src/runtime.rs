//! The runtime commands: `show` and `context`, the in-process answers to
//! henia's own preloads, and the splice of delivered preloads into a body.

use std::cell::{Cell, OnceCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write as _};
use std::path::Path;

use satz::Frontend as _;
use satz::Origin;
use satz::markdown::Frontmatter;
use serde_json::{Map, Value};

use crate::artifact::Source;
use crate::build::{self, BuildError};
use crate::component::{
    self, Declaration, Diagnostic, DiagnosticId, DocId, Expansion, Targets, Unit,
};
use crate::config::{Config, Disclosure, RuntimeSettings};
use crate::host::Host;
use crate::library::{
    self, Address, AddressError, Library, LibrarySkill, Lookup, Miss, Package, PackageSettings,
    Part, Resolved, Resource, SkillId, SkillRef, Tier,
};
use crate::name::{
    Anchor, CommandLine, HarnessName, NonEmpty, PackageName, RelPath, Revision12, Sha256, SkillName,
};
use crate::preload::{
    self, Asker, Command, Discovered, Outcome, OwnCommand, Placement, PreloadConfigError, Refusal,
    Sandbox, Shape, SkillDir,
};
use crate::profile::{HarnessConfig, ProfileLayers, wire::HarnessTable};
use crate::reference::{MARKDOWN, RefTarget};
use crate::slots::{self, Payload, Presentation, Provider, SlotName, ValueKind};

/// Output longer than this many bytes prints its contents instead.
pub const OUTPUT_BUDGET: usize = 28_000;

/// How deep inline slot contents answer the own preloads they hold.
const INLINE_DEPTH: usize = 4;

/// The harness name a neutral caller expands components for.
const NEUTRAL: &str = "none";

/// Why a runtime command cannot run.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum RuntimeError {}

/// The harness a command renders for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Caller {
    /// No harness: neutral rendering.
    Neutral,
    /// A harness.
    Harness(HarnessName),
}

impl fmt::Display for Caller {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Neutral => Ok(()),
            Self::Harness(name) => f.write_str(name.as_str()),
        }
    }
}

/// The library as a caller reads it, with what its skills render with:
/// each package's profile layers and the project's components, built-ins
/// included, as [`crate::build::build`] takes them.
#[derive(Clone, Copy)]
pub struct Reading<'a> {
    /// The library.
    pub library: &'a Library,
    /// The caller.
    pub caller: &'a Caller,
    /// Each package's profile layers.
    pub layers: &'a PackageLayers,
    /// The project's components.
    pub declarations: &'a [Declaration],
}

/// Where `show` keeps the bodies it renders between runs, by a key over
/// every input a render reads.
pub trait RenderCache {
    /// The body kept under `key`.
    fn get(&self, key: &str) -> Option<String>;
    /// Keeps `body` under `key`.
    fn put(&self, key: &str, body: &str);
}

/// The profile layers each package's harnesses load.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PackageLayers {
    packages: BTreeMap<PackageName, ProfileLayers>,
    none: ProfileLayers,
}

impl PackageLayers {
    /// The `layers` of each package of `library` at its
    /// [`library::project_root`].
    #[must_use]
    pub fn new(library: &Library, layers: impl Fn(&Path) -> ProfileLayers) -> Self {
        let packages = library
            .packages()
            .iter()
            .map(|package| {
                let project = library::project_root(package.root());
                (package.name().clone(), layers(project))
            })
            .collect();
        Self {
            packages,
            none: ProfileLayers::default(),
        }
    }

    /// The layers of `package`, the embedded profiles alone for a package
    /// without any.
    fn of(&self, package: &PackageName) -> &ProfileLayers {
        self.packages.get(package).unwrap_or(&self.none)
    }
}

/// How the caller was detected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detection {
    /// `--harness`.
    Flag,
    /// `$HENIA_HARNESS`.
    Env,
    /// An ancestor process.
    Ancestor,
    /// `$AI_AGENT`.
    AiAgent,
    /// `$CODEX_THREAD_ID`.
    CodexThread,
    /// `$CLAUDECODE`.
    ClaudeCode,
    /// Nothing detected.
    None,
}

/// The environment variables caller detection reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CallerEnv {
    /// `$HENIA_HARNESS`.
    pub henia_harness: Option<String>,
    /// `$AI_AGENT`.
    pub ai_agent: Option<String>,
    /// `$CODEX_THREAD_ID`.
    pub codex_thread_id: Option<String>,
    /// `$CLAUDECODE`.
    pub claude_code: Option<String>,
}

/// The agent executables henia recognises, by base name.
const AGENTS: [(&str, &str); 6] = [
    ("claude", "claude"),
    ("claude-code", "claude"),
    ("codex", "codex"),
    ("pi", "pi"),
    ("omp", "omp"),
    ("opencode", "opencode"),
];

/// The caller: `flag`, else `$HENIA_HARNESS`, else the nearest of
/// `ancestors` (argument vectors, parent first) that runs an agent, else
/// `$AI_AGENT`, `$CODEX_THREAD_ID` and `$CLAUDECODE`; `none` is neutral.
#[must_use]
pub fn detect(
    flag: Option<&HarnessName>,
    env: &CallerEnv,
    ancestors: &[Vec<String>],
) -> (Caller, Detection) {
    let named = |name: &str| match name {
        "none" => Caller::Neutral,
        name => name.parse().map_or(Caller::Neutral, Caller::Harness),
    };
    if let Some(flag) = flag {
        return (named(flag.as_str()), Detection::Flag);
    }
    if let Some(harness) = set(env.henia_harness.as_ref()) {
        return (named(harness), Detection::Env);
    }
    let agent = |name: &str| {
        AGENTS
            .iter()
            .find(|(base, _)| *base == name)
            .map(|(_, harness)| *harness)
    };
    for argv in ancestors {
        let found = argv.iter().take(2).find_map(|word| {
            let base = Path::new(word).file_stem()?.to_str()?;
            agent(base)
        });
        if let Some(harness) = found {
            return (named(harness), Detection::Ancestor);
        }
    }
    if let Some(name) = set(env.ai_agent.as_ref()).and_then(|agent| agent.split('_').next())
        && !name.is_empty()
    {
        return (named(agent(name).unwrap_or(name)), Detection::AiAgent);
    }
    if set(env.codex_thread_id.as_ref()).is_some() {
        return (named("codex"), Detection::CodexThread);
    }
    if set(env.claude_code.as_ref()).is_some() {
        return (named("claude"), Detection::ClaudeCode);
    }
    (Caller::Neutral, Detection::None)
}

/// A variable's value, unless unset or empty.
fn set(value: Option<&String>) -> Option<&str> {
    value.map(String::as_str).filter(|value| !value.is_empty())
}

/// How much of a skill `show` prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShowView {
    /// The whole body.
    Full,
    /// The head.
    Head,
    /// The table of contents.
    Toc,
}

/// That the caller's installed copy of a skill is older than the library's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stale {
    harness: HarnessName,
    skill: SkillRef,
    installed: Revision12,
    current: Revision12,
}

impl fmt::Display for Stale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "henia: the {} copy of {} was installed from an older revision of the skill; run henia install to update it",
            self.harness, self.skill
        )
    }
}

/// A skill's or resource's sections, each as its `henia show` command,
/// printed in place of what is missing or over the budget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillContents(String);

impl fmt::Display for SkillContents {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What `show` prints.
#[derive(Clone)]
pub enum Shown {
    /// The rendered body, then a listing printed as is.
    Body {
        /// The text whose preloads run.
        text: String,
        /// The contents, resources and related skills after it.
        listing: String,
        /// Whether the caller's installed copy is stale.
        stale: Option<Stale>,
        /// Whether preloads run.
        preloads: PreloadsRun,
    },
    /// A resource file or directory listing, printed as is.
    Resource(String),
    /// The body is over the budget; its contents print instead.
    OverBudget {
        /// What is over.
        of: BudgetScope,
        /// How the skill or resource is written.
        name: String,
        /// The contents.
        contents: SkillContents,
    },
    /// The address names nothing; why.
    Missing(String),
    /// The address does not parse.
    Invalid(AddressError),
    /// The skill or resource has no such section.
    NoSection {
        /// How the skill or resource is written.
        name: String,
        /// The section.
        anchor: Anchor,
        /// Its contents.
        contents: SkillContents,
    },
    /// Diagnostics stopped the render.
    RenderStopped(Stopped),
}

impl fmt::Display for Shown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Body { text, listing, .. } => write!(f, "{text}{listing}"),
            Self::Resource(text) => f.write_str(text),
            Self::OverBudget {
                of: BudgetScope::Skill,
                name,
                contents,
            } => write!(
                f,
                "{name} exceeds the output budget; read its sections:\n\n{contents}"
            ),
            Self::OverBudget {
                of: BudgetScope::Section(anchor),
                name,
                contents,
            } => write!(
                f,
                "{name}#{anchor} exceeds the output budget; read its subsections:\n\n{contents}"
            ),
            Self::Missing(message) => writeln!(f, "henia: {message}"),
            Self::Invalid(error) => writeln!(f, "henia: {error}"),
            Self::NoSection {
                name,
                anchor,
                contents,
            } => write!(f, "henia: {name} has no section \"{anchor}\"\n{contents}"),
            Self::RenderStopped(stopped) => write!(f, "{stopped}"),
        }
    }
}

/// A render that component diagnostics stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stopped {
    skill: SkillId,
    caller: Caller,
    diagnostics: NonEmpty<Diagnostic>,
}

impl fmt::Display for Stopped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "henia: rendering {} for {:?} stopped:",
            self.skill,
            self.caller.to_string()
        )?;
        for diagnostic in &self.diagnostics {
            writeln!(f, "{diagnostic}")?;
        }
        Ok(())
    }
}

impl Stopped {
    /// The render of `skill` for `caller` that `diagnostics` stopped.
    #[must_use]
    pub fn new(skill: SkillId, caller: Caller, diagnostics: NonEmpty<Diagnostic>) -> Self {
        Self {
            skill,
            caller,
            diagnostics,
        }
    }
}

/// What is over the budget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BudgetScope {
    /// The whole skill.
    Skill,
    /// A section.
    Section(Anchor),
}

/// Whether a body's preloads run.
#[derive(Debug, Clone)]
pub enum PreloadsRun {
    /// They run.
    Ran,
    /// They do not; prints `henia: preloads not run: <err>`.
    NotRun(PreloadConfigError),
}

/// The revisions the caller's install manifests record: the project's for
/// its own and its dependencies' skills, the global one for global skills.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InstalledRevisions {
    project: BTreeMap<SkillName, Revision12>,
    global: BTreeMap<SkillName, Revision12>,
}

impl InstalledRevisions {
    /// The revisions of the project's and the global manifest.
    #[must_use]
    pub fn new(
        project: BTreeMap<SkillName, Revision12>,
        global: BTreeMap<SkillName, Revision12>,
    ) -> Self {
        Self { project, global }
    }

    fn of(&self, tier: Tier, name: &SkillName) -> Option<&Revision12> {
        match tier {
            Tier::Global => self.global.get(name),
            Tier::Project | Tier::Dependency => self.project.get(name),
        }
    }
}

/// What `context` prints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContextShown {
    /// The related skills and their contents.
    Related {
        /// The listing.
        text: String,
        /// Whether the budget cut it.
        cut: Cut,
    },
    /// The skill references nothing.
    NoReferences(SkillRef),
    /// The skill is not in the library; why.
    Missing(String),
    /// The address does not parse.
    Invalid(AddressError),
}

impl fmt::Display for ContextShown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Related { text, cut } => {
                f.write_str(text)?;
                match cut {
                    Cut::Complete => Ok(()),
                    Cut::AtBudget => writeln!(f, "henia: context truncated at the budget"),
                }
            }
            Self::NoReferences(skill) => {
                writeln!(f, "{skill} references no other library skills")
            }
            Self::Missing(message) => writeln!(f, "henia: {message}"),
            Self::Invalid(error) => writeln!(f, "henia: {error}"),
        }
    }
}

/// Whether the budget cut a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cut {
    /// Everything printed.
    Complete,
    /// The budget cut it.
    AtBudget,
}

/// Renders a skill or a part of one for the caller.
#[must_use]
pub fn show(
    reading: Reading<'_>,
    address: Result<Address, AddressError>,
    view: ShowView,
    installed: &InstalledRevisions,
    settings: &RuntimeSettings,
    cache: &dyn RenderCache,
) -> Shown {
    let Reading {
        library, caller, ..
    } = reading;
    let address = match address {
        Ok(address) => address,
        Err(error) => return Shown::Invalid(error),
    };
    let resolved = match library::lookup(library, &address) {
        Lookup::Found(resolved) => resolved,
        Lookup::Missing(miss) => return Shown::Missing(missed(library, address.skill(), &miss)),
    };
    let id = match &resolved {
        Resolved::Skill(id)
        | Resolved::Module(id, _)
        | Resolved::Directory(id, _)
        | Resolved::File(id, _) => id.clone(),
    };
    let Some(skill) = library.skill(&id) else {
        unreachable!("lookup resolves to a library skill");
    };
    let name = library::reference(library, &id).to_string();
    let disclose = discloses(skill, settings);
    match resolved {
        Resolved::Skill(_) => {}
        Resolved::Directory(_, dir) => {
            let rel = dir
                .as_path()
                .strip_prefix(skill.dir())
                .ok()
                .and_then(|rel| rel.to_str()?.parse::<RelPath>().ok());
            return Shown::Resource(resource_list(library, &id, &name, rel.as_ref()));
        }
        Resolved::Module(_, file) | Resolved::File(_, file) => {
            let section = match address.part() {
                Part::Module { section, .. } | Part::File { section, .. } => section.clone(),
                Part::Whole | Part::Section(_) => None,
            };
            return show_resource(skill, &name, file.as_path(), section.as_ref(), view);
        }
    }
    let renderer = Renderer::new(reading).cached(cache);
    let body = match renderer.rendered(&id, false) {
        Rendered::Body(body) => body,
        Rendered::Stopped(stopped) => return Shown::RenderStopped(stopped),
    };
    let preloads = match settings.preload() {
        Ok(_) => PreloadsRun::Ran,
        Err(error) => PreloadsRun::NotRun(error.clone()),
    };
    if view != ShowView::Full {
        return outline(&renderer, skill, &name, &body, view, disclose).map_or_else(
            Shown::RenderStopped,
            |(text, listing)| Shown::Body {
                text,
                listing,
                stale: stale(skill, &name, caller, installed, library),
                preloads,
            },
        );
    }
    if let Part::Section(anchor) = address.part() {
        return match section(&body, anchor) {
            Some(text) if text.len() <= OUTPUT_BUDGET => Shown::Body {
                text: text.to_owned(),
                listing: String::new(),
                stale: None,
                preloads,
            },
            Some(_) => Shown::OverBudget {
                of: BudgetScope::Section(anchor.clone()),
                name: name.clone(),
                contents: SkillContents(contents(&name, &body)),
            },
            None => Shown::NoSection {
                contents: SkillContents(contents(&name, &body)),
                name,
                anchor: anchor.clone(),
            },
        };
    }
    if body.len() > OUTPUT_BUDGET {
        return Shown::OverBudget {
            of: BudgetScope::Skill,
            contents: SkillContents(contents(&name, &body)),
            name,
        };
    }
    let listing = if disclose {
        resource_list(library, &id, &name, None)
    } else {
        String::new()
    };
    Shown::Body {
        text: body,
        listing,
        stale: None,
        preloads,
    }
}

/// What `--head` and `--toc` print: the head, whose preloads run, and the
/// contents, resources and related skills the head does not place itself.
fn outline(
    renderer: &Renderer<'_>,
    skill: &LibrarySkill,
    name: &str,
    body: &str,
    view: ShowView,
    disclose: bool,
) -> Result<(String, String), Stopped> {
    let id = skill.id();
    let mut text = String::new();
    let mut listing = String::new();
    let (mut placed_contents, mut placed_related) = (false, false);
    if view == ShowView::Head {
        let head = match renderer.rendered(id, true) {
            Rendered::Body(head) => head,
            Rendered::Stopped(stopped) => return Err(stopped),
        };
        let head = head.trim();
        let names = [id.name().as_str(), name];
        for found in preload::find(head) {
            match preload::classify(found.command()) {
                Command::Own(OwnCommand::ShowToc(skill) | OwnCommand::ShowHead(skill))
                    if names.contains(&skill.to_string().as_str()) =>
                {
                    placed_contents = true;
                }
                Command::Own(OwnCommand::Context(skill))
                    if names.contains(&skill.to_string().as_str()) =>
                {
                    placed_related = true;
                }
                _ => {}
            }
        }
        if !head.is_empty() {
            text = format!("{head}\n\n");
        }
    }
    if !placed_contents {
        let _ = write!(
            listing,
            "Read the sections of {name} as the task needs them:\n\n{}",
            contents(name, body)
        );
    }
    if disclose {
        listing.push_str(&resource_list(renderer.library, id, name, None));
    }
    if view == ShowView::Head && !placed_related {
        listing.push_str(&related(renderer, skill));
    }
    Ok((text, listing))
}

/// Lists the skills a skill references.
#[must_use]
pub fn context(reading: Reading<'_>, skill: Result<SkillRef, AddressError>) -> ContextShown {
    let library = reading.library;
    let skill = match skill {
        Ok(skill) => skill,
        Err(error) => return ContextShown::Invalid(error),
    };
    let address = Address::for_path(&skill, "");
    let id = match library::lookup(library, &address) {
        Lookup::Found(Resolved::Skill(id)) => id,
        Lookup::Found(_) => unreachable!("a whole-skill address resolves to its skill"),
        Lookup::Missing(miss) => {
            return ContextShown::Missing(missed(library, address.skill(), &miss));
        }
    };
    let Some(found) = library.skill(&id) else {
        unreachable!("lookup resolves to a library skill");
    };
    let renderer = Renderer::new(reading);
    let text = related(&renderer, found);
    if text.is_empty() {
        return ContextShown::NoReferences(library::reference(library, &id));
    }
    let text = text.trim_start_matches('\n');
    if text.len() > OUTPUT_BUDGET {
        let cut = text[..OUTPUT_BUDGET].rfind('\n').map_or(0, |at| at + 1);
        return ContextShown::Related {
            text: text[..cut].to_owned(),
            cut: Cut::AtBudget,
        };
    }
    ContextShown::Related {
        text: text.to_owned(),
        cut: Cut::Complete,
    }
}

/// The bodies of every library skill as `show` renders them for `caller`.
#[must_use]
pub fn rendered_bodies(reading: Reading<'_>) -> BTreeMap<SkillId, String> {
    let renderer = Renderer::new(reading);
    reading
        .library
        .ordered()
        .map(|(_, id, _)| (id.clone(), renderer.body(id)))
        .collect()
}

/// The text before and after the name in the code spans each library
/// skill's references to skills render as for the caller, for the skills
/// whose package configures the caller's harness.
#[must_use]
pub fn skill_syntax(reading: Reading<'_>) -> BTreeMap<SkillId, (String, String)> {
    let renderer = Renderer::new(reading);
    reading
        .library
        .ordered()
        .filter_map(|(package, id, _)| {
            let (harness, named) = renderer.package_harness(package);
            let (prefix, suffix) = harness.skill_syntax().filter(|_| named)?;
            Some((id.clone(), (prefix.to_owned(), suffix.to_owned())))
        })
        .collect()
}

/// A preload's delivered output, as `show` splices it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delivered {
    /// An own command's in-process answer, spliced raw.
    Resolved(String),
    /// A foreign preload's output, echoed in a `text` fence.
    Ran(String),
}

/// Splices the preloads `deliver` delivers into `body`: an own command's
/// answer raw, a mid-sentence one-line answer inline, a run's output in a
/// `text` fence after its command; a preload `deliver` returns `None` for
/// stays as written.
#[must_use]
pub fn expand(body: &str, mut deliver: impl FnMut(&Discovered) -> Option<Delivered>) -> String {
    let preloads = preload::find(body);
    if preloads.is_empty() {
        return body.to_owned();
    }
    let mut out = String::with_capacity(body.len());
    let mut last = 0;
    for found in preloads {
        let span = found.span();
        let (indent, block) = match found.shape() {
            Shape::Inline { indent, .. } => (indent.as_str(), false),
            Shape::Block { indent } => (indent.as_str(), true),
        };
        let Some(delivered) = deliver(&found) else {
            out.push_str(&body[last..span.end]);
            last = span.end;
            continue;
        };
        let (mut text, markdown) = match delivered {
            Delivered::Resolved(answer) => (answer, true),
            Delivered::Ran(output) => (fence(indent, found.command().as_str(), &output), false),
        };
        let mid_sentence = matches!(
            found.shape(),
            Shape::Inline {
                placement: Placement::MidSentence,
                ..
            }
        );
        if markdown
            && mid_sentence
            && let Some(span_text) = inline_span(&text)
        {
            out.push_str(&body[last..span.start]);
            out.push_str(span_text);
            last = span.end;
            continue;
        }
        if markdown {
            text = indented(indent, &text);
        }
        let segment = &body[last..span.start];
        out.push_str(if block {
            segment
        } else {
            segment.trim_end_matches([' ', '\t'])
        });
        last = span.end;
        if !block {
            if !text.is_empty() && !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            last += body[last..].len() - body[last..].trim_start_matches([' ', '\t']).len();
            if body[last..].starts_with('\n') {
                last += 1;
            } else if last < body.len() && !text.is_empty() {
                text.push_str(indent);
            }
        }
        out.push_str(&text);
        if text.is_empty() && out.ends_with("\n\n") && body[last..].starts_with('\n') {
            last += 1;
        }
    }
    out.push_str(&body[last..]);
    out
}

/// A one-line answer as it reads inside a sentence: without a list marker.
fn inline_span(markdown: &str) -> Option<&str> {
    let line = markdown.trim();
    let spans = !line.is_empty()
        && !line.contains('\n')
        && !line.starts_with("```")
        && !line.starts_with('#');
    spans.then(|| line.strip_prefix("- ").unwrap_or(line))
}

/// `markdown`'s non-empty lines after `prefix`; nothing for a blank answer.
fn indented(prefix: &str, markdown: &str) -> String {
    if markdown.trim().is_empty() {
        return String::new();
    }
    markdown
        .trim_end_matches('\n')
        .split('\n')
        .fold(String::new(), |mut out, line| {
            if !line.is_empty() {
                out.push_str(prefix);
            }
            out.push_str(line);
            out.push('\n');
            out
        })
}

/// A run's `command` and `output` in a `text` fence longer than any
/// backtick run they hold, each line after `indent`.
#[must_use]
pub fn fence(indent: &str, command: &str, output: &str) -> String {
    let held = format!("{command}{output}");
    let mut ticks = 3;
    while held.contains(&"`".repeat(ticks)) {
        ticks += 1;
    }
    let delimiter = format!("{indent}{}", "`".repeat(ticks));
    let mut out = format!("{delimiter}text\n");
    for (at, line) in command.split('\n').enumerate() {
        let prompt = if at == 0 { "$ " } else { "> " };
        let _ = writeln!(out, "{indent}{prompt}{line}");
    }
    if !output.is_empty() {
        for line in output.trim_end_matches('\n').split('\n') {
            let _ = writeln!(out, "{indent}{line}");
        }
    }
    let _ = writeln!(out, "{delimiter}");
    out
}

/// Where foreign preloads run: in the project, through the host, under the
/// preload settings and the platform's sandbox, probed on first use.
pub struct Runner<'a, H> {
    host: &'a H,
    settings: &'a preload::Settings,
    project: &'a Path,
    sandbox: OnceCell<Option<Sandbox>>,
}

impl<'a, H: Host> Runner<'a, H> {
    /// Runs preloads in `project` through `host` under `settings`.
    #[must_use]
    pub fn new(host: &'a H, settings: &'a preload::Settings, project: &'a Path) -> Self {
        Self {
            host,
            settings,
            project,
            sandbox: OnceCell::new(),
        }
    }

    /// Checks `command`, asks the policy about it and runs it in the sandbox.
    fn run(&self, asker: &Asker, dir: &Path, command: &CommandLine) -> Outcome {
        let consulted = preload::consult(
            self.host,
            &Command::Foreign(command.clone()),
            self.settings,
            &SkillDir::new(dir.to_owned()),
            self.project,
            asker,
        );
        let checked = match consulted {
            Ok(checked) => checked,
            Err(outcome) => return outcome,
        };
        let sandbox = *self.sandbox.get_or_init(preload::sandbox::probe);
        match preload::sandbox::run(&checked, self.project, self.settings, sandbox) {
            Ok(run) => preload::outcome(Ok(checked), run),
            Err(outcome) => outcome,
        }
    }
}

/// What `henia preload` prints and the outcome it ends with.
#[derive(Debug, Clone)]
pub struct Preloaded {
    /// The printed text.
    pub text: String,
    /// The outcome.
    pub outcome: Outcome,
}

/// What a run delivers below its command, as henia-go prints it.
fn delivered(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Ran { output, notes } => {
            let mut text = String::from_utf8_lossy(output).into_owned();
            if notes.is_empty() {
                return text;
            }
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            let notes: Vec<String> = notes.iter().map(ToString::to_string).collect();
            text + &notes.join("\n")
        }
        Outcome::Refused(refusal) => format!("henia: {refusal}"),
        Outcome::RefusedAfterRewrite { refusal, policy } => {
            format!("henia: {refusal} (after {policy} rewrote it)")
        }
        Outcome::PolicyFailed { policy, cause } => {
            format!("henia: blocked: {policy} failed: {cause}")
        }
        Outcome::NoBash => "henia: not run: bash not found".to_owned(),
        Outcome::Unsandboxable => "henia: not run: no write sandbox is available here; set [preload] unsandboxed = \"run\" in the user henia.toml to run preloads without one".to_owned(),
        Outcome::Undeclared { skill } => format!(
            "henia: {}",
            Refusal::not_a_preload(format!("{skill} declares no such preload"))
        ),
        Outcome::ConfigError(error) => format!("henia: preload not run: {error}"),
        Outcome::MissingSkill(_) => unreachable!("a missing skill is named where it is looked up"),
    }
}

/// The in-process answers to henia's own preloads: slots, contents and
/// context, against the library as the caller reads it.
pub struct Answers<'a> {
    renderer: Renderer<'a>,
    resolution: OnceCell<slots::Resolution>,
    depth: Cell<usize>,
}

impl<'a> Answers<'a> {
    /// The answers from the library as `reading` reads it.
    #[must_use]
    pub fn new(reading: Reading<'a>) -> Self {
        Self {
            renderer: Renderer::new(reading),
            resolution: OnceCell::new(),
            depth: Cell::new(0),
        }
    }

    /// The answer to `command`, when it is one henia answers in-process.
    #[must_use]
    pub fn answer(&self, command: &OwnCommand) -> Option<String> {
        let library = self.renderer.library;
        match command {
            OwnCommand::Slots {
                presentation,
                slots,
            } => {
                let requested: Vec<_> = slots.iter().cloned().collect();
                Some(self.slots(*presentation, &requested))
            }
            OwnCommand::ShowToc(skill) => Some(match self.skill(skill) {
                Ok(id) => {
                    let name = library::reference(library, &id).to_string();
                    contents(&name, &self.renderer.body(&id))
                }
                Err(message) => format!("henia: {message}\n"),
            }),
            OwnCommand::Context(skill) => Some(match self.skill(skill) {
                Ok(id) => library.skill(&id).map_or_else(String::new, |found| {
                    related(&self.renderer, found)
                        .trim_start_matches('\n')
                        .to_owned()
                }),
                Err(message) => format!("henia: {message}\n"),
            }),
            OwnCommand::ShowHead(_) => None,
        }
    }

    /// The providers of `requested` as Markdown pointers, or their content
    /// inline.
    #[must_use]
    pub fn slots(&self, presentation: Presentation, requested: &[SlotName]) -> String {
        let library = self.renderer.library;
        let resolution = self.resolution.get_or_init(|| {
            let (config, path) = project_config(library);
            slots::resolve(library, &config, &path)
        });
        if presentation == Presentation::Markdown || self.depth.get() >= INLINE_DEPTH {
            return slots::markdown(library, resolution, requested);
        }
        slots::inline(library, resolution, requested, |provider, kind| {
            self.content(provider, kind)
        })
    }

    /// The slots the `henia slots` preloads of `skill` apply, in order, as
    /// its body renders for the caller.
    ///
    /// # Errors
    ///
    /// Why `skill` names no library skill.
    pub fn applied(&self, skill: &SkillRef) -> Result<Vec<SlotName>, String> {
        let id = self.skill(skill)?;
        let mut found: Vec<SlotName> = Vec::new();
        for preload in preload::find(&self.renderer.body(&id)) {
            if let Command::Own(OwnCommand::Slots { slots, .. }) =
                preload::classify(preload.command())
            {
                for slot in &slots {
                    if !found.contains(slot) {
                        found.push(slot.clone());
                    }
                }
            }
        }
        Ok(found)
    }

    /// What `command`, a preload of `skill`, delivers: henia's own answer,
    /// else the outcome of running it.
    pub fn deliver(
        &self,
        runner: &Runner<'_, impl Host>,
        skill: &SkillId,
        command: &CommandLine,
    ) -> Delivered {
        if let Command::Own(own) = preload::classify(command)
            && let Some(answer) = self.answer(&own)
        {
            return Delivered::Resolved(answer);
        }
        Delivered::Ran(delivered(&self.run(runner, skill, command)))
    }

    /// `henia preload`: `command` when the skill written `skill` declares
    /// it, answered or run as `show` delivers it, above its outcome.
    pub fn preload(
        &self,
        runner: Result<&Runner<'_, impl Host>, &PreloadConfigError>,
        skill: &str,
        command: &CommandLine,
    ) -> Preloaded {
        let library = self.renderer.library;
        let shown = |outcome: Outcome| Preloaded {
            text: fence("", command.as_str(), &delivered(&outcome)),
            outcome,
        };
        let Ok(written) = skill.parse::<SkillRef>() else {
            return shown(Outcome::Refused(Refusal::not_a_preload(no_skill(skill))));
        };
        let id = match library::lookup(library, &Address::for_path(&written, "")) {
            Lookup::Found(Resolved::Skill(id)) => id,
            Lookup::Found(_) => unreachable!("a whole-skill address resolves to its skill"),
            Lookup::Missing(miss) => {
                let reason = missed(library, &written, &miss);
                return Preloaded {
                    text: fence(
                        "",
                        command.as_str(),
                        &format!("henia: {}", Refusal::not_a_preload(reason)),
                    ),
                    outcome: Outcome::MissingSkill(miss),
                };
            }
        };
        if !self.declares(&id, command) {
            return shown(Outcome::Undeclared {
                skill: library::reference(library, &id),
            });
        }
        let runner = match runner {
            Ok(runner) => runner,
            Err(error) => {
                let outcome = Outcome::ConfigError(error.clone());
                return Preloaded {
                    text: format!("{}\n", delivered(&outcome)),
                    outcome,
                };
            }
        };
        if let Command::Own(own) = preload::classify(command)
            && let Some(answer) = self.answer(&own)
        {
            return Preloaded {
                text: indented("", &answer),
                outcome: Outcome::Ran {
                    output: answer.into_bytes(),
                    notes: Vec::new(),
                },
            };
        }
        shown(self.run(runner, &id, command))
    }

    /// Runs `command`, a foreign preload of `skill`, asking the policy as
    /// the skill and the caller.
    fn run(
        &self,
        runner: &Runner<'_, impl Host>,
        skill: &SkillId,
        command: &CommandLine,
    ) -> Outcome {
        let library = self.renderer.library;
        let Some(found) = library.skill(skill) else {
            unreachable!("a looked up skill is in the library");
        };
        let tier = library
            .packages()
            .iter()
            .find(|package| package.name() == skill.package())
            .map_or(Tier::Global, Package::tier);
        let asker = Asker {
            skill: skill.name().clone(),
            package: skill.package().clone(),
            tier,
            caller: self.renderer.caller.clone(),
        };
        runner.run(&asker, found.dir(), command)
    }

    /// Whether `skill` declares `command`: its own `show --head`, `--toc`
    /// or `context`, or a preload of its body as it renders neutrally or for
    /// any harness its package configures.
    fn declares(&self, skill: &SkillId, command: &CommandLine) -> bool {
        if let Command::Own(
            OwnCommand::ShowHead(own) | OwnCommand::ShowToc(own) | OwnCommand::Context(own),
        ) = preload::classify(command)
            && own.to_string() == skill.name().as_str()
        {
            return true;
        }
        let renderer = &self.renderer;
        let harnesses = renderer
            .library
            .packages()
            .iter()
            .find(|package| package.name() == skill.package())
            .and_then(|package| match package.settings() {
                PackageSettings::Configured(config) => {
                    Some(config.harnesses().keys().cloned().collect::<Vec<_>>())
                }
                _ => None,
            })
            .unwrap_or_default();
        std::iter::once(Caller::Neutral)
            .chain(harnesses.into_iter().map(Caller::Harness))
            .any(|caller| {
                let reading = Reading {
                    library: renderer.library,
                    caller: &caller,
                    layers: renderer.layers,
                    declarations: renderer.declarations,
                };
                preload::find(&Renderer::new(reading).body(skill))
                    .iter()
                    .any(|found| preload::declares(found.command(), command))
            })
    }

    fn skill(&self, skill: &SkillRef) -> Result<SkillId, String> {
        let library = self.renderer.library;
        let address = Address::for_path(skill, "");
        match library::lookup(library, &address) {
            Lookup::Found(Resolved::Skill(id)) => Ok(id),
            Lookup::Found(_) => unreachable!("a whole-skill address resolves to its skill"),
            Lookup::Missing(miss) => Err(missed(library, address.skill(), &miss)),
        }
    }

    /// What `provider` fills its slot with, inline.
    fn content(&self, provider: &Provider, kind: ValueKind) -> String {
        let library = self.renderer.library;
        let slot = provider.slot();
        match (kind, provider.offer().payload()) {
            (ValueKind::Command, Payload::Command(line)) => format!("```bash\n{line}\n```"),
            (ValueKind::Text, Payload::Text(text)) => text.clone(),
            (ValueKind::Path, Payload::Path(path)) => {
                let file = library
                    .skill(provider.skill())
                    .map(|skill| skill.dir().join(path.as_path()));
                let text = library.skill(provider.skill()).and_then(|skill| {
                    let file = skill.dir().join(path.as_path());
                    skill
                        .files()
                        .iter()
                        .find(|source| source.path() == file)
                        .map(|source| source.text().to_owned())
                });
                match text {
                    Some(text) => self.nested(&text),
                    None => format!(
                        "henia: {slot}: open {}: no such file or directory",
                        file.unwrap_or_default().display()
                    ),
                }
            }
            (_, payload) => {
                let body = self.renderer.body(provider.skill());
                let body = match payload {
                    Payload::Section(anchor) => {
                        let Some(text) = section(&body, anchor) else {
                            let name = library::reference(library, provider.skill());
                            return format!("henia: {slot}: {name} has no section \"{anchor}\"");
                        };
                        text.to_owned()
                    }
                    _ => body,
                };
                self.nested(&body)
            }
        }
    }

    /// `text` with the own preloads it holds answered one level deeper.
    fn nested(&self, text: &str) -> String {
        self.depth.set(self.depth.get() + 1);
        let expanded = expand(text, |found| match preload::classify(found.command()) {
            Command::Own(own) => self.answer(&own).map(Delivered::Resolved),
            Command::Foreign(_) => None,
        });
        self.depth.set(self.depth.get() - 1);
        expanded
    }
}

/// What rendering a skill for the caller produced.
enum Rendered {
    Body(String),
    Stopped(Stopped),
}

/// The library as the caller reads it: every skill document expanded with
/// its package's components, each skill rendered with its package's harness
/// for the caller, or neutrally when the package configures none.
struct Renderer<'a> {
    library: &'a Library,
    caller: &'a Caller,
    layers: &'a PackageLayers,
    declarations: &'a [Declaration],
    expansions: OnceCell<BTreeMap<DocId, Expansion>>,
    cache: Option<&'a dyn RenderCache>,
    inputs: OnceCell<Sha256>,
}

impl<'a> Renderer<'a> {
    fn new(reading: Reading<'a>) -> Self {
        Self {
            library: reading.library,
            caller: reading.caller,
            layers: reading.layers,
            declarations: reading.declarations,
            expansions: OnceCell::new(),
            cache: None,
            inputs: OnceCell::new(),
        }
    }

    /// The renderer, keeping its bodies in `cache`.
    fn cached(self, cache: &'a dyn RenderCache) -> Self {
        Self {
            cache: Some(cache),
            ..self
        }
    }

    /// The cache key of the body of `id`, or its head alone: the digest of
    /// the henia version and every input a render reads.
    fn key(&self, id: &SkillId, head: bool) -> String {
        let inputs = self.inputs.get_or_init(|| {
            let inputs = format!(
                "{:?}\0{:?}\0{:?}\0{:?}",
                self.caller, self.layers, self.declarations, self.library
            );
            Sha256::of(inputs.as_bytes())
        });
        let key = format!("{}\0{inputs}\0{id}\0{head}", env!("CARGO_PKG_VERSION"));
        Sha256::of(key.as_bytes()).to_string()
    }

    /// The full body, a stopped render's message in its place.
    fn body(&self, id: &SkillId) -> String {
        match self.rendered(id, false) {
            Rendered::Body(body) => body,
            Rendered::Stopped(stopped) => stopped.to_string(),
        }
    }

    /// The body of `id`, or its head alone; a failed render's message
    /// before the canonical text.
    fn rendered(&self, id: &SkillId, head: bool) -> Rendered {
        let Some(skill) = self.library.skill(id) else {
            return Rendered::Body(String::new());
        };
        let canonical = canonical_body(skill);
        let Some(package) = self.package(id) else {
            return Rendered::Body(canonical);
        };
        let (harness, named) = self.package_harness(package);
        let served = self.served(package, &harness, named);
        let key = self.cache.map(|cache| (cache, self.key(id, head)));
        if let Some(body) = key.as_ref().and_then(|(cache, key)| cache.get(key)) {
            return Rendered::Body(body);
        }
        let doc = DocId::Skill(id.clone());
        match self.expansions().get(&doc) {
            Some(Expansion::Expanded(body)) => {
                match harness.render_shown(id, body, &served, self.library, head) {
                    Ok(text) => {
                        if let Some((cache, key)) = &key {
                            cache.put(key, &text);
                        }
                        Rendered::Body(text)
                    }
                    Err(cause) => Rendered::Body(format!(
                        "henia: rendering {id} for {:?} failed ({}); canonical text follows\n\n{canonical}",
                        self.caller.to_string(),
                        failure(&cause)
                    )),
                }
            }
            Some(Expansion::Diagnostics(diagnostics)) => Rendered::Stopped(Stopped {
                skill: id.clone(),
                caller: self.caller.clone(),
                diagnostics: diagnostics.clone(),
            }),
            None => Rendered::Body(canonical),
        }
    }

    fn package(&self, id: &SkillId) -> Option<&'a Package> {
        self.library
            .packages()
            .iter()
            .find(|package| package.name() == id.package())
    }

    /// The skills that render as their `henia show` command: every one but
    /// those of the package that its own harness for the caller builds and
    /// lets the agent invoke.
    fn served(&self, package: &Package, harness: &HarnessConfig, named: bool) -> BTreeSet<String> {
        self.library
            .ordered()
            .filter(|(owner, id, skill)| {
                !named
                    || owner.name() != package.name()
                    || !harness.projects_skill(id.name())
                    || build::manual(skill)
            })
            .map(|(_, id, _)| id.name().to_string())
            .collect()
    }

    fn expansions(&self) -> &BTreeMap<DocId, Expansion> {
        self.expansions.get_or_init(|| {
            let (config, _) = project_config(self.library);
            let target = match self.caller {
                Caller::Harness(name) => name.clone(),
                Caller::Neutral => neutral_name(),
            };
            let targets = Targets {
                harnesses: build::targets(self.library, &config),
                target,
            };
            let (units, failed) = self.units(&targets);
            component::expand_for_render(&units, &targets, self.library, &failed)
                .into_iter()
                .collect()
        })
    }

    /// A unit per skill document of the library, resources included, its
    /// body templated as build templates it, and the errors of each file
    /// before expansion: the `invalid-template` of a body that does not
    /// template and the source-stage component checks.
    fn units(&self, targets: &Targets) -> (Vec<Unit>, BTreeMap<String, Vec<Diagnostic>>) {
        let known = build::known(self.library);
        let mut units = Vec::new();
        let mut failures = Vec::new();
        let mut checked: BTreeMap<&PackageName, (Vec<Source>, Vec<Declaration>)> = BTreeMap::new();
        for (package, id, skill) in self.library.ordered() {
            let (harness, _) = self.package_harness(package);
            let declarations = build::components(package, self.declarations);
            let raw: Map<String, Value> = skill.frontmatter().clone().into_iter().collect();
            let scope = build::scope(&known, targets, &harness, package.name(), &raw);
            let mut unit = |doc: DocId, source: &Source| {
                let document = build::templated_body(source, &scope).map_or_else(
                    |message| {
                        let origin = Origin::new(source.path().to_string_lossy(), None)
                            .unwrap_or_else(|_| unreachable!("the origin names a file"));
                        failures.push(Diagnostic::error(
                            DiagnosticId::InvalidTemplate,
                            origin,
                            message,
                        ));
                        build::body(source)
                    },
                    |(document, _)| document,
                );
                checked
                    .entry(package.name())
                    .or_insert_with(|| (Vec::new(), declarations.clone()))
                    .0
                    .push(source.clone());
                units.push(Unit {
                    doc,
                    document,
                    declarations: declarations.clone(),
                    scope: scope.clone(),
                    variables: harness.variables().clone(),
                });
            };
            for source in skill.files() {
                let Some(rel) = skill
                    .relative(source)
                    .and_then(|rel| rel.parse::<RelPath>().ok())
                else {
                    continue;
                };
                let markdown = rel
                    .as_path()
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("md"));
                if rel.as_str() != "SKILL.md" && markdown {
                    unit(DocId::Resource(id.clone(), rel), source);
                }
            }
            let main = Source::new(skill.main(), skill.main_text().to_owned());
            unit(DocId::Skill(id.clone()), &main);
            failures.extend(build::untransformed(&main, &raw, &harness));
        }
        let packages = checked.iter().map(|(package, (sources, declarations))| {
            (*package, sources.as_slice(), declarations.as_slice())
        });
        let mut failed = build::source_checks(packages, &known, targets);
        for diagnostic in failures {
            failed
                .entry(diagnostic.origin().file().to_owned())
                .or_default()
                .push(diagnostic);
        }
        (units, failed)
    }

    /// The harness the skills of `package` render with for the caller: the
    /// package's own `[harness.<caller>]` table over its profile layers, and
    /// whether it has one, else the neutral harness.
    fn package_harness(&self, package: &Package) -> (HarnessConfig, bool) {
        let layers = self.layers.of(package.name());
        if let (Caller::Harness(name), PackageSettings::Configured(own)) =
            (self.caller, package.settings())
            && let Some(table) = own.harnesses().get(name)
            && let Ok(harness) = build::harness_config(name, table, own.build(), layers)
        {
            return (harness, true);
        }
        let harness = build::harness_config(
            &neutral_name(),
            &HarnessTable::default(),
            &build::defaults(),
            layers,
        )
        .unwrap_or_else(|_| unreachable!("an empty harness table parses"));
        (harness, false)
    }
}

/// The name a neutral caller's components expand for.
fn neutral_name() -> HarnessName {
    NEUTRAL
        .parse()
        .unwrap_or_else(|_| unreachable!("none is a harness name"))
}

/// The merged config of the project package and its henia.toml, else the
/// defaults and `henia.toml`.
pub(crate) fn project_config(library: &Library) -> (Config, std::path::PathBuf) {
    let project = library
        .packages()
        .iter()
        .find(|package| package.tier() == Tier::Project);
    match project.map(Package::settings) {
        Some(PackageSettings::Configured(own)) => (own.build().clone(), own.path().to_owned()),
        _ => (build::defaults(), "henia.toml".into()),
    }
}

/// Whether `show` lists the skill's resources: its frontmatter's
/// `henia.resources.disclosure`, else the setting.
fn discloses(skill: &LibrarySkill, settings: &RuntimeSettings) -> bool {
    skill
        .frontmatter()
        .get("henia")
        .and_then(|henia| henia.get("resources"))
        .and_then(|resources| resources.get("disclosure"))
        .and_then(Value::as_bool)
        .unwrap_or(settings.disclosure() == Disclosure::Listed)
}

/// The caller's stale installed copy of `skill`, when its manifest records
/// an older revision.
fn stale(
    skill: &LibrarySkill,
    name: &str,
    caller: &Caller,
    installed: &InstalledRevisions,
    library: &Library,
) -> Option<Stale> {
    let Caller::Harness(harness) = caller else {
        return None;
    };
    let tier = library
        .packages()
        .iter()
        .find(|package| package.name() == skill.id().package())?
        .tier();
    let recorded = installed.of(tier, skill.id().name())?;
    let current = crate::install::revision(skill);
    (*recorded != current).then(|| Stale {
        harness: harness.clone(),
        skill: name
            .parse()
            .unwrap_or_else(|_| library::reference(library, skill.id())),
        installed: recorded.clone(),
        current,
    })
}

/// Why the skill of `address` is missing, as henia-go words it.
#[must_use]
pub fn missed(library: &Library, written: impl fmt::Display, miss: &Miss) -> String {
    match miss {
        Miss::NoSkill { .. } => no_skill(written),
        Miss::Ambiguous { candidates, .. } => {
            let ids: Vec<String> = candidates.iter().map(ToString::to_string).collect();
            format!("\"{written}\" is ambiguous; name one of {}", ids.join(", "))
        }
        Miss::NoModule { skill, path } => {
            let modules = dotted(path);
            format!(
                "{}.{modules}: no module {modules}; henia show the skill to list its resources",
                library::reference(library, skill)
            )
        }
        Miss::FileAndDirectory { skill, path } => {
            let modules = dotted(path);
            let rel = modules.replace('.', "/");
            format!(
                "{}.{modules}: {modules} names both {rel}.md and {rel}/; address one by path",
                library::reference(library, skill)
            )
        }
        Miss::OutsideSkill { skill, path } => format!(
            "{}/{path}: resource paths stay inside the skill directory",
            library::reference(library, skill)
        ),
    }
}

fn no_skill(written: impl fmt::Display) -> String {
    format!("no skill named \"{written}\" in the library; henia ls lists them")
}

fn dotted(path: &NonEmpty<crate::name::ModuleSegment>) -> String {
    path.iter()
        .map(crate::name::ModuleSegment::as_str)
        .collect::<Vec<_>>()
        .join(".")
}

/// The skill's `SKILL.md` without its frontmatter.
fn canonical_body(skill: &LibrarySkill) -> String {
    let text = skill.main_text();
    let head = Frontmatter::parse(&skill.main().to_string_lossy(), text)
        .value
        .map_or(0, |head| head.body);
    text[head..].to_owned()
}

/// The render failure without the file it names.
fn failure(cause: &BuildError) -> String {
    match cause {
        BuildError::Document { message, .. } => message.clone(),
        other => other.to_string(),
    }
}

/// The text of the section `anchor` of `body`.
fn section<'b>(body: &'b str, anchor: &Anchor) -> Option<&'b str> {
    library::sections(Path::new(""), body)
        .into_iter()
        .find(|section| section.anchor == anchor.as_str())
        .and_then(|section| body.get(section.start as usize..section.end as usize))
}

/// Each section of `body` as a list item naming its `henia show` command,
/// nested by heading level.
fn contents(name: &str, body: &str) -> String {
    let mut out = String::new();
    let mut open: Vec<u32> = Vec::new();
    for section in library::sections(Path::new(""), body) {
        while open.last().is_some_and(|level| *level >= section.level) {
            open.pop();
        }
        let _ = writeln!(
            out,
            "{}- {}: `{}`",
            "  ".repeat(open.len()),
            section.title,
            slots::show(&format!("{name}#{}", section.anchor))
        );
        open.push(section.level);
    }
    out
}

/// The resources of skill `id` below `sub`, each as its address.
fn resource_list(library: &Library, id: &SkillId, name: &str, sub: Option<&RelPath>) -> String {
    let resources = library::resources(library, id, sub);
    if resources.is_empty() {
        return String::new();
    }
    let skill: SkillRef = name
        .parse()
        .unwrap_or_else(|_| library::reference(library, id));
    let mut out = String::from("\n## Resources\n\nRead one with `henia show <address>`:\n\n");
    for resource in resources {
        let (path, description, files) = match resource {
            Resource::File { path, description } => (path.to_string(), description, 0),
            Resource::Directory {
                path,
                description,
                files,
            } => (format!("{path}/"), description, files),
        };
        let _ = write!(out, "- `{}`", Address::for_path(&skill, &path));
        if files > 0 {
            let _ = write!(out, " ({files} files)");
        }
        if let Some(description) = description.filter(|text| !text.is_empty()) {
            let _ = write!(out, ": {description}");
        }
        out.push('\n');
    }
    out
}

/// A resource file of `skill` as `show` prints it.
fn show_resource(
    skill: &LibrarySkill,
    name: &str,
    file: &Path,
    section_anchor: Option<&Anchor>,
    view: ShowView,
) -> Shown {
    let rel = file.strip_prefix(skill.dir()).map_or_else(
        |_| file.display().to_string(),
        |rel| rel.display().to_string(),
    );
    let Some(source) = skill.files().iter().find(|source| source.path() == file) else {
        return Shown::Missing(format!(
            "{name}/{rel}: lstat {}: no such file or directory",
            file.display()
        ));
    };
    let text = library::resource_body(source);
    let skill_ref: SkillRef = name.parse().unwrap_or_else(|_| skill.id().to_ref());
    let address = Address::for_path(&skill_ref, &rel).to_string();
    if view == ShowView::Toc {
        return Shown::Resource(format!(
            "Read the sections of {address} as the task needs them:\n\n{}",
            contents(&address, text)
        ));
    }
    let text = match section_anchor {
        Some(anchor) => match section(text, anchor) {
            Some(text) => text,
            None => {
                return Shown::NoSection {
                    contents: SkillContents(contents(&address, text)),
                    name: address,
                    anchor: anchor.clone(),
                };
            }
        },
        None => text,
    };
    if text.len() > OUTPUT_BUDGET {
        return Shown::OverBudget {
            of: BudgetScope::Skill,
            contents: SkillContents(contents(&address, text)),
            name: address,
        };
    }
    Shown::Resource(text.to_owned())
}

/// The library skills the canonical body of `skill` references, each with
/// its description and contents, once and in order.
fn related(renderer: &Renderer<'_>, skill: &LibrarySkill) -> String {
    let library = renderer.library;
    let tree = MARKDOWN.parse("", &canonical_body(skill));
    let mut seen = BTreeSet::new();
    let mut out = String::new();
    for reference in crate::reference::recognize(&tree) {
        let RefTarget::Skill(address) = reference.target() else {
            continue;
        };
        let whole = Address::for_path(address.skill(), "");
        let Lookup::Found(Resolved::Skill(id)) = library::lookup(library, &whole) else {
            continue;
        };
        if id == *skill.id() || !seen.insert(id.clone()) {
            continue;
        }
        let Some(found) = library.skill(&id) else {
            continue;
        };
        let name = library::reference(library, &id).to_string();
        let description = found
            .frontmatter()
            .get("description")
            .and_then(Value::as_str)
            .map_or("", str::trim);
        let _ = writeln!(out, "\nSkill {name}: {description}");
        out.push_str(&contents(&name, &renderer.body(&id)));
    }
    out
}

#[cfg(test)]
mod tests;
