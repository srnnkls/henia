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
    relative(root, &walk(root))
}

fn package_listed(root: &Path) -> Vec<String> {
    let files = System
        .walk_package(root)
        .unwrap_or_else(|error| panic!("walk_package {}: {error}", root.display()));
    relative(root, &files)
}

fn relative(root: &Path, files: &[PathBuf]) -> Vec<String> {
    let mut files: Vec<String> = files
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

#[cfg(unix)]
#[test]
fn package_walk_skips_failing_entries_and_continues() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    let scratch = Scratch::new("walk-failing-entries");
    let root = &scratch.0;
    write_tree(root, &["a.md", "c/y.md", "d/z.md", "e.md"]);
    symlink(root.join("missing"), root.join("b")).expect("a dangling link");
    let unreadable = root.join("d");
    fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o000)).expect("mode 000");

    let walked = System.walk_package(root).map(|files| {
        let mut files: Vec<String> = files
            .iter()
            .filter_map(|file| file.strip_prefix(root).ok())
            .map(|file| file.to_string_lossy().into_owned())
            .collect();
        files.sort();
        files
    });
    fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o755)).expect("mode 755");

    assert_eq!(
        walked.map_err(|error| error.to_string()),
        Ok(vec![
            "a.md".to_owned(),
            "c/y.md".to_owned(),
            "e.md".to_owned()
        ])
    );
}

#[cfg(unix)]
#[test]
fn package_walk_of_a_link_farm_matches_its_working_tree() {
    use std::os::unix::fs::symlink;

    let scratch = Scratch::new("walk-link-farm");
    let tree = scratch.0.join("tree");
    fs::create_dir_all(&tree).expect("the working tree");
    git_init(&tree);
    fs::write(tree.join(".gitignore"), "resources/\ndocs/draft.md\n").expect(".gitignore");
    write_tree(
        &tree,
        &[
            "henia.toml",
            "skills/guide/SKILL.md",
            "docs/a.md",
            "docs/draft.md",
            "resources/secret.md",
        ],
    );
    write_tree(&scratch.0, &["outside/b.md"]);
    symlink(scratch.0.join("outside"), tree.join("resources/gestalt")).expect("an outside link");
    let other = scratch.0.join("other");
    write_tree(&other, &["c.md"]);
    git_init(&other);
    symlink(&other, tree.join("resources/other")).expect("a link into another repository");
    let farm = scratch.0.join("farm");
    fs::create_dir_all(farm.join("docs")).expect("the farm");
    for entry in [
        ".gitignore",
        "henia.toml",
        "skills",
        "resources",
        "docs/a.md",
        "docs/draft.md",
    ] {
        symlink(tree.join(entry), farm.join(entry)).expect("a farm link");
    }
    let open = scratch.0.join("open");
    fs::create_dir_all(open.join("resources")).expect("the uncollapsed farm");
    for entry in [
        ".gitignore",
        "henia.toml",
        "skills",
        "docs",
        "resources/gestalt",
        "resources/other",
    ] {
        symlink(tree.join(entry), open.join(entry)).expect("a farm link");
    }

    let want = [
        ".gitignore",
        "docs/a.md",
        "henia.toml",
        "skills/guide/SKILL.md",
    ];
    assert_eq!(package_listed(&tree), want, "the working tree");
    assert_eq!(package_listed(&farm), want, "the link farm");
    assert_eq!(package_listed(&open), want, "the uncollapsed link farm");
}

