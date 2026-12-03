//! The write commands against the built binary: `build`, `install`, `add`,
//! `rm`, `sync` and `update`, each run in fresh directories under isolated
//! HOME and XDG roots.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

/// A scratch directory holding `home` (HOME and the XDG roots) and the
/// directories a test lays out beside it.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("write")
            .join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("home")).unwrap_or_else(|err| panic!("home: {err}"));
        fs::create_dir_all(dir.join("project")).unwrap_or_else(|err| panic!("project: {err}"));
        Self(fs::canonicalize(&dir).unwrap_or_else(|err| panic!("{}: {err}", dir.display())))
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.0.join(relative)
    }

    fn project(&self) -> PathBuf {
        self.path("project")
    }

    fn home(&self) -> PathBuf {
        self.path("home")
    }

    fn data(&self) -> PathBuf {
        self.path("home/data")
    }

    fn put(&self, relative: &str, text: &str) -> PathBuf {
        let path = self.path(relative);
        put(&path, text);
        path
    }

    /// The project's dependency store, where `henia sync` puts its packages.
    fn store(&self) -> PathBuf {
        let key = henia::library::project_key(&self.project()).to_string();
        self.data().join("henia/packages").join(key)
    }

    /// `henia args` in `cwd`, with nothing of the caller's environment but
    /// `PATH` and no git checkout above the scratch.
    fn run(&self, cwd: &Path, args: &[&str]) -> Output {
        self.run_with(cwd, args, &[])
    }

    /// [`Self::run`] with `vars` set besides.
    fn run_with(&self, cwd: &Path, args: &[&str], vars: &[(&str, &str)]) -> Output {
        let home = self.home();
        Command::new(env!("CARGO_BIN_EXE_henia"))
            .args(args)
            .current_dir(cwd)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", &home)
            .env("XDG_DATA_HOME", home.join("data"))
            .env("XDG_STATE_HOME", home.join("state"))
            .env("XDG_CACHE_HOME", home.join("cache"))
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("HENIA_HARNESS", "none")
            .env("GIT_CEILING_DIRECTORIES", &self.0)
            .envs(vars.iter().copied())
            .output()
            .unwrap_or_else(|err| panic!("henia {args:?} did not start: {err}"))
    }

    /// `henia args` in the project; panics unless it exits 0.
    fn ok(&self, args: &[&str]) -> Output {
        let output = self.run(&self.project(), args);
        assert_eq!(
            output.status.code(),
            Some(0),
            "henia {}:\n{}",
            args.join(" "),
            text(&output)
        );
        output
    }

    /// `git args` in `dir` under the scratch HOME, as a fixed author.
    fn git(&self, dir: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(dir)
            .env("HOME", self.home())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("XDG_CONFIG_HOME", self.home().join("config"))
            .output()
            .unwrap_or_else(|err| panic!("git {args:?} did not start: {err}"));
        assert!(
            output.status.success(),
            "git {}: {}",
            args.join(" "),
            text(&output)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }
}

fn put(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap_or_else(|err| panic!("{}: {err}", parent.display()));
    }
    fs::write(path, text).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
}

