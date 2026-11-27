//! Install records and the install plan over meros.

pub mod wire;

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use crate::build::HarnessBuild;
use crate::name::{HarnessName, NameError, RelPath, Revision12, Sha256, SkillName};

/// Why an install record does not parse.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum InstallError {
    /// A record target that is not an absolute directory.
    #[error("install record target {0:?} is not an absolute directory")]
    Target(String),
    /// A recorded file or hash that does not parse.
    #[error("install record file {path:?}")]
    File {
        /// The recorded path.
        path: String,
        /// Why it does not parse.
        source: NameError,
    },
    /// A recorded revision that does not parse.
    #[error("install record revision of {skill:?}")]
    Revision {
        /// The recorded skill.
        skill: String,
        /// Why it does not parse.
        source: NameError,
    },
    /// A parked set filed under another target's key.
    #[error("parked install records {key} hold the records of {target}, whose key is {expected}")]
    ParkedKey {
        /// The key the set is filed under.
        key: TargetKey,
        /// The set's target.
        target: PathBuf,
        /// The target's key.
        expected: TargetKey,
    },
}

/// An absolute directory.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AbsDir(PathBuf);

impl AbsDir {
    /// The directory.
    #[must_use]
    pub fn as_path(&self) -> &Path {
        &self.0
    }
}

/// An absolute file path.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AbsPath(PathBuf);

/// A henia-go config unit id.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GoUnitId(String);

/// Where an install's records live.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Location {
    /// `<root>/.henia/state/install`.
    Project {
        /// The project directory.
        root: PathBuf,
    },
    /// `$XDG_STATE_HOME/henia/install`.
    Global {
        /// The state directory.
        state: PathBuf,
    },
}

/// The records of one install into one target.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordSet {
    target: AbsDir,
    files: BTreeMap<RelPath, Sha256>,
    revisions: BTreeMap<SkillName, Revision12>,
    roots: RootRecords,
    units: Units,
}

/// Whole files installed into the project root or the home directory.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RootRecords {
    project: Option<FileRecord>,
    home: Option<FileRecord>,
}

/// The whole files one install wrote into a root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRecord {
    target: AbsDir,
    files: BTreeMap<RelPath, Sha256>,
}

/// The config units a set owns, before and after the meros migration.
#[derive(Debug, Clone, PartialEq)]
pub enum Units {
    /// No config units.
    None,
    /// henia-go's `.units` record, not yet migrated.
    Legacy(BTreeMap<AbsPath, BTreeMap<GoUnitId, Sha256>>),
    /// meros records per config file.
    Meros(BTreeMap<AbsPath, meros::Record>),
}

/// A harness's active record set and the sets parked for other targets.
#[derive(Debug, Clone, PartialEq)]
pub struct InstallRecord {
    harness: HarnessName,
    location: Location,
    active: Option<RecordSet>,
    parked: BTreeMap<TargetKey, RecordSet>,
}

/// The key a target's parked set is filed under: `hex(sha256(target)[:6])`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TargetKey(Revision12);

impl TargetKey {
    /// The key of `target`.
    #[must_use]
    pub fn of(target: &Path) -> Self {
        Self(Sha256::of(target.as_os_str().as_encoded_bytes()).revision())
    }

    /// The key's text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl FromStr for TargetKey {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, NameError> {
        text.parse().map(Self)
    }
}

impl fmt::Display for TargetKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl TryFrom<wire::Manifest> for RecordSet {
    type Error = Vec<InstallError>;

    fn try_from(manifest: wire::Manifest) -> Result<Self, Vec<InstallError>> {
        let mut problems = Vec::new();
        let target = Path::new(&manifest.target);
        let target = if target.is_absolute() {
            Some(AbsDir(target.to_owned()))
        } else {
            problems.push(InstallError::Target(manifest.target.clone()));
            None
        };
        let mut files = BTreeMap::new();
        for (path, hash) in manifest.files {
            match path.parse().and_then(|rel| Ok((rel, hash.parse()?))) {
                Ok((rel, hash)) => {
                    files.insert(rel, hash);
                }
                Err(source) => problems.push(InstallError::File { path, source }),
            }
        }
        let mut revisions = BTreeMap::new();
        for (skill, revision) in manifest.revisions {
            match skill.parse().and_then(|name| Ok((name, revision.parse()?))) {
                Ok((name, revision)) => {
                    revisions.insert(name, revision);
                }
                Err(source) => problems.push(InstallError::Revision { skill, source }),
            }
        }
        match target {
            Some(target) if problems.is_empty() => Ok(Self {
                target,
                files,
                revisions,
                roots: RootRecords::default(),
                units: Units::None,
            }),
            _ => Err(problems),
        }
    }
}