#[cfg(unix)]
#[test]
fn package_walk_treats_links_to_a_tree_and_its_subdirectory_alike() {
    use std::os::unix::fs::symlink;

    let scratch = Scratch::new("package-walk-links");
    let repo = scratch.0.join("repo");
    fs::create_dir_all(&repo).expect("the repository");
    git_init(&repo);
    fs::write(repo.join(".gitignore"), "sub/drafts/\n").expect(".gitignore");
    write_tree(&repo, &["sub/kept.md", "sub/drafts/draft.md"]);
    let farm = scratch.0.join("farm");
    fs::create_dir_all(&farm).expect("the farm");
    symlink(&repo, farm.join("whole")).expect("a link to the tree");
    symlink(repo.join("sub"), farm.join("sub")).expect("a link to a subdirectory");

    assert_eq!(
        package_listed(&farm),
        ["sub/kept.md", "whole/.gitignore", "whole/sub/kept.md"]
    );
}

#[cfg(unix)]
#[test]
fn walk_of_a_link_into_an_ignored_subdirectory_lists_its_files() {
    use std::os::unix::fs::symlink;

    let scratch = Scratch::new("walk-link-ignored");
    let repo = scratch.0.join("repo");
    fs::create_dir_all(&repo).expect("the repository");
    git_init(&repo);
    fs::write(repo.join(".gitignore"), "sub/drafts/\n").expect(".gitignore");
    write_tree(&repo, &["sub/kept.md", "sub/drafts/draft.md"]);
    let project = scratch.0.join("project");
    fs::create_dir_all(&project).expect("the project");
    symlink(repo.join("sub"), project.join("link")).expect("a link into the repository");

    assert_eq!(listed(&project), ["link/drafts/draft.md", "link/kept.md"]);
}

#[cfg(unix)]
#[test]
fn tree_rejects_a_dangling_link() {
    use std::os::unix::fs::symlink;

    let scratch = Scratch::new("tree-dangling");
    let root = &scratch.0;
    write_tree(root, &["a.md"]);
    symlink(root.join("missing"), root.join("b")).expect("a dangling link");

    assert!(System.tree(root).is_err(), "dangling link skipped");
}

