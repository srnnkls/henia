//! henia's directories, package stores and the package resources linked
//! into skills.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};
use std::{fs, io};

use super::{HostError, System, io_error, wire};
use crate::artifact::PackageResource;
use crate::config::{Environment, ResourceLinks};
use crate::deps::StoreKey;
use crate::library::{self, ResourceFile};
use crate::name::RelPath;

/// The platform conventions directories resolve by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    /// macOS: `~/Library/Application Support` and `~/Library/Caches`.
    MacOs,
    /// Other Unix systems: the XDG base directory defaults.
    Unix,
}

/// henia's directories as adrg/xdg resolves them: an `XDG_*` variable that
/// is absolute once `~` or `$HOME` at its start expands, else the platform's
/// default, each joined with `henia`. An absolute `HENIA_CONFIG_DIR` is the
/// whole config directory, ahead of `XDG_CONFIG_HOME`.
#[must_use]
pub fn resolve_directories(platform: Platform, env: &Environment) -> wire::Directories {
    let home = env.home();
    let (config, data, state, cache) = match platform {
        Platform::MacOs => {
            let support = home.join("Library/Application Support");
            (
                support.clone(),
                support.clone(),
                support,
                home.join("Library/Caches"),
            )
        }
        Platform::Unix => (
            home.join(".config"),
            home.join(".local/share"),
            home.join(".local/state"),
            home.join(".cache"),
        ),
    };
    let absolute = |name: &str| {
        env.var(name)
            .map(|value| expand_home(value, home))
            .filter(|path| path.is_absolute())
    };
    let dir = |name: &str, fallback: PathBuf| absolute(name).unwrap_or(fallback).join("henia");
    wire::Directories {
        config: absolute("HENIA_CONFIG_DIR").unwrap_or_else(|| dir("XDG_CONFIG_HOME", config)),
        data: dir("XDG_DATA_HOME", data),
        state: dir("XDG_STATE_HOME", state),
        cache: dir("XDG_CACHE_HOME", cache),
    }
}

fn expand_home(value: &str, home: &Path) -> PathBuf {
    match value
        .strip_prefix('~')
        .or_else(|| value.strip_prefix("$HOME"))
    {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None => PathBuf::from(value),
    }
}

/// [`resolve_directories`] for this platform and process environment.
pub(super) fn directories() -> Result<wire::Directories, HostError> {
    let home = std::env::home_dir().ok_or(HostError::NoHome)?;
    let vars: BTreeMap<String, String> = std::env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
        .collect();
    let platform = if cfg!(target_os = "macos") {
        Platform::MacOs
    } else {
        Platform::Unix
    };
    Ok(resolve_directories(platform, &Environment::new(home, vars)))
}

/// The `.gitignore` of a project's `.henia` directory.
const GITIGNORE: &str = "/*\n!/.gitignore\n!/henia.toml\n!/henia.lock\n!/skills/\n!/harnesses/\n!/lint/\n!/components/\n";

const EXCLUDE_START: &str = "# henia: package resources linked into skills";
const EXCLUDE_END: &str = "# henia: end";

impl System {
    /// Writes the `.gitignore` of a `.henia` directory unless it has one.
    ///
    /// # Errors
    ///
    /// When the file cannot be written.
    pub fn ensure_gitignore(&self, dir: &Path) -> Result<(), HostError> {
        let path = dir.join(".gitignore");
        if fs::symlink_metadata(&path).is_ok() {
            return Ok(());
        }
        fs::write(&path, GITIGNORE).map_err(|source| io_error(&path, source))
    }

