//! Whole files: written where henia owns them, kept where they are in the
//! way, removed when no longer built.

use std::collections::BTreeMap;
use std::path::Path;

use super::{
    AbsDir, AbsPath, ConflictCause, FileOutcome, FileRecord, FileState, InstallError, RecordSet,
    Request, RootRecords, place, read_optional,
};
use crate::build::OutputOrigin;
use crate::host::Host;
use crate::name::{FileMode, RelPath, Sha256};
use crate::profile::{ConfigContent, ConfigRoot};

/// The directory a group of whole files goes into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Root {
    Harness,
    Project,
    Home,
}

/// The whole files of one directory, with what henia recorded there.
struct Group {
    root: Root,
    dir: AbsDir,
    recorded: Option<BTreeMap<RelPath, Sha256>>,
    files: Vec<Planned>,
}

/// A file to install and the state of its destination.
struct Planned {
    rel: RelPath,
    bytes: Vec<u8>,
    mode: FileMode,
    state: FileState,
    unchanged: bool,
}

/// The whole files of an install, grouped by directory.
pub(super) struct Whole(Vec<Group>);

/// Materializes the build's whole files and classifies each destination,
/// writing nothing.
pub(super) fn plan(
    host: &impl Host,
    request: &Request<'_>,
    previous: &RecordSet,
) -> Result<Whole, InstallError> {
    let recorded = |record: Option<&FileRecord>, dir: &AbsDir| {
        record.map(|record| {
            if record.target == *dir {
                record.files.clone()
            } else {
                BTreeMap::new()
            }
        })
    };
    let mut groups = vec![Group {
        root: Root::Harness,
        dir: request.target.clone(),
        recorded: Some(previous.files.clone()),
        files: Vec::new(),
    }];
    if let Some(project) = &request.roots.project {
        groups.push(Group {
            root: Root::Project,
            dir: project.clone(),
            recorded: recorded(previous.roots.project.as_ref(), project),
            files: Vec::new(),
        });
    }
    groups.push(Group {
        root: Root::Home,
        dir: request.roots.home.clone(),
        recorded: recorded(previous.roots.home.as_ref(), &request.roots.home),
        files: Vec::new(),
    });
    let layout = request.config.config_layout();
    for (rel, file) in request.build.files() {
        let config = match file.origin() {
            OutputOrigin::Config(id) => layout.and_then(|files| files.get(id)),
            _ => None,
        };
        let root = match config {
            Some(config) if matches!(config.content(), ConfigContent::Merged { .. }) => continue,
            Some(config) => match config.root() {
                ConfigRoot::Harness => Root::Harness,
                ConfigRoot::Project => Root::Project,
                ConfigRoot::Home => Root::Home,
            },
            None => Root::Harness,
        };
        let Some(group) = groups.iter_mut().find(|group| group.root == root) else {
            continue;
        };
        let (bytes, mode) = crate::build::materialize(
            host,
            request.roots.project.as_ref().map(AbsDir::as_path),
            file,
            Some(request.config),
            request.library,
            request.build.served(),
        )?;
        let (state, unchanged) = state(host, group, rel, &bytes)?;
        group.files.push(Planned {
            rel: rel.clone(),
            bytes,
            mode,
            state,
            unchanged,
        });
    }
    Ok(Whole(groups))
}

impl Whole {
    /// The files in the way that `force` does not override.
    pub(super) fn conflicts(&self, force: &meros::Force) -> BTreeMap<AbsPath, FileOutcome> {
        if matches!(force, meros::Force::On) {
            return BTreeMap::new();
        }
        self.0
            .iter()
            .flat_map(|group| {
                group.files.iter().filter_map(|file| match file.state {
                    FileState::Conflicting(cause) => Some((
                        AbsPath(group.dir.as_path().join(file.rel.as_path())),
                        FileOutcome::Conflict(cause),
                    )),
                    _ => None,
                })
            })
            .collect()
    }