#[cfg(unix)]
#[test]
fn subdirectories_follow_links_and_leave_out_dangling_ones() {
    use std::os::unix::fs::symlink;

    let scratch = Scratch::new("subdirectories");
    let root = scratch.0.join("skills");
    write_tree(&root, &["b/SKILL.md", "README.md"]);
    write_tree(&scratch.0, &["elsewhere/SKILL.md"]);
    symlink(scratch.0.join("elsewhere"), root.join("a")).expect("a link to a directory");
    symlink(scratch.0.join("missing"), root.join("c")).expect("a dangling link");

    let names = System.subdirectories(&root).expect("the directories");
    assert_eq!(names, ["a", "b"]);
    assert!(
        System.subdirectories(&scratch.0.join("missing")).is_err(),
        "a missing root lists as empty"
    );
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

#[test]
fn schema_cache_names_keep_urls_apart() {
    let mut seen = BTreeMap::new();
    for url in [
        "https://example.com/a/b.json",
        "https://example.com/a_b.json",
        "http://example.com/a/b.json",
    ] {
        let name = cache_name(url);
        if let Some(other) = seen.insert(name.clone(), url) {
            panic!("{url} and {other} share {name}");
        }
    }
    assert_eq!(
        cache_name("https://www.schemastore.org/claude-code-settings.json"),
        "www.schemastore.org_claude-code-settings-a93b7523.json",
        "henia-go's cache name"
    );
}

#[test]
fn schema_cache_refreshes_after_ttl() {
    use std::cell::{Cell, RefCell};
    use std::time::{Duration, SystemTime};

    let scratch = Scratch::new("schema-cache");
    let dir = scratch.0.join("schemas");
    let url = "https://example.com/schema.json";
    let hour = Duration::from_secs(3600);
    let now = SystemTime::now() + Duration::from_secs(60);
    let fetched = Cell::new(0);
    let body = RefCell::new(r#"{"type": "object", "required": ["a"]}"#.to_owned());
    let online = SchemaCache::new(dir.clone(), hour, |_url: &str| {
        fetched.set(fetched.get() + 1);
        Ok(body.borrow().clone().into_bytes())
    });
    let load = |cache: &SchemaCache<_>, at: SystemTime| {
        cache
            .load(url, at)
            .unwrap_or_else(|error| panic!("{url} loads: {error}"))
    };

    load(&online, now);
    load(&online, now);
    assert_eq!(fetched.get(), 1, "fresh cache refetched");

    *body.borrow_mut() = r#"{"type": "object"}"#.to_owned();
    assert_eq!(load(&online, now + 2 * hour), r#"{"type": "object"}"#);
    assert_eq!(fetched.get(), 2, "expired cache not refreshed");

    let offline = SchemaCache::new(dir.clone(), hour, |_url: &str| {
        Err(io::Error::other("offline"))
    });
    assert_eq!(
        offline
            .load(url, now + 4 * hour)
            .unwrap_or_else(|error| panic!("offline did not fall back to the stale copy: {error}")),
        r#"{"type": "object"}"#
    );

    let empty = SchemaCache::new(scratch.0.join("empty"), hour, |_url: &str| {
        Err(io::Error::other("offline"))
    });
    assert!(
        empty.load(url, now).is_err(),
        "an unknown schema loaded offline"
    );

    let html = SchemaCache::new(dir, hour, |_url: &str| Ok(b"<html>".to_vec()));
    assert_eq!(
        html.load(url, now + 6 * hour)
            .unwrap_or_else(|error| panic!("a non-JSON response dropped the stale copy: {error}")),
        r#"{"type": "object"}"#,
        "a non-JSON response replaced the schema"
    );
}

fn git_status(repo: &Path) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["status", "--porcelain", "--untracked-files=all"])
        .output()
        .expect("git");
    assert!(output.status.success(), "git status {}", repo.display());
    String::from_utf8(output.stdout).expect("UTF-8")
}

#[test]
fn ensure_gitignore_keeps_existing() {
    let scratch = Scratch::new("gitignore");
    let dir = &scratch.0;
    let path = dir.join(".gitignore");

    System.ensure_gitignore(dir).expect("a written .gitignore");
    assert_eq!(
        fs::read_to_string(&path).expect(".gitignore"),
        "/*\n!/.gitignore\n!/henia.toml\n!/henia.lock\n!/skills/\n!/harnesses/\n!/lint/\n!/components/\n"
    );

    fs::write(&path, "custom\n").expect(".gitignore");
    System.ensure_gitignore(dir).expect("a kept .gitignore");
    assert_eq!(
        fs::read_to_string(&path).expect(".gitignore"),
        "custom\n",
        "an existing .gitignore overwritten"
    );
}

#[cfg(unix)]
#[test]
fn link_resources_links_declared_resources_out_of_git() {
    use crate::config::ResourceLinks;

    let scratch = Scratch::new("link-resources");
    let root = &scratch.0;
    git_init(root);
    let skill = root.join("skills/loqui");
    fs::create_dir_all(&skill).expect("the skill");
    fs::write(
        skill.join("SKILL.md"),
        "---\nname: loqui\nhenia:\n  resources:\n    package:\n      languages/: languages/\n---\n",
    )
    .expect("SKILL.md");
    write_tree(root, &["languages/python/README.md"]);
    let before = git_status(root);

    System
        .link_resources(root, ResourceLinks::Linked)
        .expect("linked resources");

    assert_eq!(
        fs::read_link(skill.join("languages")).expect("a link"),
        Path::new("../../languages")
    );
    let declared: crate::name::RelPath = "languages/python/README.md".parse().expect("a path");
    assert!(
        System.resource_file(&skill, &declared).is_ok(),
        "the linked resource does not resolve"
    );
    assert_eq!(git_status(root), before, "git sees the link");
    System
        .link_resources(root, ResourceLinks::Linked)
        .expect("relinked resources");

    System
        .link_resources(root, ResourceLinks::Copied)
        .expect("unlinked resources");

    assert!(
        fs::symlink_metadata(skill.join("languages")).is_err(),
        "the link survives copied resources"
    );
    let exclude = fs::read_to_string(root.join(".git/info/exclude")).unwrap_or_default();
    assert!(
        !exclude.contains("skills/loqui"),
        "exclude keeps the link:\n{exclude}"
    );
}

#[cfg(unix)]
#[test]
fn link_resources_fails_on_an_invalid_declaration_and_links_nothing() {
    use crate::config::ResourceLinks;

    for (case, frontmatter, message) in [
        (
            "escaping",
            "name: loqui\nhenia:\n  resources:\n    package:\n      tool: ../../../bin/tool\n",
            Some(
                "henia.resources.package: \"../../../bin/tool\" is not a relative path inside the package",
            ),
        ),
        (
            "nested",
            "name: loqui\nhenia:\n  resources:\n    package:\n      a/: a/\n      a/b/: b/\n",
            Some("henia.resources.package: a/b/ lies inside a/"),
        ),
        ("yaml", "name: [loqui\n", None),
    ] {
        let scratch = Scratch::new(&format!("link-invalid-{case}"));
        let root = &scratch.0;
        git_init(root);
        let skill = root.join("skills/loqui");
        fs::create_dir_all(&skill).expect("the skill");
        fs::write(skill.join("SKILL.md"), format!("---\n{frontmatter}---\n")).expect("SKILL.md");
        write_tree(root, &["a/x.md", "b/y.md"]);

        let error = System
            .link_resources(root, ResourceLinks::Linked)
            .expect_err(case);

        let text = error.to_string();
        let prefix = format!("{}: ", skill.display());
        assert!(text.starts_with(&prefix), "{case}: {text}");
        if let Some(message) = message {
            assert_eq!(&text[prefix.len()..], message, "{case}");
        }
        let entries: Vec<_> = fs::read_dir(&skill)
            .expect("the skill directory")
            .map(|entry| entry.expect("an entry").file_name())
            .collect();
        assert_eq!(entries, ["SKILL.md"], "{case}: links placed");
    }
}

#[test]
fn prune_stores_removes_only_stores_nothing_used() {
    use std::time::{Duration, SystemTime};

    use crate::deps::StoreKey;

    let scratch = Scratch::new("prune-stores");
    let dirs = wire::Directories {
        config: scratch.0.join("config/henia"),
        data: scratch.0.join("data/henia"),
        state: scratch.0.join("state/henia"),
        cache: scratch.0.join("cache/henia"),
    };
    let stores = |key: &str| {
        [
            dirs.data.join("packages").join(key),
            dirs.state.join("packages").join(key),
        ]
    };
    let old = SystemTime::now() - Duration::from_hours(48);
    for key in ["lock-current", "lock-stale", "lock-recent", "global"] {
        for dir in stores(key) {
            fs::create_dir_all(&dir).expect("a store");
            if key != "lock-recent" {
                fs::File::open(&dir)
                    .and_then(|handle| handle.set_modified(old))
                    .expect("an old store");
            }
        }
    }
    let keep = StoreKey::Locked("lock-current".parse().expect("a lock key"));

    System
        .prune_stores(&dirs, &keep, Duration::from_hours(24))
        .expect("pruned stores");

    for (key, kept) in [
        ("lock-current", true),
        ("lock-stale", false),
        ("lock-recent", true),
        ("global", true),
    ] {
        for dir in stores(key) {
            assert_eq!(dir.exists(), kept, "{} kept", dir.display());
        }
    }
}

#[test]
fn directories_resolve_as_adrg_xdg_does() {
    use std::collections::BTreeMap;

    use crate::config::Environment;

    let directories = |platform: Platform, home: &str, vars: &[(&str, &str)]| {
        let vars: BTreeMap<String, String> = vars
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        resolve_directories(platform, &Environment::new(PathBuf::from(home), vars))
    };
    let expected = |config: &str, data: &str, state: &str, cache: &str| wire::Directories {
        config: PathBuf::from(config),
        data: PathBuf::from(data),
        state: PathBuf::from(state),
        cache: PathBuf::from(cache),
    };

    assert_eq!(
        directories(Platform::MacOs, "/Users/u", &[]),
        expected(
            "/Users/u/Library/Application Support/henia",
            "/Users/u/Library/Application Support/henia",
            "/Users/u/Library/Application Support/henia",
            "/Users/u/Library/Caches/henia",
        ),
        "macOS without XDG_*"
    );
    assert_eq!(
        directories(Platform::Unix, "/home/u", &[]),
        expected(
            "/home/u/.config/henia",
            "/home/u/.local/share/henia",
            "/home/u/.local/state/henia",
            "/home/u/.cache/henia",
        ),
        "Unix without XDG_*"
    );
    assert_eq!(
        directories(
            Platform::MacOs,
            "/Users/u",
            &[
                ("XDG_CONFIG_HOME", "/x/config"),
                ("XDG_DATA_HOME", "relative/data"),
                ("XDG_STATE_HOME", "~/state"),
                ("XDG_CACHE_HOME", "$HOME/cache"),
            ]
        ),
        expected(
            "/x/config/henia",
            "/Users/u/Library/Application Support/henia",
            "/Users/u/state/henia",
            "/Users/u/cache/henia",
        ),
        "absolute XDG_* kept, relative ignored, home expanded"
    );
}

fn chain(error: &(dyn std::error::Error + 'static)) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text = format!("{text}: {cause}");
        source = cause.source();
    }
    text
}

fn phora_stub(dir: &Path, version: &str) {
    use std::os::unix::fs::PermissionsExt as _;
    fs::create_dir_all(dir).expect("the stub directory");
    let path = dir.join("phora");
    fs::write(&path, format!("#!/bin/sh\necho 'phora {version}'\n")).expect("the stub");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("an executable stub");
}

fn phora_release(scratch: &Path, binary: &str) -> Vec<u8> {
    let dir = scratch.join("release");
    fs::create_dir_all(dir.join("phora-x")).expect("the release directory");
    fs::write(dir.join("phora-x/README.md"), "readme").expect("the readme");
    fs::write(dir.join("phora-x/phora"), binary).expect("the binary");
    let tar = scratch.join("release.tar");
    let status = Command::new("tar")
        .env("COPYFILE_DISABLE", "1")
        .arg("-cf")
        .arg(&tar)
        .arg("-C")
        .arg(&dir)
        .arg("phora-x")
        .status()
        .expect("tar");
    assert!(status.success(), "tar");
    let output = Command::new("xz").arg("-c").arg(&tar).output().expect("xz");
    assert!(output.status.success(), "xz");
    output.stdout
}

fn serve_release(data: Vec<u8>) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use std::io::{BufRead as _, BufReader, Write as _};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a local port");
    let url = format!("http://{}", listener.local_addr().expect("an address"));
    let requests = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&requests);
    let wanted = format!("GET /v{}/phora-test-target.tar.xz ", phora::VERSION);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            counted.fetch_add(1, Ordering::SeqCst);
            let mut reader = BufReader::new(&stream);
            let mut request = String::new();
            let _ = reader.read_line(&mut request);
            loop {
                let mut header = String::new();
                if reader.read_line(&mut header).unwrap_or(0) <= 2 {
                    break;
                }
            }
            let (status, body): (&str, &[u8]) = if request.starts_with(&wanted) {
                ("200 OK", &data)
            } else {
                ("404 Not Found", b"")
            };
            let mut writer = &stream;
            let _ = write!(
                writer,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = writer.write_all(body);
        }
    });
    (url, requests)
}

