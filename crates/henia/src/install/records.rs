//! Install record files, read and written in henia-go's schema.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::{
    AbsDir, AbsPath, FileRecord, GoUnitId, InstallError, InstallRecord, Location, RecordSet,
    RootRecords, TargetKey, Units, place, read_optional, wire,
};
use crate::host::Host;
use crate::name::{FileMode, HarnessName, RelPath, Revision12, Sha256, SkillName};

impl InstallRecord {
    /// A harness's records at `location`: the manifest with its siblings as
    /// the active set, and every parked set; none when nothing is recorded.
    ///
    /// # Errors
    ///
    /// When a record file cannot be read or does not parse, or a parked set
    /// is filed under another target's key.
    pub fn read(
        host: &impl Host,
        harness: HarnessName,
        location: Location,
    ) -> Result<Self, InstallError> {
        let dir = location.dir();
        let active = read_set(host, &dir, harness.as_str())?;
        let mut parked = Vec::new();
        for name in record_names(host, &dir)? {
            let key = name
                .strip_prefix(harness.as_str())
                .and_then(|rest| rest.strip_prefix('@'))
                .and_then(|rest| rest.strip_suffix(".json"))
                .and_then(|key| key.parse::<TargetKey>().ok());
            let Some(key) = key else {
                continue;
            };
            if let Some(set) = read_set(host, &dir, &format!("{harness}@{key}"))? {
                parked.push((key, set));
            }
        }
        Self::new(harness, location, active, parked).map_err(|problems| InstallError::Record {
            file: dir,
            reason: joined(&problems),
        })
    }

    /// Writes every set through a temporary file and a rename, the siblings
    /// and `<harness>.meros.json` before each manifest and the parked sets
    /// before the active one, whose manifest commits a switch; then removes
    /// the record files of sets the record no longer holds.
    ///
    /// # Errors
    ///
    /// When a record file cannot be written or removed.
    pub fn write(&self, host: &impl Host) -> Result<(), InstallError> {
        let dir = self.location.dir();
        let harness = self.harness.as_str();
        let sets = self
            .parked
            .iter()
            .map(|(key, set)| (format!("{harness}@{key}"), set))
            .chain(self.active.iter().map(|set| (harness.to_owned(), set)));
        let mut written = BTreeSet::new();
        for (stem, set) in sets {
            let roots = [("project", &set.roots.project), ("home", &set.roots.home)];
            for (kind, root) in roots {
                if let Some(root) = root {
                    let text = manifest(&root.target, &root.files, &BTreeMap::new());
                    written.insert(place_json(
                        host,
                        &dir,
                        &format!("{stem}.{kind}.json"),
                        &text,
                    )?);
                }
            }
            if let Units::Meros(records) = &set.units {
                let records: wire::MerosRecords = records
                    .iter()
                    .map(|(file, record)| (file.0.to_string_lossy().into_owned(), record.clone()))
                    .collect();
                written.insert(place_json(
                    host,
                    &dir,
                    &format!("{stem}.meros.json"),
                    &records,
                )?);
            }
            let text = manifest(&set.target, &set.files, &set.revisions);
            written.insert(place_json(host, &dir, &format!("{stem}.json"), &text)?);
        }
        for name in record_names(host, &dir)? {
            if held(&name, harness) && !written.contains(&name) {
                host.remove(&dir.join(&name))?;
            }
        }
        Ok(())
    }

    /// The set of the target the manifest names.
    #[must_use]
    pub fn active(&self) -> Option<&RecordSet> {
        self.active.as_ref()
    }

    /// The sets of other targets, by target key.
    #[must_use]
    pub fn parked(&self) -> &BTreeMap<TargetKey, RecordSet> {
        &self.parked
    }

    /// Makes `target` the active target: an active set of another target
    /// is parked, and `target`'s parked set, if any, is taken as its
    /// previous records.
    pub(super) fn switch(&mut self, target: &AbsDir) -> Option<RecordSet> {
        if let Some(active) = self.active.take() {
            if active.target == *target {
                return Some(active);
            }
            self.parked
                .insert(TargetKey::of(active.target.as_path()), active);
        }
        self.parked.remove(&TargetKey::of(target.as_path()))
    }
}

/// The set whose manifest is `<stem>.json`, with its siblings.
fn read_set(host: &impl Host, dir: &Path, stem: &str) -> Result<Option<RecordSet>, InstallError> {
    let path = dir.join(format!("{stem}.json"));
    let Some(mut set) = read_manifest(host, &path)? else {
        return Ok(None);
    };
    set.roots = RootRecords {
        project: read_root(host, &dir.join(format!("{stem}.project.json")))?,
        home: read_root(host, &dir.join(format!("{stem}.home.json")))?,
    };
    let units = dir.join(format!("{stem}.units.json"));
    if let Some(bytes) = read_optional(host, &units)? {
        set.units = Units::Legacy(read_units(&units, &bytes)?);
    } else if let Some(records) = read_meros(host, dir, stem)? {
        set.units = Units::Meros(records);
    }
    Ok(Some(set))
}

