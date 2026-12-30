//! The directory a harness gets for one project in place of the user's, and
//! where the user's own one is.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt as _, symlink};
use std::path::{Path, PathBuf};

use henia::host::Host as _;
use serde_json::Value;

use crate::failure::Failure;
use crate::load::Context;

/// Every isolated directory, by project and harness, below henia's state.
const ISOLATION: &str = "isolation";

/// A harness's directory for the project. It outlasts the launch, so the
/// harness keeps its sessions, project trust and preferences there.
pub(super) struct Home(PathBuf);

impl Home {
    pub(super) fn open(context: &Context, harness: &str) -> Result<Self, Failure> {
        let real = context
            .host
            .canonicalize(&context.project)
            .unwrap_or_else(|_| context.project.clone());
        let key = henia::library::project_key(&real).to_string();
        let home = Self(context.dirs.state.join(ISOLATION).join(key).join(harness));
        home.dir("")?;
        Ok(home)
    }

    pub(super) fn path(&self, relative: &str) -> PathBuf {
        if relative.is_empty() {
            self.0.clone()
        } else {
            self.0.join(relative)
        }
    }

    /// The directory `relative`, created for the user alone.
    pub(super) fn dir(&self, relative: &str) -> Result<PathBuf, Failure> {
        let path = self.path(relative);
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&path)
            .map_err(|error| at(&path, &error))?;
        Ok(path)
    }

    /// Writes `text` to `relative` unless the file already holds it.
    pub(super) fn write(&self, relative: &str, text: &str) -> Result<PathBuf, Failure> {
        let path = self.path(relative);
        if fs::read_to_string(&path).is_ok_and(|held| held == text) {
            return Ok(path);
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| at(parent, &error))?;
        }
        fs::write(&path, text).map_err(|error| at(&path, &error))?;
        Ok(path)
    }

    /// Removes the file henia wrote to `relative`, if any.
    pub(super) fn remove(&self, relative: &str) -> Result<(), Failure> {
        let path = self.path(relative);
        match fs::remove_file(&path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(at(&path, &error)),
            _ => Ok(()),
        }
    }

    /// Links `relative` to the user's `target` while that exists. A file the
    /// harness put there itself, such as a login made in the project, stays.
    pub(super) fn link(&self, relative: &str, target: &Path) -> Result<(), Failure> {
        let path = self.path(relative);
        match fs::symlink_metadata(&path) {
            Ok(metadata) if !metadata.is_symlink() => return Ok(()),
            Ok(_) if fs::read_link(&path).is_ok_and(|held| held == target) && target.exists() => {
                return Ok(());
            }
            Ok(_) => self.remove(relative)?,
            Err(_) => {}
        }
        if !target.exists() {
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| at(parent, &error))?;
        }
        match symlink(target, &path) {
            // Another launch in the project linked it first.
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => Err(at(&path, &error)),
            _ => Ok(()),
        }
    }
}

fn at(path: &Path, error: &io::Error) -> Failure {
    Failure::new(format!("{}: {error}", path.display()))
}

/// The variable that carries the user's own value of `name` into an isolated
/// harness.
pub(super) fn user_var(name: &str) -> String {
    format!("HENIA_USER_{name}")
}

/// The user's own value of `name`, empty when unset: the caller's, unless an
/// isolated harness is the caller and henia set it.
pub(super) fn original(name: &str) -> OsString {
    std::env::var_os(user_var(name))
        .or_else(|| std::env::var_os(name))
        .unwrap_or_default()
}

/// The user's directory `name` sets, else `default` below the home.
pub(super) fn user_dir(context: &Context, name: &str, default: &str) -> PathBuf {
    let set = original(name);
    if set.is_empty() {
        context.env.home().join(default)
    } else {
        PathBuf::from(set)
    }
}

/// The JSON at `path`, null when it cannot be read as such.
pub(super) fn read(context: &Context, path: &Path) -> Value {
    context
        .text(path)
        .ok()
        .flatten()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// The entries of `dir` that `keep` accepts, as hooks to name in a warning.
pub(super) fn listed(dir: &Path, keep: impl Fn(&Path) -> bool) -> Vec<String> {
    let mut found: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| keep(path))
        .collect();
    found.sort();
    found
        .iter()
        .map(|path| path.display().to_string())
        .collect()
}

/// Whether `path` is a script, or a directory that may hold one.
pub(super) fn is_script(path: &Path) -> bool {
    path.is_dir()
        || path
            .extension()
            .is_some_and(|extension| extension == "ts" || extension == "js")
}

/// Whether `value` holds a non-empty array or object.
pub(super) fn holds(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(entries)) => !entries.is_empty(),
        _ => false,
    }
}

/// The first of `names` in each directory from the project's root down to the
/// working directory, and whether one lies above the project.
pub(super) fn instructions(context: &Context, names: &[&str]) -> (Vec<PathBuf>, bool) {
    let first = |dir: &Path| {
        names
            .iter()
            .map(|name| dir.join(name))
            .find(|path| fs::metadata(path).is_ok_and(|found| found.is_file() && found.len() > 0))
    };
    let mut own: Vec<PathBuf> = project_dirs(context)
        .iter()
        .filter_map(|dir| first(dir))
        .collect();
    own.reverse();
    let outside = context
        .project
        .ancestors()
        .skip(1)
        .any(|dir| first(dir).is_some());
    (own, outside)
}

/// The directories from the working directory up to the project's root.
pub(super) fn project_dirs(context: &Context) -> Vec<PathBuf> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| context.project.clone());
    if !cwd.starts_with(&context.project) {
        return vec![context.project.clone()];
    }
    cwd.ancestors()
        .take_while(|dir| dir.starts_with(&context.project))
        .map(Path::to_owned)
        .collect()
}