fn phora_lookup(
    tools: &Path,
    search_path: Vec<PathBuf>,
    releases: &str,
    sha256: &str,
) -> phora::Lookup {
    phora::Lookup {
        override_path: None,
        search_path,
        tools: tools.to_owned(),
        releases: releases.to_owned(),
        archive: Some(phora::Archive {
            name: "phora-test-target.tar.xz".to_owned(),
            sha256: sha256.to_owned(),
        }),
    }
}

#[test]
fn phora_fetches_pinned_release() {
    use std::os::unix::fs::PermissionsExt as _;
    use std::sync::atomic::Ordering;

    let scratch = Scratch::new("phora-fetch");
    let bin = scratch.0.join("bin");
    phora_stub(&bin, "0.3.9");
    let data = phora_release(&scratch.0, "binary");
    let sha256 = crate::name::Sha256::of(&data);
    let (url, requests) = serve_release(data);
    let tools = scratch.0.join("tools");
    let lookup = phora_lookup(&tools, vec![bin], &url, sha256.as_str());

    let mut log = Vec::new();
    let path = phora::locate(&lookup, &mut log).unwrap_or_else(|error| panic!("{}", chain(&error)));

    assert_eq!(path, tools.join("phora").join(phora::VERSION).join("phora"));
    assert_eq!(fs::read_to_string(&path).expect("the binary"), "binary");
    let mode = fs::metadata(&path)
        .expect("the binary")
        .permissions()
        .mode();
    assert_ne!(mode & 0o100, 0, "mode {mode:o}");
    let log = String::from_utf8_lossy(&log);
    assert!(
        log.contains(&format!("Fetching phora {}", phora::VERSION)),
        "log = {log:?}"
    );
    let cached = phora::locate(&lookup, &mut io::sink())
        .unwrap_or_else(|error| panic!("cached lookup: {}", chain(&error)));
    assert_eq!(cached, path);
    assert_eq!(requests.load(Ordering::SeqCst), 1, "requests");
}

