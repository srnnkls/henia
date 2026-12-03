//! Finding phora, and fetching its pinned release when none fits.

use std::fs;
use std::io::{self, Read as _, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use super::wire::PhoraOutput;

/// The phora release henia fetches.
pub const VERSION: &str = "0.5.0";

/// The oldest phora henia runs from `PATH`.
const MINIMUM: (u32, u32, u32) = (0, 5, 0);

/// Where phora releases are published.
pub const RELEASES: &str = "https://github.com/srnnkls/phora/releases/download";

/// The largest release archive henia downloads.
const ARCHIVE_LIMIT: u64 = 256 << 20;

/// A release archive and its digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Archive {
    /// The archive's file name.
    pub name: String,
    /// Its SHA-256 digest in lowercase hex.
    pub sha256: String,
}

/// Where to look for phora.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lookup {
    /// `HENIA_PHORA`.
    pub override_path: Option<PathBuf>,
    /// The `PATH` directories.
    pub search_path: Vec<PathBuf>,
    /// The tools directory pinned releases install into.
    pub tools: PathBuf,
    /// The base URL of the releases.
    pub releases: String,
    /// This platform's release archive, if one is published.
    pub archive: Option<Archive>,
}

/// Why no phora was found.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PhoraError {
    /// No phora on `PATH` and no release for this platform.
    #[error(
        "henia needs phora to fetch dependencies, and no release fits this platform; install it from https://github.com/srnnkls/phora or set HENIA_PHORA"
    )]
    NoRelease,
    /// The pinned release could not be fetched.
    #[error("fetch phora {VERSION}")]
    Fetch(#[source] FetchError),
}

/// Why the pinned release could not be fetched.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum FetchError {
    /// The download failed.
    #[error("{url}")]
    Http {
        /// The archive URL.
        url: String,
        /// The HTTP error.
        source: Box<ureq::Error>,
    },
    /// The archive is not the pinned one.
    #[error("{url}: sha256 {got}, want {want}")]
    Checksum {
        /// The archive URL.
        url: String,
        /// The downloaded archive's digest.
        got: String,
        /// The pinned digest.
        want: String,
    },
    /// The archive is not xz.
    #[error("{url}")]
    Xz {
        /// The archive URL.
        url: String,
        /// The decompression error.
        source: lzma_rs::error::Error,
    },
    /// The archive has no `phora` file.
    #[error("{url} holds no phora binary")]
    NoBinary {
        /// The archive URL.
        url: String,
    },
    /// The archive is not a tar.
    #[error("{url}")]
    Unpack {
        /// The archive URL.
        url: String,
        /// The I/O error.
        source: io::Error,
    },
    /// The binary could not be installed.
    #[error("{}", path.display())]
    Install {
        /// The install path.
        path: PathBuf,
        /// The I/O error.
        source: io::Error,
    },
}

/// The pinned release archive for `os` and `arch`, as `std::env::consts`
/// names them.
#[must_use]
pub fn pinned_archive(os: &str, arch: &str) -> Option<Archive> {
    let (name, sha256) = match (os, arch) {
        ("macos", "aarch64") => (
            "phora-aarch64-apple-darwin.tar.xz",
            "92913b650f6231d52688da1288b35e44df5703ce8478aaa70db0bc8ef94bb312",
        ),
        ("macos", "x86_64") => (
            "phora-x86_64-apple-darwin.tar.xz",
            "93c5589a9423d57d2433cb3ed53cac907787cfa150095fc481ba8d51f81b1953",
        ),
        ("linux", "aarch64") => (
            "phora-aarch64-unknown-linux-musl.tar.xz",
            "f7e93c54577790b7460f2160b91388441d75754d0abfbd9bdaaf8d4c490f2a15",
        ),
        ("linux", "x86_64") => (
            "phora-x86_64-unknown-linux-musl.tar.xz",
            "b2d4ca9926a2655be61d60f7f4b49b104ed5d5be8cb28d5afded5df402a29842",
        ),
        _ => return None,
    };
    Some(Archive {
        name: name.to_owned(),
        sha256: sha256.to_owned(),
    })
}