impl InstallRecord {
    /// A harness's records, each parked set checked against its key.
    ///
    /// # Errors
    ///
    /// When a parked set is filed under another target's key.
    pub fn new(
        harness: HarnessName,
        location: Location,
        active: Option<RecordSet>,
        parked: Vec<(TargetKey, RecordSet)>,
    ) -> Result<Self, Vec<InstallError>> {
        let problems: Vec<InstallError> = parked
            .iter()
            .filter_map(|(key, set)| {
                let expected = TargetKey::of(set.target.as_path());
                (*key != expected).then(|| InstallError::ParkedKey {
                    key: key.clone(),
                    target: set.target.as_path().to_owned(),
                    expected,
                })
            })
            .collect();
        if problems.is_empty() {
            Ok(Self {
                harness,
                location,
                active,
                parked: parked.into_iter().collect(),
            })
        } else {
            Err(problems)
        }
    }
}

/// A file's state in its target before an install.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileState {
    /// Not there.
    Absent,
    /// Installed by henia and unchanged.
    Ours,
    /// Not henia's, but byte-identical to the build.
    Identical,
    /// In the way.
    Conflicting(ConflictCause),
}

/// Why a file is in the way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictCause {
    /// henia did not install it.
    Unowned,
    /// It was edited since henia installed it.
    Edited,
    /// It is a symlink.
    Symlink,
    /// It is a directory.
    Directory,
}

/// A config target as meros read it.
#[derive(Debug)]
pub enum ConfigTargetRead {
    /// The target's snapshot.
    Read(meros::Snapshot),
    /// meros refused the target; `--force` cannot override this.
    Refused {
        /// The target.
        file: AbsPath,
        /// Why meros refused it.
        cause: meros::ReadError,
    },
}

/// What an install did, per file and unit.
#[derive(Debug)]
#[expect(dead_code, reason = "read in HRS-016")]
pub struct Report {
    files: BTreeMap<AbsPath, FileOutcome>,
    units: BTreeMap<AbsPath, BTreeMap<meros::UnitKey, meros::Outcome>>,
    migrated: BTreeMap<AbsPath, Migration>,
    refused: BTreeMap<AbsPath, meros::ReadError>,
}

/// What an install did to one whole file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileOutcome {
    /// Written.
    Written,
    /// Already up to date.
    Unchanged,
    /// Removed.
    Removed,
    /// Kept because the user edited it.
    KeptEdited,
    /// Not written because of a conflict.
    Conflict(ConflictCause),
    /// Written over a conflict under `--force`.
    Forced(ConflictCause),
}

/// The henia-go units of one config file after migration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Migration {
    adopted: Vec<meros::UnitKey>,
    user_owned: Vec<GoUnitId>,
}

/// The result of an install command.
#[derive(Debug)]
pub enum InstallOutcome {
    /// Everything installed.
    Installed(Report),
    /// Some files or units conflict.
    Conflicts(Report),
    /// A disabled harness's files were removed.
    Uninstalled {
        /// How many files.
        removed: usize,
    },
    /// Nothing to install.
    NothingToInstall(NothingReason),
}

/// Why there is nothing to install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NothingReason(String);

/// What triggered an install.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    /// An install command.
    Explicit,
    /// A sync; a failure reports the harness as not installed.
    Sync,
}

/// The writes and removals an install will apply.
#[derive(Debug)]
#[expect(dead_code, reason = "read in HRS-016")]
pub struct InstallPlan {
    files: BTreeMap<AbsPath, FileState>,
    meros: Option<meros::Plan>,
}

/// Plans an install of the builds over the current records and targets.
#[must_use]
#[expect(clippy::todo, reason = "ported in HRS-016")]
pub fn plan(
    record: &InstallRecord,
    builds: &[HarnessBuild],
    targets: &[ConfigTargetRead],
    force: meros::Force,
    trigger: Trigger,
) -> InstallPlan {
    let _ = (record, builds, targets, force, trigger);
    todo!()
}

/// Reports an applied plan.
#[must_use]
#[expect(clippy::todo, reason = "ported in HRS-016")]
pub fn report(plan: &InstallPlan, applied: meros::Applied) -> InstallOutcome {
    let _ = (plan, applied);
    todo!()
}