#[test]
fn phora_rejects_checksum_mismatch() {
    let scratch = Scratch::new("phora-checksum");
    let (url, _) = serve_release(phora_release(&scratch.0, "tampered"));
    let tools = scratch.0.join("tools");
    let lookup = phora_lookup(&tools, Vec::new(), &url, &"0".repeat(64));

    let error = phora::locate(&lookup, &mut io::sink()).expect_err("a tampered release");

    let message = chain(&error);
    assert!(message.contains("sha256"), "{message}");
    assert!(
        !tools
            .join("phora")
            .join(phora::VERSION)
            .join("phora")
            .exists(),
        "a tampered binary was installed"
    );
}

#[test]
fn phora_prefers_compliant_path() {
    use std::sync::atomic::Ordering;

    let scratch = Scratch::new("phora-compliant");
    let bin = scratch.0.join("bin");
    phora_stub(&bin, "0.5.0");
    let (url, requests) = serve_release(Vec::new());
    let lookup = phora_lookup(&scratch.0.join("tools"), vec![bin.clone()], &url, "");

    let path =
        phora::locate(&lookup, &mut io::sink()).unwrap_or_else(|error| panic!("{}", chain(&error)));
    assert_eq!(path, bin.join("phora"));
    assert_eq!(requests.load(Ordering::SeqCst), 0, "requests");

    let overridden = phora::Lookup {
        override_path: Some(PathBuf::from("/opt/phora")),
        ..lookup
    };
    let path = phora::locate(&overridden, &mut io::sink())
        .unwrap_or_else(|error| panic!("{}", chain(&error)));
    assert_eq!(path, PathBuf::from("/opt/phora"), "HENIA_PHORA ignored");
}

