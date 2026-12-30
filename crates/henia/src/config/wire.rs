//! henia.toml, per file, as henia-go reads it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{deps, lint, preload, profile};

/// One henia.toml: project, `.local`, user, package or embedded defaults.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HeniaToml {
    /// `[lint]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lint: Option<lint::wire::LintToml>,
    /// The artifact kinds to build.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifacts: Option<Vec<String>>,
    /// `[shared]`, fed to every harness's config rendering.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared: Option<BTreeMap<String, Value>>,
    /// `[build]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<BuildToml>,
    /// `[harness.<name>]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<BTreeMap<String, profile::wire::HarnessTable>>,
    /// `[preload]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preload: Option<preload::wire::PreloadToml>,
    /// `[resources]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resources: Option<ResourcesToml>,
    /// `[dependencies.<name>]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dependencies: Option<BTreeMap<String, deps::wire::Dependency>>,
    /// `[slots."<slot>"]` or nested `[slots.<a>.<b>]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slots: Option<BTreeMap<String, Value>>,
    /// `[install.<harness>]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install: Option<BTreeMap<String, InstallToml>>,
    /// Whether global installs add the henia skill.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install_henia_skill: Option<bool>,
    /// Whether the project reads nothing of the user's but `[preload]`;
    /// project files only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isolation: Option<bool>,
    /// `[package]`, what the package offers its consumers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<PackageToml>,
    /// Keys henia does not know.
    #[serde(flatten)]
    pub unknown: BTreeMap<String, Value>,
}

/// `[package]`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PackageToml {
    /// The artifact directories consumers load.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifacts: Option<Vec<String>>,
    /// The `.henia/harnesses` profiles consumers may name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profiles: Option<Vec<String>>,
    /// The package-relative files consumers may source; a trailing `/`
    /// offers a directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<String>>,
    /// Whether the `.henia/lint` modules join consumers' lint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lint: Option<bool>,
    /// The `[dependencies]` entries consumers sync with the package.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires: Option<Vec<String>>,
    /// The slots the package's skills fill that its consumers declare.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fills: Option<Vec<String>>,
    /// `[package.slots."<slot>"]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slots: Option<BTreeMap<String, Value>>,
    /// Keys henia does not know.
    #[serde(flatten)]
    pub unknown: BTreeMap<String, Value>,
}

/// `[build]`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BuildToml {
    /// Remove the output before building.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clean: Option<bool>,
    /// The output directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// Keys henia does not know.
    #[serde(flatten)]
    pub unknown: BTreeMap<String, Value>,
}

/// `[resources]`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ResourcesToml {
    /// Whether `show` lists a skill's resources.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disclosure: Option<bool>,
    /// Whether package resources are linked into skills.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<bool>,
    /// Keys henia does not know.
    #[serde(flatten)]
    pub unknown: BTreeMap<String, Value>,
}

/// `[install.<harness>]`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct InstallToml {
    /// The install directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// `false` uninstalls the harness.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// Keys henia does not know.
    #[serde(flatten)]
    pub unknown: BTreeMap<String, Value>,
}

/// The tables runtime settings read from a raw henia.toml; other keys are
/// ignored.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RuntimeToml {
    /// `[preload]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preload: Option<preload::wire::PreloadToml>,
    /// `[resources]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resources: Option<ResourcesToml>,
}
