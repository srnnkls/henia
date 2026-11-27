//! The effects library modules need (AD-14); the CLI runs them and passes
//! their results in.

pub mod wire;

use std::io;
use std::path::{Path, PathBuf};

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
}

/// Filesystem, process and network effects.
pub trait Host {
    /// The files under `root`, following symlinks and skipping what git
    /// ignores (`git ls-files`).
    ///
    /// # Errors
    ///
    /// When the root cannot be walked.
    fn walk(&self, root: &Path) -> Result<Vec<PathBuf>, HostError>;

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
