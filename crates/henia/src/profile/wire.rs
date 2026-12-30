//! `[harness.<name>]` tables and harness profile TOML layers.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `[harness.<name>]` in henia.toml.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HarnessTable {
    /// `[harness.X.files."<out-path>"]` support files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<BTreeMap<String, SupportFileToml>>,
    /// The harness profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Whether `henia run` isolates the harness in an isolated project;
    /// project files only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isolation: Option<bool>,
    /// Whether frontmatter problems fail the build.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strict: Option<bool>,
    /// `xml`, `markdown`, `md` or `keep`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directives: Option<String>,
    /// `flat` or `nested`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<String>,
    /// The artifact kinds this harness builds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifacts: Option<Vec<String>>,
    /// Frontmatter renames and value maps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frontmatter: Option<FrontmatterToml>,
    /// Template variables.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variables: Option<BTreeMap<String, String>>,
    /// Tool names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<BTreeMap<String, String>>,
    /// Reference format templates by kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub references: Option<BTreeMap<String, String>>,
    /// `[harness.X.skills]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills: Option<ArtifactsToml>,
    /// `[harness.X.agents]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agents: Option<ArtifactsToml>,
    /// `[harness.X.commands]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commands: Option<ArtifactsToml>,
    /// Native config by profile config file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<BTreeMap<String, Value>>,
    /// Defaults for keys a merged config file lacks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_config: Option<BTreeMap<String, Value>>,
    /// The status line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub statusline: Option<BTreeMap<String, Value>>,
    /// Keys henia does not know.
    #[serde(flatten)]
    pub unknown: BTreeMap<String, Value>,
}

/// One support file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SupportFileToml {
    /// The source file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The package that offers `source`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
    /// Text replacements, old to new.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replace: Option<BTreeMap<String, String>>,
    /// Keys henia does not know.
    #[serde(flatten)]
    pub unknown: BTreeMap<String, Value>,
}

/// `frontmatter = { rename, values }`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FrontmatterToml {
    /// Key renames.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rename: Option<BTreeMap<String, String>>,
    /// Value maps per key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<BTreeMap<String, BTreeMap<String, String>>>,
    /// Keys henia does not know.
    #[serde(flatten)]
    pub unknown: BTreeMap<String, Value>,
}

/// `[harness.X.skills|agents|commands]`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ArtifactsToml {
    /// The artifact profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// `flat` or `nested`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<String>,
    /// Frontmatter renames and value maps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frontmatter: Option<FrontmatterToml>,
    /// `static`, `dynamic` or `hybrid`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// Names built statically.
    #[serde(rename = "static", default, skip_serializing_if = "Option::is_none")]
    pub static_names: Option<Vec<String>>,
    /// Names served dynamically.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dynamic: Option<Vec<String>>,
    /// Names built with a dynamic body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hybrid: Option<Vec<String>>,
    /// Whether the skill catalog renders.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog: Option<bool>,
    /// Keys henia does not know.
    #[serde(flatten)]
    pub unknown: BTreeMap<String, Value>,
}

/// One harness profile layer: embedded, user or project `transform.toml`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileToml {
    /// `xml`, `markdown`, `md` or `keep`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directives: Option<String>,
    /// Built-in command names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commands: Option<Vec<String>>,
    /// Built-in agent names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agents: Option<Vec<String>>,
    /// `[skill]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<ArtifactProfileToml>,
    /// `[agent]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<ArtifactProfileToml>,
    /// `[command]`, reserved and empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<BTreeMap<String, Value>>,
    /// `[config]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<ConfigToml>,
    /// Flat form of `[skill] fields`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<Vec<String>>,
    /// Flat form of `[skill] consume`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consume: Option<Vec<String>>,
    /// Flat form of `[skill] controls`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controls: Option<Vec<String>>,
    /// Flat form of `[skill] aliases`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aliases: Option<BTreeMap<String, String>>,
    /// Flat form of `[skill] computed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computed: Option<BTreeMap<String, String>>,
    /// Flat form of `[skill] files`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<BTreeMap<String, SidecarToml>>,
    /// Flat form of `[skill] preloads`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preloads: Option<bool>,
}

/// `[skill]` or `[agent]` of a profile.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtifactProfileToml {
    /// The output frontmatter keys.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<Vec<String>>,
    /// Keys removed after computed fields run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consume: Option<Vec<String>>,
    /// The invocation controls the harness maps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controls: Option<Vec<String>>,
    /// Canonical to harness key renames.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aliases: Option<BTreeMap<String, String>>,
    /// Computed field expressions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computed: Option<BTreeMap<String, String>>,
    /// Sidecar files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<BTreeMap<String, SidecarToml>>,
    /// Whether the harness runs preloads natively.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preloads: Option<bool>,
}

/// A sidecar file of an artifact profile.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SidecarToml {
    /// The path, with `{name}` placeholders.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// `yaml`, `json` or `text`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    /// The value expression.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

/// `[config]` of a profile.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigToml {
    /// `[config.files.<id>]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<BTreeMap<String, ConfigFileToml>>,
}

/// `[config.files.<id>]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigFileToml {
    /// The path, relative to its root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// `yaml`, `json`, `toml` or `text`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    /// The value expression.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// A JSON Schema URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    /// `replace` or `concat`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arrays: Option<String>,
    /// Octal permissions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// `harness`, `project` or `home`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    /// Whether install owns units rather than the whole file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge: Option<bool>,
    /// Dotted paths whose members are units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entries: Option<Vec<String>>,
    /// Dotted paths of arrays later henia.toml layers extend.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extend: Option<Vec<String>>,
}
