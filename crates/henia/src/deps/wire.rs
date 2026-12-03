//! `[dependencies.<name>]`, the generated phora manifest and the lock.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One `[dependencies.<name>]` table.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Dependency {
    /// A forge repository, `<owner>/<repo>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    /// The forge of `repo`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// A git URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git: Option<String>,
    /// A local directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// A branch pin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// A tag pin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// A revision pin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rev: Option<String>,
    /// The package directory inside the source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    /// The skills to take.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills: Option<Vec<String>>,
    /// Deploy a path dependency as a link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<bool>,
    /// Take what the package's phora.toml publishes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transitive: Option<bool>,
    /// Keys henia does not know.
    #[serde(flatten)]
    pub unknown: BTreeMap<String, Value>,
}

/// The phora.toml henia generates from its dependencies.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PhoraToml {
    /// `[sources.<key>]`.
    #[serde(default)]
    pub sources: BTreeMap<String, PhoraSource>,
    /// `[targets.<key>]`.
    #[serde(default)]
    pub targets: BTreeMap<String, PhoraTarget>,
}

/// One phora source.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoraSource {
    /// The forge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// A forge repository.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    /// A git URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git: Option<String>,
    /// A local directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// A branch pin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// A tag pin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// A revision pin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rev: Option<String>,
    /// The directory inside the source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    /// `link` for a live path deployment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deploy: Option<String>,
    /// Take what the source's phora.toml publishes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transitive: Option<bool>,
    /// The paths a skill filter takes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include: Option<Vec<String>>,
}

/// One phora target.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhoraTarget {
    /// The store directory, relative to the state directory.
    pub path: String,
    /// The source keys, or a table of sources with their `take` rules.
    pub sources: Value,
}

/// henia.lock and phora.lock.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Lock {
    /// The lock format version.
    pub version: i64,
    /// The locked sources, sorted by name.
    #[serde(default)]
    pub sources: Vec<BTreeMap<String, Value>>,
}

/// The `[dependencies]` of a henia.toml, its other tables ignored.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Manifest {
    /// `[dependencies.<name>]`.
    #[serde(default)]
    pub dependencies: BTreeMap<String, Dependency>,
    /// `[package]`, its other keys ignored.
    #[serde(default)]
    pub package: Requires,
}

/// The `requires` and `files` of a `[package]`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Requires {
    /// The `[dependencies]` entries consumers sync with the package.
    #[serde(default)]
    pub requires: Vec<String>,
    /// The package-relative files and directories consumers may source.
    #[serde(default)]
    pub files: Vec<String>,
}