/// The phora to run: `HENIA_PHORA`, a `PATH` phora at least 0.5.0, or the
/// pinned release, fetched into the tools directory when missing and
/// announced on `log`.
///
/// # Errors
///
/// When no release fits this platform or the release cannot be fetched.
pub fn locate(lookup: &Lookup, mut log: impl Write) -> Result<PathBuf, PhoraError> {
    if let Some(path) = &lookup.override_path {
        return Ok(path.clone());
    }
    if let Some(path) = on_path(&lookup.search_path, "phora")
        && compliant(&path)
    {
        return Ok(path);
    }
    let path = lookup.tools.join("phora").join(VERSION).join("phora");
    if path.exists() {
        return Ok(path);
    }
    let Some(archive) = lookup
        .archive
        .as_ref()
        .filter(|_| !lookup.tools.as_os_str().is_empty())
    else {
        return Err(PhoraError::NoRelease);
    };
    let _ = writeln!(log, "Fetching phora {VERSION}");
    fetch(&lookup.releases, archive, &path).map_err(PhoraError::Fetch)?;
    Ok(path)
}

/// The first executable `name` in `dirs`.
pub(crate) fn on_path(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt as _;
    dirs.iter()
        .filter(|dir| !dir.as_os_str().is_empty())
        .map(|dir| dir.join(name))
        .find(|path| {
            fs::metadata(path)
                .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        })
}

/// Whether `phora --version` reports at least the minimum version.
fn compliant(program: &Path) -> bool {
    let Ok(output) = Command::new(program).arg("--version").output() else {
        return false;
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let Some(version) = text.trim().strip_prefix("phora ") else {
        return false;
    };
    let mut parts = version
        .split(|c: char| !c.is_ascii_digit())
        .map(str::parse::<u32>);
    match (parts.next(), parts.next(), parts.next()) {
        (Some(Ok(major)), Some(Ok(minor)), Some(Ok(patch))) => (major, minor, patch) >= MINIMUM,
        _ => false,
    }
}

/// Downloads `archive`, checks its digest and installs its `phora` at `path`.
fn fetch(releases: &str, archive: &Archive, path: &Path) -> Result<(), FetchError> {
    let url = format!("{releases}/v{VERSION}/{}", archive.name);
    let http = |source| FetchError::Http {
        url: url.clone(),
        source: Box::new(source),
    };
    let data = ureq::get(&url)
        .call()
        .map_err(http)?
        .body_mut()
        .with_config()
        .limit(ARCHIVE_LIMIT)
        .read_to_vec()
        .map_err(http)?;
    let got = crate::name::Sha256::of(&data);
    if got.as_str() != archive.sha256 {
        return Err(FetchError::Checksum {
            url,
            got: got.to_string(),
            want: archive.sha256.clone(),
        });
    }
    let mut tar = Vec::new();
    lzma_rs::xz_decompress(&mut data.as_slice(), &mut tar).map_err(|source| FetchError::Xz {
        url: url.clone(),
        source,
    })?;
    let unpack = |source| FetchError::Unpack {
        url: url.clone(),
        source,
    };
    let mut entries = tar::Archive::new(tar.as_slice());
    for entry in entries.entries().map_err(unpack)? {
        let mut entry = entry.map_err(unpack)?;
        let named = entry
            .path()
            .is_ok_and(|name| name.file_name().is_some_and(|name| name == "phora"));
        if entry.header().entry_type().is_file() && named {
            let mut binary = Vec::new();
            entry.read_to_end(&mut binary).map_err(unpack)?;
            return install(&binary, path).map_err(|source| FetchError::Install {
                path: path.to_owned(),
                source,
            });
        }
    }
    Err(FetchError::NoBinary { url })
}

/// Writes an executable `binary` to `path` through a temporary file beside it.
fn install(binary: &[u8], path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let temporary = dir.join(format!(".phora-{}", std::process::id()));
    let installed = fs::write(&temporary, binary)
        .and_then(|()| fs::set_permissions(&temporary, fs::Permissions::from_mode(0o755)))
        .and_then(|()| fs::rename(&temporary, path));
    if installed.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    installed
}

/// The text phora reported for a failed run: its failure messages and
/// standard error, or its output when both are empty.
#[must_use]
pub fn detail(output: &PhoraOutput) -> String {
    let mut problems: Vec<String> = output
        .events
        .iter()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|event| {
            matches!(
                event.get("type").and_then(Value::as_str),
                Some("error" | "failure" | "failed")
            )
        })
        .filter_map(|event| Some(event.get("message")?.as_str()?.to_owned()))
        .collect();
    problems.push(output.stderr.clone());
    let detail = problems.join("\n").trim().to_owned();
    if detail.is_empty() {
        output.events.join("\n").trim().to_owned()
    } else {
        detail
    }
}
