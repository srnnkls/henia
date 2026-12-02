//! Harness profiles and harness configuration.

mod compile;
mod embedded;
mod harness;
mod load;
mod project;
mod render;
mod schema;
pub mod wire;

pub(crate) use compile::tool_list;
pub(crate) use harness::deciding_profile;
pub use project::project;
pub(crate) use project::{json_frontmatter, source_file, support};

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::{Map, Value};

use crate::artifact::SupportFile;
use crate::config::ArtifactKinds;
use crate::name::{
    ArtifactName, CommandLine, DottedPath, FieldName, FileMode, FileName, HarnessName, NonEmpty,
    ProfileName, RelPath, SkillName, ToolName, VarName,
};
use crate::reference::RefKindTag;
use crate::template::Template;

pub use load::ProfileLayers;
pub use schema::Schemas;

/// Why a harness table or profile does not parse, or a profile does not
/// compile or render.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ProfileError {
    /// No embedded, user or project layer defines the profile.
    #[error("unknown profile {0:?}")]
    Unknown(String),
    /// A profile's merged layers do not parse.
    #[error("profile {profile}: {message}")]
    Load {
        /// The profile.
        profile: ProfileName,
        /// What is wrong.
        message: String,
    },
    /// A `[harness.X]` table does not parse.
    #[error("harness {harness}: {message}")]
    Harness {
        /// The harness.
        harness: HarnessName,
        /// What is wrong.
        message: String,
    },
    /// A harness without a profile carries config or a status line.
    #[error("config and statusline need a profile with [config] files")]
    NeedsProfile,
    /// An artifact's metadata does not compile through a profile.
    #[error("{0}")]
    Compile(String),
    /// A config file does not render.
    #[error("{0}")]
    Render(String),
    /// A schema is neither pinned nor fetched, or does not compile.
    #[error("schema {url} unavailable: {reason}")]
    SchemaUnavailable {
        /// The schema URL.
        url: String,
        /// Why.
        reason: String,
    },
    /// A value breaks its schema.
    #[error("{0}")]
    SchemaViolation(String),
}

/// What an artifact profile emits for one artifact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compiled {
    /// The harness frontmatter.
    pub frontmatter: Map<String, Value>,
    /// The sidecar files by path.
    pub files: BTreeMap<RelPath, String>,
    /// Problems that omit a field.
    pub warnings: Vec<String>,
}

/// What a harness's config file values read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigInput {
    /// `[shared]`.
    pub shared: Value,
    /// The harness inputs: the status line with its script as `content`.
    pub harness: Value,
    /// `[harness.X.config]`, keys naming a config file addressing it.
    pub native: Value,
    /// The render context: `name`, `profile`, `path`, `variables`, `tools`,
    /// `keys`, `install` and `install_dir`.
    pub ctx: Value,
}

/// The config files a harness profile renders.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RenderedConfig {
    /// The file contents by path.
    pub files: BTreeMap<RelPath, String>,
    /// The permissions of files not written `0644`.
    pub modes: BTreeMap<RelPath, FileMode>,
    /// Schema violations.
    pub warnings: Vec<String>,
}

/// A harness as henia renders for it.
#[derive(Debug, Clone)]
pub struct HarnessConfig {
    name: HarnessName,
    profiling: Profiling,
    strictness: Strictness,
    directives: DirectiveFormat,
    artifacts: ArtifactKinds,
    skills: SkillTarget,
    agents: ArtifactTarget,
    commands: ArtifactTarget,
    frontmatter: FrontmatterMapping,
    variables: BTreeMap<VarName, String>,
    tools: BTreeMap<ToolName, String>,
    references: BTreeMap<RefKindTag, Template>,
    files: BTreeMap<RelPath, SupportFile>,
}

/// `[harness.X.frontmatter]`: key renames and value maps.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FrontmatterMapping {
    rename: BTreeMap<FieldName, FieldName>,
    values: BTreeMap<FieldName, BTreeMap<String, String>>,
}