fn json(path: &Path) -> Value {
    serde_json::from_str(&read(path)).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Whether one line of `report` holds every needle, ignoring case.
fn names(report: &str, needles: &[&str]) -> bool {
    report.lines().any(|line| {
        let line = line.to_lowercase();
        needles
            .iter()
            .all(|needle| line.contains(&needle.to_lowercase()))
    })
}

/// The files below `dir`, relative and sorted.
fn files(dir: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
        let entries = fs::read_dir(dir).unwrap_or_else(|err| panic!("{}: {err}", dir.display()));
        for entry in entries {
            let path = entry
                .unwrap_or_else(|err| panic!("{}: {err}", dir.display()))
                .path();
            if path.is_dir() {
                walk(root, &path, out);
            } else if let Ok(rel) = path.strip_prefix(root) {
                out.push(rel.to_string_lossy().into_owned());
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

/// The sorted entry names of `dir`.
fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap_or_else(|err| panic!("{}: {err}", dir.display()))
        .map(|entry| {
            entry
                .unwrap_or_else(|err| panic!("{}: {err}", dir.display()))
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

fn utf8(path: &Path) -> &str {
    path.to_str()
        .unwrap_or_else(|| panic!("a UTF-8 path: {}", path.display()))
}

/// A failure exit (AD-12), not a panic.
fn failed(output: &Output) -> bool {
    matches!(output.status.code(), Some(1 | 2))
}

const INSTRUCTION: &str = "---\nform: container\nattributes:\n  priority:\n    type: string\nbody:\n  kind: markdown\nrender: keep\n---\n";

#[test]
fn build_multiple_harnesses() {
    let scratch = Scratch::new("build-multiple-harnesses");
    scratch.put(
        "project/skills/example/SKILL.md",
        "---\nname: example\ndescription: Example\npriority: critical\n---\n\n:::prioritized\nUse :!read.\n:::\n",
    );
    scratch.put("project/skills/example/reference/guide.md", "# Guide\n");
    scratch.put(
        "project/henia.toml",
        "[harness.claude]\ndirectives = 'xml'\n[harness.claude.tools]\nread = 'Read'\n[harness.codex]\ndirectives = 'keep'\n",
    );
    scratch.put("project/.henia/components/instruction.md", INSTRUCTION);
    scratch.put(
        "project/.henia/components/prioritized.md",
        "---\nform: container\nbody:\n  kind: markdown\n---\n:::instruction{priority=\"{{ priority }}\"}\n::body\n:::\n",
    );
    let output = scratch.path("out");
    let project = scratch.project();
    let args = ["build", utf8(&project), "--output", utf8(&output)];
    scratch.ok(&args);
    for (harness, want) in [
        ("claude", "<instruction priority=\"critical\">\nUse `Read`."),
        ("codex", ":::instruction{priority=\"critical\"}\nUse "),
    ] {
        let skill = read(&output.join(harness).join("skills/example/SKILL.md"));
        assert!(skill.contains(want), "{harness} output:\n{skill}");
        assert!(
            output
                .join(harness)
                .join("skills/example/reference/guide.md")
                .is_file(),
            "{harness} misses the skill resource"
        );
    }
    let first = read(&output.join("claude/skills/example/SKILL.md"));
    scratch.ok(&args);
    assert_eq!(
        read(&output.join("claude/skills/example/SKILL.md")),
        first,
        "rebuild differs"
    );
}

#[test]
fn build_preflight_and_selection() {
    let scratch = Scratch::new("build-preflight-and-selection");
    scratch.put(
        "project/skills/a/SKILL.md",
        "---\nname: a\ndescription: A\n---\n\n# Valid\n",
    );
    scratch.put(
        "project/skills/z/SKILL.md",
        "---\nname: z\ndescription: Z\n---\n\n:::broken\n",
    );
    scratch.put(
        "project/henia.toml",
        "[harness.claude]\ndirectives = 'xml'\n",
    );
    let output = scratch.path("out");
    let project = scratch.project();
    let broken = scratch.run(
        &project,
        &["build", utf8(&project), "--output", utf8(&output)],
    );
    assert!(
        failed(&broken),
        "a malformed directive built: {:?}\n{}",
        broken.status.code(),
        text(&broken)
    );
    let skills = output.join("claude/skills");
    assert!(
        skills.join("a/SKILL.md").is_file(),
        "the valid document beside a failed one was not written\n{}",
        text(&broken)
    );
    assert!(
        !skills.join("z").exists(),
        "the failed document was written"
    );
    let unknown = scratch.run(&project, &["build", utf8(&project), "--harness", "unknown"]);
    assert!(
        failed(&unknown),
        "an unknown harness built: {:?}\n{}",
        unknown.status.code(),
        text(&unknown)
    );
}

#[test]
fn build_profiles_with_templates_and_sidecars() {
    let scratch = Scratch::new("build-profiles-with-templates-and-sidecars");
    scratch.put(
        "project/skills/example/SKILL.md",
        "---\nname: example\ndescription: Example skill\nhenia:\n  auto_invoke: false\n  variables:\n    priority: high\n  targets:\n    codex:\n      openai:\n        interface:\n          display_name: \"{{ title }}\"\n---\n\n::include{component=\"instructions\"}\n",
    );
    scratch.put(
        "project/henia.toml",
        "[harness.claude]\nprofile = \"claude\"\nstrict = true\n[harness.codex]\nprofile = \"codex\"\nstrict = true\n[harness.codex.variables]\ntitle = \"Example display\"\n",
    );
    scratch.put("project/.henia/components/instruction.md", INSTRUCTION);
    scratch.put(
        "project/.henia/components/instructions.md",
        "---\nform: leaf\nbody:\n  kind: none\n---\n:::instruction{priority=\"{{ priority }}\"}\nUse :$example.\n:::\n",
    );
    let output = scratch.path("out");
    let project = scratch.project();
    scratch.ok(&["build", utf8(&project), "--output", utf8(&output)]);
    let claude = read(&output.join("claude/skills/example/SKILL.md"));
    assert!(
        claude.contains("disable-model-invocation: true")
            && claude.contains("<instruction priority=\"high\">"),
        "{claude}"
    );
    let sidecar = read(&output.join("codex/skills/example/agents/openai.yaml"));
    assert!(
        sidecar.contains("display_name: Example display")
            && sidecar.contains("allow_implicit_invocation: false"),
        "{sidecar}"
    );
}

#[test]
fn build_output_setting_and_cli_override() {
    let scratch = Scratch::new("build-output-setting-and-cli-override");
    scratch.put(
        "source/skills/example/SKILL.md",
        "---\nname: example\ndescription: Example\n---\n# Example\n",
    );
    let config = scratch.put(
        "project/henia.toml",
        "[build]\noutput='artifacts'\n[harness.claude]\nprofile='claude'\n",
    );
    let source = scratch.path("source");
    let override_dir = scratch.path("override");
    for (destination, extra) in [
        (scratch.path("project/artifacts"), None),
        (override_dir.clone(), Some(utf8(&override_dir))),
    ] {
        let mut args = vec!["--config", utf8(&config), "build", utf8(&source)];
        if let Some(dir) = extra {
            args.extend(["--output", dir]);
        }
        scratch.ok(&args);
        assert!(
            destination.join("claude/skills/example/SKILL.md").is_file(),
            "henia {}: nothing in {}",
            args.join(" "),
            destination.display()
        );
    }
}

/// A source with its own henia.toml, or none, and a working directory
/// whose henia.toml declares a different harness.
fn source_config_fixture(name: &str, source_config: bool) -> Scratch {
    let scratch = Scratch::new(name);
    scratch.put(
        "source/skills/example/SKILL.md",
        "---\nname: example\ndescription: Example\n---\n# Example\n",
    );
    if source_config {
        scratch.put(
            "source/henia.toml",
            "[build]\noutput = 'artifacts'\n[harness.source-only]\ndirectives = 'markdown'\n",
        );
    }
    scratch.put(
        "project/henia.toml",
        "[harness.cwd-only]\ndirectives = 'markdown'\n",
    );
    scratch
}

fn assert_harnesses(output: &Path, want: &[&str]) {
    assert_eq!(entries(output), want, "harnesses in {}", output.display());
    for harness in want {
        assert!(
            output
                .join(harness)
                .join("skills/example/SKILL.md")
                .is_file(),
            "{harness} misses the example skill"
        );
    }
}

#[test]
fn build_reads_source_config() {
    let scratch = source_config_fixture("build-reads-source-config", true);
    let source = scratch.path("source");
    scratch.ok(&["build", utf8(&source)]);
    assert_harnesses(&source.join("artifacts"), &["source-only"]);
    let override_dir = scratch.path("override");
    scratch.ok(&["build", utf8(&source), "--output", utf8(&override_dir)]);
    assert_harnesses(&override_dir, &["source-only"]);
}

#[test]
fn build_explicit_config_overrides_source_config() {
    let scratch = source_config_fixture("build-explicit-config-overrides-source-config", true);
    let explicit = scratch.put(
        "explicit.toml",
        "[harness.explicit-only]\ndirectives = 'markdown'\n",
    );
    let source = scratch.path("source");
    let output = scratch.path("out");
    scratch.ok(&[
        "build",
        "--config",
        utf8(&explicit),
        utf8(&source),
        "--output",
        utf8(&output),
    ]);
    assert_harnesses(&output, &["explicit-only"]);
}

#[test]
fn build_without_source_config_reads_working_directory_config() {
    let scratch = source_config_fixture(
        "build-without-source-config-reads-working-directory-config",
        false,
    );
    let source = scratch.path("source");
    let output = scratch.path("out");
    scratch.ok(&["build", utf8(&source), "--output", utf8(&output)]);
    assert_harnesses(&output, &["cwd-only"]);
}

#[test]
fn build_renders_dependency_skills_under_the_project_harness() {
    let scratch = Scratch::new("build-renders-dependency-skills-under-the-project-harness");
    let dep = scratch.store().join("tropos");
    for (relative, content) in [
        (
            "henia.toml",
            "[harness.claude]\nartifacts = ['skills', 'agents']\nstrict = true\n[harness.claude.skills]\ndefault = 'dynamic'\nhybrid = ['entry']\nstatic = ['pinned']\n[harness.claude.variables]\nteam = 'tropos'\n[harness.claude.agents]\nprofile = 'terse-agent'\nlayout = 'flat'\n[harness.claude.files]\n'CLAUDE.md' = { source = 'instructions/AGENTS.md' }\n",
        ),
        (
            ".henia/harnesses/terse-agent/transform.toml",
            "fields = ['name', 'description']\n",
        ),
        ("instructions/AGENTS.md", "# Instructions\n"),
        (
            "skills/entry/SKILL.md",
            "---\nname: entry\ndescription: Entry skill.\n---\n\n# Entry\n\nMore.\n",
        ),
        (
            "skills/pinned/SKILL.md",
            "---\nname: pinned\ndescription: Pinned skill.\n---\n\n# Pinned\n\nAsk {{ team }}.\n",
        ),
        (
            "skills/library/SKILL.md",
            "---\nname: library\ndescription: Library skill.\n---\n\n# Library\n",
        ),
        (
            "agents/helper.md",
            "---\nname: helper\ndescription: Helper agent.\n---\n\nHelp.\n",
        ),
    ] {
        put(&dep.join(relative), content);
    }
    scratch.put(
        "project/henia.toml",
        "[harness.claude.variables]\nteam = 'cmw'\n",
    );
    scratch.put(
        "project/.henia/skills/own/SKILL.md",
        "---\nname: own\ndescription: Own skill.\nunsupported-key: kept out\n---\n\n# Own\n",
    );
    let output = scratch.path("out");
    scratch.ok(&["build", "--output", utf8(&output)]);
    assert_eq!(
        files(&output),
        [
            "claude/skills/entry/SKILL.md",
            "claude/skills/library/SKILL.md",
            "claude/skills/own/SKILL.md",
            "claude/skills/pinned/SKILL.md",
        ],
        "the dependency's artifacts, modes, agent profile and files stay its own"
    );
    let entry = read(&output.join("claude/skills/entry/SKILL.md"));
    assert!(
        !entry.contains("henia show entry --head"),
        "the dependency's hybrid listing reached the project:\n{entry}"
    );
    let pinned = read(&output.join("claude/skills/pinned/SKILL.md"));
    assert!(
        pinned.contains("Ask cmw."),
        "pinned misses the project's variables:\n{pinned}"
    );
}

#[test]
fn build_takes_project_modes_alone_over_dependency_skills() {
    let scratch = Scratch::new("build-takes-project-modes-alone-over-dependency-skills");
    let dep = scratch.store().join("tropos");
    put(
        &dep.join("henia.toml"),
        "[harness.claude.skills]\ndefault = 'dynamic'\n",
    );
    put(
        &dep.join("skills/library/SKILL.md"),
        "---\nname: library\ndescription: Library skill.\n---\n\n# Library\n",
    );
    scratch.put(
        "project/henia.toml",
        "[harness.codex]\n[harness.claude.skills]\ndynamic = ['quiet']\n",
    );
    scratch.put(
        "project/.henia/skills/own/SKILL.md",
        "---\nname: own\ndescription: Own skill.\n---\n\n# Own\n",
    );
    scratch.put(
        "project/.henia/skills/quiet/SKILL.md",
        "---\nname: quiet\ndescription: Quiet skill.\n---\n\n# Quiet\n",
    );
    let output = scratch.path("out");
    scratch.ok(&["build", "--output", utf8(&output)]);
    for (path, want) in [
        ("claude/skills/own/SKILL.md", true),
        ("claude/skills/quiet/SKILL.md", false),
        ("claude/skills/library/SKILL.md", true),
        ("codex/skills/library/SKILL.md", true),
        ("codex/skills/quiet/SKILL.md", true),
        ("gemini", false),
    ] {
        assert_eq!(output.join(path).exists(), want, "{path} exists");
    }
}

/// tropos configures claude strict with its own modes; imp ships a skill
/// with frontmatter claude does not support; the project has two skills.
fn dependency_harness_fixture(name: &str, project_config: &str) -> (Scratch, PathBuf, PathBuf) {
    let scratch = Scratch::new(name);
    let store = scratch.store();
    let tropos = store.join("tropos");
    put(
        &tropos.join("henia.toml"),
        "[harness.claude]\nstrict = true\n[harness.claude.skills]\ndefault = 'dynamic'\nhybrid = ['entry']\nstatic = ['pinned']\n",
    );
    put(
        &tropos.join("skills/entry/SKILL.md"),
        "---\nname: entry\ndescription: Entry skill.\n---\n\n# Entry\n\nMore.\n",
    );
    put(
        &tropos.join("skills/pinned/SKILL.md"),
        "---\nname: pinned\ndescription: Pinned skill.\n---\n\n# Pinned\n",
    );
    put(
        &tropos.join("skills/library/SKILL.md"),
        "---\nname: library\ndescription: Library skill.\n---\n\n# Library\n",
    );
    put(
        &store.join("imp/skills/ext/SKILL.md"),
        "---\nname: ext\ndescription: External skill.\nversion: 1.0.0\n---\n\n# Ext\n",
    );
    scratch.put("project/henia.toml", project_config);
    scratch.put(
        "project/.henia/skills/own/SKILL.md",
        "---\nname: own\ndescription: Own skill.\nversion: 1.0.0\n---\n\n# Own\n",
    );
    scratch.put(
        "project/.henia/skills/quiet/SKILL.md",
        "---\nname: quiet\ndescription: Quiet skill.\n---\n\n# Quiet\n",
    );
    let output = scratch.path("out");
    (scratch, tropos, output)
}

/// A case name, the project config and whether each claude skill builds.
type ModeCase = (&'static str, &'static str, &'static [(&'static str, bool)]);

#[test]
fn build_applies_project_modes_alone_to_every_package() {
    let cases: [ModeCase; 4] = [
        (
            "a-static-listing-leaves-every-other-skill-dynamic",
            "[harness.claude.skills]\nstatic = ['ext']\n",
            &[
                ("own", false),
                ("quiet", false),
                ("ext", true),
                ("entry", false),
                ("pinned", false),
                ("library", false),
            ],
        ),
        (
            "a-dynamic-listing-changes-only-it",
            "[harness.claude.skills]\ndynamic = ['quiet']\n",
            &[
                ("own", true),
                ("quiet", false),
                ("ext", true),
                ("entry", true),
                ("pinned", true),
                ("library", true),
            ],
        ),
        (
            "a-project-default-covers-every-unlisted-skill",
            "[harness.claude.skills]\ndefault = 'dynamic'\nstatic = ['library']\n",
            &[
                ("own", false),
                ("quiet", false),
                ("ext", false),
                ("entry", false),
                ("pinned", false),
                ("library", true),
            ],
        ),
        (
            "a-project-listing-of-a-dependency-skill",
            "[harness.claude.skills]\ndynamic = ['pinned']\n",
            &[
                ("own", true),
                ("quiet", true),
                ("entry", true),
                ("pinned", false),
                ("library", true),
            ],
        ),
    ];
    for (name, config, want) in cases {
        let (scratch, _, output) = dependency_harness_fixture(name, config);
        scratch.ok(&["build", "--output", utf8(&output)]);
        for (skill, built) in want {
            assert_eq!(
                output
                    .join("claude/skills")
                    .join(skill)
                    .join("SKILL.md")
                    .is_file(),
                *built,
                "{name}: {skill} built"
            );
        }
        let entry = output.join("claude/skills/entry/SKILL.md");
        if entry.is_file() {
            let entry = read(&entry);
            assert!(
                !entry.contains("henia show entry --head"),
                "{name}: the dependency's hybrid listing reached the project:\n{entry}"
            );
        }
    }
}

#[test]
fn build_ignores_a_dependency_harness_strictness() {
    let (scratch, tropos, output) = dependency_harness_fixture(
        "build-ignores-a-dependency-harness-strictness",
        "[harness.claude.skills]\ndynamic = ['quiet']\n",
    );
    let args = ["build", "--output", utf8(&output)];
    let first = scratch.run(&scratch.project(), &args);
    assert_eq!(first.status.code(), Some(0), "{}", text(&first));
    put(
        &tropos.join("skills/pinned/SKILL.md"),
        "---\nname: pinned\ndescription: Pinned skill.\nversion: 1.0.0\n---\n\n# Pinned\n",
    );
    let second = scratch.run(&scratch.project(), &args);
    assert_eq!(
        second.status.code(),
        Some(0),
        "the dependency's strict table failed the project's build:\n{}",
        text(&second)
    );
}

#[test]
fn build_applies_project_strictness_to_dependencies() {
    let (scratch, _, output) = dependency_harness_fixture(
        "build-applies-project-strictness-to-dependencies",
        "[harness.claude]\nstrict = true\n[harness.claude.skills]\nstatic = ['ext']\n",
    );
    let built = scratch.run(&scratch.project(), &["build", "--output", utf8(&output)]);
    assert!(
        failed(&built) && stderr(&built).contains("version"),
        "unsupported frontmatter passed the project's strict table: {:?}\n{}",
        built.status.code(),
        text(&built)
    );
}

const PACKAGE_HOOKS: &str = r#"[harness.claude.config]
model = "sonnet"
effortLevel = "high"
[harness.claude.config.hooks]
SessionStart = [{ hooks = [{ type = "command", command = "fas" }] }]
PreToolUse = [
  { hooks = [{ type = "command", command = "fas" }] },
  { matcher = "Task", hooks = [{ type = "command", command = "peer" }] },
]
"#;

const USER_HOOKS: &str = r#"[harness.claude.config]
model = "opus"
[harness.claude.config.hooks]
SessionStart = [{ hooks = [{ type = "command", command = "limen" }] }]
PreToolUse = [
  { hooks = [{ type = "command", command = "fas" }] },
  { matcher = "Ask", hooks = [{ type = "command", command = "limen" }] },
]
Stop = [{ hooks = [{ type = "command", command = "limen" }] }]
"#;

fn hook_commands(settings: &Value, event: &str) -> Vec<String> {
    settings["hooks"][event]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|group| group["hooks"].as_array().into_iter().flatten())
        .filter_map(|hook| hook["command"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn build_takes_harness_config_from_the_project_alone() {
    let scratch = Scratch::new("build-takes-harness-config-from-the-project-alone");
    let dep = scratch.store().join("tropos");
    put(
        &dep.join("henia.toml"),
        &format!("[harness.claude]\nartifacts = ['skills', 'config']\n{PACKAGE_HOOKS}"),
    );
    put(
        &dep.join("skills/pinned/SKILL.md"),
        "---\nname: pinned\ndescription: Pinned skill.\n---\n\n# Pinned\n",
    );
    scratch.put("home/config/henia/config.toml", USER_HOOKS);
    scratch.put(
        "project/henia.toml",
        "[harness.claude]\nartifacts = ['skills', 'config']\n[harness.claude.config]\neffortLevel = \"low\"\n[harness.claude.config.hooks]\nStop = [{ hooks = [{ type = \"command\", command = \"project\" }] }]\n",
    );
    let output = scratch.path("out");
    scratch.ok(&["build", "--output", utf8(&output)]);
    let settings = json(&output.join("claude/settings.json"));
    assert!(
        settings.get("model").is_none() && settings["effortLevel"] == "low",
        "neither the dependency's nor the user's model reaches a project build: {settings}"
    );
    for (event, want) in [
        ("SessionStart", [].as_slice()),
        ("PreToolUse", [].as_slice()),
        ("Stop", ["project"].as_slice()),
    ] {
        assert_eq!(hook_commands(&settings, event), want, "{event} hooks");
    }
}

#[test]
fn install_global_takes_harness_config_from_the_user_alone() {
    let scratch = Scratch::new("install-global-takes-harness-config-from-the-user-alone");
    let tropos = scratch.data().join("henia/packages/global/tropos");
    put(
        &tropos.join("henia.toml"),
        &format!("[harness.claude]\nartifacts = ['skills', 'config']\n{PACKAGE_HOOKS}"),
    );
    put(&tropos.join("skills/own/SKILL.md"), OWN_SKILL);
    let claude = scratch.home().join(".claude");
    fs::create_dir_all(&claude).unwrap_or_else(|err| panic!("claude home: {err}"));
    scratch.put(
        "home/config/henia/config.toml",
        &format!("artifacts = ['skills', 'config']\n{USER_HOOKS}"),
    );
    scratch.put(
        "project/henia.toml",
        "[harness.claude.config]\neffortLevel = \"low\"\n",
    );
    scratch.ok(&["install", "--global"]);
    let settings = json(&claude.join("settings.json"));
    assert!(
        settings["model"] == "opus" && settings.get("effortLevel").is_none(),
        "the user's config alone reaches the global install: {settings}"
    );
    for (event, want) in [
        ("SessionStart", ["limen"].as_slice()),
        ("PreToolUse", ["fas", "limen"].as_slice()),
        ("Stop", ["limen"].as_slice()),
    ] {
        assert_eq!(hook_commands(&settings, event), want, "{event} hooks");
    }
}

#[test]
fn build_reads_statusline_files_and_expands_supporting_documents() {
    let scratch = Scratch::new("build-reads-statusline-files-and-expands-supporting-documents");
    scratch.put(
        "project/.henia/skills/own/SKILL.md",
        "---\nname: own\ndescription: Own.\n---\n\n# Own\n",
    );
    scratch.put("project/.henia/AGENTS.md", "Use :$own.\n\nDraft.\n");
    scratch.put("project/.henia/notes.txt", "Use :$own.\n");
    scratch.put("project/line.sh", "echo hi\n");
    scratch.put(
        "project/henia.toml",
        "artifacts = [\"skills\", \"config\"]\n[harness.claude.references]\nskill = \"/{{ name }}\"\n[harness.claude.statusline]\nfile = \"line.sh\"\n[harness.claude.files]\n\"CLAUDE.md\" = { source = \"AGENTS.md\", replace = { \"Draft.\" = \"Final.\" } }\n\"notes.txt\" = { source = \"notes.txt\" }\n",
    );
    let built = scratch.ok(&["build"]);
    assert!(
        stdout(&built).lines().any(
            |line| line.starts_with("Built ") && line.ends_with(" artifact(s) in .henia/build")
        ),
        "henia-go's build summary:\n{}",
        text(&built)
    );
    let out = scratch.path("project/.henia/build/claude");
    assert_eq!(
        read(&out.join("statusline.sh")),
        "#!/bin/sh\necho hi\n",
        "the statusline file is the published script"
    );
    let command = json(&out.join("settings.json"))["statusLine"]["command"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(
        command.ends_with("/statusline.sh\""),
        "settings run the published script: {command}"
    );
    assert_eq!(
        read(&out.join("CLAUDE.md")),
        "Use `/own`.\n\nFinal.\n",
        "a Markdown supporting document resolves its references and replacements"
    );
    assert_eq!(
        read(&out.join("notes.txt")),
        "Use :$own.\n",
        "a non-Markdown supporting document is copied as written"
    );
}

#[test]
fn build_renders_pi_skill_references_through_the_configured_template() {
    let scratch = Scratch::new("build-renders-pi-skill-references");
    scratch.put(
        "project/.henia/skills/a/SKILL.md",
        "---\nname: a\ndescription: A.\n---\n\n# A\n\nUse :$b first.\n",
    );
    scratch.put(
        "project/.henia/skills/b/SKILL.md",
        "---\nname: b\ndescription: B.\n---\n\n# B\n",
    );
    scratch.put(
        "project/henia.toml",
        "[harness.pi.references]\nskill = \"/skill:{{ name }}\"\n[harness.claude]\n",
    );
    scratch.ok(&["build", "--harness", "pi"]);
    let build = scratch.path("project/.henia/build");
    assert_eq!(entries(&build), ["pi"], "only the selected harness builds");
    let skill = read(&build.join("pi/skills/a/SKILL.md"));
    assert!(skill.contains("Use `/skill:b` first."), "{skill}");
}

/// A project installing claude's skills, statusline and `model`.
fn claude_project(name: &str) -> Scratch {
    let scratch = Scratch::new(name);
    for skill in ["own", "second"] {
        scratch.put(
            &format!("project/.henia/skills/{skill}/SKILL.md"),
            &format!("---\nname: {skill}\ndescription: The {skill} skill.\n---\n\n# {skill}\n"),
        );
    }
    scratch.put("project/line.sh", "echo hi\n");
    scratch.put(
        "project/henia.toml",
        "artifacts = [\"skills\", \"config\"]\n[harness.claude.statusline]\nfile = \"line.sh\"\n[harness.claude.config]\nmodel = \"opus\"\neffortLevel = \"high\"\n",
    );
    scratch
}

fn set_model(settings: &Path, model: &str) {
    let mut doc = json(settings);
    doc["model"] = Value::from(model);
    put(settings, &format!("{doc:#}\n"));
}

#[test]
fn install_reports_kept_conflicting_forced_and_released_units() {
    let scratch = claude_project("install-reports-kept-conflicting-forced-and-released-units");
    let target = scratch.path("project/.claude");
    let settings = target.join("settings.json");
    let second = target.join("skills/second/SKILL.md");
    let install = ["install", "--harness", "claude"];

    let first = scratch.ok(&install);
    assert!(
        names(
            &stdout(&first),
            &[
                "Installed ",
                &format!(" file(s) for claude into {}", utf8(&target))
            ]
        ),
        "henia-go's install summary:\n{}",
        text(&first)
    );
    assert_eq!(read(&target.join("statusline.sh")), "#!/bin/sh\necho hi\n");
    assert_eq!(json(&settings)["model"], "opus");

    put(&second, "# Mine now\n");
    fs::remove_dir_all(scratch.path("project/.henia/skills/second"))
        .unwrap_or_else(|err| panic!("second: {err}"));
    let kept = scratch.ok(&install);
    assert_eq!(
        read(&second),
        "# Mine now\n",
        "an edited stale file was removed"
    );
    assert!(
        names(&text(&kept), &["skills/second/SKILL.md", "kept"]),
        "the report names the kept file:\n{}",
        text(&kept)
    );

    set_model(&settings, "sonnet");
    let conflict = scratch.run(&scratch.project(), &install);
    assert!(
        failed(&conflict),
        "a conflict exits non-zero: {:?}\n{}",
        conflict.status.code(),
        text(&conflict)
    );
    assert_eq!(
        json(&settings)["model"],
        "sonnet",
        "a conflict overwrote the edit"
    );
    assert!(
        names(
            &stderr(&conflict),
            &[
                &format!(
                    "{}: model not installed by henia or edited since",
                    utf8(&settings)
                ),
                "pass --force"
            ]
        ),
        "henia-go's conflict text:\n{}",
        text(&conflict)
    );

    let forced = scratch.ok(&["install", "--harness", "claude", "--force"]);
    assert_eq!(json(&settings)["model"], "opus", "--force kept the edit");
    assert!(
        names(&text(&forced), &["model", "forced"]),
        "the report names the forced unit:\n{}",
        text(&forced)
    );

    set_model(&settings, "haiku");
    scratch.put(
        "project/henia.toml",
        "artifacts = [\"skills\", \"config\"]\n[harness.claude.statusline]\nfile = \"line.sh\"\n[harness.claude.config]\neffortLevel = \"high\"\n",
    );
    let released = scratch.ok(&install);
    assert_eq!(
        json(&settings)["model"],
        "haiku",
        "a released edit was removed"
    );
    assert!(
        names(&text(&released), &["model", "released"]),
        "the report names the released unit:\n{}",
        text(&released)
    );
}

#[test]
fn install_migrates_henia_go_units_on_first_use() {
    let scratch = Scratch::new("install-migrates-henia-go-units-on-first-use");
    let target = scratch.path("project/.claude");
    let settings = target.join("settings.json");
    scratch.put(
        "project/.henia/skills/own/SKILL.md",
        "---\nname: own\ndescription: Own.\n---\n\n# Own\n",
    );
    put(
        &settings,
        "{\n  \"model\": \"opus&<sonnet>\",\n  \"ratio\": 0.25\n}\n",
    );
    let records = scratch.path("project/.henia/state/install");
    put(
        &records.join("claude.json"),
        &format!(
            "{{\n  \"target\": \"{}\",\n  \"files\": {{}}\n}}",
            utf8(&target)
        ),
    );
    put(
        &records.join("claude.units.json"),
        &format!(
            "{{\n  \"{}\": {{\n    \"{{\\\"path\\\":[\\\"model\\\"]}}\": \"0b11aaaaafd320dbe3abfad36170d3d65b8f4eafc6fa9452214c77e62059551e\",\n    \"{{\\\"path\\\":[\\\"ratio\\\"]}}\": \"14be4b45f18e0d8c67b4f719b5144eee88497e413709d11d85b096d8e2346310\"\n  }}\n}}",
            utf8(&settings)
        ),
    );
    scratch.put(
        "project/henia.toml",
        "artifacts = [\"skills\", \"config\"]\n[harness.claude.config]\nmodel = \"haiku\"\n",
    );
    let installed = scratch.ok(&["install", "--harness", "claude"]);
    let doc = json(&settings);
    assert!(
        doc["model"] == "haiku" && doc["ratio"] == 0.25,
        "the unchanged unit is henia's, the edited one the user's: {doc}"
    );
    assert!(
        records.join("claude.units.json.migrated").is_file()
            && !records.join("claude.units.json").exists()
            && records.join("claude.meros.json").is_file(),
        "the units file is migrated: {:?}",
        entries(&records)
    );
    let report = text(&installed);
    assert!(
        names(&report, &[utf8(&settings), "migrated"]),
        "the report names the migrated file:\n{report}"
    );
    assert!(
        names(&report, &["ratio", "user-owned"]),
        "the report names the user-owned unit:\n{report}"
    );
}

#[test]
fn install_edits_commented_yaml_and_refuses_anchored_yaml() {
    let scratch = Scratch::new("install-edits-commented-yaml-and-refuses-anchored-yaml");
    let target = scratch.path("project/.omp");
    let yaml = target.join("config.yml");
    scratch.put(
        "project/.henia/skills/own/SKILL.md",
        "---\nname: own\ndescription: Own.\n---\n\n# Own\n",
    );
    scratch.put(
        "project/henia.toml",
        "artifacts = [\"skills\", \"config\"]\n[shared.mcp.github]\ncommand = \"gh-mcp\"\n[harness.omp.config]\nretry = { maxRetries = 3 }\n",
    );
    put(&yaml, "# mine\ntheme: dark\n");
    scratch.ok(&["install", "--harness", "omp"]);
    let edited = read(&yaml);
    assert!(
        edited.contains("# mine")
            && edited.contains("theme: dark")
            && edited.contains("maxRetries: 3"),
        "the commented file is edited with its comment kept:\n{edited}"
    );

    let anchored = "base: &b 1\nother: *b\n";
    put(&yaml, anchored);
    fs::remove_dir_all(target.join("skills")).unwrap_or_else(|err| panic!("skills: {err}"));
    fs::remove_file(target.join("mcp.json")).unwrap_or_else(|err| panic!("mcp.json: {err}"));
    for force in [false, true] {
        let mut args = vec!["install", "--harness", "omp"];
        if force {
            args.push("--force");
        }
        let refused = scratch.run(&scratch.project(), &args);
        assert!(
            failed(&refused) && names(&text(&refused), &[utf8(&yaml)]),
            "henia {}: the anchored file is a reported conflict: {:?}\n{}",
            args.join(" "),
            refused.status.code(),
            text(&refused)
        );
        assert_eq!(
            read(&yaml),
            anchored,
            "--force={force}: a refused file was written"
        );
        assert!(
            target.join("skills/own/SKILL.md").is_file(),
            "--force={force}: a refused file blocked the skills"
        );
        assert_eq!(
            json(&target.join("mcp.json"))["mcpServers"]["github"]["command"],
            "gh-mcp",
            "--force={force}: a refused file blocked the other config targets"
        );
    }
}

/// A forge repository that `--repo srnnkls/loqui` reaches offline: the
/// scratch HOME's git config rewrites github.com to a local directory.
fn forge(scratch: &Scratch) -> PathBuf {
    let forge = scratch.path("forge");
    let repo = forge.join("srnnkls/loqui");
    put(
        &repo.join("skills/style/SKILL.md"),
        "---\nname: style\ndescription: Style.\n---\n\n# Style\n\nVersion one.\n",
    );
    scratch.git(&repo, &["init", "-q", "-b", "main"]);
    scratch.git(&repo, &["add", "skills"]);
    scratch.git(&repo, &["commit", "-q", "-m", "one"]);
    std::os::unix::fs::symlink(&repo, forge.join("srnnkls/loqui.git"))
        .unwrap_or_else(|err| panic!("loqui.git: {err}"));
    scratch.put(
        "home/.gitconfig",
        &format!(
            "[url \"file://{}/\"]\n\tinsteadOf = https://github.com/\n",
            utf8(&forge)
        ),
    );
    repo
}

fn locked_commit(scratch: &Scratch) -> String {
    locked_commit_in(&scratch.path("project/henia.lock"))
        .unwrap_or_else(|| panic!("henia.lock locks no loqui"))
}

/// The commit the lock at `path` pins loqui to; `None` without one.
fn locked_commit_in(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let lock: toml::Table =
        toml::from_str(&text).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    lock.get("sources")?
        .as_array()?
        .iter()
        .find(|source| source["name"].as_str() == Some("loqui"))
        .and_then(|source| source["commit"].as_str())
        .map(str::to_owned)
}

fn declared(scratch: &Scratch) -> Option<toml::Value> {
    let manifest: toml::Table = toml::from_str(&read(&scratch.path("project/henia.toml")))
        .unwrap_or_else(|err| panic!("henia.toml: {err}"));
    manifest
        .get("dependencies")
        .and_then(|dependencies| dependencies.get("loqui"))
        .cloned()
}

#[test]
fn add_sync_update_and_rm_drive_phora_at_the_locked_commit() {
    let scratch = Scratch::new("add-sync-update-and-rm-drive-phora");
    let repo = forge(&scratch);
    let one = scratch.git(&repo, &["rev-parse", "HEAD"]);

    scratch.ok(&["add", "loqui", "--repo", "srnnkls/loqui", "--no-sync"]);
    let loqui = declared(&scratch).unwrap_or_else(|| panic!("add declared no loqui"));
    assert_eq!(loqui["repo"].as_str(), Some("srnnkls/loqui"), "{loqui}");

    let show = |want: &str| {
        let shown = stdout(&scratch.ok(&["show", "style"]));
        assert!(
            shown.contains(want),
            "henia show style, want {want:?}:\n{shown}"
        );
    };
    scratch.ok(&["sync", "--no-install"]);
    assert_eq!(
        locked_commit(&scratch),
        one,
        "sync locks the fetched commit"
    );
    show("Version one.");

    put(
        &repo.join("skills/style/SKILL.md"),
        "---\nname: style\ndescription: Style.\n---\n\n# Style\n\nVersion two.\n",
    );
    scratch.git(&repo, &["commit", "-q", "-am", "two"]);
    let two = scratch.git(&repo, &["rev-parse", "HEAD"]);
    fs::remove_dir_all(scratch.data().join("henia/packages"))
        .unwrap_or_else(|err| panic!("packages: {err}"));
    scratch.ok(&["sync", "--no-install"]);
    assert_eq!(locked_commit(&scratch), one, "sync moved the lock");
    show("Version one.");

    scratch.ok(&["update", "--no-install"]);
    assert_eq!(
        locked_commit(&scratch),
        two,
        "update locks the latest commit"
    );
    show("Version two.");

    scratch.ok(&["rm", "loqui", "--no-install"]);
    assert_eq!(declared(&scratch), None, "rm kept the dependency");
    let shown = stdout(&scratch.run(&scratch.project(), &["show", "style"]));
    assert!(
        !shown.contains("Version"),
        "rm kept the package in the library:\n{shown}"
    );
}

#[test]
fn checkouts_switch_to_a_lock_that_drops_a_deployed_file() {
    let scratch = Scratch::new("checkouts-switch-to-a-lock-that-drops-a-deployed-file");
    let pkg = scratch.path("pkg");
    put(
        &pkg.join("skills/pkg/SKILL.md"),
        "---\nname: pkg\ndescription: pkg.\n---\n",
    );
    put(&pkg.join("extra.txt"), "dropped later\n");
    scratch.git(&pkg, &["init", "-q", "-b", "main"]);
    scratch.git(&pkg, &["add", "skills", "extra.txt"]);
    scratch.git(&pkg, &["commit", "-q", "-m", "first"]);
    let manifest = format!(
        "[dependencies.pkg]\ngit = \"file://{}\"\nbranch = \"main\"\n",
        utf8(&pkg)
    );
    let checkout = |name: &str| scratch.path(name);
    for name in ["a", "b"] {
        put(&checkout(name).join("henia.toml"), &manifest);
    }
    let sync = |name: &str, command: &str| {
        let output = scratch.run(&checkout(name), &[command, "--no-install"]);
        assert_eq!(
            output.status.code(),
            Some(0),
            "{command} {name}:\n{}",
            text(&output)
        );
    };
    let lock = |name: &str| checkout(name).join("henia.lock");
    let copy_lock = |from: &str, to: &str| put(&lock(to), &read(&lock(from)));

    sync("a", "sync");
    copy_lock("a", "b");
    scratch.git(&pkg, &["rm", "-q", "extra.txt"]);
    scratch.git(&pkg, &["commit", "-q", "-m", "drop extra"]);
    sync("b", "update");
    copy_lock("b", "a");
    sync("a", "sync");

    let store_key = |name: &str| {
        let dir = checkout(name);
        let files = henia::library::wire::StoreFiles {
            manifest: read(&dir.join("henia.toml")),
            local_manifest: None,
            lock: Some(read(&lock(name))),
            local_lock: None,
        };
        match henia::library::store_key(henia::library::project_key(&dir), &files) {
            henia::deps::StoreKey::Project(key) => key.to_string(),
            henia::deps::StoreKey::Locked(key) => key.to_string(),
        }
    };
    let key = store_key("a");
    assert_eq!(
        key,
        store_key("b"),
        "checkouts on one lock use different stores"
    );
    assert!(
        !scratch
            .data()
            .join("henia/packages")
            .join(&key)
            .join("pkg/extra.txt")
            .exists(),
        "the store of the new lock still holds the dropped file"
    );
}

const OWN_SKILL: &str = "---\nname: own\ndescription: Own.\n---\n\n# Own\n";

#[test]
fn install_project_reads_install_tables_of_the_project_only() {
    let scratch = Scratch::new("install-project-reads-install-tables-of-the-project-only");
    scratch.put("project/.henia/skills/own/SKILL.md", OWN_SKILL);
    scratch.put("project/henia.toml", "[harness.claude]\n");
    let elsewhere = scratch.path("elsewhere");
    scratch.put(
        "home/config/henia/config.toml",
        &format!("[install.claude]\npath = \"{}\"\n", utf8(&elsewhere)),
    );
    scratch.ok(&["install", "--harness", "claude"]);
    assert!(
        scratch
            .path("project/.claude/skills/own/SKILL.md")
            .is_file(),
        "the project install skipped the project's .claude"
    );
    assert!(
        !elsewhere.exists(),
        "a project install went into the user's [install] path"
    );

    scratch.put(
        "home/config/henia/config.toml",
        "[install.claude]\nenabled = false\n",
    );
    scratch.ok(&["install"]);
    assert!(
        scratch
            .path("project/.claude/skills/own/SKILL.md")
            .is_file(),
        "the user's enabled = false uninstalled the project's harness"
    );
}

#[test]
fn build_with_config_layers_that_config_over_a_dependency_harness() {
    let scratch = Scratch::new("build-with-config-layers-that-config-over-a-dependency-harness");
    let dep = scratch.store().join("tropos");
    put(
        &dep.join("henia.toml"),
        "[harness.claude]\n[harness.claude.skills]\nstatic = ['pinned']\n",
    );
    put(
        &dep.join("skills/pinned/SKILL.md"),
        "---\nname: pinned\ndescription: Pinned skill.\n---\n\n# Pinned\n\nAsk {{ team }}.\n",
    );
    scratch.put(
        "project/henia.toml",
        "[harness.claude.variables]\nteam = 'main'\n",
    );
    let alt = scratch.put(
        "project/alt.toml",
        "[harness.claude.variables]\nteam = 'alt'\n",
    );
    let output = scratch.path("out");
    scratch.ok(&["build", "--config", utf8(&alt), "--output", utf8(&output)]);
    let pinned = read(&output.join("claude/skills/pinned/SKILL.md"));
    assert!(
        pinned.contains("Ask alt."),
        "the dependency harness took another config than the build's:\n{pinned}"
    );
}

#[test]
fn install_global_ignores_the_invoking_project() {
    let scratch = Scratch::new("install-global-ignores-the-invoking-project");
    let tropos = scratch.data().join("henia/packages/global/tropos");
    put(&tropos.join("henia.toml"), "[harness.claude]\n");
    put(&tropos.join("skills/own/SKILL.md"), OWN_SKILL);
    let target = scratch.path("claude");
    scratch.put(
        "home/config/henia/config.toml",
        &format!("[install.claude]\npath = \"{}\"\n", utf8(&target)),
    );
    scratch.put("project/henia.toml", "[harness.claude]\n");
    scratch.put(
        "project/.henia/harnesses/claude/transform.toml",
        "fields = 1\n",
    );
    scratch.ok(&["install", "--global"]);
    assert!(
        target.join("skills/own/SKILL.md").is_file(),
        "a global install read the invoking project's profile"
    );
}

#[test]
fn install_global_ignores_the_invoking_project_components() {
    let scratch = Scratch::new("install-global-ignores-the-invoking-project-components");
    let tropos = scratch.data().join("henia/packages/global/tropos");
    put(&tropos.join("henia.toml"), "[harness.claude]\n");
    put(
        &tropos.join("skills/own/SKILL.md"),
        "---\nname: own\ndescription: Own.\n---\n\n# Own\n\n:::head\nHead body.\n:::\n",
    );
    let target = scratch.path("claude");
    scratch.put(
        "home/config/henia/config.toml",
        &format!("[install.claude]\npath = \"{}\"\n", utf8(&target)),
    );
    scratch.put("project/henia.toml", "[harness.claude]\n");
    scratch.put(
        "project/.henia/components/head.md",
        "---\nform: container\nattributes:\n  title:\n    type: string\n    required: true\nbody:\n  kind: markdown\n---\n## {{ title }}\n\n::body\n",
    );
    let installed = scratch.run(&scratch.project(), &["install", "--global"]);
    assert_eq!(installed.status.code(), Some(0), "{}", text(&installed));
    let skill = read(&target.join("skills/own/SKILL.md"));
    assert!(
        skill.contains("Head body."),
        "a global install rendered with the invoking project's components:\n{skill}"
    );
}

#[test]
fn install_uninstalls_a_disabled_project_harness() {
    let scratch = Scratch::new("install-uninstalls-a-disabled-project-harness");
    let dep = scratch.store().join("tropos");
    put(
        &dep.join("henia.toml"),
        "[harness.mine]\nprofile = \"claude\"\n",
    );
    put(
        &dep.join("skills/pinned/SKILL.md"),
        "---\nname: pinned\ndescription: Pinned skill.\n---\n\n# Pinned\n",
    );
    scratch.put("project/.henia/skills/own/SKILL.md", OWN_SKILL);
    scratch.put("project/henia.toml", "[install.mine]\npath = \".mine\"\n");
    let borrowed = scratch.run(&scratch.project(), &["install"]);
    assert!(
        failed(&borrowed) && stderr(&borrowed).contains("produces no mine harness"),
        "a dependency's harness table reached the project install: {:?}\n{}",
        borrowed.status.code(),
        text(&borrowed)
    );

    scratch.put(
        "project/henia.toml",
        "[harness.mine]\nprofile = \"claude\"\n[install.mine]\npath = \".mine\"\n",
    );
    scratch.ok(&["install"]);
    let own = scratch.path("project/.mine/skills/own/SKILL.md");
    assert!(own.is_file(), "the project's harness did not install");

    scratch.put(
        "project/henia.toml",
        "[harness.mine]\nprofile = \"claude\"\n[install.mine]\nenabled = false\n",
    );
    let disabled = scratch.ok(&["install"]);
    assert!(
        !own.exists(),
        "a disabled harness kept its files:\n{}",
        text(&disabled)
    );
}

#[test]
fn install_global_finds_cleaned_harness_homes() {
    let scratch = Scratch::new("install-global-finds-cleaned-harness-homes");
    let tropos = scratch.data().join("henia/packages/global/tropos");
    put(&tropos.join("henia.toml"), "[harness.codex]\n");
    put(&tropos.join("skills/own/SKILL.md"), OWN_SKILL);
    let codex = scratch.home().join("codex");
    fs::create_dir_all(&codex).unwrap_or_else(|err| panic!("codex: {err}"));
    let installed = scratch.run_with(
        &scratch.project(),
        &["install", "--global"],
        &[("CODEX_HOME", "~/cx/../codex")],
    );
    assert_eq!(installed.status.code(), Some(0), "{}", text(&installed));
    assert!(
        codex.join("skills/own/SKILL.md").is_file(),
        "the codex home named through `..` was skipped:\n{}",
        text(&installed)
    );
}

#[test]
fn install_prints_each_build_warning_once() {
    let scratch = Scratch::new("install-prints-each-build-warning-once");
    scratch.put("project/.henia/skills/own/SKILL.md", OWN_SKILL);
    scratch.put(
        "project/henia.toml",
        "artifacts = [\"skills\", \"config\"]\n[harness.codex.config]\nbogus = 1\n",
    );
    let installed = scratch.ok(&["install", "--harness", "codex"]);
    let warnings = stderr(&installed)
        .lines()
        .filter(|line| line.contains("config file config.toml"))
        .count();
    assert_eq!(warnings, 1, "{}", text(&installed));
}

#[test]
fn install_reports_the_migration_before_a_conflict() {
    let scratch = Scratch::new("install-reports-the-migration-before-a-conflict");
    let target = scratch.path("project/.claude");
    let settings = target.join("settings.json");
    scratch.put("project/.henia/skills/own/SKILL.md", OWN_SKILL);
    put(&target.join("skills/own/SKILL.md"), "# Mine\n");
    put(
        &settings,
        "{\n  \"model\": \"opus&<sonnet>\",\n  \"ratio\": 0.25\n}\n",
    );
    let records = scratch.path("project/.henia/state/install");
    put(
        &records.join("claude.json"),
        &format!(
            "{{\n  \"target\": \"{}\",\n  \"files\": {{}}\n}}",
            utf8(&target)
        ),
    );
    put(
        &records.join("claude.units.json"),
        &format!(
            "{{\n  \"{}\": {{\n    \"{{\\\"path\\\":[\\\"model\\\"]}}\": \"0b11aaaaafd320dbe3abfad36170d3d65b8f4eafc6fa9452214c77e62059551e\",\n    \"{{\\\"path\\\":[\\\"ratio\\\"]}}\": \"14be4b45f18e0d8c67b4f719b5144eee88497e413709d11d85b096d8e2346310\"\n  }}\n}}",
            utf8(&settings)
        ),
    );
    scratch.put(
        "project/henia.toml",
        "artifacts = [\"skills\", \"config\"]\n[harness.claude.config]\nmodel = \"haiku\"\n",
    );
    let conflict = scratch.run(&scratch.project(), &["install", "--harness", "claude"]);
    assert!(
        failed(&conflict),
        "a conflict exits non-zero: {:?}\n{}",
        conflict.status.code(),
        text(&conflict)
    );
    let report = text(&conflict);
    assert!(
        names(&report, &[utf8(&settings), "migrated"]) && names(&report, &["ratio", "user-owned"]),
        "the conflicting install hides its report:\n{report}"
    );
}

#[test]
fn build_fails_on_a_missing_statusline_file() {
    let scratch = Scratch::new("build-fails-on-a-missing-statusline-file");
    scratch.put("project/.henia/skills/own/SKILL.md", OWN_SKILL);
    scratch.put(
        "project/henia.toml",
        "artifacts = [\"skills\", \"config\"]\n[harness.claude.statusline]\nfile = \"missing.sh\"\n",
    );
    let built = scratch.run(&scratch.project(), &["build"]);
    assert!(
        failed(&built),
        "a missing statusline file built: {:?}\n{}",
        built.status.code(),
        text(&built)
    );
    assert!(
        stderr(&built).contains("claude") && stderr(&built).contains("statusline.file"),
        "the error does not name the statusline file: {}",
        stderr(&built)
    );
    assert!(
        !scratch
            .path("project/.henia/build/claude/settings.json")
            .exists(),
        "settings point at a statusline that is never written"
    );
}

#[test]
fn build_keeps_code_literal_in_body_templates() {
    let scratch = Scratch::new("build-keeps-code-literal-in-body-templates");
    scratch.put(
        "project/skills/code/SKILL.md",
        "---\nname: code\ndescription: Code.\nhenia:\n  variables:\n    x: Valued.\n---\n\n# Code\n\nValue {{ x }}.\n\n    {{ nowhere }}\n\n- item\n\n  ~~~\n  {{ nowhere }}\n  ~~~\n\nSpan `{% endraw %}` here.\n",
    );
    scratch.put("project/henia.toml", "[harness.claude]\n");
    let output = scratch.path("out");
    scratch.ok(&["build", "--output", utf8(&output)]);
    let code = read(&output.join("claude/skills/code/SKILL.md"));
    assert!(
        code.contains("Value Valued.")
            && code.matches("{{ nowhere }}").count() == 2
            && code.contains("`{% endraw %}`"),
        "code changed under the body template:\n{code}"
    );
}

#[test]
fn sync_global_reads_and_locks_in_the_henia_config_dir() {
    let scratch = Scratch::new("sync-global-reads-and-locks-in-the-henia-config-dir");
    let repo = forge(&scratch);
    let commit = scratch.git(&repo, &["rev-parse", "HEAD"]);
    let user = scratch.path("dotfiles/henia");
    let stale = "[dependencies.stale]\nrepo = \"srnnkls/stale\"\n";
    put(&user.join("henia.toml"), stale);
    let vars = [("HENIA_CONFIG_DIR", utf8(&user))];
    let added = scratch.run_with(
        &scratch.project(),
        &[
            "add",
            "loqui",
            "--repo",
            "srnnkls/loqui",
            "--global",
            "--no-sync",
        ],
        &vars,
    );
    assert_eq!(added.status.code(), Some(0), "{}", text(&added));
    assert!(
        fs::read_to_string(user.join("config.toml"))
            .is_ok_and(|manifest| manifest.contains("[dependencies.loqui]")),
        "add --global did not declare loqui in the user config.toml:\n{}",
        text(&added)
    );
    assert_eq!(
        read(&user.join("henia.toml")),
        stale,
        "add --global edited the user henia.toml"
    );
    let synced = scratch.run_with(
        &scratch.project(),
        &["sync", "--global", "--no-install"],
        &vars,
    );
    assert_eq!(
        locked_commit_in(&user.join("henia.lock")),
        Some(commit),
        "sync --global did not lock the user config.toml in henia.lock:\n{}",
        text(&synced)
    );
    assert!(
        !user.join("config.lock").exists(),
        "sync --global wrote a config.lock"
    );
    assert!(
        !scratch.path("home/config/henia/henia.lock").exists(),
        "sync --global wrote the lock under XDG_CONFIG_HOME"
    );
}

#[test]
fn build_loads_the_user_config_from_the_henia_config_dir() {
    let scratch = Scratch::new("build-loads-the-user-config-from-the-henia-config-dir");
    let user = scratch.path("dotfiles/henia");
    let target = scratch.path("mine-home");
    put(
        &user.join("config.toml"),
        &format!(
            "[harness.mine]\nprofile = \"custom\"\n[harness.mine.variables]\nteam = \"dotfiles\"\n[install.mine]\npath = \"{}\"\n",
            utf8(&target)
        ),
    );
    put(
        &user.join("config.local.toml"),
        "[harness.mine.variables]\nlead = \"local\"\n",
    );
    put(
        &user.join("henia.local.toml"),
        "[harness.mine.variables]\nlead = \"stale\"\n",
    );
    put(
        &user.join("components/note.md"),
        "---\nform: leaf\nbody:\n  kind: none\n---\nA user note.\n",
    );
    put(
        &user.join("harnesses/custom/transform.toml"),
        "[skill]\nfields = [\"name\", \"description\"]\n",
    );
    scratch.put(
        "home/config/henia/config.toml",
        "[harness.mine.variables]\nteam = \"xdg\"\n",
    );
    scratch.put(
        "project/henia.toml",
        "[harness.mine]\nprofile = \"custom\"\n",
    );
    let body = "# Own\n\nAsk {% if team is defined %}{{ team }}{% else %}nobody{% endif %} and {% if lead is defined %}{{ lead }}{% else %}nobody{% endif %}.\n\n::include{component=\"note\"}\n";
    scratch.put(
        "project/.henia/skills/own/SKILL.md",
        &format!("---\nname: own\ndescription: Own.\nlicense: MIT\n---\n\n{body}"),
    );
    put(
        &scratch
            .data()
            .join("henia/packages/global/tropos/skills/global/SKILL.md"),
        &format!("---\nname: global\ndescription: Global.\nlicense: MIT\n---\n\n{body}"),
    );
    let output = scratch.path("out");
    let vars = [("HENIA_CONFIG_DIR", utf8(&user))];
    let built = scratch.run_with(
        &scratch.project(),
        &["build", "--output", utf8(&output)],
        &vars,
    );
    assert_eq!(
        built.status.code(),
        Some(0),
        "the user layers did not load from HENIA_CONFIG_DIR:\n{}",
        text(&built)
    );
    let skill = read(&output.join("mine/skills/own/SKILL.md"));
    assert!(
        skill.contains("Ask nobody and nobody."),
        "the user harness tables reached a project build:\n{skill}"
    );
    assert!(
        skill.contains("A user note."),
        "the user component did not load from HENIA_CONFIG_DIR:\n{skill}"
    );
    assert!(
        !skill.contains("license:"),
        "the user profile did not load from HENIA_CONFIG_DIR:\n{skill}"
    );
    let installed = scratch.run_with(&scratch.project(), &["install", "--global"], &vars);
    assert_eq!(installed.status.code(), Some(0), "{}", text(&installed));
    let global = target.join("skills/global/SKILL.md");
    assert!(
        global.is_file(),
        "the [install.mine] path of the user config.toml did not reach the global install:\n{}",
        text(&installed)
    );
    let global = read(&global);
    assert!(
        global.contains("Ask dotfiles and local."),
        "the user config.toml and config.local.toml did not reach the global install from HENIA_CONFIG_DIR:\n{global}"
    );
    assert!(
        !global.contains("license:"),
        "the user profile did not reach the global install:\n{global}"
    );
}

fn global_pi_omp(scratch: &Scratch, manifest: &str) {
    let tropos = scratch.data().join("henia/packages/global/tropos");
    put(
        &tropos.join("henia.toml"),
        &format!(
            "{manifest}[harness.pi]\nprofile = \"pi-omp\"\n[harness.omp]\nprofile = \"pi-omp\"\n"
        ),
    );
    put(
        &tropos.join(".henia/harnesses/pi-omp/transform.toml"),
        "[skill]\nfields = [\"name\", \"description\"]\n",
    );
    put(
        &tropos.join("skills/own/SKILL.md"),
        "---\nname: own\ndescription: Own.\nlicense: MIT\n---\n\n# Own\n",
    );
    for home in [".pi/agent", ".omp/agent"] {
        fs::create_dir_all(scratch.home().join(home)).unwrap_or_else(|err| panic!("{home}: {err}"));
    }
}

#[test]
fn install_global_writes_the_user_pi_config_beside_a_package_pi_profile() {
    for (name, manifest) in [
        (
            "install-global-user-pi-config-offered",
            "[package]\nprofiles = [\"pi-omp\"]\n",
        ),
        ("install-global-user-pi-config-unoffered", ""),
    ] {
        let scratch = Scratch::new(name);
        global_pi_omp(&scratch, manifest);
        scratch.put(
            "home/config/henia/config.toml",
            "artifacts = [\"skills\", \"config\"]\n[harness.pi.config]\npackages = [\"npm:pi-extra\"]\n",
        );
        let installed = scratch.run(&scratch.project(), &["install", "--global"]);
        assert_eq!(
            installed.status.code(),
            Some(0),
            "{name}:\n{}",
            text(&installed)
        );
        let settings = json(&scratch.home().join(".pi/agent/settings.json"));
        assert_eq!(
            settings["packages"],
            serde_json::json!(["npm:pi-extra"]),
            "{name}: the user's pi config: {settings}"
        );
    }
}

#[test]
fn install_global_writes_each_harness_config_file_through_a_shared_offered_profile() {
    let scratch = Scratch::new("install-global-shared-offered-profile");
    global_pi_omp(&scratch, "[package]\nprofiles = [\"pi-omp\"]\n");
    scratch.put(
        "home/config/henia/config.toml",
        "artifacts = [\"skills\", \"config\"]\n[harness.pi]\nprofile = \"tropos:pi-omp\"\n[harness.pi.config]\ntheme = \"dark\"\n[harness.omp]\nprofile = \"tropos:pi-omp\"\n[harness.omp.config]\ntheme = \"light\"\n",
    );
    let installed = scratch.run(&scratch.project(), &["install", "--global"]);
    assert_eq!(installed.status.code(), Some(0), "{}", text(&installed));
    let settings = json(&scratch.home().join(".pi/agent/settings.json"));
    assert_eq!(settings["theme"], "dark", "pi's settings.json: {settings}");
    let config = read(&scratch.home().join(".omp/agent/config.yml"));
    assert!(
        config.lines().any(|line| line == "theme: light"),
        "omp's config.yml:\n{config}"
    );
    for home in [".pi/agent", ".omp/agent"] {
        let skill = read(&scratch.home().join(home).join("skills/own/SKILL.md"));
        assert!(
            !skill.contains("license:"),
            "{home}: the offered profile did not transform the skill:\n{skill}"
        );
    }
}

fn offered_files(name: &str, offer: &str) -> Scratch {
    let scratch = Scratch::new(name);
    offered_package(&scratch.store().join("tropos"), offer);
    scratch
}

fn offered_package(tropos: &Path, offer: &str) {
    put(
        &tropos.join("henia.toml"),
        &format!("[package]\nfiles = [\"{offer}\"]\n"),
    );
    put(
        &tropos.join("instructions/AGENTS.md"),
        "# Instructions\n\nUse :$lib.\n",
    );
    put(&tropos.join("secret.md"), "# Secret\n");
    put(
        &tropos.join("skills/lib/SKILL.md"),
        "---\nname: lib\ndescription: Lib.\n---\n\n# Lib\n",
    );
}

#[test]
fn build_sources_an_offered_package_file() {
    for (name, offer) in [
        ("build-sources-an-offered-file", "instructions/AGENTS.md"),
        (
            "build-sources-a-file-of-an-offered-directory",
            "instructions/",
        ),
    ] {
        let scratch = offered_files(name, offer);
        scratch.put(
            "project/henia.toml",
            "[harness.claude.files]\n\"CLAUDE.md\" = { package = \"tropos\", source = \"instructions/AGENTS.md\" }\n",
        );
        let output = scratch.path("out");
        let built = scratch.run(&scratch.project(), &["build", "--output", utf8(&output)]);
        assert_eq!(built.status.code(), Some(0), "{name}:\n{}", text(&built));
        assert_eq!(
            read(&output.join("claude/CLAUDE.md")),
            "# Instructions\n\nUse `/lib`.\n",
            "{name}: the package's file renders as the harness file"
        );
    }
}

#[test]
fn build_refuses_a_package_file_the_package_does_not_offer() {
    let scratch = offered_files("build-refuses-an-unoffered-file", "instructions/AGENTS.md");
    scratch.put(
        "project/henia.toml",
        "[harness.claude.files]\n\"CLAUDE.md\" = { package = \"tropos\", source = \"secret.md\" }\n",
    );
    let output = scratch.path("out");
    let built = scratch.run(&scratch.project(), &["build", "--output", utf8(&output)]);
    assert!(
        failed(&built) && stderr(&built).contains("secret.md"),
        "an unoffered package file built: {:?}\n{}",
        built.status.code(),
        text(&built)
    );
    assert!(
        !output.join("claude/CLAUDE.md").exists(),
        "the unoffered file was written"
    );
}

#[test]
fn build_names_offered_package_profiles() {
    let scratch = Scratch::new("build-names-offered-package-profiles");
    let tropos = scratch.store().join("tropos");
    put(
        &tropos.join("henia.toml"),
        "[package]\nprofiles = [\"terse\"]\n",
    );
    for profile in ["terse", "hidden"] {
        put(
            &tropos.join(format!(".henia/harnesses/{profile}/transform.toml")),
            "[skill]\nfields = [\"name\", \"description\"]\n",
        );
    }
    scratch.put(
        "project/.henia/skills/own/SKILL.md",
        "---\nname: own\ndescription: Own.\nlicense: MIT\n---\n\n# Own\n",
    );
    let output = scratch.path("out");
    let build = |profile: &str| {
        scratch.put(
            "project/henia.toml",
            &format!("[harness.claude]\nprofile = \"{profile}\"\n"),
        );
        scratch.run(&scratch.project(), &["build", "--output", utf8(&output)])
    };

    let offered = build("tropos:terse");
    assert_eq!(offered.status.code(), Some(0), "{}", text(&offered));
    let skill = read(&output.join("claude/skills/own/SKILL.md"));
    assert!(
        !skill.contains("license:"),
        "the offered profile did not transform the skill:\n{skill}"
    );
    for (profile, named, why) in [
        (
            "tropos:hidden",
            "hidden",
            "a profile the package does not offer",
        ),
        ("terse", "terse", "an unqualified name of a package profile"),
    ] {
        let refused = build(profile);
        assert!(
            failed(&refused) && stderr(&refused).contains(named),
            "{why} resolved: {:?}\n{}",
            refused.status.code(),
            text(&refused)
        );
    }
}

#[test]
fn install_project_reads_no_user_harness_table_and_writes_under_the_project_only() {
    let scratch = Scratch::new("install-project-reads-no-user-harness-table");
    scratch.put("project/.henia/skills/own/SKILL.md", OWN_SKILL);
    scratch.put(
        "project/henia.toml",
        "[harness.claude]\nartifacts = [\"skills\", \"config\"]\n[harness.claude.config]\neffortLevel = \"low\"\n",
    );
    scratch.put("home/config/henia/AGENTS.md", "# User instructions\n");
    scratch.put(
        "home/config/henia/config.toml",
        "artifacts = [\"skills\", \"config\"]\n[harness.claude.config]\nmodel = \"opus\"\n[harness.claude.files]\n\"CLAUDE.md\" = { source = \"AGENTS.md\" }\n[harness.codex]\n",
    );
    for home in [".claude", ".codex"] {
        fs::create_dir_all(scratch.home().join(home)).unwrap_or_else(|err| panic!("{home}: {err}"));
    }
    scratch.ok(&["install"]);
    let settings = json(&scratch.path("project/.claude/settings.json"));
    assert!(
        settings.get("model").is_none() && settings["effortLevel"] == "low",
        "the user's harness config reached the project install: {settings}"
    );
    assert!(
        !scratch.path("project/.claude/CLAUDE.md").exists(),
        "the user's harness file reached the project install"
    );
    assert!(
        !scratch.path("project/.codex").exists(),
        "the user's harness selection reached the project install"
    );
    for home in [".claude", ".codex"] {
        assert_eq!(
            entries(&scratch.home().join(home)),
            Vec::<String>::new(),
            "a project install wrote under ~/{home}"
        );
    }
}

#[test]
fn install_global_targets_the_user_harnesses_else_the_presets() {
    let scratch = Scratch::new("install-global-targets-the-user-harnesses");
    let tropos = scratch.data().join("henia/packages/global/tropos");
    put(&tropos.join("henia.toml"), "[harness.claude]\n");
    put(&tropos.join("skills/own/SKILL.md"), OWN_SKILL);
    for home in [".claude", ".codex"] {
        fs::create_dir_all(scratch.home().join(home)).unwrap_or_else(|err| panic!("{home}: {err}"));
    }
    let installed = |home: &str| {
        scratch
            .home()
            .join(home)
            .join("skills/own/SKILL.md")
            .is_file()
    };

    scratch.put("home/config/henia/config.toml", "[harness.codex]\n");
    scratch.ok(&["install", "--global"]);
    assert_eq!(
        (installed(".claude"), installed(".codex")),
        (false, true),
        "the user config names codex alone; the package's claude table selects nothing"
    );

    scratch.put("home/config/henia/config.toml", "");
    scratch.ok(&["install", "--global"]);
    assert_eq!(
        (installed(".claude"), installed(".codex")),
        (true, true),
        "a user config naming no harness installs the presets"
    );
}

#[test]
fn build_expands_a_package_components_without_a_henia_toml() {
    let scratch = Scratch::new("build-expands-package-components-without-config");
    let dep = scratch.store().join("dep");
    put(
        &dep.join(".henia/components/intro.md"),
        "---\nform: leaf\nbody:\n  kind: none\n---\nDependency intro.\n",
    );
    put(
        &dep.join("skills/dep/SKILL.md"),
        "---\nname: dep\ndescription: Dep.\n---\n\n# Dep\n\n::intro\n",
    );
    scratch.put("project/henia.toml", "[harness.claude]\n");
    let output = scratch.path("out");
    let built = scratch.run(&scratch.project(), &["build", "--output", utf8(&output)]);
    assert_eq!(built.status.code(), Some(0), "{}", text(&built));
    let skill = read(&output.join("claude/skills/dep/SKILL.md"));
    assert!(
        skill.contains("Dependency intro."),
        "the package's own component did not expand its skill:\n{skill}"
    );
}

#[test]
fn build_loads_the_artifacts_a_package_offers() {
    for (name, manifest, agent) in [
        (
            "package-offers-skills-only",
            Some("[package]\nartifacts = [\"skills\"]\n"),
            false,
        ),
        (
            "package-without-a-package-table",
            Some("[harness.codex]\n"),
            true,
        ),
        ("package-without-a-henia-toml", None, true),
    ] {
        let scratch = Scratch::new(name);
        let dep = scratch.store().join("dep");
        if let Some(manifest) = manifest {
            put(&dep.join("henia.toml"), manifest);
        }
        put(
            &dep.join("skills/lib/SKILL.md"),
            "---\nname: lib\ndescription: Lib.\n---\n\n# Lib\n",
        );
        put(
            &dep.join("agents/helper.md"),
            "---\nname: helper\ndescription: Helper agent.\n---\n\nHelp.\n",
        );
        scratch.put(
            "project/henia.toml",
            "artifacts = [\"skills\", \"agents\"]\n[harness.claude]\nartifacts = [\"skills\", \"agents\"]\n",
        );
        let output = scratch.path("out");
        let built = scratch.run(&scratch.project(), &["build", "--output", utf8(&output)]);
        assert_eq!(built.status.code(), Some(0), "{name}:\n{}", text(&built));
        assert!(
            output.join("claude/skills/lib/SKILL.md").is_file(),
            "{name}: the package's skill did not build"
        );
        assert_eq!(
            output.join("claude/agents/helper/AGENT.md").is_file(),
            agent,
            "{name}: the package's agent built"
        );
    }
}

#[test]
fn build_sources_a_file_of_a_package_without_documents() {
    for (name, manifest, skill) in [
        (
            "package-offering-only-files",
            "[package]\nfiles = [\"AGENTS.md\"]\n",
            false,
        ),
        (
            "package-offering-no-artifacts",
            "[package]\nartifacts = []\nfiles = [\"AGENTS.md\"]\n",
            true,
        ),
    ] {
        let scratch = Scratch::new(name);
        let instr = scratch.store().join("instr");
        put(&instr.join("henia.toml"), manifest);
        put(&instr.join("AGENTS.md"), "# Instructions\n");
        if skill {
            put(&instr.join("skills/lib/SKILL.md"), OWN_SKILL);
        }
        scratch.put(
            "project/henia.toml",
            "[harness.claude.files]\n\"CLAUDE.md\" = { package = \"instr\", source = \"AGENTS.md\" }\n",
        );
        let output = scratch.path("out");
        let built = scratch.run(&scratch.project(), &["build", "--output", utf8(&output)]);
        assert_eq!(built.status.code(), Some(0), "{name}:\n{}", text(&built));
        assert_eq!(
            read(&output.join("claude/CLAUDE.md")),
            "# Instructions\n",
            "{name}: the package's offered file"
        );
    }
}

#[test]
fn build_reads_only_the_package_section_of_a_dependency_manifest() {
    for (name, local) in [
        (
            "package-harness-type-error",
            "[harness.claude]\nstrict = \"yes\"\n",
        ),
        ("package-lint-unknown-key", "[lint]\nmystery = 1\n"),
        ("package-top-level-unknown-key", "mystery = 1\n"),
    ] {
        let scratch = Scratch::new(name);
        let dep = scratch.store().join("dep");
        put(
            &dep.join("henia.toml"),
            &format!("[package]\nartifacts = [\"skills\"]\nfiles = [\"AGENTS.md\"]\n\n{local}"),
        );
        put(&dep.join("AGENTS.md"), "# Instructions\n");
        put(
            &dep.join("skills/lib/SKILL.md"),
            "---\nname: lib\ndescription: Lib.\n---\n\n# Lib\n",
        );
        put(
            &dep.join("agents/helper.md"),
            "---\nname: helper\ndescription: Helper agent.\n---\n\nHelp.\n",
        );
        scratch.put(
            "project/henia.toml",
            "artifacts = [\"skills\", \"agents\"]\n[harness.claude]\nartifacts = [\"skills\", \"agents\"]\n[harness.claude.files]\n\"CLAUDE.md\" = { package = \"dep\", source = \"AGENTS.md\" }\n",
        );
        let output = scratch.path("out");
        let built = scratch.run(&scratch.project(), &["build", "--output", utf8(&output)]);
        assert_eq!(built.status.code(), Some(0), "{name}:\n{}", text(&built));
        assert_eq!(
            read(&output.join("claude/CLAUDE.md")),
            "# Instructions\n",
            "{name}: the package's offered file"
        );
        assert!(
            !output.join("claude/agents/helper/AGENT.md").exists(),
            "{name}: the package's own config widened what its [package] offers"
        );
    }
}

#[test]
fn install_global_renders_support_files_under_the_user_config() {
    let scratch = Scratch::new("install-global-support-files-under-the-user-config");
    let gp = scratch.data().join("henia/packages/global/gp");
    put(
        &gp.join("skills/core/SKILL.md"),
        "---\nname: core\ndescription: Core.\nhenia:\n  slots:\n    core.style:\n---\n\n# Core\n\n:slot[core.style]\n",
    );
    put(
        &gp.join("skills/a/SKILL.md"),
        "---\nname: a\ndescription: A.\nhenia:\n  provides:\n    core.style:\n---\n\nUse :$b.\n",
    );
    put(
        &gp.join("skills/b/SKILL.md"),
        "---\nname: b\ndescription: B.\n---\n\n# B\n",
    );
    scratch.put(
        "home/config/henia/inst.md",
        "Direct :$b.\n\n:slot[core.style]{.inline}\n",
    );
    let files = "[harness.claude.files]\n\"CLAUDE.md\" = { source = \"inst.md\" }\n";
    fs::create_dir_all(scratch.home().join(".claude"))
        .unwrap_or_else(|err| panic!(".claude: {err}"));
    let installed = || {
        let output = scratch.run(&scratch.project(), &["install", "--global"]);
        assert_eq!(output.status.code(), Some(0), "{}", text(&output));
        read(&scratch.home().join(".claude/CLAUDE.md"))
    };

    scratch.put("home/config/henia/config.toml", files);
    let rendered = installed();
    assert!(
        rendered.contains("Direct `/b`.") && rendered.contains("Use `/b`."),
        "the inlined provider did not render under the user's claude table:\n{rendered}"
    );

    scratch.put(
        "home/config/henia/config.toml",
        &format!("{files}[slots.\"core.style\"]\ndisable = [\"gp:a\"]\n"),
    );
    let rendered = installed();
    assert!(
        !rendered.contains("Use "),
        "the user's [slots] disable did not reach the support file:\n{rendered}"
    );
}

#[test]
fn build_refuses_an_offered_file_that_links_out_of_its_offer() {
    for (name, target) in [
        ("offered-file-links-out-of-the-directory", "../secret.md"),
        ("offered-file-links-out-of-the-package", "outside"),
    ] {
        let scratch = offered_files(name, "instructions/");
        let outside = scratch.put("outside.md", "# Outside\n");
        let link = scratch.store().join("tropos/instructions/link.md");
        let target = if target == "outside" {
            outside
        } else {
            PathBuf::from(target)
        };
        std::os::unix::fs::symlink(&target, &link)
            .unwrap_or_else(|err| panic!("{}: {err}", link.display()));
        scratch.put(
            "project/henia.toml",
            "[harness.claude.files]\n\"CLAUDE.md\" = { package = \"tropos\", source = \"instructions/link.md\" }\n",
        );
        let output = scratch.path("out");
        let built = scratch.run(&scratch.project(), &["build", "--output", utf8(&output)]);
        assert!(
            failed(&built) && stderr(&built).contains("instructions/link.md"),
            "{name}: a linked source built: {:?}\n{}",
            built.status.code(),
            text(&built)
        );
        assert!(
            !output.join("claude/CLAUDE.md").exists(),
            "{name}: the link's target was written"
        );
    }
}

/// [`offered_files`] for a `tropos` linked from its working tree `work/tropos`,
/// synced, with `CLAUDE.md` sourced from its `source`.
fn linked_offered_files(name: &str, source: &str) -> Scratch {
    let scratch = Scratch::new(name);
    let work = scratch.path("work/tropos");
    offered_package(&work, "instructions/");
    scratch.put(
        "project/henia.toml",
        &format!(
            "[dependencies.tropos]\npath = \"{}\"\nlink = true\n\n[harness.claude.files]\n\"CLAUDE.md\" = {{ package = \"tropos\", source = \"{source}\" }}\n",
            utf8(&work)
        ),
    );
    scratch.ok(&["sync", "--no-install"]);
    let stored = scratch.store().join("tropos/instructions");
    assert!(
        fs::symlink_metadata(&stored).is_ok_and(|meta| meta.file_type().is_symlink()),
        "{name}: {} is not a link into the working tree",
        stored.display()
    );
    scratch
}

#[test]
fn build_sources_an_offered_file_of_a_linked_dependency() {
    let scratch = linked_offered_files(
        "build-sources-an-offered-file-of-a-linked-dependency",
        "instructions/AGENTS.md",
    );
    let output = scratch.path("out");
    let built = scratch.run(&scratch.project(), &["build", "--output", utf8(&output)]);
    assert_eq!(built.status.code(), Some(0), "{}", text(&built));
    assert_eq!(
        read(&output.join("claude/CLAUDE.md")),
        "# Instructions\n\nUse `/lib`.\n",
        "the linked package's file renders as the harness file"
    );
}

#[test]
fn build_refuses_a_linked_dependency_file_that_links_out_of_its_offer() {
    for (name, target) in [
        ("linked-file-links-out-of-the-directory", "../secret.md"),
        ("linked-file-links-out-of-the-working-tree", "outside"),
    ] {
        let scratch = linked_offered_files(name, "instructions/link.md");
        let outside = scratch.put("outside.md", "# Outside\n");
        let link = scratch.path("work/tropos/instructions/link.md");
        let target = if target == "outside" {
            outside
        } else {
            PathBuf::from(target)
        };
        std::os::unix::fs::symlink(&target, &link)
            .unwrap_or_else(|err| panic!("{}: {err}", link.display()));
        let output = scratch.path("out");
        let built = scratch.run(&scratch.project(), &["build", "--output", utf8(&output)]);
        assert!(
            failed(&built) && stderr(&built).contains("instructions/link.md"),
            "{name}: a linked source built: {:?}\n{}",
            built.status.code(),
            text(&built)
        );
        assert!(
            !output.join("claude/CLAUDE.md").exists(),
            "{name}: the link's target was written"
        );
    }
}

#[test]
fn install_project_refuses_a_path_outside_the_project() {
    for (name, path, outside, needle) in [
        (
            "install-path-home",
            "~/agents-home",
            "home/agents-home",
            "agents-home",
        ),
        ("install-path-absolute", "", "outside-abs", "outside-abs"),
        (
            "install-path-dots",
            "../outside-dots",
            "outside-dots",
            "outside-dots",
        ),
        ("install-path-link", "escape", "escape-target", "escape"),
    ] {
        let scratch = Scratch::new(name);
        scratch.put("project/.henia/skills/own/SKILL.md", OWN_SKILL);
        let outside = scratch.path(outside);
        let path = if path.is_empty() {
            utf8(&outside).to_owned()
        } else {
            path.to_owned()
        };
        if name == "install-path-link" {
            fs::create_dir_all(&outside).unwrap_or_else(|err| panic!("{name}: {err}"));
            std::os::unix::fs::symlink(&outside, scratch.project().join(&path))
                .unwrap_or_else(|err| panic!("{name}: {err}"));
        }
        scratch.put(
            "project/henia.toml",
            &format!("[harness.claude]\n[install.claude]\npath = \"{path}\"\n"),
        );
        let installed = scratch.run(&scratch.project(), &["install"]);
        assert!(
            failed(&installed) && names(&stderr(&installed), &["claude", needle]),
            "{name}: a project install to {path:?} ran: {:?}\n{}",
            installed.status.code(),
            text(&installed)
        );
        assert!(
            !outside.exists() || entries(&outside).is_empty(),
            "{name}: a project install wrote under {}",
            outside.display()
        );
    }
}

#[test]
fn only_install_global_sources_a_global_package_file() {
    let scratch = Scratch::new("only-install-global-sources-a-global-package-file");
    let tropos = scratch.data().join("henia/packages/global/tropos");
    put(
        &tropos.join("henia.toml"),
        "[package]\nfiles = [\"AGENTS.md\"]\n",
    );
    put(&tropos.join("AGENTS.md"), "# Instructions\n");
    put(&tropos.join("skills/own/SKILL.md"), OWN_SKILL);
    let files = "[harness.claude.files]\n\"CLAUDE.md\" = { package = \"tropos\", source = \"AGENTS.md\" }\n";
    fs::create_dir_all(scratch.home().join(".claude"))
        .unwrap_or_else(|err| panic!(".claude: {err}"));

    scratch.put("home/config/henia/config.toml", files);
    scratch.ok(&["install", "--global"]);
    assert_eq!(
        read(&scratch.home().join(".claude/CLAUDE.md")),
        "# Instructions\n",
        "install --global sources the global package's file"
    );

    scratch.put("project/henia.toml", files);
    scratch.put("project/.henia/skills/own/SKILL.md", OWN_SKILL);
    let output = scratch.path("out");
    let built = scratch.run(&scratch.project(), &["build", "--output", utf8(&output)]);
    assert!(
        failed(&built) && stderr(&built).contains("tropos"),
        "a project build sourced a global package's file: {:?}\n{}",
        built.status.code(),
        text(&built)
    );
    assert!(
        !output.join("claude/CLAUDE.md").exists(),
        "the global package's file reached the project build"
    );
}