/// henia-go's `<stem>.units.json` record at `path`.
fn read_units(
    path: &Path,
    bytes: &[u8],
) -> Result<BTreeMap<AbsPath, BTreeMap<GoUnitId, Sha256>>, InstallError> {
    let invalid = |reason: String| InstallError::Record {
        file: path.to_owned(),
        reason,
    };
    let units: wire::UnitsFile =
        serde_json::from_slice(bytes).map_err(|error| invalid(error.to_string()))?;
    units
        .into_iter()
        .map(|(file, units)| {
            let file = PathBuf::from(file);
            if !file.is_absolute() {
                return Err(invalid(format!("{} is not absolute", file.display())));
            }
            let units = units
                .into_iter()
                .map(|(id, hash)| match hash.parse() {
                    Ok(hash) => Ok((GoUnitId(id), hash)),
                    Err(error) => Err(invalid(format!("unit {id}: {error}"))),
                })
                .collect::<Result<_, _>>()?;
            Ok((AbsPath(file), units))
        })
        .collect()
}

/// The meros records in `<stem>.meros.json`; none when it is missing.
pub(super) fn read_meros(
    host: &impl Host,
    dir: &Path,
    stem: &str,
) -> Result<Option<BTreeMap<AbsPath, meros::Record>>, InstallError> {
    let meros = dir.join(format!("{stem}.meros.json"));
    let Some(bytes) = read_optional(host, &meros)? else {
        return Ok(None);
    };
    let invalid = |reason: String| InstallError::Record {
        file: meros.clone(),
        reason,
    };
    let records: wire::MerosRecords =
        serde_json::from_slice(&bytes).map_err(|error| invalid(error.to_string()))?;
    records
        .into_iter()
        .map(|(file, record)| {
            let file = PathBuf::from(file);
            if file.is_absolute() {
                Ok((AbsPath(file), record))
            } else {
                Err(invalid(format!("{} is not absolute", file.display())))
            }
        })
        .collect::<Result<_, _>>()
        .map(Some)
}

/// The whole files recorded in a `.project` or `.home` sibling.
fn read_root(host: &impl Host, path: &Path) -> Result<Option<FileRecord>, InstallError> {
    Ok(read_manifest(host, path)?.map(|set| FileRecord {
        target: set.target,
        files: set.files,
    }))
}

fn read_manifest(host: &impl Host, path: &Path) -> Result<Option<RecordSet>, InstallError> {
    let Some(bytes) = read_optional(host, path)? else {
        return Ok(None);
    };
    let invalid = |reason: String| InstallError::Record {
        file: path.to_owned(),
        reason,
    };
    let manifest: wire::Manifest =
        serde_json::from_slice(&bytes).map_err(|error| invalid(error.to_string()))?;
    RecordSet::try_from(manifest)
        .map(Some)
        .map_err(|problems| invalid(joined(&problems)))
}

fn manifest(
    target: &AbsDir,
    files: &BTreeMap<RelPath, Sha256>,
    revisions: &BTreeMap<SkillName, Revision12>,
) -> wire::Manifest {
    wire::Manifest {
        target: target.as_path().to_string_lossy().into_owned(),
        files: files
            .iter()
            .map(|(rel, hash)| (rel.to_string(), hash.to_string()))
            .collect(),
        revisions: revisions
            .iter()
            .map(|(skill, revision)| (skill.to_string(), revision.to_string()))
            .collect(),
    }
}

/// Places `value` as henia-go writes records, 2-space indented without a
/// trailing newline, at `dir/name`, and returns `name`.
fn place_json(
    host: &impl Host,
    dir: &Path,
    name: &str,
    value: &impl Serialize,
) -> Result<String, InstallError> {
    let path = dir.join(name);
    let text = serde_json::to_string_pretty(value).map_err(|error| InstallError::Record {
        file: path.clone(),
        reason: error.to_string(),
    })?;
    place(host, &path, text.as_bytes(), FileMode::default())?;
    Ok(name.to_owned())
}

/// The names of the files directly in `dir`.
fn record_names(host: &impl Host, dir: &Path) -> Result<Vec<String>, InstallError> {
    if !host.is_dir(dir)? {
        return Ok(Vec::new());
    }
    Ok(host
        .tree(dir)?
        .into_iter()
        .filter(|path| path.parent() == Some(dir))
        .filter_map(|path| Some(path.file_name()?.to_str()?.to_owned()))
        .collect())
}

/// Whether `name` is a record file this module writes for `harness`:
/// `<harness>[@<key>][.project|.home|.meros].json`.
fn held(name: &str, harness: &str) -> bool {
    let Some(rest) = name
        .strip_prefix(harness)
        .and_then(|rest| rest.strip_suffix(".json"))
    else {
        return false;
    };
    let kind = match rest.strip_prefix('@') {
        Some(keyed) => {
            let (key, kind) = keyed.split_once('.').unwrap_or((keyed, ""));
            if key.parse::<TargetKey>().is_err() {
                return false;
            }
            kind
        }
        None if rest.is_empty() => "",
        None => match rest.strip_prefix('.') {
            Some(kind) => kind,
            None => return false,
        },
    };
    matches!(kind, "" | "project" | "home" | "meros")
}

fn joined(problems: &[InstallError]) -> String {
    problems
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}