/// Whether a harness renders through a profile.
#[derive(Debug, Clone)]
pub enum Profiling {
    /// Through a profile.
    Profiled {
        /// The profile.
        profile: Box<HarnessProfile>,
        /// `[harness.X.config]`.
        config: NativeConfig,
        /// `[harness.X.default_config]`.
        default_config: DefaultConfig,
        /// The status line.
        statusline: Option<Statusline>,
    },
    /// Without a profile; config and status line need one.
    Unprofiled,
}

/// Native config by profile config file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NativeConfig(BTreeMap<FileName, Value>);

/// Defaults for keys a merged config file lacks.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DefaultConfig(BTreeMap<FileName, Value>);

/// Whether frontmatter problems fail the build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strictness {
    /// They warn.
    Warn,
    /// They fail.
    Fail,
}

/// How directives render.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirectiveFormat {
    /// As XML tags.
    Xml,
    /// As Markdown; `md` parses to this.
    Markdown,
    /// As written.
    Keep,
}

/// How a harness takes skills.
#[derive(Debug, Clone)]
pub enum SkillTarget {
    /// Through a skill profile, in the nested layout.
    Profiled {
        /// The profile.
        profile: ArtifactProfile,
        /// Static, dynamic or hybrid per skill.
        modes: SkillModes,
        /// Whether the catalog renders.
        catalog: Catalog,
    },
    /// Without a profile.
    Unprofiled {
        /// The output layout.
        layout: Layout,
        /// Static, dynamic or hybrid per skill.
        modes: SkillModes,
        /// Whether the catalog renders.
        catalog: Catalog,
    },
}

/// How a harness takes commands or agents.
#[derive(Debug, Clone)]
pub struct ArtifactTarget {
    layout: Layout,
    modes: ArtifactModes,
    profile: Option<ArtifactProfile>,
    /// The harness profile `profile` comes from, which its render context
    /// names.
    profile_name: Option<ProfileName>,
    /// The skill section of a per-type profile, whose preload support a
    /// command's preloads follow.
    preloads: Option<ArtifactProfile>,
}

/// The output layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// `<name>.md`.
    Flat,
    /// `<name>/<MAIN>.md`.
    Nested,
}

/// Skill modes: a default and the listed exceptions, one mode per name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillModes {
    default: SkillMode,
    listed: BTreeMap<SkillName, SkillMode>,
}

/// How a skill reaches a harness.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillMode {
    /// Built in full.
    Static,
    /// Served by `henia show`.
    Dynamic,
    /// Built with a head that `henia show` completes.
    Hybrid,
}

/// Command or agent modes: a default and the listed exceptions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactModes {
    default: ArtifactMode,
    listed: BTreeMap<ArtifactName, ArtifactMode>,
}

/// How a command or agent reaches a harness.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtifactMode {
    /// Built in full.
    Static,
    /// Served by `henia show`.
    Dynamic,
}

/// Whether the skill catalog renders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Catalog {
    /// It renders.
    Generate,
    /// It does not.
    Skip,
}

/// A harness status line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statusline {
    source: StatuslineSource,
    padding: Option<u32>,
    refresh_interval: Option<u32>,
    hide_vim_mode: Option<bool>,
}

/// What a status line runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatuslineSource {
    /// A command line.
    Command(CommandLine),
    /// An inline script.
    Script(String),
    /// A script file.
    File(PathBuf),
}

/// The built-in commands and agents a profile names.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Builtins {
    commands: Vec<String>,
    agents: Vec<String>,
}

/// The invocation controls a harness maps.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Controls {
    auto_invoke: bool,
    user_invocable: bool,
}

/// A merged harness profile.
#[derive(Debug, Clone)]
pub struct HarnessProfile {
    name: ProfileName,
    directives: DirectiveFormat,
    builtin: Builtins,
    skill: Option<ArtifactProfile>,
    agent: AgentProfile,
    config_files: BTreeMap<FileId, ConfigFile>,
}

impl HarnessProfile {
    /// The commands and agents built into the harness, as `command:<name>`
    /// and `agent:<name>`.
    pub(crate) fn builtins(&self) -> Vec<String> {
        let commands = self
            .builtin
            .commands
            .iter()
            .map(|name| format!("command:{name}"));
        let agents = self
            .builtin
            .agents
            .iter()
            .map(|name| format!("agent:{name}"));
        commands.chain(agents).collect()
    }
}

