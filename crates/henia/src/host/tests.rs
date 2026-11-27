use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::*;

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let temp = fs::canonicalize(std::env::temp_dir()).expect("a temporary directory");
        let dir = temp.join(format!("henia-host-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("a scratch directory");
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_tree(root: &Path, paths: &[&str]) {
    for path in paths {
        let full = root.join(path);
        fs::create_dir_all(full.parent().expect("a parent")).expect("the parent directory");
        fs::write(&full, format!("# {path}\n")).expect("the file");
    }
}

fn git_init(repo: &Path) {
    let status = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["init", "-q"])
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .status()
        .expect("git");
    assert!(status.success(), "git init {}", repo.display());
    let status = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["config", "core.excludesFile", "/dev/null"])
        .status()
        .expect("git");
    assert!(status.success(), "git config {}", repo.display());
}

fn walk(root: &Path) -> Vec<PathBuf> {
    System
        .walk(root)
        .unwrap_or_else(|error| panic!("walk {}: {error}", root.display()))
}

fn listed(root: &Path) -> Vec<String> {
    let mut files: Vec<String> = walk(root)
        .iter()
        .map(|file| {
            file.strip_prefix(root)
                .unwrap_or_else(|_| panic!("{} outside {}", file.display(), root.display()))
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    files.sort();
    files
}

#[test]
fn files_applies_filters_to_root() {
    let scratch = Scratch::new("files-root");
    let repo = &scratch.0;
    git_init(repo);
    fs::write(repo.join(".gitignore"), "ignored.md\n").expect(".gitignore");
    write_tree(repo, &["docs/a.md", "docs/sub/b.md", "docs/ignored.md"]);
    let docs = repo.join("docs");

    assert_eq!(listed(&docs), ["a.md", "sub/b.md"]);
    let file = docs.join("a.md");
    assert_eq!(
        walk(&file),
        std::slice::from_ref(&file),
        "a file root lists itself"
    );
    let ignored = docs.join("ignored.md");
    assert_eq!(
        walk(&ignored),
        std::slice::from_ref(&ignored),
        "an ignored file root"
    );
}

#[test]
fn files_skips_dot_and_tooling_dirs_below_root() {
    let scratch = Scratch::new("files-tooling");
    let root = scratch.0.join("vendor");
    write_tree(
        &root,
        &[
            "a.md",
            "notes.txt",
            ".hidden/b.md",
            "node_modules/c.md",
            "vendor/d.md",
            ".git/e.md",
            "deep/f.md",
            "deep/vendor/g.md",
        ],
    );

    assert_eq!(
        listed(&root),
        [".hidden/b.md", "a.md", "deep/f.md", "notes.txt"]
    );
}

#[test]
fn files_skips_git_ignored_below_root() {
    let scratch = Scratch::new("files-ignored");
    let repo = &scratch.0;
    git_init(repo);
    fs::write(repo.join(".gitignore"), "ignored.md\nbuild/\n").expect(".gitignore");
    write_tree(
        repo,
        &[
            "docs/kept.md",
            "docs/ignored.md",
            "docs/build/out.md",
            "build/inner.md",
        ],
    );

    assert_eq!(
        listed(&repo.join("docs")),
        ["kept.md"],
        "below an unignored root"
    );
    assert_eq!(
        listed(&repo.join("build")),
        ["inner.md"],
        "the ignored root itself"
    );
}

#[cfg(unix)]
#[test]
fn walk_rejects_symlink_cycle() {
    use std::os::unix::fs::symlink;

    let scratch = Scratch::new("walk-cycle");
    let root = &scratch.0;
    write_tree(root, &["real/f.md"]);
    symlink(root.join("real"), root.join("link")).expect("a directory link");
    assert_eq!(listed(root), ["link/f.md", "real/f.md"], "links followed");

    symlink(root, root.join("loop")).expect("a cyclic link");
    assert!(System.walk(root).is_err(), "symlink cycle accepted");
}

#[test]
fn tree_lists_every_file_unfiltered() {
    let scratch = Scratch::new("tree");
    let repo = &scratch.0;
    git_init(repo);
    fs::write(repo.join(".gitignore"), "ignored.md\n").expect(".gitignore");
    write_tree(
        repo,
        &[
            "skills/a/SKILL.md",
            "skills/a/ignored.md",
            "skills/a/vendor/lib.md",
            "skills/a/node_modules/m.md",
        ],
    );
    let root = repo.join("skills");

    let mut files: Vec<String> = System
        .tree(&root)
        .unwrap_or_else(|error| panic!("tree {}: {error}", root.display()))
        .iter()
        .map(|file| {
            file.strip_prefix(&root)
                .expect("below the root")
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    files.sort();
    assert_eq!(
        files,
        [
            "a/SKILL.md",
            "a/ignored.md",
            "a/node_modules/m.md",
            "a/vendor/lib.md"
        ]
    );
}

#[test]
fn find_rejects_two_project_configs() {
    let scratch = Scratch::new("find-config");
    let dir = &scratch.0;
    match System.find_config(dir) {
        Err(HostError::Io { source, .. }) => {
            assert_eq!(source.kind(), io::ErrorKind::NotFound);
        }
        other => panic!("find_config without config = {other:?}; want not found"),
    }

    write_tree(dir, &[".henia/henia.toml"]);
    assert_eq!(
        System.find_config(dir).expect("one config"),
        dir.join(".henia/henia.toml")
    );

    write_tree(dir, &["henia.toml"]);
    let error = System.find_config(dir).expect_err("both configs accepted");
    assert!(error.to_string().contains("keep one"), "{error}");
}

#[test]
fn load_config_missing() {
    let scratch = Scratch::new("config-missing");
    assert!(
        System.find_config(&scratch.0.join("missing.toml")).is_err(),
        "accepted missing configuration"
    );
}
