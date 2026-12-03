//! Where each harness installs.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use super::{AbsDir, InstallError};
use crate::config::{Environment, InstallTarget};
use crate::name::HarnessName;

/// Whether harnesses install into a project or the user's harness homes.
#[derive(Debug, Clone, Copy)]
pub enum TargetScope<'a> {
    /// Into the project at this root.
    Project(&'a Path),
    /// Into the harness homes; these are the homes that exist.
    Global(&'a BTreeSet<PathBuf>),
}

/// The directory a harness installs into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessTarget {
    /// The harness.
    pub harness: HarnessName,
    /// Its directory.
    pub dir: AbsDir,
    /// Whether `[install.<harness>]` lists it.
    pub explicit: bool,
}

/// The directory below a project root each harness reads.
const PROJECT_DIRS: [(&str, &str); 9] = [
    ("claude", ".claude"),
    ("codex", ".codex"),
    ("pi", ".pi"),
    ("omp", ".omp"),
    ("opencode", ".opencode"),
    ("gemini", ".gemini"),
    ("cursor", ".cursor"),
    ("github", ".github"),
    ("agentskills", ".agents"),
];

/// Each harness's home: the variable naming it, else the default.
const HOMES: [(&str, Option<&str>, &str); 4] = [
    ("claude", Some("CLAUDE_CONFIG_DIR"), "~/.claude"),
    ("codex", Some("CODEX_HOME"), "~/.codex"),
    ("pi", Some("PI_CODING_AGENT_DIR"), "~/.pi/agent"),
    ("omp", None, "~/.omp/agent"),
];

/// The install targets of the harnesses `built` produces and those the
/// `[install]` tables `install` list, by harness name: a disabled one installs nowhere, a
/// `path` is used as given (`~/` expanded; relative to the project root in
/// a project), else the harness's project directory or home; a global
/// install skips an unlisted harness whose home does not exist.
///
/// # Errors
///
/// When a listed harness has no known directory and no `path`, a project
/// build does not produce a listed harness, or a project `path` is
/// absolute, starts with `~/` or leaves the project.
pub fn targets(
    install: &BTreeMap<HarnessName, InstallTarget>,
    env: &Environment,
    scope: TargetScope<'_>,
    built: &BTreeSet<HarnessName>,
) -> Result<Vec<HarnessTarget>, InstallError> {
    let names: BTreeSet<&HarnessName> = built.iter().chain(install.keys()).collect();
    let mut found = Vec::new();
    for name in names {
        let listed = install.get(name);
        let path = match listed {
            Some(InstallTarget::Disabled) => continue,
            Some(InstallTarget::Enabled { path }) => {
                path.as_ref().map(|path| expand(env, path.as_path()))
            }
            None => None,
        };
        let explicit = listed.is_some();
        let unresolved = |message: String| Err(InstallError::Unresolved(message));
        let dir = match scope {
            TargetScope::Project(root) => {
                if !built.contains(name) {
                    return unresolved(format!(
                        "install.{name}: the project build produces no {name} harness"
                    ));
                }
                let known = PROJECT_DIRS
                    .iter()
                    .find(|(harness, _)| *harness == name.as_str())
                    .map(|(_, dir)| PathBuf::from(dir));
                let written = match listed {
                    Some(InstallTarget::Enabled { path: Some(path) }) => Some(path.as_path()),
                    _ => None,
                };
                if let Some(written) = written {
                    let joined = cleaned(&root.join(written));
                    if written.is_absolute()
                        || written.starts_with("~")
                        || !joined.starts_with(cleaned(root))
                    {
                        return unresolved(format!(
                            "install.{name}: path {:?} is outside the project",
                            written.display()
                        ));
                    }
                }
                match written.map(Path::to_owned).or(known) {
                    Some(path) => cleaned(&root.join(path)),
                    None if explicit => {
                        return unresolved(format!(
                            "install.{name}: henia knows no project directory for this harness; set its path"
                        ));
                    }
                    None => continue,
                }
            }
            TargetScope::Global(present) => match path {
                Some(path) => path,
                None => match home(name, env) {
                    Some(home) if explicit || present.contains(&home) => home,
                    None if explicit => {
                        return unresolved(format!(
                            "install.{name}: henia knows no home for this harness; set its path"
                        ));
                    }
                    _ => continue,
                },
            },
        };
        found.push(HarnessTarget {
            harness: name.clone(),
            dir: AbsDir::try_from(dir)?,
            explicit,
        });
    }
    Ok(found)
}

/// Each harness home henia knows, named by its variable or at its default,
/// cleaned.
#[must_use]
pub fn homes(env: &Environment) -> Vec<(HarnessName, AbsDir)> {
    HOMES
        .iter()
        .filter_map(|(name, _, _)| {
            let name: HarnessName = name.parse().ok()?;
            let home = AbsDir::try_from(home(&name, env)?).ok()?;
            Some((name, home))
        })
        .collect()
}

fn home(harness: &HarnessName, env: &Environment) -> Option<PathBuf> {
    let (_, var, default) = HOMES
        .iter()
        .find(|(name, _, _)| *name == harness.as_str())?;
    let home = var
        .and_then(|var| env.var(var))
        .filter(|home| !home.is_empty())
        .unwrap_or(default);
    Some(expand(env, Path::new(home)))
}

/// `path` with a leading `~/` replaced by the home directory, cleaned.
fn expand(env: &Environment, path: &Path) -> PathBuf {
    path.strip_prefix("~")
        .map_or_else(|_| path.to_owned(), |rest| cleaned(&env.home().join(rest)))
}

/// `path` cleaned lexically, as Go's `filepath.Join` leaves it: `.` dropped
/// and `..` applied, never above the root.
fn cleaned(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}
