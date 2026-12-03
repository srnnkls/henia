//! Install record files, as henia-go writes them: 2-space indent, no
//! trailing newline.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// `<harness>.json`, `<harness>.project.json` and `<harness>.home.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// The directory the files went into.
    pub target: String,
    /// Relative path to the sha256 of the installed bytes.
    pub files: BTreeMap<String, String>,
    /// Skill to the revision installed; only on the main manifest.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub revisions: BTreeMap<String, String>,
}

/// `<harness>.units.json`: destination file to unit id to unit hash.
pub type UnitsFile = BTreeMap<String, BTreeMap<String, String>>;

/// `<harness>.meros.json`: destination file to its meros record.
pub type MerosRecords = BTreeMap<String, meros::Record>;
