//! Hugging Face hub cache resolution and semantic model selection.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use henia::config::Environment;
use henia::host::System;
use henia::lint::wire::SemanticToml;
use henia::lint::{HfRepoId, HubRevision, SemanticSettings};
use henia::similarity::{hub_cache, model_dir, snapshot};

const HASH: &str = "6fc8051fab2a1e0ee76689cf08c853792ac285e7";
const REPO: &str = "minishlab/potion-retrieval-32M";

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let temp = fs::canonicalize(std::env::temp_dir())
            .unwrap_or_else(|err| panic!("a temporary directory: {err}"));
        let dir = temp.join(format!("henia-similarity-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir)
            .unwrap_or_else(|err| panic!("a scratch directory {}: {err}", dir.display()));
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn repo(text: &str) -> HfRepoId {
    text.parse()
        .unwrap_or_else(|_| panic!("{text} is a repo id"))
}

fn commit() -> HubRevision {
    HubRevision::Commit(
        HASH.parse()
            .unwrap_or_else(|err| panic!("{HASH} is a commit id: {err:?}")),
    )
}

/// The repo's snapshot directory, with `reference` pointing at it when given.
fn cached_model(cache: &Path, reference: Option<&str>) -> PathBuf {
    let dir = cache.join("models--minishlab--potion-retrieval-32M");
    let snapshot = dir.join("snapshots").join(HASH);
    fs::create_dir_all(&snapshot)
        .unwrap_or_else(|err| panic!("a snapshot directory {}: {err}", snapshot.display()));
    if let Some(reference) = reference {
        let path = dir.join("refs").join(reference);
        let refs = path
            .parent()
            .unwrap_or_else(|| panic!("{} has a parent", path.display()));
        fs::create_dir_all(refs)
            .unwrap_or_else(|err| panic!("a refs directory {}: {err}", refs.display()));
        fs::write(&path, HASH).unwrap_or_else(|err| panic!("a ref file {}: {err}", path.display()));
    }
    snapshot
}

#[test]
fn hub_cache_resolution_order() {
    let home = PathBuf::from("/home/u");
    let mut vars = BTreeMap::from([
        ("XDG_CACHE_HOME".to_owned(), "/xdg-cache".to_owned()),
        ("HF_HOME".to_owned(), "/hf-home".to_owned()),
        ("HF_HUB_CACHE".to_owned(), "/hub-cache".to_owned()),
    ]);
    for (want, unset) in [
        ("/hub-cache", Some("HF_HUB_CACHE")),
        ("/hf-home/hub", Some("HF_HOME")),
        ("/xdg-cache/huggingface/hub", Some("XDG_CACHE_HOME")),
        ("/home/u/.cache/huggingface/hub", None),
    ] {
        let got = hub_cache(&Environment::new(home.clone(), vars.clone()));
        assert_eq!(got, PathBuf::from(want), "vars {vars:?}");
        if let Some(unset) = unset {
            vars.insert(unset.to_owned(), String::new());
        }
    }
}

#[test]
fn snapshot_follows_ref() {
    let cache = Scratch::new("follows-ref");
    let want = cached_model(cache.path(), Some("main"));
    let got =
        snapshot(&System, cache.path(), &repo(REPO), &HubRevision::Main).expect("main resolves");
    assert_eq!(got.as_path(), want);

    cached_model(cache.path(), Some("pr/1"));
    let got = snapshot(
        &System,
        cache.path(),
        &repo(REPO),
        &HubRevision::Ref("pr/1".to_owned()),
    )
    .expect("pr/1 resolves");
    assert_eq!(got.as_path(), want);
}

#[test]
fn snapshot_takes_commit_hash() {
    let cache = Scratch::new("commit-hash");
    let want = cached_model(cache.path(), None);
    let got = snapshot(&System, cache.path(), &repo(REPO), &commit()).expect("the hash resolves");
    assert_eq!(got.as_path(), want);
}

#[test]
fn snapshot_missing_model() {
    let cache = Scratch::new("missing");
    let models = cache.path().join("models--minishlab--potion-retrieval-32M");

    let error = snapshot(&System, cache.path(), &repo(REPO), &HubRevision::Main)
        .expect_err("no ref is cached")
        .to_string();
    let reference = models.join("refs").join("main");
    assert!(error.contains(&reference.display().to_string()), "{error}");
    assert!(
        error.contains("`hf download minishlab/potion-retrieval-32M`"),
        "{error}"
    );

    let error = snapshot(&System, cache.path(), &repo(REPO), &commit())
        .expect_err("no snapshot is cached")
        .to_string();
    let snapshot_dir = models.join("snapshots").join(HASH);
    assert!(
        error.contains(&snapshot_dir.display().to_string()),
        "{error}"
    );
    assert!(
        error.contains(&format!(
            "`hf download minishlab/potion-retrieval-32M --revision {HASH}`"
        )),
        "{error}"
    );

    for text in ["potion", "../x", "a/b/c", "/abs/path"] {
        assert!(
            text.parse::<HfRepoId>().is_err(),
            "{text} parsed as a repo id"
        );
    }

    let error = snapshot(
        &System,
        cache.path(),
        &repo(REPO),
        &HubRevision::Ref("../../escape".to_owned()),
    )
    .expect_err("an escaping revision")
    .to_string();
    assert!(error.contains("invalid revision"), "{error}");
}

#[test]
fn query_model_accepts_repo_id() {
    let cache = Scratch::new("model-dir");
    let models = cache.path().join("models--minishlab--potion-retrieval-32M");
    let want = models.join("snapshots").join(HASH);
    fs::create_dir_all(&want).expect("a snapshot directory");
    fs::write(want.join("config.json"), "{}").expect("a config file");
    fs::create_dir_all(models.join("refs")).expect("a refs directory");
    fs::write(models.join("refs").join("main"), format!("{HASH}\n")).expect("a ref file");
    let local = Scratch::new("model-dir-local");
    let configured = SemanticSettings::try_from(SemanticToml {
        model: Some(REPO.to_owned()),
        ..SemanticToml::default()
    })
    .expect("a hub model setting");
    let unconfigured = SemanticSettings::default();

    let resolve = |flag: Option<&str>, settings: &SemanticSettings| {
        model_dir(&System, flag, settings, cache.path())
            .unwrap_or_else(|error| panic!("{flag:?}: {error}"))
            .map(|dir| dir.as_path().to_owned())
    };
    assert_eq!(resolve(Some(REPO), &unconfigured), Some(want.clone()));
    let local_dir = local.path().display().to_string();
    assert_eq!(
        resolve(Some(&local_dir), &configured),
        Some(local.path().to_owned())
    );
    assert_eq!(resolve(None, &configured), Some(want));
    assert_eq!(resolve(None, &unconfigured), None);

    let error = model_dir(
        &System,
        Some("minishlab/potion-base-8M"),
        &unconfigured,
        cache.path(),
    )
    .expect_err("an uncached repo")
    .to_string();
    assert!(
        error.contains("hf download minishlab/potion-base-8M"),
        "{error}"
    );
}