    /// Writes every changed file, removes the recorded files no longer
    /// built unless edited, and returns the harness directory's records
    /// and the root records.
    pub(super) fn apply(
        self,
        host: &impl Host,
        outcomes: &mut BTreeMap<AbsPath, FileOutcome>,
    ) -> Result<(BTreeMap<RelPath, Sha256>, RootRecords), InstallError> {
        let mut main = BTreeMap::new();
        let mut roots = RootRecords::default();
        for group in self.0 {
            let mut files = BTreeMap::new();
            for file in group.files {
                let path = group.dir.as_path().join(file.rel.as_path());
                let outcome = match file.state {
                    FileState::Conflicting(cause) => FileOutcome::Forced(cause),
                    _ if file.unchanged => FileOutcome::Unchanged,
                    _ => FileOutcome::Written,
                };
                if outcome != FileOutcome::Unchanged {
                    place(host, &path, &file.bytes, file.mode)?;
                }
                outcomes.insert(AbsPath(path), outcome);
                files.insert(file.rel, Sha256::of(&file.bytes));
            }
            for (rel, hash) in group.recorded.iter().flatten() {
                if files.contains_key(rel) {
                    continue;
                }
                if let Some(outcome) = remove_stale(host, group.dir.as_path(), rel, hash)? {
                    outcomes.insert(AbsPath(group.dir.as_path().join(rel.as_path())), outcome);
                }
            }
            let record = (group.recorded.is_some() || !files.is_empty()).then(|| FileRecord {
                target: group.dir.clone(),
                files: files.clone(),
            });
            match group.root {
                Root::Harness => main = files,
                Root::Project => roots.project = record,
                Root::Home => roots.home = record,
            }
        }
        Ok((main, roots))
    }
}

/// Removes every unedited whole file `set` records and returns how many.
pub(super) fn remove_all(host: &impl Host, set: &RecordSet) -> Result<usize, InstallError> {
    let groups = std::iter::once((&set.target, &set.files)).chain(
        [&set.roots.project, &set.roots.home]
            .into_iter()
            .flatten()
            .map(|root| (&root.target, &root.files)),
    );
    let mut removed = 0;
    for (dir, files) in groups {
        for (rel, hash) in files {
            if remove_stale(host, dir.as_path(), rel, hash)? == Some(FileOutcome::Removed) {
                removed += 1;
            }
        }
    }
    Ok(removed)
}

/// Removes a recorded file still holding the recorded bytes, then the
/// directories it leaves empty below `dir`; keeps an edited one.
fn remove_stale(
    host: &impl Host,
    dir: &Path,
    rel: &RelPath,
    hash: &Sha256,
) -> Result<Option<FileOutcome>, InstallError> {
    let path = dir.join(rel.as_path());
    let Some(current) = read_optional(host, &path)? else {
        return Ok(None);
    };
    if Sha256::of(&current) != *hash {
        return Ok(Some(FileOutcome::KeptEdited));
    }
    host.remove(&path)?;
    let mut parent = path.parent();
    while let Some(empty) = parent.filter(|parent| *parent != dir && parent.starts_with(dir)) {
        if !host.tree(empty).is_ok_and(|files| files.is_empty()) {
            break;
        }
        host.remove(empty)?;
        parent = empty.parent();
    }
    Ok(Some(FileOutcome::Removed))
}

/// The destination's state and whether it already holds `bytes`.
///
/// # Errors
///
/// When a directory between the group's directory and the file is a
/// symlink, or the destination cannot be inspected.
fn state(
    host: &impl Host,
    group: &Group,
    rel: &RelPath,
    bytes: &[u8],
) -> Result<(FileState, bool), InstallError> {
    let mut ancestor = rel.as_path().parent();
    while let Some(dir) = ancestor.filter(|dir| !dir.as_os_str().is_empty()) {
        let at = group.dir.as_path().join(dir);
        if host.is_link(&at)? {
            return Err(InstallError::Symlinked(at));
        }
        ancestor = dir.parent();
    }
    let path = group.dir.as_path().join(rel.as_path());
    if host.is_link(&path)? {
        return Ok((FileState::Conflicting(ConflictCause::Symlink), false));
    }
    if host.is_dir(&path)? {
        return Ok((FileState::Conflicting(ConflictCause::Directory), false));
    }
    let Some(current) = read_optional(host, &path)? else {
        return Ok((FileState::Absent, false));
    };
    let recorded = group.recorded.as_ref().and_then(|files| files.get(rel));
    let unchanged = current == bytes;
    let state = if recorded == Some(&Sha256::of(&current)) {
        FileState::Ours
    } else if unchanged {
        FileState::Identical
    } else if recorded.is_some() {
        FileState::Conflicting(ConflictCause::Edited)
    } else {
        FileState::Conflicting(ConflictCause::Unowned)
    };
    Ok((state, unchanged))
}
