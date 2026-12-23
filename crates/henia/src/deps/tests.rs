use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::{fs, io};

use super::*;
use crate::host::wire::{Directories, PhoraOutput, Process};
use crate::host::{Host, HostError};
use crate::name::RelPath;

const STATE: &str = "/state/p";
const STORE: &str = "/store/p";
const MANIFEST: &str = "/p/henia.toml";

fn package(text: &str) -> PackageName {
    text.parse().expect("a package name")
}

fn dependency(name: &str, wire: wire::Dependency) -> Dependency {
    Dependency::try_from((package(name), wire))
        .unwrap_or_else(|problems| panic!("{name}: {problems:?}"))
}

fn rejection(name: &str, wire: wire::Dependency) -> Vec<DepsError> {
    Dependency::try_from((package(name), wire)).expect_err("a rejected dependency")
}

fn layout(state: &str, store: &str) -> StoreLayout {
    StoreLayout {
        manifest: PathBuf::from("/p/henia.toml"),
        lock: PathBuf::from("/p/henia.lock"),
        state: PathBuf::from(state),
        store: PathBuf::from(store),
        home: PathBuf::from("/home/me"),
    }
}

fn generated(dependencies: &[Dependency], layout: &StoreLayout) -> String {
    plan(
        dependencies,
        Operation::Sync,
        layout,
        &CarriedResources::default(),
    )
    .manifest()
    .to_owned()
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

fn lock_text(entries: &[(String, String)]) -> String {
    let mut text = "version = 1\n".to_owned();
    for (name, commit) in entries {
        writeln!(
            text,
            "\n[[sources]]\nname = \"{name}\"\ncommit = \"{commit}\""
        )
        .expect("a String takes every write");
    }
    text
}

fn commits(text: &str) -> BTreeMap<String, String> {
    let lock: wire::Lock = toml::from_str(text).expect("a lock");
    lock.sources
        .iter()
        .filter_map(|source| {
            let name = source.get("name")?.as_str()?;
            let commit = source.get("commit")?.as_str()?;
            Some((name.to_owned(), commit.to_owned()))
        })
        .collect()
}

/// The `[sources]` keys of a generated phora.toml.
fn source_names(manifest: &str) -> Vec<String> {
    let table: toml::Table = toml::from_str(manifest).expect("a phora.toml");
    table
        .get("sources")
        .and_then(toml::Value::as_table)
        .map_or_default(|sources| sources.keys().cloned().collect())
}

fn deployed() -> PhoraOutput {
    PhoraOutput {
        events: vec![r#"{"type":"summary","deployed":1,"removed":0,"failures":0}"#.to_owned()],
        stderr: String::new(),
    }
}

/// What a phora run found when it started.
struct Run {
    args: Vec<String>,
    manifest: String,
    local: Option<String>,
    links: Vec<PathBuf>,
}

type Script = Box<dyn Fn(&Fake, &[String]) -> PhoraOutput>;

/// An in-memory filesystem with directory links and a scripted phora.
struct Fake {
    files: RefCell<BTreeMap<PathBuf, Vec<u8>>>,
    links: RefCell<BTreeMap<PathBuf, PathBuf>>,
    runs: RefCell<Vec<Run>>,
    script: Script,
}

impl Fake {
    fn new(
        files: &[(&str, &str)],
        script: impl Fn(&Fake, &[String]) -> PhoraOutput + 'static,
    ) -> Self {
        Self {
            files: RefCell::new(
                files
                    .iter()
                    .map(|(path, text)| (PathBuf::from(path), text.as_bytes().to_vec()))
                    .collect(),
            ),
            links: RefCell::new(BTreeMap::new()),
            runs: RefCell::new(Vec::new()),
            script: Box::new(script),
        }
    }

    fn resolve(&self, path: &Path) -> PathBuf {
        for (link, target) in self.links.borrow().iter() {
            if let Ok(rest) = path.strip_prefix(link) {
                return joined(target, rest);
            }
        }
        path.to_owned()
    }

    fn put(&self, path: impl AsRef<Path>, text: &str) {
        let real = self.resolve(path.as_ref());
        self.files
            .borrow_mut()
            .insert(real, text.as_bytes().to_vec());
    }

    fn text(&self, path: impl AsRef<Path>) -> Option<String> {
        self.files
            .borrow()
            .get(&self.resolve(path.as_ref()))
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
    }

    fn link(&self, at: &str, target: &str) {
        self.links
            .borrow_mut()
            .insert(PathBuf::from(at), PathBuf::from(target));
    }

    fn copy_tree(&self, from: &str, to: &str) {
        let files: Vec<(PathBuf, Vec<u8>)> = self
            .files
            .borrow()
            .iter()
            .filter_map(|(path, bytes)| {
                let rest = path.strip_prefix(from).ok()?;
                Some((Path::new(to).join(rest), bytes.clone()))
            })
            .collect();
        for (path, bytes) in files {
            self.put(path, &String::from_utf8_lossy(&bytes));
        }
    }

    /// The files stored at or below `dir`, links not followed.
    fn below(&self, dir: &str) -> BTreeMap<PathBuf, Vec<u8>> {
        self.files
            .borrow()
            .iter()
            .filter(|(path, _)| path.starts_with(dir))
            .map(|(path, bytes)| (path.clone(), bytes.clone()))
            .collect()
    }
}

fn joined(base: &Path, rest: &Path) -> PathBuf {
    if rest.as_os_str().is_empty() {
        base.to_owned()
    } else {
        base.join(rest)
    }
}

fn missing(path: &Path) -> HostError {
    HostError::Io {
        path: path.to_owned(),
        source: io::ErrorKind::NotFound.into(),
    }
}

impl Host for Fake {
    fn walk(&self, root: &Path) -> Result<Vec<PathBuf>, HostError> {
        self.tree(root)
    }

    fn tree(&self, root: &Path) -> Result<Vec<PathBuf>, HostError> {
        let files = self.files.borrow();
        let real = self.resolve(root);
        let mut found: Vec<PathBuf> = files
            .keys()
            .filter_map(|file| Some(joined(root, file.strip_prefix(&real).ok()?)))
            .collect();
        for (link, target) in self.links.borrow().iter() {
            if link.starts_with(root) && link != root {
                if !files.keys().any(|file| file.starts_with(target)) {
                    return Err(missing(link));
                }
                found.extend(
                    files
                        .keys()
                        .filter_map(|file| Some(joined(link, file.strip_prefix(target).ok()?))),
                );
            }
        }
        if found.is_empty() {
            return Err(missing(root));
        }
        found.sort();
        Ok(found)
    }

    fn subdirectories(&self, root: &Path) -> Result<Vec<OsString>, HostError> {
        let real = self.resolve(root);
        let mut names: Vec<OsString> = self
            .files
            .borrow()
            .keys()
            .filter_map(|file| {
                let mut below = file.strip_prefix(&real).ok()?.iter();
                let name = below.next()?.to_owned();
                below.next().map(|_| name)
            })
            .collect();
        names.dedup();
        if names.is_empty() {
            return Err(missing(root));
        }
        Ok(names)
    }

    fn find_config(&self, project: &Path) -> Result<PathBuf, HostError> {
        panic!(
            "sync reads the manifest the layout names, not {}",
            project.display()
        )
    }

    fn read(&self, path: &Path) -> Result<Vec<u8>, HostError> {
        self.files
            .borrow()
            .get(&self.resolve(path))
            .cloned()
            .ok_or_else(|| missing(path))
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> Result<(), HostError> {
        let real = self.resolve(path);
        self.files.borrow_mut().insert(real, bytes.to_vec());
        Ok(())
    }

    fn remove(&self, path: &Path) -> Result<(), HostError> {
        if self.links.borrow_mut().remove(path).is_some() {
            return Ok(());
        }
        let real = self.resolve(path);
        self.files
            .borrow_mut()
            .retain(|file, _| !file.starts_with(&real));
        self.links
            .borrow_mut()
            .retain(|link, _| !link.starts_with(path));
        Ok(())
    }

    fn is_link(&self, path: &Path) -> Result<bool, HostError> {
        Ok(self.links.borrow().contains_key(path))
    }

    fn directories(&self) -> Result<Directories, HostError> {
        panic!("sync takes its directories from the layout")
    }

    fn schema(&self, url: &str) -> Result<String, HostError> {
        panic!("sync fetches no schema, asked for {url}")
    }

    fn processes(&self) -> Result<Vec<Process>, HostError> {
        panic!("sync lists no processes")
    }

    /// Resolves the symlinks of the real filesystem, which the in-memory
    /// paths do not reach.
    fn canonicalize(&self, path: &Path) -> Result<PathBuf, HostError> {
        fs::canonicalize(path).map_err(|source| HostError::Io {
            path: path.to_owned(),
            source,
        })
    }

    fn phora(&self, dir: &Path, args: &[String]) -> Result<PhoraOutput, HostError> {
        self.runs.borrow_mut().push(Run {
            args: args.to_vec(),
            manifest: self.text(dir.join("phora.toml")).unwrap_or_default(),
            local: self.text(dir.join("phora.local.toml")),
            links: self.links.borrow().keys().cloned().collect(),
        });
        Ok((self.script)(self, args))
    }
}

#[test]
fn forge_shorthands() {
    for (shorthand, forge, repo, root) in [
        ("srnnkls/loqui", Forge::GitHub, "srnnkls/loqui", None),
        (
            "github:srnnkls/tropos",
            Forge::GitHub,
            "srnnkls/tropos",
            None,
        ),
        (
            "gitlab:group/repo/sub/pkg",
            Forge::GitLab,
            "group/repo",
            Some("sub/pkg"),
        ),
        (
            "codeberg.org/me/dotfiles",
            Forge::Codeberg,
            "me/dotfiles",
            None,
        ),
        (
            "github.com/srnnkls/loqui/skill",
            Forge::GitHub,
            "srnnkls/loqui",
            Some("skill"),
        ),
    ] {
        let (got_forge, got_repo, got_root) = Forge::shorthand(shorthand)
            .unwrap_or_else(|error| panic!("Forge::shorthand({shorthand:?}): {error}"));
        assert_eq!(
            (
                got_forge,
                got_repo.as_str(),
                got_root.as_ref().map(RelPath::as_str)
            ),
            (forge, repo, root),
            "{shorthand}"
        );
    }
    for bad in [
        "https://github.com/me/x.git",
        "git@github.com:me/x.git",
        "loqui",
        ":me/x",
        "github.com/me",
    ] {
        assert!(
            Forge::shorthand(bad).is_err(),
            "Forge::shorthand({bad:?}) accepted"
        );
    }
}

#[test]
fn forge_dependencies() {
    let loqui = dependency(
        "loqui",
        wire::Dependency {
            host: Some("github".to_owned()),
            repo: Some("srnnkls/loqui".to_owned()),
            branch: Some("main".to_owned()),
            skills: Some(vec!["loqui".to_owned()]),
            ..wire::Dependency::default()
        },
    );
    let mine = dependency(
        "mine",
        wire::Dependency {
            host: Some("gitlab".to_owned()),
            repo: Some("group/mine".to_owned()),
            tag: Some("v1".to_owned()),
            ..wire::Dependency::default()
        },
    );

    let text = add("", &loqui, Path::new(MANIFEST)).expect("loqui is new");
    assert_eq!(
        text,
        "[dependencies.loqui]\nhost = \"github\"\nrepo = \"srnnkls/loqui\"\nbranch = \"main\"\nskills = [\"loqui\"]\n"
    );
    assert_eq!(
        add("[build]\noutput = \"dist\"", &mine, Path::new(MANIFEST)).expect("mine is new"),
        "[build]\noutput = \"dist\"\n\n[dependencies.mine]\nhost = \"gitlab\"\nrepo = \"group/mine\"\ntag = \"v1\"\n"
    );
    let text = add(&text, &mine, Path::new(MANIFEST)).expect("mine is new");
    assert_eq!(
        text,
        "[dependencies.loqui]\nhost = \"github\"\nrepo = \"srnnkls/loqui\"\nbranch = \"main\"\nskills = [\"loqui\"]\n\n[dependencies.mine]\nhost = \"gitlab\"\nrepo = \"group/mine\"\ntag = \"v1\"\n"
    );

    let declared = read(&text, Path::new("/p"), Path::new("/home/me"))
        .unwrap_or_else(|problems| panic!("{problems:?}"));
    let manifest = generated(&declared, &layout("/w", "/w/store"));
    assert!(
        manifest
            .starts_with("# Generated by henia from its [dependencies]; edits are overwritten.\n"),
        "phora.toml:\n{manifest}"
    );
    assert!(
        [
            "[sources.loqui]\nhost = \"github\"\nrepo = \"srnnkls/loqui\"\nbranch = \"main\"\ninclude = [\"henia.toml\", \".henia/\", \"skills/loqui/\"]\n",
            "[sources.loqui]\nrepo = \"srnnkls/loqui\"\nbranch = \"main\"\ninclude = [\"henia.toml\", \".henia/\", \"skills/loqui/\"]\n",
        ]
        .iter()
        .any(|block| manifest.contains(block)),
        "phora.toml lacks the loqui source in\n{manifest}"
    );
    for block in [
        "[targets.loqui]\npath = \"store/loqui\"\nsources = [\"loqui\"]\n",
        "[sources.mine]\nhost = \"gitlab\"\nrepo = \"group/mine\"\ntag = \"v1\"\n",
    ] {
        assert!(
            manifest.contains(block),
            "phora.toml lacks\n{block}in\n{manifest}"
        );
    }

    for wire in [
        wire::Dependency {
            repo: Some("srnnkls/loqui".to_owned()),
            git: Some("https://github.com/srnnkls/loqui.git".to_owned()),
            ..wire::Dependency::default()
        },
        wire::Dependency {
            repo: Some("srnnkls/loqui".to_owned()),
            path: Some("/tmp/loqui".to_owned()),
            ..wire::Dependency::default()
        },
        wire::Dependency {
            host: Some("gitlab".to_owned()),
            git: Some("https://gitlab.com/x/y.git".to_owned()),
            ..wire::Dependency::default()
        },
        wire::Dependency {
            repo: Some("https://github.com/srnnkls/loqui".to_owned()),
            ..wire::Dependency::default()
        },
        wire::Dependency {
            repo: Some("loqui".to_owned()),
            ..wire::Dependency::default()
        },
    ] {
        let shown = format!("{wire:?}");
        assert!(
            Dependency::try_from((package("loqui"), wire)).is_err(),
            "{shown} validates"
        );
    }
}

#[test]
fn local_overrides_and_link() {
    assert_eq!(
        local(Path::new("/p/henia.toml")),
        PathBuf::from("/p/henia.local.toml")
    );
    assert_eq!(
        local(Path::new("/p/henia.lock")),
        PathBuf::from("/p/henia.local.lock")
    );

    let declared = read(
        "[dependencies.loqui]\npath = \"~/projects/loqui\"\nlink = true\n\n[dependencies.vendored]\npath = \"vendor/tools\"\n",
        Path::new("/p"),
        Path::new("/home/me"),
    )
    .unwrap_or_else(|problems| panic!("{problems:?}"));
    let source = |name: &str| {
        declared
            .iter()
            .find(|dependency| dependency.name().as_str() == name)
            .map(|dependency| dependency.source().clone())
    };
    assert_eq!(
        source("loqui"),
        Some(Source::Path {
            dir: PathBuf::from("/home/me/projects/loqui"),
            delivery: Delivery::Link,
        })
    );
    assert_eq!(
        source("vendored"),
        Some(Source::Path {
            dir: PathBuf::from("/p/vendor/tools"),
            delivery: Delivery::Copy,
        })
    );

    let problems = read(
        "[dependencies.x]\ngit = \"https://example.test/x.git\"\nlink = true\n",
        Path::new("/p"),
        Path::new("/home/me"),
    )
    .expect_err("link without path");
    assert_eq!(problems, vec![DepsError::LinkNeedsPath(package("x"))]);
    assert_eq!(
        problems[0].to_string(),
        "dependency x: link deploys a path dependency live; it needs path"
    );

    let manifest = generated(&declared, &layout("/w", "/w/store"));
    assert!(
        manifest
            .contains("[sources.loqui]\npath = \"/home/me/projects/loqui\"\ndeploy = \"link\"\n"),
        "phora.toml:\n{manifest}"
    );
}

#[test]
fn merge_lock_keeps_overridden_entries() {
    let lock = |text: &str| -> wire::Lock { toml::from_str(text).expect("a lock") };
    let tracked = lock(
        "version = 1\n\n[[sources]]\nname = \"a\"\ncommit = \"1\"\n\n[[sources]]\nname = \"loqui\"\ncommit = \"2\"\n",
    );
    let overrides = [package("loqui")];

    let unchanged = merge_lock(
        &lock("version = 1\n\n[[sources]]\nname = \"a\"\ncommit = \"1\"\n"),
        &tracked,
        &overrides,
    );
    assert_eq!(unchanged, tracked, "an unchanged lock changes");

    let merged = merge_lock(
        &lock("version = 1\n\n[[sources]]\nname = \"a\"\ncommit = \"3\"\n"),
        &tracked,
        &overrides,
    );
    assert_eq!(
        merged,
        lock(
            "version = 1\n\n[[sources]]\nname = \"a\"\ncommit = \"3\"\n\n[[sources]]\nname = \"loqui\"\ncommit = \"2\"\n"
        )
    );
}

#[test]
fn transitive_passes_through() {
    let tropos = dependency(
        "tropos",
        wire::Dependency {
            git: Some("https://example.test/tropos.git".to_owned()),
            transitive: Some(true),
            ..wire::Dependency::default()
        },
    );
    let text = add("", &tropos, Path::new(MANIFEST)).expect("tropos is new");
    assert_eq!(
        text,
        "[dependencies.tropos]\ngit = \"https://example.test/tropos.git\"\ntransitive = true\n"
    );

    let declared = read(&text, Path::new("/p"), Path::new("/home/me"))
        .unwrap_or_else(|problems| panic!("{problems:?}"));
    assert_eq!(
        declared
            .iter()
            .map(Dependency::contents)
            .collect::<Vec<_>>(),
        [&Contents::Transitive]
    );
    let manifest = generated(&declared, &layout("/w", "/w/store"));
    assert!(
        manifest.contains(
            "[sources.tropos]\ngit = \"https://example.test/tropos.git\"\ntransitive = true\n"
        ),
        "phora.toml:\n{manifest}"
    );

    for wire in [
        wire::Dependency {
            git: Some("https://example.test/tropos.git".to_owned()),
            transitive: Some(true),
            skills: Some(vec!["git".to_owned()]),
            ..wire::Dependency::default()
        },
        wire::Dependency {
            git: Some("https://example.test/tropos.git".to_owned()),
            transitive: Some(true),
            root: Some("pkg".to_owned()),
            ..wire::Dependency::default()
        },
    ] {
        assert_eq!(
            rejection("tropos", wire),
            vec![DepsError::TransitiveSubtree(package("tropos"))]
        );
    }
}

#[test]
fn remove_cuts_the_dependency_block() {
    let text = "[build]\noutput = \"dist\"\n\n[dependencies.a]\nrepo = \"o/a\"\n\n[dependencies.b] # pinned\nrepo = \"o/b\"\ntag = \"v1\"\n\n[dependencies.c]\nrepo = \"o/c\"\n";
    assert_eq!(
        remove(text, &package("b"), Path::new(MANIFEST)).expect("b is declared"),
        "[build]\noutput = \"dist\"\n\n[dependencies.a]\nrepo = \"o/a\"\n\n[dependencies.c]\nrepo = \"o/c\"\n"
    );
    assert_eq!(
        remove(text, &package("c"), Path::new(MANIFEST)).expect("c is declared"),
        "[build]\noutput = \"dist\"\n\n[dependencies.a]\nrepo = \"o/a\"\n\n[dependencies.b] # pinned\nrepo = \"o/b\"\ntag = \"v1\"\n"
    );
    assert_eq!(
        remove(
            "[dependencies.a]\nrepo = \"o/a\"\n",
            &package("a"),
            Path::new(MANIFEST)
        )
        .expect("a is declared"),
        ""
    );

    let undeclared =
        remove(text, &package("d"), Path::new(MANIFEST)).expect_err("d is not declared");
    assert!(
        undeclared.to_string().starts_with("no dependency d"),
        "{undeclared}"
    );
    let inline = remove(
        "[dependencies]\nd = { repo = \"o/d\" }\n",
        &package("d"),
        Path::new(MANIFEST),
    )
    .expect_err("d is declared inline");
    assert!(
        inline
            .to_string()
            .starts_with("dependency d is declared inline"),
        "{inline}"
    );
    assert_eq!(undeclared.to_string(), "no dependency d in /p/henia.toml");
    assert_eq!(
        inline.to_string(),
        "dependency d is declared inline in /p/henia.toml; remove it there"
    );
}

#[test]
fn add_rejects_a_declared_dependency() {
    let a = dependency(
        "a",
        wire::Dependency {
            repo: Some("o/a".to_owned()),
            ..wire::Dependency::default()
        },
    );
    for text in [
        "[dependencies.a]\nrepo = \"o/other\"\n",
        "[dependencies]\na = { repo = \"o/a\" }\n",
    ] {
        let error = add(text, &a, Path::new(MANIFEST)).expect_err("a is declared");
        assert_eq!(
            error.to_string(),
            "dependency a is already declared in /p/henia.toml",
            "{text}"
        );
    }
}

#[test]
fn closure_follows_stored_manifests() {
    let git = |name: &str, branch: &str| {
        dependency(
            name,
            wire::Dependency {
                git: Some(format!("file:///remote/{name}")),
                branch: Some(branch.to_owned()),
                ..wire::Dependency::default()
            },
        )
    };
    let stored = |path: &str, dependencies: Vec<Dependency>| {
        StoredManifest(vec![(PathBuf::from(path), dependencies)])
    };
    let manifest = Path::new(MANIFEST);
    let top = [git("middle", "main")];
    let names = |declared: &BTreeMap<PackageName, Dependency>| {
        declared.keys().map(ToString::to_string).collect::<Vec<_>>()
    };

    let leaf = BTreeMap::from([
        (
            package("middle"),
            stored("/store/p/middle/henia.toml", vec![git("leaf", "main")]),
        ),
        (
            package("leaf"),
            stored("/store/p/leaf/henia.toml", vec![git("tip", "main")]),
        ),
    ]);
    let declared = closure(manifest, &top, &[], &leaf).expect("a closure");
    assert_eq!(names(&declared), ["leaf", "middle", "tip"]);

    let conflicting = BTreeMap::from([(
        package("middle"),
        stored("/store/p/middle/henia.toml", vec![git("leaf", "dev")]),
    )]);
    let top = [git("middle", "main"), git("leaf", "main")];
    let declared = closure(manifest, &top, &[], &conflicting)
        .unwrap_or_else(|error| panic!("the consumer's own leaf wins: {error}"));
    assert_eq!(names(&declared), ["leaf", "middle"]);
    assert_eq!(
        declared[&package("leaf")],
        git("leaf", "main"),
        "the consumer's own declaration of leaf wins over middle's"
    );

    let overridden = [dependency(
        "leaf",
        wire::Dependency {
            path: Some("/live/leaf".to_owned()),
            ..wire::Dependency::default()
        },
    )];
    let declared =
        closure(manifest, &top, &overridden, &conflicting).expect("an overridden conflict");
    assert_eq!(names(&declared), ["leaf", "middle"]);
    assert_eq!(declared[&package("leaf")], git("leaf", "main"));
}

#[test]
fn sync_keeps_transitive_pins_at_their_locked_commit() {
    let leaf_head = Rc::new(RefCell::new("l1".to_owned()));
    let head = Rc::clone(&leaf_head);
    let fake = Fake::new(
        &[(
            "/p/henia.toml",
            "[dependencies.middle]\ngit = \"file:///remote/middle\"\nbranch = \"main\"\n",
        )],
        move |fake, args| {
            let manifest = fake.text("/state/p/phora.toml").expect("a phora.toml");
            let locked = fake
                .text("/state/p/phora.lock")
                .map_or_default(|text| commits(&text));
            let mut lock = Vec::new();
            for name in source_names(&manifest) {
                let head = if name == "leaf" {
                    head.borrow().clone()
                } else {
                    "m1".to_owned()
                };
                let commit = locked
                    .get(&name)
                    .filter(|_| args[0] == "sync")
                    .cloned()
                    .unwrap_or(head);
                if name == "middle" {
                    fake.put(
                        "/store/p/middle/henia.toml",
                        "[package]\nrequires = [\"leaf\"]\n\n[dependencies.leaf]\ngit = \"file:///remote/leaf\"\nbranch = \"main\"\n\n[dependencies.own]\ngit = \"file:///remote/own\"\nbranch = \"main\"\n",
                    );
                }
                fake.put(
                    format!("/store/p/{name}/skills/{name}/SKILL.md"),
                    &format!("---\nname: {name}\n---\n"),
                );
                lock.push((name, commit));
            }
            fake.put("/state/p/phora.lock", &lock_text(&lock));
            deployed()
        },
    );
    let layout = layout(STATE, STORE);
    let locked_leaf = |fake: &Fake| {
        commits(&fake.text("/p/henia.lock").expect("a henia.lock"))
            .get("leaf")
            .cloned()
    };

    sync(&fake, &layout, Operation::Sync).expect("the first sync");
    assert_eq!(locked_leaf(&fake).as_deref(), Some("l1"), "the first sync");
    assert!(
        fake.runs
            .borrow()
            .iter()
            .all(|run| !run.manifest.contains("[sources.own]")),
        "a dependency middle does not require reached the sync:\n{}",
        fake.runs.borrow()[fake.runs.borrow().len() - 1].manifest
    );

    *leaf_head.borrow_mut() = "l2".to_owned();
    fake.runs.borrow_mut().clear();
    sync(&fake, &layout, Operation::Sync).expect("the second sync");

    let runs = fake.runs.borrow();
    assert!(
        runs[0]
            .manifest
            .contains("[sources.leaf]\ngit = \"file:///remote/leaf\"\nbranch = \"main\"\n"),
        "the first pass does not name the stored leaf:\n{}",
        runs[0].manifest
    );
    assert_eq!(
        locked_leaf(&fake).as_deref(),
        Some("l1"),
        "a sync moved the transitive leaf from its locked commit"
    );
}

#[test]
fn update_past_a_stale_store_that_declares_a_dependency_differently() {
    let leaf_branch = Rc::new(RefCell::new("main"));
    let branch = Rc::clone(&leaf_branch);
    let fake = Fake::new(
        &[(
            "/p/henia.toml",
            "[dependencies.middle]\ngit = \"file:///remote/middle\"\nbranch = \"main\"\n",
        )],
        move |fake, _| {
            let manifest = fake.text("/state/p/phora.toml").expect("a phora.toml");
            let mut lock = Vec::new();
            for name in source_names(&manifest) {
                if name == "middle" {
                    fake.put(
                        "/store/p/middle/henia.toml",
                        &format!(
                            "[package]\nrequires = [\"leaf\"]\n\n[dependencies.leaf]\ngit = \"file:///remote/leaf\"\nbranch = \"{}\"\n",
                            branch.borrow()
                        ),
                    );
                }
                fake.put(
                    format!("/store/p/{name}/skills/{name}/SKILL.md"),
                    &format!("---\nname: {name}\n---\n"),
                );
                lock.push((name, "c1".to_owned()));
            }
            fake.put("/state/p/phora.lock", &lock_text(&lock));
            deployed()
        },
    );
    let layout = layout(STATE, STORE);
    sync(&fake, &layout, Operation::Sync).expect("the first sync");

    *leaf_branch.borrow_mut() = "dev";
    fake.put(
        "/p/henia.toml",
        "[dependencies.middle]\ngit = \"file:///remote/middle\"\nbranch = \"main\"\n\n[dependencies.leaf]\ngit = \"file:///remote/leaf\"\nbranch = \"dev\"\n",
    );
    fake.runs.borrow_mut().clear();

    if let Err(error) = sync(&fake, &layout, Operation::Update) {
        panic!(
            "update must get past the stale store's declaration of leaf: {}",
            chain(&error)
        );
    }
    let runs = fake.runs.borrow();
    assert!(!runs.is_empty(), "the update ran no phora");
    for run in runs.iter() {
        assert_eq!(run.args.first().map(String::as_str), Some("update"));
    }
    let last = &runs[runs.len() - 1].manifest;
    assert!(
        last.contains("[sources.leaf]\ngit = \"file:///remote/leaf\"\nbranch = \"dev\"\n"),
        "phora.toml:\n{last}"
    );
}

#[test]
fn sync_places_package_resources_inside_their_skill() {
    const PACKAGE: [(&str, &str); 7] = [
        ("/pkg/henia.toml", ""),
        ("/pkg/.henia/lint/rule.md", "rule\n"),
        (
            "/pkg/skills/loqui/SKILL.md",
            "---\nname: loqui\nhenia:\n  resources:\n    package:\n      languages/: languages/\n      principles.md: shared/principles.md\n---\n",
        ),
        ("/pkg/skills/other/SKILL.md", "---\nname: other\n---\n"),
        ("/pkg/languages/python/README.md", "# Python\n"),
        ("/pkg/shared/principles.md", "# Principles\n"),
        ("/pkg/unrelated/notes.md", "notes\n"),
    ];
    const TAKE: &str = r#"["**", { "languages/" = "skills/loqui/languages" }, { "shared/principles.md" = "skills/loqui/principles.md" }]"#;
    let git = "git = \"file:///pkg\"\nbranch = \"main\"\n";
    let whole_take = format!("[targets.loqui.sources]\nloqui = {{ take = {TAKE} }}\n");
    let linked_take =
        format!("[targets.loqui.sources]\nloqui = {{ take = {TAKE}, collapse = false }}\n");
    let taken_include = "include = [\"henia.toml\", \".henia/\", \"skills/loqui/\", \"languages/\", \"shared/principles.md\"]\n".to_owned();
    let linked_source = "[sources.loqui]\npath = \"/pkg\"\ndeploy = \"link\"\n".to_owned();

    for (case, declared, want, absent) in [
        (
            "whole package",
            git.to_owned(),
            vec![whole_take.clone()],
            vec!["include = "],
        ),
        (
            "taken skills",
            format!("{git}skills = [\"loqui\"]\n"),
            vec![taken_include, whole_take.clone()],
            vec![],
        ),
        (
            "linked",
            "path = \"/pkg\"\nlink = true\n".to_owned(),
            vec![linked_source, linked_take.clone()],
            vec![],
        ),
    ] {
        let mut files = PACKAGE.to_vec();
        let manifest = format!("[dependencies.loqui]\n{declared}");
        files.push(("/p/henia.toml", &manifest));
        let fake = Fake::new(&files, |fake, _| {
            let manifest = fake.text("/state/p/phora.toml").expect("a phora.toml");
            if manifest.contains("git = \"file:///pkg\"") {
                fake.copy_tree("/pkg", "/store/p/loqui");
            }
            deployed()
        });
        let checkout = fake.below("/pkg");

        sync(&fake, &layout(STATE, STORE), Operation::Sync)
            .unwrap_or_else(|error| panic!("{case}: {}", chain(&error)));

        let written = fake.text("/state/p/phora.toml").expect("a phora.toml");
        for block in &want {
            assert!(
                written.contains(block.as_str()),
                "{case}: phora.toml lacks\n{block}in\n{written}"
            );
        }
        for text in absent {
            assert!(
                !written.contains(text),
                "{case}: phora.toml holds {text}:\n{written}"
            );
        }
        assert!(
            fake.below("/pkg") == checkout,
            "{case}: sync changed the package checkout"
        );
    }
}

#[test]
fn sync_linked_package_gaining_resources_leaves_its_checkout_alone() {
    let fake = Fake::new(
        &[
            ("/pkg/henia.toml", ""),
            ("/pkg/skills/loqui/SKILL.md", "---\nname: loqui\n---\n"),
            ("/pkg/languages/python/README.md", "# Python\n"),
            (
                "/p/henia.toml",
                "[dependencies.loqui]\npath = \"/pkg\"\nlink = true\n",
            ),
        ],
        |fake, _| {
            let manifest = fake.text("/state/p/phora.toml").expect("a phora.toml");
            if manifest.contains("collapse = false") {
                fake.put(
                    "/store/p/loqui/skills/loqui/languages/python/README.md",
                    "# Python\n",
                );
            } else {
                fake.link("/store/p/loqui/skills/loqui", "/pkg/skills/loqui");
            }
            deployed()
        },
    );
    let layout = layout(STATE, STORE);
    sync(&fake, &layout, Operation::Sync).expect("the first sync");

    fake.put(
        "/pkg/skills/loqui/SKILL.md",
        "---\nname: loqui\nhenia:\n  resources:\n    package:\n      languages/: languages/\n---\n",
    );
    let checkout = fake.below("/pkg");
    fake.runs.borrow_mut().clear();
    sync(&fake, &layout, Operation::Sync).expect("the second sync");

    let runs = fake.runs.borrow();
    assert!(
        runs[0].manifest.contains("collapse = false"),
        "phora.toml:\n{}",
        runs[0].manifest
    );
    assert!(
        !runs[0]
            .links
            .contains(&PathBuf::from("/store/p/loqui/skills/loqui")),
        "the linked run starts with the collapsed skill link in place"
    );
    assert!(
        fake.below("/pkg") == checkout,
        "sync changed the linked checkout"
    );
}

#[test]
fn sync_carries_the_resources_of_a_linked_package_past_a_dangling_link() {
    let fake = Fake::new(
        &[
            ("/pkg/henia.toml", ""),
            (
                "/pkg/skills/loqui/SKILL.md",
                "---\nname: loqui\nhenia:\n  resources:\n    package:\n      guides/: guides/\n---\n",
            ),
            ("/pkg/guides/python/README.md", "# Python\n"),
            (
                "/p/henia.toml",
                "[dependencies.loqui]\npath = \"/pkg\"\nlink = true\n",
            ),
        ],
        |_, _| deployed(),
    );
    fake.link("/pkg/skills/loqui/languages", "/pkg/languages");

    sync(&fake, &layout(STATE, STORE), Operation::Sync).expect("the sync");

    let runs = fake.runs.borrow();
    assert!(
        runs[0]
            .manifest
            .contains("{ \"guides/\" = \"skills/loqui/guides\" }"),
        "phora.toml:\n{}",
        runs[0].manifest
    );
}

#[test]
fn sync_keeps_a_linked_package_with_resources_in_the_store() {
    const STORED: &str = "/store/p/loqui/skills/loqui/SKILL.md";
    let fail = Rc::new(RefCell::new(false));
    let failing = Rc::clone(&fail);
    let fake = Fake::new(
        &[
            ("/pkg/henia.toml", ""),
            (
                "/pkg/skills/loqui/SKILL.md",
                "---\nname: loqui\nhenia:\n  resources:\n    package:\n      languages/: languages/\n---\n",
            ),
            ("/pkg/languages/python/README.md", "# Python\n"),
            (
                "/p/henia.toml",
                "[dependencies.loqui]\npath = \"/pkg\"\nlink = true\n",
            ),
        ],
        move |fake, _| {
            if *failing.borrow() {
                return PhoraOutput {
                    events: vec![
                        r#"{"type":"failure","message":"loqui: unreachable"}"#.to_owned(),
                        r#"{"type":"summary","deployed":0,"removed":0,"failures":1}"#.to_owned(),
                    ],
                    stderr: String::new(),
                };
            }
            if fake.text(STORED).is_some() {
                return PhoraOutput {
                    events: vec![
                        r#"{"type":"summary","deployed":0,"removed":0,"failures":0}"#.to_owned(),
                    ],
                    stderr: String::new(),
                };
            }
            fake.copy_tree("/pkg/skills", "/store/p/loqui/skills");
            fake.put(
                "/store/p/loqui/skills/loqui/languages/python/README.md",
                "# Python\n",
            );
            deployed()
        },
    );
    let layout = layout(STATE, STORE);
    sync(&fake, &layout, Operation::Sync).expect("the first sync");
    let store = fake.below("/store/p/loqui");

    let report = sync(&fake, &layout, Operation::Sync).expect("the no-op sync");
    assert_eq!(report.deployed, 0, "a no-op sync redeployed the package");
    assert!(
        fake.below("/store/p/loqui") == store,
        "a no-op sync changed the store"
    );

    *fail.borrow_mut() = true;
    sync(&fake, &layout, Operation::Sync).expect_err("a failed phora run");
    assert!(
        fake.below("/store/p/loqui") == store,
        "a failed phora run dropped the stored package"
    );
}

#[test]
fn sync_targets_the_store_from_the_real_state_directory() {
    let temp = fs::canonicalize(std::env::temp_dir()).expect("a temporary directory");
    let scratch = temp.join(format!("henia-deps-spelling-{}", std::process::id()));
    let _ = fs::remove_dir_all(&scratch);
    let real = scratch.join("private/var");
    fs::create_dir_all(real.join("state")).expect("the state directory");
    symlink(&real, scratch.join("var")).expect("the shorter spelling");
    let fake = Fake::new(
        &[(MANIFEST, "[dependencies.t]\ngit = \"file:///remote/t\"\n")],
        |_, _| deployed(),
    );
    let layout = StoreLayout {
        state: scratch.join("var/state"),
        store: real.join("store"),
        ..layout(STATE, STORE)
    };

    let synced = sync(&fake, &layout, Operation::Sync);
    let _ = fs::remove_dir_all(&scratch);

    synced.expect("the sync");
    let manifest = fake.runs.borrow()[0].manifest.clone();
    assert!(
        manifest.contains("[targets.t]\npath = \"../store/t\"\n"),
        "the target does not lead from the real state directory to the store:\n{manifest}"
    );
}

#[test]
fn sync_reports_why_a_manifest_does_not_parse() {
    let fake = Fake::new(
        &[(
            "/p/henia.toml",
            "[dependencies.Bad]\ngit = \"file:///remote/bad\"\n",
        )],
        |_, _| panic!("phora runs on a manifest that does not parse"),
    );
    let error = sync(&fake, &layout(STATE, STORE), Operation::Sync)
        .expect_err("an invalid dependency name");
    assert_eq!(
        error.to_string(),
        "/p/henia.toml: dependency \"Bad\": invalid package name \"Bad\""
    );
}

#[test]
fn sync_writes_local_overrides_to_phora_local_toml() {
    const TRACKED: &str = "version = 1\n\n[[sources]]\nname = \"a\"\ncommit = \"1\"\n\n[[sources]]\nname = \"loqui\"\ncommit = \"2\"\n";
    const LOCAL_LOCK: &str =
        "version = 1\n\n[[sources]]\nname = \"loqui\"\npath = \"/live/loqui\"\n";
    let fake = Fake::new(
        &[
            (
                "/p/henia.toml",
                "[dependencies.a]\ngit = \"file:///remote/a\"\n\n[dependencies.loqui]\ngit = \"file:///remote/loqui\"\n",
            ),
            (
                "/p/henia.local.toml",
                "[dependencies.loqui]\npath = \"/live/loqui\"\nlink = true\n",
            ),
            ("/p/henia.lock", TRACKED),
            (
                "/live/loqui/skills/loqui/SKILL.md",
                "---\nname: loqui\n---\n",
            ),
        ],
        |fake, _| {
            let manifest = fake.text("/state/p/phora.toml").expect("a phora.toml");
            let locked = fake
                .text("/state/p/phora.lock")
                .map_or_default(|text| commits(&text));
            let lock: Vec<(String, String)> = source_names(&manifest)
                .into_iter()
                .map(|name| {
                    let commit = locked.get(&name).cloned().unwrap_or_else(|| "9".to_owned());
                    (name, commit)
                })
                .collect();
            fake.put("/state/p/phora.lock", &lock_text(&lock));
            if fake.text("/state/p/phora.local.toml").is_some() {
                fake.put("/state/p/phora.local.lock", LOCAL_LOCK);
            }
            deployed()
        },
    );

    sync(&fake, &layout(STATE, STORE), Operation::Sync)
        .unwrap_or_else(|error| panic!("{}", chain(&error)));

    let runs = fake.runs.borrow();
    let shared = &runs[0].manifest;
    assert!(shared.contains("[sources.a]\n"), "phora.toml:\n{shared}");
    assert!(!shared.contains("[sources.loqui]"), "phora.toml:\n{shared}");
    let local = runs[0].local.as_deref().unwrap_or_default();
    assert!(
        local.contains("[sources.loqui]\npath = \"/live/loqui\"\ndeploy = \"link\"\n"),
        "phora.local.toml:\n{local}"
    );
    assert_eq!(
        fake.text("/p/henia.lock").as_deref(),
        Some(TRACKED),
        "the tracked lock is rewritten or loses the overridden entry"
    );
    assert_eq!(
        fake.text("/p/henia.local.lock").as_deref(),
        Some(LOCAL_LOCK)
    );
}

#[test]
fn sync_reports_phora_failures() {
    let fake = Fake::new(
        &[(
            "/p/henia.toml",
            "[dependencies.a]\ngit = \"file:///remote/a\"\n",
        )],
        |_, _| PhoraOutput {
            events: vec![
                r#"{"type":"failure","message":"a: repository not found"}"#.to_owned(),
                r#"{"type":"summary","deployed":0,"removed":0,"failures":1}"#.to_owned(),
            ],
            stderr: String::new(),
        },
    );
    let error = sync(&fake, &layout(STATE, STORE), Operation::Sync)
        .expect_err("a failed phora run fails the sync");
    let message = chain(&error);
    assert!(
        message.contains("phora sync failed: a: repository not found"),
        "{message}"
    );
}

#[test]
fn sync_fails_on_store_content_phora_did_not_deploy() {
    let fake = Fake::new(
        &[(
            "/p/henia.toml",
            "[dependencies.a]\ngit = \"file:///remote/a\"\n",
        )],
        |_, _| {
            PhoraOutput {
            events: vec![
                r#"{"kind":"conflict_foreign","message":"phora: skipping foreign content at ../../store/p/a/skills; use --force to overwrite","type":"warning"}"#.to_owned(),
                r#"{"artifact":"skills","message":null,"reason":"conflict","source":"a","target":"a","type":"artifact_skipped"}"#.to_owned(),
                r#"{"type":"summary","deployed":0,"removed":0,"failures":0,"conflicts":1}"#.to_owned(),
            ],
            stderr: String::new(),
        }
        },
    );
    let error = sync(&fake, &layout(STATE, STORE), Operation::Sync)
        .expect_err("store content phora skipped fails the sync");
    let message = chain(&error);
    assert!(message.contains("/store/p/a/skills"), "{message}");
}

fn storing_middle(
    files: &'static [(&'static str, &'static str)],
) -> impl Fn(&Fake, &[String]) -> PhoraOutput {
    move |fake, _| {
        let manifest = fake.text("/state/p/phora.toml").expect("a phora.toml");
        let mut lock = Vec::new();
        for name in source_names(&manifest) {
            if name == "middle" {
                for (path, text) in files {
                    fake.put(format!("/store/p/middle/{path}"), text);
                }
            }
            fake.put(
                format!("/store/p/{name}/skills/{name}/SKILL.md"),
                &format!("---\nname: {name}\n---\n"),
            );
            lock.push((name, "c1".to_owned()));
        }
        fake.put("/state/p/phora.lock", &lock_text(&lock));
        deployed()
    }
}

const MIDDLE: &str = "[dependencies.middle]\ngit = \"file:///remote/middle\"\nbranch = \"main\"\n";

#[test]
fn sync_parses_only_the_dependencies_a_package_requires() {
    const MIDDLE_FILES: &[(&str, &str)] = &[(
        "henia.toml",
        "[package]\nrequires = [\"leaf\"]\n\n[dependencies.leaf]\ngit = \"file:///remote/leaf\"\nbranch = \"main\"\n\n[dependencies.Bad]\ngit = \"file:///remote/bad\"\n",
    )];
    let fake = Fake::new(&[("/p/henia.toml", MIDDLE)], storing_middle(MIDDLE_FILES));

    if let Err(error) = sync(&fake, &layout(STATE, STORE), Operation::Sync) {
        panic!(
            "an entry middle does not require failed the sync: {}",
            chain(&error)
        );
    }
    let written = fake.text("/state/p/phora.toml").expect("a phora.toml");
    assert!(
        written.contains("[sources.leaf]\ngit = \"file:///remote/leaf\"\nbranch = \"main\"\n"),
        "the required leaf did not sync:\n{written}"
    );
}

#[test]
fn sync_reads_requires_from_the_manifest_package_loading_selects() {
    const MIDDLE_FILES: &[(&str, &str)] = &[
        ("henia.toml", "[package]\n"),
        (
            ".henia/henia.toml",
            "[package]\nrequires = [\"leaf\"]\n\n[dependencies.leaf]\ngit = \"file:///remote/leaf\"\nbranch = \"main\"\n",
        ),
    ];
    let fake = Fake::new(&[("/p/henia.toml", MIDDLE)], storing_middle(MIDDLE_FILES));

    sync(&fake, &layout(STATE, STORE), Operation::Sync)
        .unwrap_or_else(|error| panic!("{}", chain(&error)));
    let runs = fake.runs.borrow();
    assert!(
        runs.iter()
            .all(|run| !run.manifest.contains("[sources.leaf]")),
        "a requires of the .henia/henia.toml beside the root henia.toml reached the sync:\n{}",
        runs[runs.len() - 1].manifest
    );
}

#[test]
fn sync_of_taken_skills_keeps_the_package_offered_files() {
    let fake = Fake::new(
        &[
            (
                "/p/henia.toml",
                "[dependencies.tropos]\ngit = \"file:///pkg\"\nbranch = \"main\"\nskills = [\"lib\"]\n",
            ),
            (
                "/pkg/henia.toml",
                "[package]\nfiles = [\"instructions/AGENTS.md\", \"docs/\"]\n",
            ),
            ("/pkg/skills/lib/SKILL.md", "---\nname: lib\n---\n"),
            ("/pkg/instructions/AGENTS.md", "# Instructions\n"),
            ("/pkg/docs/guide.md", "# Guide\n"),
        ],
        |fake, _| {
            fake.copy_tree("/pkg", "/store/p/tropos");
            deployed()
        },
    );

    sync(&fake, &layout(STATE, STORE), Operation::Sync)
        .unwrap_or_else(|error| panic!("{}", chain(&error)));
    let written = fake.text("/state/p/phora.toml").expect("a phora.toml");
    let include = written
        .lines()
        .find(|line| line.starts_with("include = "))
        .unwrap_or_else(|| panic!("no include list:\n{written}"));
    for offered in ["\"instructions/AGENTS.md\"", "\"docs/\""] {
        assert!(
            include.contains(offered),
            "the include list of a skills-filtered package lacks its offered {offered}:\n{written}"
        );
    }
}
