//! The effects library modules need (AD-14); the CLI runs them and passes
//! their results in.

pub mod wire;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{fs, io};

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

    #[expect(clippy::todo, reason = "ported in HRS-007")]
    fn directories(&self) -> Result<wire::Directories, HostError> {
        todo!()
    }

    #[expect(clippy::todo, reason = "ported in HRS-011")]
    fn schema(&self, url: &str) -> Result<String, HostError> {
        let _ = url;
        todo!()
    }

    #[expect(clippy::todo, reason = "ported in HRS-021")]
    fn processes(&self) -> Result<Vec<wire::Process>, HostError> {
        todo!()
    }

    #[expect(clippy::todo, reason = "ported in HRS-018")]
    fn phora(&self, dir: &Path, args: &[String]) -> Result<wire::PhoraOutput, HostError> {
        let _ = (dir, args);
        todo!()
    }
}

/// Directories below the root that hold tooling or vendored files.
const SKIPPED_DIRS: [&str; 3] = [".git", "node_modules", "vendor"];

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