/// How a profile maps agents; `[command]` is reserved.
#[derive(Debug, Clone)]
pub enum AgentProfile {
    /// Its own `[agent]` section.
    Own(ArtifactProfile),
    /// The `[skill]` section.
    SkillProfile,
    /// Agents are not mapped.
    Unmapped,
}

/// How an artifact's metadata maps to a harness.
#[derive(Debug, Clone)]
pub struct ArtifactProfile {
    fields: NonEmpty<FieldName>,
    consume: Vec<FieldName>,
    controls: Controls,
    aliases: Vec<(FieldName, FieldName)>,
    computed: BTreeMap<FieldName, ProfileValue>,
    sidecars: BTreeMap<FileName, Sidecar>,
    preloads: PreloadSupport,
}

/// A file an artifact profile emits beside the artifact.
#[derive(Debug, Clone)]
pub struct Sidecar {
    path: NamePattern,
    format: FileFormat,
    value: ProfileValue,
}

/// A relative path with `{name}` placeholders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamePattern(String);

/// What computes a value: the profile's embedded Rust or a template.
#[derive(Debug, Clone)]
pub enum ProfileValue {
    /// Typed Rust of an embedded profile; `Err` is `require`'s message.
    Embedded(fn(&ComputeInput) -> Result<Option<Value>, String>),
    /// A template of a user or project profile layer.
    Expression(Template),
}

/// What a computed value reads by name: `input`, `settings`, `native` and
/// `ctx` for an artifact, `shared`, `harness` and `ctx` for a config file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComputeInput {
    scope: Value,
}

impl ComputeInput {
    /// The value of `name`; null when unset.
    fn get(&self, name: &str) -> &Value {
        self.scope.get(name).unwrap_or(&Value::Null)
    }
}

impl ProfileValue {
    /// The value over `input`; `None` for none.
    fn eval(&self, input: &ComputeInput) -> Result<Option<Value>, String> {
        match self {
            Self::Embedded(compute) => compute(input),
            Self::Expression(template) => crate::template::evaluate(template, &input.scope),
        }
    }
}

/// Whether a harness runs `!` preloads itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreloadSupport {
    /// It runs them.
    Native,
    /// henia projects their output.
    Projected,
}

/// A profile config file id.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FileId {
    /// `main`, which receives native keys that name no other file.
    Main,
    /// Another file.
    Named(FileName),
}

/// A JSON Schema URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaUrl(String);

/// A harness config file a profile writes.
#[derive(Debug, Clone)]
pub struct ConfigFile {
    path: RelPath,
    root: ConfigRoot,
    schema: Option<SchemaUrl>,
    mode: FileMode,
    value: Option<ProfileValue>,
    arrays: Arrays,
    #[expect(dead_code, reason = "profile layers merge it before load")]
    extend: Vec<DottedPath>,
    content: ConfigContent,
}

impl ConfigFile {
    /// The path below its root.
    pub(crate) fn path(&self) -> &RelPath {
        &self.path
    }

    /// The directory the path is relative to.
    pub(crate) fn root(&self) -> ConfigRoot {
        self.root
    }

    /// The JSON schema URL it validates against.
    pub(crate) fn schema(&self) -> Option<&str> {
        self.schema.as_ref().map(|url| url.0.as_str())
    }

    /// Whether install owns it whole or by units.
    pub(crate) fn content(&self) -> &ConfigContent {
        &self.content
    }
}

/// The directory a config file's path is relative to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigRoot {
    /// The harness directory.
    Harness,
    /// The project root.
    Project,
    /// The home directory.
    Home,
}

/// Whether install owns a config file whole or by units.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigContent {
    /// The whole file.
    Whole {
        /// The file format.
        format: FileFormat,
    },
    /// Units inside a structured file.
    Merged {
        /// The file format.
        format: StructuredFormat,
        /// The paths whose members are units, with their identity.
        entries: BTreeMap<DottedPath, EntryIdentity>,
    },
}

