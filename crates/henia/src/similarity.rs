//! Semantic model selection: a model directory, or a Hugging Face repo
//! resolved to its snapshot in the local hub cache.

use std::io;
use std::path::{Path, PathBuf};

use crate::config::Environment;
use crate::host::{Host, HostError};
use crate::lint::{HfRepoId, HubRevision, ModelDir, ModelSource, SemanticSettings};

/// Why a Hub model does not resolve to a cached snapshot.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum HubError {
    /// The revision is absolute or leaves the repo's directory.
    #[error("semantic model {repo}: invalid revision {revision:?}")]
    InvalidRevision {
        /// The repo.
        repo: HfRepoId,
        /// The revision.
        revision: String,
    },
    /// The ref or snapshot is not cached.
    #[error(
        "semantic model {repo}@{revision} is not in the Hugging Face cache: {} does not exist; run `hf download {repo}{}`",
        path.display(),
        download_revision(revision)
    )]
    Missing {
        /// The repo.
        repo: HfRepoId,
        /// The revision.
        revision: String,
        /// The missing ref file or snapshot directory.
        path: PathBuf,
    },
    /// The ref file holds no commit hash.
    #[error("semantic model {repo}@{revision}: {} holds no commit hash", path.display())]
    NoCommit {
        /// The repo.
        repo: HfRepoId,
        /// The revision.
        revision: String,
        /// The ref file.
        path: PathBuf,
    },
    /// The ref file cannot be read.
    #[error("semantic model {repo}@{revision}: {}: {source}", path.display())]
    Unreadable {
        /// The repo.
        repo: HfRepoId,
        /// The revision.
        revision: String,
        /// The ref file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
}

fn download_revision(revision: &str) -> String {
    if revision == "main" {
        String::new()
    } else {
        format!(" --revision {revision}")
    }
}

/// The Hugging Face hub cache: `$HF_HUB_CACHE`, else `$HF_HOME/hub`, else
/// `$XDG_CACHE_HOME/huggingface/hub`, else `~/.cache/huggingface/hub`; an
/// empty variable counts as unset.
#[must_use]
pub fn hub_cache(environment: &Environment) -> PathBuf {
    let var = |name| environment.var(name).filter(|value| !value.is_empty());
    if let Some(dir) = var("HF_HUB_CACHE") {
        PathBuf::from(dir)
    } else if let Some(dir) = var("HF_HOME") {
        Path::new(dir).join("hub")
    } else if let Some(dir) = var("XDG_CACHE_HOME") {
        Path::new(dir).join("huggingface").join("hub")
    } else {
        environment
            .home()
            .join(".cache")
            .join("huggingface")
            .join("hub")
    }
}

/// The snapshot directory of `repo` at `revision` in `cache`: a commit
/// directly, a branch or tag through its `refs` file.
///
/// # Errors
///
/// When the revision is absolute or holds `..`, its ref file is missing,
/// unreadable or holds no commit hash, or the snapshot is not cached.
pub fn snapshot(
    host: &impl Host,
    cache: &Path,
    repo: &HfRepoId,
    revision: &HubRevision,
) -> Result<ModelDir, HubError> {
    let text = match revision {
        HubRevision::Main => "main",
        HubRevision::Ref(name) => name.as_str(),
        HubRevision::Commit(commit) => commit.as_str(),
    };
    let fail = |path: PathBuf| HubError::Missing {
        repo: repo.clone(),
        revision: text.to_owned(),
        path,
    };
    if Path::new(text).is_absolute() || text.contains("..") {
        return Err(HubError::InvalidRevision {
            repo: repo.clone(),
            revision: text.to_owned(),
        });
    }
    let dir = cache.join(format!("models--{}", repo.as_str().replace('/', "--")));
    let hash = match revision {
        HubRevision::Commit(commit) => commit.as_str().to_owned(),
        HubRevision::Main | HubRevision::Ref(_) => {
            let path = dir.join("refs").join(text);
            let data = match host.read(&path) {
                Ok(data) => data,
                Err(HostError::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                    return Err(fail(path));
                }
                Err(error) => {
                    let source = match error {
                        HostError::Io { source, .. } => source,
                        other => io::Error::other(other.to_string()),
                    };
                    return Err(HubError::Unreadable {
                        repo: repo.clone(),
                        revision: text.to_owned(),
                        path,
                        source,
                    });
                }
            };
            let hash = String::from_utf8_lossy(&data);
            let hash = hash.trim();
            if hash.parse::<crate::name::CommitId>().is_err() {
                return Err(HubError::NoCommit {
                    repo: repo.clone(),
                    revision: text.to_owned(),
                    path,
                });
            }
            hash.to_owned()
        }
    };
    let snapshot = dir.join("snapshots").join(hash);
    if host.is_dir(&snapshot).unwrap_or(false) {
        Ok(ModelDir::new(snapshot))
    } else {
        Err(fail(snapshot))
    }
}

/// The model a query embeds with: `model`, an existing directory or text
/// that is no repo id as a directory, else a Hub repo at `main`; without
/// `model`, the configured one; none when neither names a model.
///
/// # Errors
///
/// When the Hub model chosen is not cached.
pub fn model_dir(
    host: &impl Host,
    model: Option<&str>,
    semantic: &SemanticSettings,
    cache: &Path,
) -> Result<Option<ModelDir>, HubError> {
    let Some(model) = model else {
        return match semantic.model() {
            None => Ok(None),
            Some(ModelSource::Local(dir)) => Ok(Some(dir.clone())),
            Some(ModelSource::Hub { repo, revision }) => {
                snapshot(host, cache, repo, revision).map(Some)
            }
        };
    };
    match model.parse::<HfRepoId>() {
        Ok(repo) if !host.is_dir(Path::new(model)).unwrap_or(false) => {
            snapshot(host, cache, &repo, &HubRevision::Main).map(Some)
        }
        _ => Ok(Some(ModelDir::new(PathBuf::from(model)))),
    }
}
