//! Install records and the install over meros.

mod files;
mod migrate;
mod records;
mod targets;
mod units;
pub mod wire;

pub use targets::{HarnessTarget, TargetScope, homes, targets};
pub use units::config_targets;

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use crate::build::{DocumentOutcome, HarnessBuild};
use crate::host::{Host, HostError};
use crate::library::{Library, LibrarySkill};
use crate::name::{HarnessName, NameError, RelPath, Revision12, Sha256, SkillName};
use crate::profile::{HarnessConfig, Schemas, Strictness};

/// Why an install or its records fail.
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
    /// A path that is not absolute.
    #[error("{} is not an absolute path", .0.display())]
    NotAbsolute(PathBuf),
    /// A record file that does not parse.
    #[error("{}: {reason}", file.display())]
    Record {
        /// The record file.
        file: PathBuf,
        /// Why it does not parse.
        reason: String,
    },
    /// An `[install.<harness>]` table no target resolves for.
    #[error("{0}")]
    Unresolved(String),
    /// Documents of the harness build failed.
    #[error("the build failed: {0}")]
    Build(String),
    /// A strict harness's merged config breaks its schema.
    #[error("invalid config: {0}")]
    Invalid(String),
    /// A directory on an installed file's path is a symlink.
    #[error("{} is a symlink; henia does not write through it", .0.display())]
    Symlinked(PathBuf),
    /// meros could not plan or apply.
    #[error("{0}")]
    Meros(String),
    /// A host read or write failed.
    #[error("{0}")]
    Host(String),
}

impl From<HostError> for InstallError {
    fn from(error: HostError) -> Self {
        Self::Host(crate::problem::chained(&error))
    }
}