/// A config file format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileFormat {
    /// JSON.
    Json,
    /// TOML.
    Toml,
    /// YAML.
    Yaml,
    /// Plain text.
    Text,
}

/// A format meros can merge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StructuredFormat {
    /// JSON.
    Json,
    /// TOML.
    Toml,
    /// YAML.
    Yaml,
}

/// How later layers' arrays combine with earlier ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrays {
    /// Later arrays replace earlier ones.
    Replace,
    /// Later arrays append.
    Concat,
}

/// How the members of an entries path are told apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryIdentity {
    /// By the shape of the value.
    ByShape,
    /// By a field of each member.
    Keyed(FieldName),
}

/// Each profile's config paths whose arrays later henia.toml layers extend.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Extensions(BTreeMap<ProfileName, Vec<DottedPath>>);

impl Extensions {
    /// The extensions of the profiles henia embeds.
    #[must_use]
    pub fn embedded() -> Self {
        Self::layered(&ProfileLayers::default())
    }

    /// The extensions of every profile `layers` define, merged across their
    /// embedded, user and project layers; a profile whose layers do not
    /// parse extends nothing.
    #[must_use]
    pub fn layered(layers: &ProfileLayers) -> Self {
        Self(
            layers
                .names()
                .into_iter()
                .filter_map(|name| {
                    let merged = layers.merged(&name).ok()?;
                    let profile = serde_json::from_value(merged).ok()?;
                    Some((name, extend_paths(profile)))
                })
                .collect(),
        )
    }

    /// The extended paths of `profile`; none for a profile it does not know.
    #[must_use]
    pub fn paths(&self, profile: &ProfileName) -> &[DottedPath] {
        self.0.get(profile).map_or(&[], Vec::as_slice)
    }
}

/// The `extend` paths of a profile's config files, each under its file id
/// and, for the main file, also bare.
fn extend_paths(profile: wire::ProfileToml) -> Vec<DottedPath> {
    let files = profile
        .config
        .and_then(|config| config.files)
        .unwrap_or_default();
    let mut paths = Vec::new();
    for (id, file) in files {
        for path in file.extend.unwrap_or_default() {
            paths.push(format!("{id}.{path}"));
            if id == "main" {
                paths.push(path);
            }
        }
    }
    let mut paths: Vec<DottedPath> = paths.iter().filter_map(|path| path.parse().ok()).collect();
    paths.sort();
    paths
}

/// `override` merged over `base`: tables merge by key, arrays concatenate
/// when `concat` holds, and any other later value replaces the earlier one.
pub(crate) fn merge(base: Value, over: Value, concat: bool) -> Value {
    match (base, over) {
        (Value::Object(mut base), Value::Object(over)) => {
            merge_tables(&mut base, over, concat);
            Value::Object(base)
        }
        (Value::Array(mut base), Value::Array(over)) if concat => {
            base.extend(over);
            Value::Array(base)
        }
        (_, over) => over,
    }
}

/// [`merge`] of the table `over` into the table `base`.
pub(crate) fn merge_tables(base: &mut Map<String, Value>, over: Map<String, Value>, concat: bool) {
    for (key, value) in over {
        let merged = match base.remove(&key) {
            Some(earlier) => merge(earlier, value, concat),
            None => value,
        };
        base.insert(key, merged);
    }
}

/// The profiles henia embeds, by name.
const EMBEDDED: [(&str, &str); 11] = [
    ("agentskills", include_str!("../profiles/agentskills.toml")),
    ("chatgpt", include_str!("../profiles/chatgpt.toml")),
    ("claude", include_str!("../profiles/claude.toml")),
    (
        "claude-upload",
        include_str!("../profiles/claude-upload.toml"),
    ),
    ("codex", include_str!("../profiles/codex.toml")),
    ("cursor", include_str!("../profiles/cursor.toml")),
    ("gemini", include_str!("../profiles/gemini.toml")),
    ("github", include_str!("../profiles/github.toml")),
    ("omp", include_str!("../profiles/omp.toml")),
    ("opencode", include_str!("../profiles/opencode.toml")),
    ("pi", include_str!("../profiles/pi.toml")),
];

#[cfg(test)]
mod tests;
