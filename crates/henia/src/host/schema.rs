//! The JSON schema cache: fetched schemas kept for a day, a stale copy
//! serving when the fetch fails.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};
use std::{fs, io};

use super::HostError;

/// How long a cached schema stays fresh.
pub(super) const TTL: Duration = Duration::from_hours(24);

/// The largest schema a fetch reads.
const LIMIT: u64 = 16 << 20;

/// Schemas cached in `dir`, fetched by `fetch` when missing or older than
/// `ttl`.
pub struct SchemaCache<F: Fn(&str) -> io::Result<Vec<u8>>> {
    dir: PathBuf,
    ttl: Duration,
    fetch: F,
}

impl<F: Fn(&str) -> io::Result<Vec<u8>>> SchemaCache<F> {
    /// A cache in `dir` whose entries stay fresh for `ttl`.
    pub fn new(dir: PathBuf, ttl: Duration, fetch: F) -> Self {
        Self { dir, ttl, fetch }
    }

    /// The schema of `url` at `now`: the fresh cached copy, else a fetched
    /// one (cached when it is JSON), else the stale copy.
    ///
    /// # Errors
    ///
    /// When nothing is cached and the fetch fails or returns no JSON.
    pub fn load(&self, url: &str, now: SystemTime) -> Result<String, HostError> {
        let path = self.dir.join(cache_name(url));
        let cached = fs::metadata(&path)
            .and_then(|metadata| metadata.modified())
            .and_then(|modified| Ok((modified, fs::read_to_string(&path)?)));
        let stale = match cached {
            Ok((modified, text)) => {
                let age = now.duration_since(modified).unwrap_or_default();
                if age < self.ttl {
                    return Ok(text);
                }
                Some(text)
            }
            Err(_) => None,
        };
        let fetched = (self.fetch)(url).and_then(|data| {
            serde_json::from_slice::<serde_json::Value>(&data)
                .map_err(io::Error::other)
                .and_then(|_| String::from_utf8(data).map_err(io::Error::other))
        });
        match (fetched, stale) {
            (Ok(text), _) => {
                // A failed write leaves the schema uncached; the fetched copy still serves.
                let _ = fs::create_dir_all(&self.dir).and_then(|()| fs::write(&path, &text));
                Ok(text)
            }
            (Err(_), Some(stale)) => Ok(stale),
            (Err(source), None) => Err(HostError::Schema {
                url: url.to_owned(),
                source,
            }),
        }
    }
}

/// henia-go's cache file name of `url`: the URL without its scheme, `/`
/// as `_`, then the first four bytes of its SHA-256 in hex.
pub(super) fn cache_name(url: &str) -> String {
    let rest = url.find("://").map_or(url, |at| &url[at + 1..]);
    let name = rest.replace('/', "_");
    let name = name.trim_matches('_');
    let name = name.strip_suffix(".json").unwrap_or(name);
    let digest = crate::name::Sha256::of(url.as_bytes());
    format!("{name}-{}.json", &digest.as_str()[..8])
}

/// Fetches a schema over HTTP(S).
pub(super) fn fetch(url: &str) -> io::Result<Vec<u8>> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err(io::Error::other("unsupported schema location"));
    }
    ureq::get(url)
        .config()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .call()
        .map_err(io::Error::other)?
        .body_mut()
        .with_config()
        .limit(LIMIT)
        .read_to_vec()
        .map_err(io::Error::other)
}