#[test]
fn phora_unsupported_platform() {
    let scratch = Scratch::new("phora-unsupported");
    let lookup = phora::Lookup {
        archive: None,
        ..phora_lookup(
            &scratch.0.join("tools"),
            Vec::new(),
            "http://127.0.0.1:9",
            "",
        )
    };

    let error = phora::locate(&lookup, &mut io::sink()).expect_err("no release fits");

    let message = chain(&error);
    assert!(
        message.contains(
            "henia needs phora to fetch dependencies, and no release fits this platform; install it from https://github.com/srnnkls/phora or set HENIA_PHORA"
        ),
        "{message}"
    );
}

#[test]
fn pinned_release() {
    assert_eq!(phora::VERSION, "0.5.0");
    for (os, arch, name, sha256) in [
        (
            "macos",
            "aarch64",
            "phora-aarch64-apple-darwin.tar.xz",
            "92913b650f6231d52688da1288b35e44df5703ce8478aaa70db0bc8ef94bb312",
        ),
        (
            "macos",
            "x86_64",
            "phora-x86_64-apple-darwin.tar.xz",
            "93c5589a9423d57d2433cb3ed53cac907787cfa150095fc481ba8d51f81b1953",
        ),
        (
            "linux",
            "aarch64",
            "phora-aarch64-unknown-linux-musl.tar.xz",
            "f7e93c54577790b7460f2160b91388441d75754d0abfbd9bdaaf8d4c490f2a15",
        ),
        (
            "linux",
            "x86_64",
            "phora-x86_64-unknown-linux-musl.tar.xz",
            "b2d4ca9926a2655be61d60f7f4b49b104ed5d5be8cb28d5afded5df402a29842",
        ),
    ] {
        assert_eq!(
            phora::pinned_archive(os, arch),
            Some(phora::Archive {
                name: name.to_owned(),
                sha256: sha256.to_owned(),
            }),
            "{os}/{arch}"
        );
    }
    assert_eq!(phora::pinned_archive("windows", "x86_64"), None);
}

