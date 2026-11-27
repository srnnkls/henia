//! The `ls --json` row and the files a store key reads.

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
    /// The byte offset in the body of the heading's line.
    pub start: u32,
    /// The byte offset in the body where the next heading of this level or
    /// above starts, else the body's length.
    pub end: u32,
}

/// The files of a project that name its package store, as the host read
/// them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreFiles {
    /// `henia.toml`.
    pub manifest: String,
    /// `henia.local.toml`, when present.
    pub local_manifest: Option<String>,
    /// `henia.lock`, when present.
    pub lock: Option<String>,
    /// `henia.local.lock`, when present.
    pub local_lock: Option<String>,
}