    /// The resource `path` of the skill at `skill_dir` when its real file
    /// lies in the skill directory, the real directory of its `SKILL.md`, or
    /// the package source of a resource the skill declares.
    ///
    /// # Errors
    ///
    /// When the file cannot be resolved or lies elsewhere.
    pub fn resource_file(
        &self,
        skill_dir: &Path,
        path: &RelPath,
    ) -> Result<ResourceFile, HostError> {
        let joined = skill_dir.join(path.as_path());
        let full = fs::canonicalize(&joined).map_err(|source| io_error(&joined, source))?;
        let main = skill_dir.join("SKILL.md");
        let roots: Vec<PathBuf> = [
            fs::canonicalize(skill_dir).ok(),
            fs::canonicalize(&main)
                .ok()
                .and_then(|real| real.parent().map(Path::to_owned)),
        ]
        .into_iter()
        .flatten()
        .collect();
        let declared = fs::read_to_string(&main)
            .ok()
            .and_then(|text| library::skill_resources(&main, &text).ok())
            .and_then(|resources| resources.package_source(path));
        let inside = roots.iter().any(|root| full.starts_with(root))
            || declared.is_some_and(|source| {
                roots.iter().any(|root| {
                    root.parent()
                        .and_then(Path::parent)
                        .and_then(|package| fs::canonicalize(package.join(source.as_path())).ok())
                        .is_some_and(|source| full.starts_with(source))
                })
            });
        if inside {
            Ok(ResourceFile(joined))
        } else {
            Err(HostError::OutsideSkill { path: joined })
        }
    }

    /// With [`ResourceLinks::Linked`], links each package resource the
    /// skills below `root` declare where a deployment places it, listing the
    /// links in the repository's `info/exclude`; otherwise removes the links
    /// it listed.
    ///
    /// # Errors
    ///
    /// When a skill or the exclude file cannot be read or written, or a file
    /// stands where a link goes.
    pub fn link_resources(&self, root: &Path, links: ResourceLinks) -> Result<(), HostError> {
        let (exclude, prefix) = exclude_file(root).unzip();
        let prefix = prefix.unwrap_or_default();
        let previous = exclude.as_deref().map(linked_paths).unwrap_or_default();
        let mut wanted = Vec::new();
        if links == ResourceLinks::Linked {
            let skills = root.join("skills");
            let names = match fs::read_dir(&skills) {
                Ok(entries) => entries
                    .map(|entry| entry.map(|entry| entry.file_name()))
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|source| io_error(&skills, source))?,
                Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
                Err(source) => return Err(io_error(&skills, source)),
            };
            let mut names = names;
            names.sort();
            for name in names {
                let skill = skills.join(&name);
                let main = skill.join("SKILL.md");
                let text = match fs::read_to_string(&main) {
                    Ok(text) => text,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                    Err(source) => return Err(io_error(&main, source)),
                };
                let resources = library::skill_resources(&main, &text).map_err(|problems| {
                    HostError::SkillResources {
                        skill: skill.clone(),
                        problems,
                    }
                })?;
                for (at, resource) in resources.package() {
                    let (PackageResource::File(source) | PackageResource::Directory(source)) =
                        resource;
                    let link = skill.join(at.as_path());
                    let rel = link.strip_prefix(root).unwrap_or(&link).to_owned();
                    let depth = rel.components().count().saturating_sub(1);
                    let target: PathBuf = std::iter::repeat_n("..", depth)
                        .collect::<PathBuf>()
                        .join(source.as_path());
                    place_link(&link, &target)?;
                    wanted.push(format!("{prefix}{}", rel.to_string_lossy()));
                }
            }
        }
        for path in &previous {
            if wanted.contains(path) {
                continue;
            }
            let at = root.join(path.strip_prefix(&prefix).unwrap_or(path));
            if fs::symlink_metadata(&at).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
                fs::remove_file(&at).map_err(|source| io_error(&at, source))?;
            }
        }
        match exclude {
            Some(exclude) if previous != wanted => write_exclude(&exclude, &wanted),
            _ => Ok(()),
        }
    }

    /// Removes every project store and its state below `dirs` untouched for
    /// longer than `unused`, keeping `keep` and the global store.
    ///
    /// # Errors
    ///
    /// When a store directory cannot be listed or removed.
    pub fn prune_stores(
        &self,
        dirs: &wire::Directories,
        keep: &StoreKey,
        unused: Duration,
    ) -> Result<(), HostError> {
        let keep = match keep {
            StoreKey::Project(key) => key.as_str(),
            StoreKey::Locked(key) => key.as_str(),
        };
        let cutoff = SystemTime::now()
            .checked_sub(unused)
            .unwrap_or(SystemTime::UNIX_EPOCH);
        for root in [dirs.data.join("packages"), dirs.state.join("packages")] {
            let entries = match fs::read_dir(&root) {
                Ok(entries) => entries,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(source) => return Err(io_error(&root, source)),
            };
            for entry in entries {
                let entry = entry.map_err(|source| io_error(&root, source))?;
                let name = entry.file_name();
                if !entry.file_type().is_ok_and(|kind| kind.is_dir())
                    || name == keep
                    || name == "global"
                {
                    continue;
                }
                let recent = entry
                    .metadata()
                    .and_then(|metadata| metadata.modified())
                    .map_or(true, |modified| modified > cutoff);
                if recent {
                    continue;
                }
                let path = entry.path();
                fs::remove_dir_all(&path).map_err(|source| io_error(&path, source))?;
            }
        }
        Ok(())
    }
}

