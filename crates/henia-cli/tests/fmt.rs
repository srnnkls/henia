//! `henia fmt` against the built binary: canonical directive fences and the
//! rewrite of deprecated backticked references.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const NESTED_INNERMOST: &str = ":::a\nouter\n\n:::b\ninner\n:::\n\n:::\n";
const NESTED_CANONICAL: &str = "::::a\nouter\n\n:::b\ninner\n:::\n\n::::\n";

/// A scratch directory holding `home` (the XDG roots) and `project`.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("fmt")
            .join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("home")).unwrap_or_else(|err| panic!("home: {err}"));
        fs::create_dir_all(dir.join("project")).unwrap_or_else(|err| panic!("project: {err}"));
        Self(fs::canonicalize(&dir).unwrap_or_else(|err| panic!("{}: {err}", dir.display())))
    }

    fn put(&self, relative: &str, text: &str) -> PathBuf {
        let path = self.0.join("project").join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap_or_else(|err| panic!("{}: {err}", parent.display()));
        }
        fs::write(&path, text).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
        path
    }

    /// `henia fmt args` in the project, with nothing of the caller's
    /// environment but `PATH` and no git checkout above the scratch.
    fn fmt(&self, args: &[&Path]) -> Output {
        let home = self.0.join("home");
        Command::new(env!("CARGO_BIN_EXE_henia"))
            .arg("fmt")
            .args(args)
            .current_dir(self.0.join("project"))
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", &home)
            .env("XDG_DATA_HOME", home.join("data"))
            .env("XDG_STATE_HOME", home.join("state"))
            .env("XDG_CACHE_HOME", home.join("cache"))
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("HENIA_HARNESS", "none")
            .env("GIT_CEILING_DIRECTORIES", &self.0)
            .output()
            .unwrap_or_else(|err| panic!("henia fmt {args:?} did not start: {err}"))
    }
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn fmt_rewrites_nested_fences_idempotently() {
    let scratch = Scratch::new("nested");
    let path = scratch.put("SKILL.md", NESTED_INNERMOST);

    let first = scratch.fmt(&[&path]);
    assert_eq!(first.status.code(), Some(0), "first run: {}", text(&first));
    assert_eq!(read(&path), NESTED_CANONICAL, "first run");

    let second = scratch.fmt(&[&path]);
    assert_eq!(
        second.status.code(),
        Some(0),
        "second run: {}",
        text(&second)
    );
    assert_eq!(read(&path), NESTED_CANONICAL, "second run changed the file");
}

#[test]
fn fmt_check_lists_changed_files_without_writing() {
    let scratch = Scratch::new("check");
    let stale = scratch.put("stale.md", NESTED_INNERMOST);
    let canonical = scratch.put("canonical.md", NESTED_CANONICAL);
    let check = Path::new("--check");

    let output = scratch.fmt(&[check, &stale, &canonical]);
    let printed = text(&output);
    assert_eq!(
        output.status.code(),
        Some(1),
        "--check on a non-canonical file exits 1: {printed}"
    );
    assert!(
        printed.contains("stale.md"),
        "--check output does not name the changed file: {printed:?}"
    );
    assert!(
        !printed.contains("canonical.md"),
        "--check output names an unchanged file: {printed:?}"
    );
    assert_eq!(read(&stale), NESTED_INNERMOST, "--check rewrote the file");

    let clean = scratch.fmt(&[check, &canonical]);
    assert_eq!(
        clean.status.code(),
        Some(0),
        "--check failed on a canonical file: {}",
        text(&clean)
    );
}

#[test]
fn fmt_leaves_canonical_files_untouched() {
    let scratch = Scratch::new("canonical");
    let source = "---\nname: example\n---\n\n# Title\n\n::::outer{kind=x}\ntext  with  spacing\n\n:::inner\nbody\n:::\n\n::::\n\n:::leaf\n:::\n";
    let path = scratch.put("SKILL.md", source);

    let output = scratch.fmt(&[&path]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    assert_eq!(read(&path), source, "canonical file changed");
}

/// tests/contract/additions.md, `fmt --references` (AC-19, AC-25): a skill's
/// backticked sigil becomes colon-sigil sugar; a plain document keeps its
/// code spans.
#[test]
fn fmt_references_rewrites_backticked_sigils_in_skills() {
    let scratch = Scratch::new("references");
    scratch.put(
        "skills/git/SKILL.md",
        "---\nname: git\ndescription: Git workflows.\n---\n\n# Git\n",
    );
    let flow = scratch.put(
        "skills/flow/SKILL.md",
        "---\nname: flow\ndescription: Flow.\n---\n\n# Flow\n\nUse `$git` first.\n",
    );
    let notes = scratch.put("docs/notes.md", "Filters take a `$param`.\n");
    let references = Path::new("--references");

    let output = scratch.fmt(&[references, &flow]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    assert_eq!(
        read(&flow),
        "---\nname: flow\ndescription: Flow.\n---\n\n# Flow\n\nUse :$git first.\n"
    );

    let output = scratch.fmt(&[references, &notes]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    assert_eq!(read(&notes), "Filters take a `$param`.\n");
}

#[test]
fn fmt_does_not_follow_directory_links() {
    let scratch = Scratch::new("links");
    let project = scratch.0.join("project");
    scratch.put("skills/a/SKILL.md", NESTED_INNERMOST);
    let outside = scratch.0.join("outside");
    fs::create_dir_all(&outside).unwrap_or_else(|err| panic!("outside: {err}"));
    fs::write(outside.join("x.md"), NESTED_INNERMOST)
        .unwrap_or_else(|err| panic!("outside: {err}"));
    let link = |target: &Path, at: &str| {
        std::os::unix::fs::symlink(target, project.join(at))
            .unwrap_or_else(|err| panic!("{at}: {err}"));
    };
    link(&outside, "outside");
    link(&project.join("skills"), "skills-link");
    link(&project, "skills/a/up");
    link(&project.join("skills/a/SKILL.md"), "linked.md");

    let output = scratch.fmt(&[Path::new("--check")]);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    let listed: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(
        listed,
        ["linked.md", "skills/a/SKILL.md"],
        "{}",
        text(&output)
    );

    let output = scratch.fmt(&[]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    assert_eq!(
        read(&outside.join("x.md")),
        NESTED_INNERMOST,
        "a file outside the given paths was rewritten"
    );
}

#[test]
fn fmt_references_rewrites_harness_support_sources() {
    let scratch = Scratch::new("references-support");
    scratch.put(
        "skills/git/SKILL.md",
        "---\nname: git\ndescription: Git workflows.\n---\n\n# Git\n",
    );
    scratch.put(
        "henia.toml",
        "[harness.claude.files]\n\"CLAUDE.md\" = { source = \"instructions/AGENTS.md\" }\n",
    );
    let agents = scratch.put("instructions/AGENTS.md", "Use `$git` first.\n");

    let output = scratch.fmt(&[Path::new("--references"), &agents]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    assert_eq!(read(&agents), "Use :$git first.\n");
}
