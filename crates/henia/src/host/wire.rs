//! What effects return.

use std::path::PathBuf;

/// henia's XDG directories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Directories {
    /// `$HENIA_CONFIG_DIR`, else `$XDG_CONFIG_HOME/henia`: the user
    /// henia.toml and layers.
    pub config: PathBuf,
    /// `$XDG_DATA_HOME/henia`: global packages.
    pub data: PathBuf,
    /// `$XDG_STATE_HOME/henia`: install records and package state.
    pub state: PathBuf,
    /// `$XDG_CACHE_HOME/henia`: render cache, schemas and tools.
    pub cache: PathBuf,
}

/// A running process as `ps` lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Process {
    /// Its id.
    pub pid: u32,
    /// Its parent's id.
    pub parent: u32,
    /// Its argument vector.
    pub argv: Vec<String>,
}

/// What a phora run printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhoraOutput {
    /// Its JSON event lines.
    pub events: Vec<String>,
    /// Its standard error.
    pub stderr: String,
}
