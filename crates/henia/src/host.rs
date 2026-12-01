//! The effects library modules need (AD-14); the CLI runs them and passes
//! their results in.

mod packages;
pub mod phora;
mod policy;
mod schema;
pub mod wire;

pub use packages::{Platform, resolve_directories};
pub use schema::SchemaCache;
#[cfg(test)]
use schema::cache_name;

use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};
use std::{fs, io};

use crate::artifact::ArtifactError;
use crate::name::{FileMode, NonEmpty};

/// Why an effect failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum HostError {
    /// A file or directory could not be read.
    #[error("{}", path.display())]
    Io {
        /// The path.
        path: PathBuf,
        /// The I/O error.
        source: io::Error,
    },
    /// A program could not start.
    #[error("{program}")]
    Spawn {
        /// The program.
        program: String,
        /// The I/O error.
        source: io::Error,
    },
    /// A program exited unsuccessfully.
    #[error("{program} failed: {stderr}")]
    Exited {
        /// The program.
        program: String,
        /// What it printed on standard error.
        stderr: String,
    },
    /// A program that exited unsuccessfully, with its exit status.
    #[error("{program} failed: {status}: {stderr}")]
    Status {
        /// The program.
        program: String,
        /// How it exited, as `exit status 3` or `signal: 9`.
        status: String,
        /// What it printed on standard error, trimmed.
        stderr: String,
    },
    /// A program killed when it ran out of time.
    #[error("{program} timed out after {after:?}")]
    TimedOut {
        /// The program.
        program: String,
        /// Its time limit.
        after: Duration,
    },
    /// An effect this host does not provide.
    #[error("this host cannot {0}")]
    Unsupported(&'static str),
    /// A project configured by both of its henia.toml files.
    #[error("both {} and {} configure the project; keep one", first.display(), second.display())]
    TwoConfigs {
        /// `henia.toml`.
        first: PathBuf,
        /// `.henia/henia.toml`.
        second: PathBuf,
    },
    /// A directory reached again through a symlink.
    #[error("symlink cycle at {}", path.display())]
    Cycle {
        /// The path that reaches it again.
        path: PathBuf,
    },
    /// A schema neither cached nor fetchable.
    #[error("schema {url} unavailable")]
    Schema {
        /// The schema URL.
        url: String,
        /// Why the fetch failed.
        source: io::Error,
    },
    /// No home directory is known.
    #[error("no home directory is known")]
    NoHome,
    /// A resource path whose real file lies outside its skill.
    #[error("{}: resource paths stay inside the skill directory", path.display())]
    OutsideSkill {
        /// The path.
        path: PathBuf,
    },
    /// A file where a package resource would be linked.
    #[error("{} exists, so the package resource declared there cannot be linked", path.display())]
    LinkBlocked {
        /// The path.
        path: PathBuf,
    },
    /// A skill whose package resources do not parse.
    #[error("{}: {}", skill.display(), problems.iter().map(ToString::to_string).collect::<Vec<_>>().join("; "))]
    SkillResources {
        /// The skill directory.
        skill: PathBuf,
        /// Why its frontmatter or `henia.resources.package` does not parse.
        problems: Vec<ArtifactError>,
    },
    /// No phora to run.
    #[error(transparent)]
    Phora(#[from] phora::PhoraError),
}

/// Filesystem, process and network effects.
pub trait Host {
    /// The regular files at or below `root`, following symlinks; below the
    /// root it skips what git ignores (`git ls-files`, the user's global
    /// excludes included) and `.git`, `node_modules` and `vendor` directories.
    ///
    /// # Errors
    ///
    /// When the root cannot be walked or a symlink cycles.
    fn walk(&self, root: &Path) -> Result<Vec<PathBuf>, HostError>;

    /// Every regular file at or below `root`, following symlinks, unfiltered.
    ///
    /// # Errors
    ///
    /// When the root cannot be walked or a symlink cycles.
    fn tree(&self, root: &Path) -> Result<Vec<PathBuf>, HostError>;

    /// The henia.toml of `project`: the file itself when it is one, else the
    /// directory's `henia.toml` or `.henia/henia.toml`.
    ///
    /// # Errors
    ///
    /// When there is none, or the directory has both.
    fn find_config(&self, project: &Path) -> Result<PathBuf, HostError>;

    /// A file's bytes.
    ///
    /// # Errors
    ///
    /// When the file cannot be read.
    fn read(&self, path: &Path) -> Result<Vec<u8>, HostError>;

    /// Writes `bytes` to `path`, creating its parent directories.
    ///
    /// # Errors
    ///
    /// When the file or a parent cannot be written.
    fn write(&self, path: &Path, bytes: &[u8]) -> Result<(), HostError>;

    /// Removes a file, a directory with its contents, or a link without its
    /// target; a missing path is no error.
    ///
    /// # Errors
    ///
    /// When the path exists and cannot be removed.
    fn remove(&self, path: &Path) -> Result<(), HostError>;

    /// Whether `path` is a symlink, not followed; a missing path is none.
    ///
    /// # Errors
    ///
    /// When the path cannot be inspected.
    fn is_link(&self, path: &Path) -> Result<bool, HostError>;

    /// henia's XDG directories.
    ///
    /// # Errors
    ///
    /// When no home directory is known.
    fn directories(&self) -> Result<wire::Directories, HostError>;

    /// A JSON schema from the schema cache, fetched into it when missing.
    ///
    /// # Errors
    ///
    /// When the schema is neither cached nor fetchable.
    fn schema(&self, url: &str) -> Result<String, HostError>;

    /// The running processes, for caller detection.
    ///
    /// # Errors
    ///
    /// When `ps` fails.
    fn processes(&self) -> Result<Vec<wire::Process>, HostError>;

    /// Runs phora in `dir` with `args`.
    ///
    /// # Errors
    ///
    /// When phora cannot be found, cannot start or fails.
    fn phora(&self, dir: &Path, args: &[String]) -> Result<wire::PhoraOutput, HostError>;

    /// The absolute form of `path` with every symlink resolved.
    ///
    /// # Errors
    ///
    /// When the path does not exist or cannot be resolved.
    fn canonicalize(&self, path: &Path) -> Result<PathBuf, HostError> {
        let _ = path;
        Err(HostError::Unsupported("canonicalize paths"))
    }

    /// Whether `path` is a directory, symlinks followed; a missing path is
    /// none.
    ///
    /// # Errors
    ///
    /// When the path cannot be inspected.
    fn is_dir(&self, path: &Path) -> Result<bool, HostError> {
        let _ = path;
        Err(HostError::Unsupported("inspect directories"))
    }

    /// Moves `from` to `to`; an empty directory at `to` is replaced.
    ///
    /// # Errors
    ///
    /// When `from` is missing, `to`'s parent is missing or `to` is occupied.
    fn rename(&self, from: &Path, to: &Path) -> Result<(), HostError> {
        let _ = (from, to);
        Err(HostError::Unsupported("rename paths"))
    }

    /// A file's permissions, symlinks followed.
    ///
    /// # Errors
    ///
    /// When the file cannot be inspected.
    fn mode(&self, path: &Path) -> Result<FileMode, HostError> {
        let _ = path;
        Err(HostError::Unsupported("read file modes"))
    }

    /// Sets a file's permissions, symlinks followed.
    ///
    /// # Errors
    ///
    /// When the file's permissions cannot be set.
    fn set_mode(&self, path: &Path, mode: FileMode) -> Result<(), HostError> {
        let _ = (path, mode);
        Err(HostError::Unsupported("set file modes"))
    }

    /// The current time; a host without a clock reads the epoch.
    fn now(&self) -> SystemTime {
        SystemTime::UNIX_EPOCH
    }

    /// Runs the preload policy `argv` in `cwd` with `request` on its
    /// standard input and returns its standard output; at `timeout` its
    /// process group is killed.
    ///
    /// # Errors
    ///
    /// When the policy cannot start, exits unsuccessfully or times out.
    fn policy(
        &self,
        cwd: &Path,
        argv: &NonEmpty<String>,
        request: &[u8],
        timeout: Duration,
    ) -> Result<Vec<u8>, HostError> {
        let _ = (cwd, argv, request, timeout);
        Err(HostError::Unsupported("run a preload policy"))
    }
}

/// The real host.
#[derive(Debug, Clone, Copy, Default)]
pub struct System;

impl Host for System {
    fn walk(&self, root: &Path) -> Result<Vec<PathBuf>, HostError> {
        let absolute = std::path::absolute(root).map_err(|source| io_error(root, source))?;
        let walk = Walk {
            root,
            ignored: git_ignored(&absolute),
            skipped: &SKIPPED_DIRS,
        };
        let mut files = Vec::new();
        walk.visit(root, &absolute, &mut Vec::new(), &mut files)?;
        Ok(files)
    }

    fn tree(&self, root: &Path) -> Result<Vec<PathBuf>, HostError> {
        let absolute = std::path::absolute(root).map_err(|source| io_error(root, source))?;
        let walk = Walk {
            root,
            ignored: BTreeSet::new(),
            skipped: &[],
        };
        let mut files = Vec::new();
        walk.visit(root, &absolute, &mut Vec::new(), &mut files)?;
        Ok(files)
    }

    fn find_config(&self, project: &Path) -> Result<PathBuf, HostError> {
        let metadata = fs::metadata(project).map_err(|source| io_error(project, source))?;
        if !metadata.is_dir() {
            return Ok(project.to_owned());
        }
        let first = project.join("henia.toml");
        let second = project.join(".henia").join("henia.toml");
        match (first.exists(), second.exists()) {
            (true, true) => Err(HostError::TwoConfigs { first, second }),
            (true, false) => Ok(first),
            (false, true) => Ok(second),
            (false, false) => Err(io_error(&first, io::ErrorKind::NotFound.into())),
        }
    }

    fn read(&self, path: &Path) -> Result<Vec<u8>, HostError> {
        fs::read(path).map_err(|source| io_error(path, source))
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> Result<(), HostError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|source| io_error(parent, source))?;
        }
        fs::write(path, bytes).map_err(|source| io_error(path, source))
    }

    fn remove(&self, path: &Path) -> Result<(), HostError> {
        let removed = match fs::symlink_metadata(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
            Ok(metadata) if metadata.is_dir() => fs::remove_dir_all(path),
            Ok(_) => fs::remove_file(path),
        };
        removed.map_err(|source| io_error(path, source))
    }

    fn is_link(&self, path: &Path) -> Result<bool, HostError> {
        match fs::symlink_metadata(path) {
            Ok(metadata) => Ok(metadata.file_type().is_symlink()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(source) => Err(io_error(path, source)),
        }
    }

    fn directories(&self) -> Result<wire::Directories, HostError> {
        packages::directories()
    }

    fn schema(&self, url: &str) -> Result<String, HostError> {
        let dir = self.directories()?.cache.join("schemas");
        SchemaCache::new(dir, schema::TTL, schema::fetch).load(url, SystemTime::now())
    }

    fn processes(&self) -> Result<Vec<wire::Process>, HostError> {
        let program = "ps".to_owned();
        let output = Command::new(&program)
            .args(["-A", "-o", "pid=,ppid=,args="])
            .output()
            .map_err(|source| HostError::Spawn {
                program: program.clone(),
                source,
            })?;
        if !output.status.success() {
            return Err(HostError::Exited {
                program,
                stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            });
        }
        Ok(String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| {
                let mut fields = line.split_whitespace();
                let pid = fields.next()?.parse().ok()?;
                let parent = fields.next()?.parse().ok()?;
                let argv: Vec<String> = fields.map(str::to_owned).collect();
                (!argv.is_empty()).then_some(wire::Process { pid, parent, argv })
            })
            .collect())
    }

    fn phora(&self, dir: &Path, args: &[String]) -> Result<wire::PhoraOutput, HostError> {
        let lookup = phora::Lookup {
            override_path: std::env::var_os("HENIA_PHORA")
                .filter(|path| !path.is_empty())
                .map(PathBuf::from),
            search_path: std::env::var_os("PATH")
                .map(|path| std::env::split_paths(&path).collect())
                .unwrap_or_default(),
            tools: self.directories()?.cache.join("tools"),
            releases: phora::RELEASES.to_owned(),
            archive: phora::pinned_archive(std::env::consts::OS, std::env::consts::ARCH),
        };
        let program = phora::locate(&lookup, io::stderr())?;
        let output = Command::new(&program)
            .args(args)
            .current_dir(dir)
            .output()
            .map_err(|source| HostError::Spawn {
                program: program.display().to_string(),
                source,
            })?;
        let ran = wire::PhoraOutput {
            events: String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(str::to_owned)
                .collect(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        };
        if output.status.success() {
            Ok(ran)
        } else {
            Err(HostError::Exited {
                program: format!("phora {}", args.first().map_or("", String::as_str)),
                stderr: phora::detail(&ran),
            })
        }
    }

    fn canonicalize(&self, path: &Path) -> Result<PathBuf, HostError> {
        fs::canonicalize(path).map_err(|source| io_error(path, source))
    }

    fn is_dir(&self, path: &Path) -> Result<bool, HostError> {
        match fs::metadata(path) {
            Ok(metadata) => Ok(metadata.is_dir()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(source) => Err(io_error(path, source)),
        }
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<(), HostError> {
        fs::rename(from, to).map_err(|source| io_error(to, source))
    }

    fn mode(&self, path: &Path) -> Result<FileMode, HostError> {
        let metadata = fs::metadata(path).map_err(|source| io_error(path, source))?;
        format!("{:o}", metadata.permissions().mode() & 0o777)
            .parse()
            .map_err(|_| unreachable!("permission bits are a file mode"))
    }

    fn set_mode(&self, path: &Path, mode: FileMode) -> Result<(), HostError> {
        fs::set_permissions(path, fs::Permissions::from_mode(mode.bits()))
            .map_err(|source| io_error(path, source))
    }

    fn now(&self) -> SystemTime {
        SystemTime::now()
    }

    fn policy(
        &self,
        cwd: &Path,
        argv: &NonEmpty<String>,
        request: &[u8],
        timeout: Duration,
    ) -> Result<Vec<u8>, HostError> {
        policy::run(cwd, argv, request, timeout)
    }
}

/// Directories that hold tooling or vendored files, which walks skip below
/// their root.
pub const SKIPPED_DIRS: [&str; 3] = [".git", "node_modules", "vendor"];

/// One walk of `root`.
struct Walk<'a> {
    root: &'a Path,
    ignored: BTreeSet<PathBuf>,
    skipped: &'a [&'a str],
}