/// Links `at` to `target` unless it already does; a file there is an error.
fn place_link(at: &Path, target: &Path) -> Result<(), HostError> {
    match fs::symlink_metadata(at) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(source) => return Err(io_error(at, source)),
        Ok(metadata) if !metadata.file_type().is_symlink() => {
            return Err(HostError::LinkBlocked {
                path: at.to_owned(),
            });
        }
        Ok(_) => {
            if fs::read_link(at).is_ok_and(|current| current == target) {
                return Ok(());
            }
            fs::remove_file(at).map_err(|source| io_error(at, source))?;
        }
    }
    if let Some(parent) = at.parent() {
        fs::create_dir_all(parent).map_err(|source| io_error(parent, source))?;
    }
    symlink(target, at).map_err(|source| io_error(at, source))
}

#[cfg(unix)]
fn symlink(target: &Path, at: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, at)
}

#[cfg(not(unix))]
fn symlink(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// The repository's `info/exclude` and the prefix that roots `root`'s paths
/// at the repository; none outside a repository.
fn exclude_file(root: &Path) -> Option<(PathBuf, String)> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args([
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "info/exclude",
            "--show-prefix",
        ])
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    let text = String::from_utf8(output.stdout).ok()?;
    let lines: Vec<&str> = text
        .strip_suffix('\n')
        .unwrap_or(&text)
        .split('\n')
        .collect();
    match lines[..] {
        [exclude, prefix] => Some((PathBuf::from(exclude), format!("/{prefix}"))),
        _ => None,
    }
}

/// The paths henia's block of `exclude` lists.
fn linked_paths(exclude: &Path) -> Vec<String> {
    let Ok(text) = fs::read_to_string(exclude) else {
        return Vec::new();
    };
    let Some((_, block)) = text.split_once(&format!("{EXCLUDE_START}\n")) else {
        return Vec::new();
    };
    let block = block
        .split_once(EXCLUDE_END)
        .map_or(block, |(block, _)| block);
    block.split_whitespace().map(str::to_owned).collect()
}

/// Replaces henia's block of `exclude` with one listing `paths`, or drops it
/// when there are none.
fn write_exclude(exclude: &Path, paths: &[String]) -> Result<(), HostError> {
    let mut text = match fs::read_to_string(exclude) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(source) => return Err(io_error(exclude, source)),
    };
    let start_line = format!("{EXCLUDE_START}\n");
    if let Some(start) = text.find(&start_line) {
        let end_line = format!("{EXCLUDE_END}\n");
        let end = text[start..]
            .find(&end_line)
            .map_or(text.len(), |at| start + at + end_line.len());
        text.replace_range(start..end, "");
    }
    if !paths.is_empty() {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&start_line);
        for path in paths {
            text.push_str(path);
            text.push('\n');
        }
        text.push_str(EXCLUDE_END);
        text.push('\n');
    }
    if let Some(parent) = exclude.parent() {
        fs::create_dir_all(parent).map_err(|source| io_error(parent, source))?;
    }
    fs::write(exclude, text).map_err(|source| io_error(exclude, source))
}