/// `error` with its causes, as an install error.
fn meros_error(error: &dyn std::error::Error) -> InstallError {
    InstallError::Meros(crate::problem::chained(error))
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

impl TryFrom<PathBuf> for AbsDir {
    type Error = InstallError;

    fn try_from(path: PathBuf) -> Result<Self, InstallError> {
        if path.is_absolute() {
            Ok(Self(path))
        } else {
            Err(InstallError::NotAbsolute(path))
        }
    }
}

/// An absolute file path.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AbsPath(PathBuf);

impl AbsPath {
    /// The path.
    #[must_use]
    pub fn as_path(&self) -> &Path {
        &self.0
    }
}

/// A henia-go config unit id.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GoUnitId(String);

impl GoUnitId {
    /// The id's text, as henia-go recorded it.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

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

impl Location {
    /// The directory holding the record files.
    fn dir(&self) -> PathBuf {
        match self {
            Self::Project { root } => root.join(".henia/state/install"),
            Self::Global { state } => state.join("install"),
        }
    }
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

impl RecordSet {
    /// No records yet for `target`.
    fn empty(target: AbsDir) -> Self {
        Self {
            target,
            files: BTreeMap::new(),
            revisions: BTreeMap::new(),
            roots: RootRecords::default(),
            units: Units::None,
        }
    }

    /// The directory the files went into.
    #[must_use]
    pub fn target(&self) -> &AbsDir {
        &self.target
    }

    /// The revision of each installed skill.
    #[must_use]
    pub fn revisions(&self) -> &BTreeMap<SkillName, Revision12> {
        &self.revisions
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
#[derive(Debug, Default)]
pub struct Report {
    files: BTreeMap<AbsPath, FileOutcome>,
    units: BTreeMap<AbsPath, BTreeMap<meros::UnitKey, meros::Outcome>>,
    migrated: BTreeMap<AbsPath, Migration>,
    refused: BTreeMap<AbsPath, meros::ReadError>,
    warnings: Vec<String>,
}

impl Report {
    /// What the install did to each whole file.
    #[must_use]
    pub fn files(&self) -> &BTreeMap<AbsPath, FileOutcome> {
        &self.files
    }

    /// Each config file's unit outcomes, as meros planned or applied them.
    #[must_use]
    pub fn units(&self) -> &BTreeMap<AbsPath, BTreeMap<meros::UnitKey, meros::Outcome>> {
        &self.units
    }

    /// The config files whose henia-go units the install migrated; a
    /// `Conflicts` report carries a migration not yet written.
    #[must_use]
    pub fn migrated(&self) -> &BTreeMap<AbsPath, Migration> {
        &self.migrated
    }

    /// The config files meros refused to read; the rest installed.
    #[must_use]
    pub fn refused(&self) -> &BTreeMap<AbsPath, meros::ReadError> {
        &self.refused
    }

    /// The schema findings of a harness whose problems warn.
    #[must_use]
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }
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
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Migration {
    adopted: Vec<meros::UnitKey>,
    user_owned: Vec<GoUnitId>,
}

impl Migration {
    /// The units adopted as meros-owned.
    #[must_use]
    pub fn adopted(&self) -> &[meros::UnitKey] {
        &self.adopted
    }

    /// The units whose value the user changed, now theirs.
    #[must_use]
    pub fn user_owned(&self) -> &[GoUnitId] {
        &self.user_owned
    }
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

/// One harness install into one target.
pub struct Request<'a> {
    /// The harness.
    pub config: &'a HarnessConfig,
    /// Its build for the install's context.
    pub build: &'a HarnessBuild,
    /// The library the build read, for the installed revisions.
    pub library: &'a Library,
    /// Where the records live.
    pub location: Location,
    /// The harness directory.
    pub target: AbsDir,
    /// The directories root-relative config files go into.
    pub roots: Roots,
    /// Whether value conflicts are overwritten.
    pub force: meros::Force,
    /// What triggered the install.
    pub trigger: Trigger,
    /// The schemas merged config files validate against.
    pub schemas: &'a Schemas,
}

/// The directories root-relative config files go into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Roots {
    /// The project root; none for a global install.
    pub project: Option<AbsDir>,
    /// The home directory.
    pub home: AbsDir,
}

/// Installs a harness build into its target: whole files as henia owns
/// them, merged config files unit by unit through meros, then the records.
/// A conflicting file or unit writes nothing; a config file meros refuses
/// lets the rest install.
///
/// # Errors
///
/// When the build has failures, a record does not parse, a strict
/// harness's merged config breaks its schema, a directory on a file's path
/// is a symlink, or a read or write fails.
pub fn install(host: &impl Host, request: &Request<'_>) -> Result<InstallOutcome, InstallError> {
    let failed = failures(request.build);
    if !failed.is_empty() {
        return Err(InstallError::Build(failed));
    }
    let mut record = InstallRecord::read(
        host,
        request.config.name().clone(),
        request.location.clone(),
    )?;
    let (migrated, units_files) = migrate::migrate(host, request.config, &mut record)?;
    let mut report = Report {
        migrated,
        ..Report::default()
    };
    let mut previous = record
        .switch(&request.target)
        .unwrap_or_else(|| RecordSet::empty(request.target.clone()));
    if let Units::Meros(records) = &mut previous.units {
        records.retain(|file, _| host.canonicalize(file.as_path()).is_ok());
    }
    let whole = files::plan(host, request, &previous)?;
    let mut plans = Vec::new();
    for target in config_targets(request.config, request.build, &previous, &request.roots)? {
        let file = AbsPath(target.file.clone());
        match read_target(target) {
            ConfigTargetRead::Read(snapshot) => {
                let plan = meros::plan(&snapshot, request.force).map_err(|e| meros_error(&e))?;
                plans.push((file, plan));
            }
            ConfigTargetRead::Refused { file, cause } => {
                report.refused.insert(file, cause);
            }
        }
    }
    report.warnings = validate(request, &plans)?;
    let conflicting = whole.conflicts(request.force);
    if !conflicting.is_empty()
        || plans
            .iter()
            .any(|(_, plan)| plan.conflicts().next().is_some())
    {
        report.files = conflicting;
        report.units = plans
            .iter()
            .map(|(file, plan)| {
                let conflicts = plan
                    .conflicts()
                    .map(|conflict| {
                        (
                            conflict.unit.clone(),
                            meros::Outcome::Conflict(conflict.clone()),
                        )
                    })
                    .collect::<BTreeMap<_, _>>();
                (file.clone(), conflicts)
            })
            .filter(|(_, conflicts)| !conflicts.is_empty())
            .collect();
        return Ok(InstallOutcome::Conflicts(report));
    }
    let (files, roots) = whole.apply(host, &mut report.files)?;
    let mut units = match previous.units {
        Units::Meros(records) => records,
        Units::None | Units::Legacy(_) => BTreeMap::new(),
    };
    for (file, plan) in plans {
        for applied in meros::apply(plan).map_err(|e| meros_error(&e))?.targets {
            if applied.record.entries.is_empty() {
                units.remove(&file);
            } else {
                units.insert(file.clone(), applied.record);
            }
            report.units.insert(file.clone(), applied.outcomes);
        }
    }
    record.active = Some(RecordSet {
        target: request.target.clone(),
        files,
        revisions: revisions(request.library, request.build),
        roots,
        units: if units.is_empty() {
            Units::None
        } else {
            Units::Meros(units)
        },
    });
    record.write(host)?;
    migrate::retire(host, &units_files)?;
    Ok(if report.refused.is_empty() {
        InstallOutcome::Installed(report)
    } else {
        InstallOutcome::Conflicts(report)
    })
}

/// Removes what henia installed for a disabled harness: its unedited whole
/// files and its config units, then its active records.
///
/// # Errors
///
/// When a record does not parse, or a read or write fails.
pub fn uninstall(
    host: &impl Host,
    config: &HarnessConfig,
    location: &Location,
) -> Result<InstallOutcome, InstallError> {
    let mut record = InstallRecord::read(host, config.name().clone(), location.clone())?;
    let (_, units_files) = migrate::migrate(host, config, &mut record)?;
    let Some(set) = record.active.take() else {
        return Ok(InstallOutcome::Uninstalled { removed: 0 });
    };
    let removed = files::remove_all(host, &set)?;
    if let Units::Meros(records) = &set.units {
        for (file, entries) in records {
            if let ConfigTargetRead::Read(snapshot) =
                read_target(units::retired(config, file, entries.clone())?)
            {
                let plan =
                    meros::plan(&snapshot, meros::Force::Off).map_err(|e| meros_error(&e))?;
                meros::apply(plan).map_err(|e| meros_error(&e))?;
            }
        }
    }
    record.write(host)?;
    migrate::retire(host, &units_files)?;
    Ok(InstallOutcome::Uninstalled { removed })
}

/// Reads one config target in its own meros call (AD-18).
fn read_target(target: meros::Target) -> ConfigTargetRead {
    let file = AbsPath(target.file.clone());
    meros::read(vec![target]).map_or_else(
        |cause| ConfigTargetRead::Refused { file, cause },
        ConfigTargetRead::Read,
    )
}

/// Validates every document the plans write against its file's schema: a
/// finding warns, or fails a strict harness.
fn validate(
    request: &Request<'_>,
    plans: &[(AbsPath, meros::Plan)],
) -> Result<Vec<String>, InstallError> {
    let merged = units::merged_files(request.config, &request.target, &request.roots);
    let mut warnings = Vec::new();
    for (path, bytes) in plans.iter().flat_map(|(_, plan)| plan.documents()) {
        let Some(file) = merged.iter().find(|file| file.path == path) else {
            continue;
        };
        let (Some(url), Some(document)) = (file.schema, units::document(file.format, bytes)) else {
            continue;
        };
        if let Err(error) = request.schemas.validate(url, &document) {
            warnings.push(format!("{}: {error}", path.display()));
        }
    }
    if request.config.strictness() == Strictness::Fail && !warnings.is_empty() {
        return Err(InstallError::Invalid(warnings.join("; ")));
    }
    Ok(warnings)
}

/// The failed documents of a build.
fn failures(build: &HarnessBuild) -> String {
    build
        .failures()
        .iter()
        .map(|(_, outcome)| match outcome {
            DocumentOutcome::Failed { error, canonical } => format!("{canonical}: {error}"),
            DocumentOutcome::Stopped(diagnostics) => diagnostics
                .iter()
                .map(crate::component::Diagnostic::message)
                .collect::<Vec<_>>()
                .join("; "),
            DocumentOutcome::Rendered(_) => String::new(),
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// The revision of each library skill whose `SKILL.md` the build installs,
/// the one of highest precedence per name.
fn revisions(library: &Library, build: &HarnessBuild) -> BTreeMap<SkillName, Revision12> {
    let mut revisions = BTreeMap::new();
    for (_, id, skill) in library.ordered() {
        let installed = format!("skills/{}/SKILL.md", id.name())
            .parse::<RelPath>()
            .is_ok_and(|main| build.files().contains_key(&main));
        if installed {
            revisions
                .entry(id.name().clone())
                .or_insert_with(|| revision(skill));
        }
    }
    revisions
}

/// The revision an install records for `skill`: its `SKILL.md`'s.
pub(crate) fn revision(skill: &LibrarySkill) -> Revision12 {
    Sha256::of(skill.main_text().as_bytes()).revision()
}

/// A file's bytes; none when it is missing.
fn read_optional(host: &impl Host, path: &Path) -> Result<Option<Vec<u8>>, InstallError> {
    match host.read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(HostError::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            Ok(None)
        }
        Err(error) => Err(error.into()),
    }
}

/// Writes `bytes` to `path` through a temporary file beside it and a rename.
fn place(
    host: &impl Host,
    path: &Path,
    bytes: &[u8],
    mode: crate::name::FileMode,
) -> Result<(), InstallError> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let temporary = path.with_file_name(format!(".henia-install-{name}"));
    host.write(&temporary, bytes)?;
    host.set_mode(&temporary, mode)?;
    host.rename(&temporary, path)?;
    Ok(())
}

#[cfg(test)]
mod tests;
