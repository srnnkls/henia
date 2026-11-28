//! An in-memory filesystem with file modes, symlinks and an injected write
//! failure, for publishing builds.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::host::{Host, HostError, wire};
use crate::name::FileMode;

#[derive(Default)]
struct State {
    files: BTreeMap<PathBuf, (Vec<u8>, FileMode)>,
    dirs: BTreeSet<PathBuf>,
    links: BTreeMap<PathBuf, PathBuf>,
}

impl State {
    fn exists(&self, path: &Path) -> bool {
        self.files.contains_key(path) || self.dirs.contains(path) || self.links.contains_key(path)
    }

    fn add_dirs(&mut self, path: &Path) {
        self.dirs.extend(
            path.ancestors()
                .filter(|dir| !dir.as_os_str().is_empty())
                .map(Path::to_owned),
        );
    }

    /// `path` with every symlink among its components followed.
    fn resolve(&self, path: &Path) -> PathBuf {
        self.resolve_within(path, 0)
    }

    fn resolve_within(&self, path: &Path, depth: usize) -> PathBuf {
        assert!(depth < 40, "symlink loop at {}", path.display());
        let mut resolved = PathBuf::new();
        for component in path.components() {
            match component {
                Component::ParentDir => {
                    resolved.pop();
                }
                Component::CurDir => {}
                other => resolved.push(other),
            }
            if let Some(target) = self.links.get(&resolved) {
                resolved = self.resolve_within(&target.clone(), depth + 1);
            }
        }
        resolved
    }

    /// `path` with the symlinks of its parent followed, its last component
    /// kept.
    fn resolve_parent(&self, path: &Path) -> PathBuf {
        match (path.parent(), path.file_name()) {
            (Some(parent), Some(name)) => self.resolve(parent).join(name),
            _ => path.to_owned(),
        }
    }

    fn below(path: &Path, root: &Path) -> bool {
        path == root || path.starts_with(root)
    }
}

/// The filesystem a publish reads its sources from and writes its output to.
#[derive(Default)]
pub(super) struct Fake {
    state: RefCell<State>,
    failing: RefCell<Option<PathBuf>>,
}

fn missing(path: &Path) -> HostError {
    HostError::Io {
        path: path.to_owned(),
        source: io::ErrorKind::NotFound.into(),
    }
}

fn refused(path: &Path, kind: io::ErrorKind) -> HostError {
    HostError::Io {
        path: path.to_owned(),
        source: kind.into(),
    }
}

impl Fake {
    /// Fails every later write to a path ending in `suffix`.
    pub(super) fn fail_writes_to(&self, suffix: &str) {
        *self.failing.borrow_mut() = Some(PathBuf::from(suffix));
    }

    /// Writes `text` to `path`, `0644`.
    pub(super) fn put(&self, path: &str, text: &str) {
        self.put_mode(path, text, "644");
    }

    /// Writes `text` to `path` with the octal `mode`.
    pub(super) fn put_mode(&self, path: &str, text: &str, mode: &str) {
        let mut state = self.state.borrow_mut();
        let path = state.resolve(Path::new(path));
        if let Some(parent) = path.parent() {
            state.add_dirs(parent);
        }
        let mode = mode
            .parse()
            .unwrap_or_else(|error| panic!("{mode} is a file mode: {error}"));
        state.files.insert(path, (text.as_bytes().to_vec(), mode));
    }

    /// Creates the directory `path`.
    pub(super) fn dir(&self, path: &str) {
        let mut state = self.state.borrow_mut();
        let path = state.resolve(Path::new(path));
        state.add_dirs(&path);
    }

    /// Makes `path` a symlink to `target`.
    pub(super) fn link(&self, path: &str, target: &str) {
        let mut state = self.state.borrow_mut();
        let path = state.resolve_parent(Path::new(path));
        if let Some(parent) = path.parent() {
            state.add_dirs(parent);
        }
        state.links.insert(path, PathBuf::from(target));
    }

    /// The text at `path`, symlinks followed.
    pub(super) fn text(&self, path: &str) -> Option<String> {
        let state = self.state.borrow();
        state
            .files
            .get(&state.resolve(Path::new(path)))
            .map(|(bytes, _)| String::from_utf8_lossy(bytes).into_owned())
    }

    /// Whether a file, directory or link is at `path`, its parent's links
    /// followed.
    pub(super) fn exists(&self, path: &str) -> bool {
        let state = self.state.borrow();
        state.exists(&state.resolve_parent(Path::new(path)))
    }

    /// The names directly below the directory `path`.
    pub(super) fn children(&self, path: &str) -> BTreeSet<String> {
        let state = self.state.borrow();
        let dir = state.resolve(Path::new(path));
        state
            .files
            .keys()
            .chain(state.dirs.iter())
            .chain(state.links.keys())
            .filter(|entry| entry.parent() == Some(dir.as_path()))
            .filter_map(|entry| Some(entry.file_name()?.to_string_lossy().into_owned()))
            .collect()
    }

    /// The regular files below `root` by their path relative to it, with
    /// their bytes and mode; panics on a symlink below it.
    pub(super) fn snapshot(&self, root: &str) -> BTreeMap<String, (String, FileMode)> {
        let state = self.state.borrow();
        let real = state.resolve(Path::new(root));
        let link = state
            .links
            .keys()
            .find(|link| link.starts_with(&real) && *link != &real);
        assert!(
            link.is_none(),
            "{} holds the symlink {link:?}",
            real.display()
        );
        state
            .files
            .iter()
            .filter_map(|(path, (bytes, mode))| {
                let relative = path.strip_prefix(&real).ok()?;
                Some((
                    relative.to_string_lossy().into_owned(),
                    (String::from_utf8_lossy(bytes).into_owned(), *mode),
                ))
            })
            .collect()
    }
}