impl Walk<'_> {
    /// Collects the files at `path`, whose absolute form is `absolute`, into
    /// `files`; `ancestors` are the canonical directories above it.
    fn visit(
        &self,
        path: &Path,
        absolute: &Path,
        ancestors: &mut Vec<PathBuf>,
        files: &mut Vec<PathBuf>,
    ) -> Result<(), HostError> {
        let below = path != self.root;
        if below && self.ignored.contains(absolute) {
            return Ok(());
        }
        let metadata = fs::metadata(path).map_err(|source| io_error(path, source))?;
        if metadata.is_file() {
            files.push(path.to_owned());
            return Ok(());
        }
        if !metadata.is_dir()
            || below
                && path
                    .file_name()
                    .is_some_and(|name| self.skipped.iter().any(|dir| name == *dir))
        {
            return Ok(());
        }
        let canonical = fs::canonicalize(path).map_err(|source| io_error(path, source))?;
        if ancestors.contains(&canonical) {
            return Err(HostError::Cycle {
                path: path.to_owned(),
            });
        }
        let mut names = fs::read_dir(path)
            .and_then(|entries| {
                entries
                    .map(|entry| entry.map(|entry| entry.file_name()))
                    .collect::<Result<Vec<_>, _>>()
            })
            .map_err(|source| io_error(path, source))?;
        names.sort();
        ancestors.push(canonical);
        for name in names {
            self.visit(&path.join(&name), &absolute.join(&name), ancestors, files)?;
        }
        ancestors.pop();
        Ok(())
    }
}

/// The absolute paths git ignores below `root`, an ignored directory once
/// for its contents; none outside a repository or without git.
fn git_ignored(root: &Path) -> BTreeSet<PathBuf> {
    let dir = if root.is_dir() {
        root
    } else {
        root.parent().unwrap_or(root)
    };
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "ls-files",
            "-z",
            "--others",
            "--ignored",
            "--exclude-standard",
            "--directory",
        ])
        .output();
    match output {
        Ok(output) if output.status.success() => String::from_utf8_lossy(&output.stdout)
            .split('\0')
            .filter(|entry| !entry.is_empty())
            .map(|entry| dir.join(entry.trim_end_matches('/')))
            .collect(),
        _ => BTreeSet::new(),
    }
}

fn io_error(path: &Path, source: io::Error) -> HostError {
    HostError::Io {
        path: path.to_owned(),
        source,
    }
}

#[cfg(test)]
mod tests;