#[test]
fn system_write_creates_parents_and_remove_leaves_link_targets() {
    use std::os::unix::fs::symlink;

    let scratch = Scratch::new("write-remove");
    let file = scratch.0.join("state/p/phora.toml");
    System.write(&file, b"x").expect("a written file");
    assert_eq!(fs::read(&file).expect("the file"), b"x");

    write_tree(
        &scratch.0,
        &[
            "checkout/skills/loqui/SKILL.md",
            "store/real/skills/a/SKILL.md",
        ],
    );
    let link = scratch.0.join("store/linked");
    symlink(scratch.0.join("checkout/skills"), &link).expect("a directory link");
    System.remove(&link).expect("a removed link");
    assert!(fs::symlink_metadata(&link).is_err(), "the link remains");
    assert!(
        scratch.0.join("checkout/skills/loqui/SKILL.md").exists(),
        "removing the link removed its target"
    );

    System
        .remove(&scratch.0.join("store/real"))
        .expect("a removed directory");
    assert!(
        !scratch.0.join("store/real").exists(),
        "the directory remains"
    );
    System.remove(&file).expect("a removed file");
    assert!(!file.exists(), "the file remains");
    System
        .remove(&scratch.0.join("missing"))
        .expect("removing a missing path succeeds");
}

type DetectCase<'a> = (
    &'a str,
    Option<&'a str>,
    crate::runtime::CallerEnv,
    Vec<Vec<String>>,
    Option<&'a str>,
);

fn argv(lines: &[&str]) -> Vec<Vec<String>> {
    lines
        .iter()
        .map(|line| line.split_whitespace().map(str::to_owned).collect())
        .collect()
}

