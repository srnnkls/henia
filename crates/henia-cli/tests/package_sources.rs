//! The skills a store package serves when walking its files meets entries
//! that fail, against the built binary under isolated XDG directories.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const GUIDE: &str = "---\nname: guide\ndescription: Guide.\nhenia:\n  resources:\n    package:\n      docs/: docs/\n---\n\n# Guide\n";
const PLAIN: &str = "---\nname: plain\ndescription: Plain.\n---\n\n# Plain\n";

/// A scratch directory holding `home` (the XDG roots), `project` and the
/// directories a test lays out beside them.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("package_sources")
            .join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("home")).unwrap_or_else(|err| panic!("home: {err}"));
        fs::create_dir_all(dir.join("project")).unwrap_or_else(|err| panic!("project: {err}"));
        Self(fs::canonicalize(&dir).unwrap_or_else(|err| panic!("{}: {err}", dir.display())))
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.0.join(relative)
    }

    fn put(&self, relative: &str, text: &str) {
        let path = self.path(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap_or_else(|err| panic!("{}: {err}", parent.display()));
        }
        fs::write(&path, text).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    }

    /// The project's dependency store directory of the package `name`.
    fn dependency(&self, name: &str) -> PathBuf {
        self.path(&format!(
            "home/data/henia/packages/{}/{name}",
            henia::library::project_key(&self.path("project"))
        ))
    }

    /// `henia args` in the project, `bin` first on its `PATH`, with nothing of the caller's environment
    /// but `PATH` and no git checkout above the scratch.
    fn run(&self, args: &[&str]) -> Output {
        let home = self.path("home");
        let mut path = self.path("bin").into_os_string();
        path.push(":");
        path.push(std::env::var_os("PATH").unwrap_or_default());
        Command::new(env!("CARGO_BIN_EXE_henia"))
            .args(args)
            .current_dir(self.path("project"))
            .env_clear()
            .env("PATH", path)
            .env("HOME", &home)
            .env("XDG_DATA_HOME", home.join("data"))
            .env("XDG_STATE_HOME", home.join("state"))
            .env("XDG_CACHE_HOME", home.join("cache"))
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("HENIA_HARNESS", "none")
            .env("GIT_CEILING_DIRECTORIES", &self.0)
            .output()
            .unwrap_or_else(|err| panic!("henia {args:?} did not start: {err}"))
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn set_mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
        .unwrap_or_else(|err| panic!("{}: {err}", path.display()));
}

fn git_init(repo: &Path) {
    let status = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["init", "-q"])
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .status()
        .unwrap_or_else(|err| panic!("git: {err}"));
    assert!(status.success(), "git init {}", repo.display());
}

#[test]
fn a_linked_package_serves_its_skills_beside_a_failing_ignored_resource() {
    let scratch = Scratch::new("linked-package");
    scratch.put("tree/.gitignore", "resources/\n");
    scratch.put("tree/henia.toml", "");
    scratch.put("tree/skills/guide/SKILL.md", GUIDE);
    scratch.put("tree/skills/plain/SKILL.md", PLAIN);
    scratch.put("tree/docs/a.md", "# A\n");
    let tree = scratch.path("tree");
    fs::create_dir_all(tree.join("resources")).unwrap_or_else(|err| panic!("resources: {err}"));
    symlink(scratch.path("missing"), tree.join("resources/gestalt"))
        .unwrap_or_else(|err| panic!("resources/gestalt: {err}"));
    git_init(&tree);
    let farm = scratch.dependency("tropos");
    fs::create_dir_all(&farm).unwrap_or_else(|err| panic!("{}: {err}", farm.display()));
    for entry in [".gitignore", "henia.toml", "skills", "docs", "resources"] {
        symlink(tree.join(entry), farm.join(entry)).unwrap_or_else(|err| panic!("{entry}: {err}"));
    }

    let output = scratch.run(&["ls"]);
    assert_eq!(
        (stdout(&output).as_str(), output.status.code()),
        (
            "guide\tdependency\tGuide.\nplain\tdependency\tPlain.\n",
            Some(0)
        ),
        "{}",
        stderr(&output)
    );
}

/// A package whose root lists nothing while its skills stay reachable: the
/// full-root walk fails, the skills remain and a warning names the root.
#[test]
fn a_walk_asks_git_for_a_working_tree_once() {
    let scratch = Scratch::new("git-runs");
    scratch.put("tree/.gitignore", "docs/ignored/\n");
    scratch.put("tree/skills/guide/SKILL.md", GUIDE);
    let skill = scratch.dependency("tropos").join("skills/guide");
    let tree = scratch.path("tree");
    for file in [
        "docs/a/1.md",
        "docs/a/2.md",
        "docs/b/3.md",
        "docs/ignored/4.md",
    ] {
        scratch.put(&format!("tree/{file}"), "# Doc\n");
        let link = skill.join(file);
        let parent = link.parent().unwrap_or(&skill);
        fs::create_dir_all(parent).unwrap_or_else(|err| panic!("{}: {err}", parent.display()));
        symlink(tree.join(file), &link).unwrap_or_else(|err| panic!("{file}: {err}"));
    }
    symlink(tree.join("skills/guide/SKILL.md"), skill.join("SKILL.md"))
        .unwrap_or_else(|err| panic!("SKILL.md: {err}"));
    git_init(&tree);
    scratch.put(
        "bin/git",
        "#!/bin/sh\necho \"$*\" >> \"$HOME/git.log\"\nPATH=${PATH#*:} exec git \"$@\"\n",
    );
    set_mode(&scratch.path("bin/git"), 0o755);

    let shown = scratch.run(&["show", "guide"]);
    let text = stdout(&shown);
    assert!(
        text.contains("guide.docs.a") && !text.contains("ignored"),
        "show guide:\n{text}{}",
        stderr(&shown)
    );
    let log = fs::read_to_string(scratch.path("home/git.log")).unwrap_or_default();
    let within = format!("-C {}", tree.display());
    let asked = log
        .lines()
        .filter(|line| line.starts_with(&within) && line.contains("rev-parse"))
        .count();
    assert_eq!(asked, 1, "git runs:\n{log}");
}

#[test]
fn an_unwalkable_package_root_keeps_its_skills_and_warns() {
    let scratch = Scratch::new("unwalkable-root");
    let root = "home/data/henia/packages/global/tropos";
    scratch.put(&format!("{root}/henia.toml"), "");
    scratch.put(&format!("{root}/skills/guide/SKILL.md"), GUIDE);
    scratch.put(&format!("{root}/skills/plain/SKILL.md"), PLAIN);
    scratch.put(&format!("{root}/docs/a.md"), "# A\n");
    let root = scratch.path(root);
    set_mode(&root, 0o111);

    let output = scratch.run(&["ls"]);
    set_mode(&root, 0o755);

    let err = stderr(&output);
    assert_eq!(
        (stdout(&output).as_str(), output.status.code()),
        ("guide\tglobal\tGuide.\nplain\tglobal\tPlain.\n", Some(0)),
        "{err}"
    );
    assert!(
        err.contains("packages/global/tropos"),
        "no warning names the package root: {err:?}"
    );
}
