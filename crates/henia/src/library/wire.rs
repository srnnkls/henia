//! The `ls --json` row.

use serde::{Deserialize, Serialize};

/// One catalog entry as `henia ls --json` prints it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// `<package>:<name>`.
    pub id: String,
    /// The skill's directory name.
    pub name: String,
    /// The package.
    pub package: String,
    /// `project`, `dependency` or `global`.
    pub tier: String,
    /// The skill directory.
    pub path: String,
    /// The trimmed frontmatter description.
    pub description: String,
    /// The skill directory digest; filled only by the index.
    pub digest: String,
    /// The heading sections; filled only by the index.
    pub sections: Vec<Section>,
}

/// A heading section of a skill body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    /// The heading anchor.
    pub anchor: String,
    /// The heading text.
    pub title: String,
    /// The heading level.
    pub level: u32,
    /// The first line.
    pub start: u32,
    /// The last line.
    pub end: u32,
}