#[test]
fn harness() {
    use crate::runtime::{Caller, CallerEnv, detect};

    let nested = argv(&[
        "/bin/zsh -lc henia show x",
        "/opt/codex/bin/codex exec",
        "-zsh",
        "/usr/local/bin/claude -p",
    ]);
    let set = |value: &str| Some(value.to_owned());
    let cases: [DetectCase<'_>; 8] = [
        (
            "flag wins",
            Some("pi"),
            CallerEnv {
                henia_harness: set("codex"),
                ..CallerEnv::default()
            },
            nested.clone(),
            Some("pi"),
        ),
        (
            "explicit neutral",
            None,
            CallerEnv {
                henia_harness: set("none"),
                ..CallerEnv::default()
            },
            nested.clone(),
            None,
        ),
        (
            "nearest ancestor over leaked markers",
            None,
            CallerEnv {
                ai_agent: set("claude-code_2-1-285_agent"),
                claude_code: set("1"),
                codex_thread_id: set("t"),
                ..CallerEnv::default()
            },
            nested,
            Some("codex"),
        ),
        (
            "node-hosted agent",
            None,
            CallerEnv::default(),
            argv(&["bash -c henia", "node /usr/lib/node_modules/pi/dist/pi.js"]),
            Some("pi"),
        ),
        (
            "AI_AGENT without agent ancestors",
            None,
            CallerEnv {
                ai_agent: set("claude-code_2-1-285_agent"),
                ..CallerEnv::default()
            },
            argv(&["-zsh"]),
            Some("claude"),
        ),
        (
            "unknown AI_AGENT names itself",
            None,
            CallerEnv {
                ai_agent: set("copilot_1_agent"),
                ..CallerEnv::default()
            },
            Vec::new(),
            Some("copilot"),
        ),
        (
            "codex marker",
            None,
            CallerEnv {
                codex_thread_id: set("t"),
                claude_code: set("1"),
                ..CallerEnv::default()
            },
            Vec::new(),
            Some("codex"),
        ),
        (
            "nothing",
            None,
            CallerEnv::default(),
            argv(&["-zsh", "tmux"]),
            None,
        ),
    ];
    for (name, flag, env, ancestors, want) in cases {
        let flag: Option<crate::name::HarnessName> =
            flag.map(|flag| flag.parse().expect("a harness name"));
        let want = want.map_or(Caller::Neutral, |harness| {
            Caller::Harness(harness.parse().expect("a harness name"))
        });
        assert_eq!(detect(flag.as_ref(), &env, &ancestors).0, want, "{name}");
    }
}

fn markdown_listed(root: &Path, at: &Path) -> Vec<String> {
    let mut files: Vec<String> = walk(at)
        .iter()
        .filter(|file| file.extension().is_some_and(|extension| extension == "md"))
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
fn git_ignored_paths_are_skipped() {
    let scratch = Scratch::new("git-ignored-paths");
    let root = &scratch.0;
    git_init(root);
    fs::write(root.join(".gitignore"), "vendored/\nnotes.md\n").expect(".gitignore");
    write_tree(
        root,
        &["skills/one/SKILL.md", "vendored/guide/SKILL.md", "notes.md"],
    );

    for at in [root.clone(), root.join("skills")] {
        assert_eq!(
            markdown_listed(root, &at),
            ["skills/one/SKILL.md"],
            "walk {}",
            at.display()
        );
    }
    assert_eq!(
        markdown_listed(root, &root.join("vendored")),
        ["vendored/guide/SKILL.md"],
        "an explicit ignored directory is walked"
    );
    assert_eq!(
        markdown_listed(root, &root.join("notes.md")),
        ["notes.md"],
        "an explicit ignored file is walked"
    );
}

#[cfg(unix)]
#[test]
fn linked_leaves_are_linted() {
    use std::os::unix::fs::symlink;

    let scratch = Scratch::new("linked-leaves");
    let root = &scratch.0;
    write_tree(root, &["checkout/SKILL.md"]);
    fs::create_dir_all(root.join("source/skills/one")).expect("the skill directory");
    symlink(
        root.join("checkout/SKILL.md"),
        root.join("source/skills/one/SKILL.md"),
    )
    .expect("a file link");

    assert_eq!(
        markdown_listed(root, &root.join("source")),
        ["source/skills/one/SKILL.md"],
        "a linked leaf is walked through its logical path"
    );
}