impl Host for Fake {
    fn walk(&self, root: &Path) -> Result<Vec<PathBuf>, HostError> {
        self.tree(root)
    }

    fn tree(&self, root: &Path) -> Result<Vec<PathBuf>, HostError> {
        let state = self.state.borrow();
        let real = state.resolve(root);
        if !state.exists(&real) {
            return Err(missing(root));
        }
        Ok(state
            .files
            .keys()
            .filter_map(|file| Some(root.join(file.strip_prefix(&real).ok()?)))
            .collect())
    }

    fn find_config(&self, project: &Path) -> Result<PathBuf, HostError> {
        panic!("publish finds no config, asked for {}", project.display())
    }

    fn read(&self, path: &Path) -> Result<Vec<u8>, HostError> {
        let state = self.state.borrow();
        state
            .files
            .get(&state.resolve(path))
            .map(|(bytes, _)| bytes.clone())
            .ok_or_else(|| missing(path))
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> Result<(), HostError> {
        if self
            .failing
            .borrow()
            .as_ref()
            .is_some_and(|suffix| path.ends_with(suffix))
        {
            return Err(refused(path, io::ErrorKind::StorageFull));
        }
        let mut state = self.state.borrow_mut();
        let real = state.resolve(path);
        if state.dirs.contains(&real) {
            return Err(refused(path, io::ErrorKind::IsADirectory));
        }
        if let Some(parent) = real.parent() {
            state.add_dirs(parent);
        }
        let mode = state
            .files
            .get(&real)
            .map_or_else(FileMode::default, |(_, mode)| *mode);
        state.files.insert(real, (bytes.to_vec(), mode));
        Ok(())
    }

    fn remove(&self, path: &Path) -> Result<(), HostError> {
        let mut state = self.state.borrow_mut();
        let entry = state.resolve_parent(path);
        if state.links.remove(&entry).is_some() {
            return Ok(());
        }
        state.files.retain(|file, _| !State::below(file, &entry));
        state.dirs.retain(|dir| !State::below(dir, &entry));
        state.links.retain(|link, _| !State::below(link, &entry));
        Ok(())
    }

    fn is_link(&self, path: &Path) -> Result<bool, HostError> {
        let state = self.state.borrow();
        Ok(state.links.contains_key(&state.resolve_parent(path)))
    }

    fn directories(&self) -> Result<wire::Directories, HostError> {
        Err(HostError::Unsupported("name directories"))
    }

    fn schema(&self, url: &str) -> Result<String, HostError> {
        panic!("publish fetches no schema, asked for {url}")
    }

    fn processes(&self) -> Result<Vec<wire::Process>, HostError> {
        Err(HostError::Unsupported("list processes"))
    }

    fn phora(&self, dir: &Path, args: &[String]) -> Result<wire::PhoraOutput, HostError> {
        panic!(
            "publish runs no phora, asked in {} for {args:?}",
            dir.display()
        )
    }

    fn canonicalize(&self, path: &Path) -> Result<PathBuf, HostError> {
        let state = self.state.borrow();
        let real = state.resolve(path);
        if state.exists(&real) {
            Ok(real)
        } else {
            Err(missing(path))
        }
    }

    fn is_dir(&self, path: &Path) -> Result<bool, HostError> {
        let state = self.state.borrow();
        Ok(state.dirs.contains(&state.resolve(path)))
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<(), HostError> {
        let mut state = self.state.borrow_mut();
        let from = state.resolve_parent(from);
        let to = state.resolve_parent(to);
        if !state.exists(&from) {
            return Err(missing(&from));
        }
        if !to
            .parent()
            .is_some_and(|parent| state.dirs.contains(parent))
        {
            return Err(missing(&to));
        }
        if state.exists(&to) {
            let occupied = state.files.keys().any(|file| file.starts_with(&to))
                || state.links.keys().any(|link| link.starts_with(&to))
                || state
                    .dirs
                    .iter()
                    .any(|dir| dir.starts_with(&to) && *dir != to);
            if occupied || !state.dirs.contains(&to) {
                return Err(refused(&to, io::ErrorKind::DirectoryNotEmpty));
            }
            state.dirs.remove(&to);
        }
        let moved = |path: &Path| -> Option<PathBuf> {
            let rest = path.strip_prefix(&from).ok()?;
            Some(if rest.as_os_str().is_empty() {
                to.clone()
            } else {
                to.join(rest)
            })
        };
        let files = std::mem::take(&mut state.files);
        state.files = files
            .into_iter()
            .map(|(path, file)| (moved(&path).unwrap_or(path), file))
            .collect();
        let dirs = std::mem::take(&mut state.dirs);
        state.dirs = dirs
            .into_iter()
            .map(|path| moved(&path).unwrap_or(path))
            .collect();
        let links = std::mem::take(&mut state.links);
        state.links = links
            .into_iter()
            .map(|(path, target)| (moved(&path).unwrap_or(path), target))
            .collect();
        Ok(())
    }

    fn mode(&self, path: &Path) -> Result<FileMode, HostError> {
        let state = self.state.borrow();
        state
            .files
            .get(&state.resolve(path))
            .map(|(_, mode)| *mode)
            .ok_or_else(|| missing(path))
    }

    fn set_mode(&self, path: &Path, mode: FileMode) -> Result<(), HostError> {
        let mut state = self.state.borrow_mut();
        let real = state.resolve(path);
        if state.dirs.contains(&real) {
            return Ok(());
        }
        let file = state.files.get_mut(&real).ok_or_else(|| missing(path))?;
        file.1 = mode;
        Ok(())
    }
}
