//! `isolation` in a project's henia.toml keeps what the user installed or
//! configured out of every command that reads the project, against the built
//! binary under isolated HOME and XDG roots.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SHARED: &str = "[harness.claude]\n";
const ISOLATED: &str = "isolation = true\n[harness.claude]\n";

/// A scratch directory holding `home` (HOME and the XDG roots) and `project`.
struct Scratch(PathBuf);

impl Scratch {
    /// A project with the skill `own` and the dependency skill `dep`, beside
    /// a user with one of everything a project reads: a package in the
    /// global store and one in the sources, a component, a profile, a lint
    /// module, a hidden disclosure and a refused preload.
    fn new(name: &str, config: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("isolation")
            .join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("home")).unwrap_or_else(|err| panic!("home: {err}"));
        fs::create_dir_all(dir.join("project")).unwrap_or_else(|err| panic!("project: {err}"));
        let scratch =
            Self(fs::canonicalize(&dir).unwrap_or_else(|err| panic!("{}: {err}", dir.display())));
        let store = format!(
            "home/data/henia/packages/{}/pinned",
            henia::library::project_key(&scratch.0.join("project"))
        );
        scratch.put("project/henia.toml", config);
        scratch.skill("project/.henia", "own", "Own body.\n");
        scratch.skill(&store, "dep", "Dependency body.\n");
        scratch.skill(
            "home/data/henia/packages/global/stored",
            "stored",
            "Stored body.\n",
        );
        scratch.skill(
            "home/data/henia/sources/sourced",
            "sourced",
            "Sourced body.\n",
        );
        scratch.put(
            "home/config/henia/config.toml",
            &format!(
                "[install.claude]\npath = \"{}\"\n\n[resources]\ndisclosure = false\n\n[[preload.refuse]]\ncommand = \"echo\"\nreason = \"the user refuses echo\"\n",
                scratch.0.join("global").display()
            ),
        );
        scratch.put(
            "home/config/henia/components/note.md",
            "---\nform: leaf\nbody:\n  kind: none\n---\nUser note.\n",
        );
        scratch.put(
            "home/config/henia/harnesses/mine/transform.toml",
            "fields = [\"name\", \"description\"]\n",
        );
        scratch.put(
            "home/config/henia/lint/house.md",
            "# House\n\n## no-body\n\nNo bodies.\n\n```sq\n(rule no-body :message \"user rule\" (paragraph) @p)\n```\n\n### Matches\n\n```md\nBody.\n```\n\n### Passes\n\n```md\n# Title\n```\n",
        );
        scratch
    }

    fn put(&self, relative: &str, text: &str) {
        let path = self.0.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap_or_else(|err| panic!("{}: {err}", parent.display()));
        }
        fs::write(&path, text).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    }

    fn skill(&self, root: &str, name: &str, body: &str) {
        self.put(
            &format!("{root}/skills/{name}/SKILL.md"),
            &format!("---\nname: {name}\ndescription: The {name} skill.\n---\n\n{body}"),
        );
    }

    /// `henia args` in the project, with nothing of the caller's environment
    /// but `PATH` and no git checkout above the scratch.
    fn run(&self, args: &[&str]) -> Output {
        let home = self.0.join("home");
        Command::new(env!("CARGO_BIN_EXE_henia"))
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
            .unwrap_or_else(|err| panic!("henia {args:?} did not start: {err}"))
    }

    /// Everything `henia args` prints.
    fn printed(&self, args: &[&str]) -> String {
        let output = self.run(args);
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    }

    /// The skills `henia ls args` lists.
    fn listed(&self, args: &[&str]) -> Vec<String> {
        let output = self.run(&[&["ls"], args].concat());
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| line.split('\t').next().map(str::to_owned))
            .collect()
    }
}

#[test]
fn the_library_leaves_out_the_global_packages() {
    let shared = Scratch::new("library-shared", SHARED);
    assert_eq!(shared.listed(&[]), ["own", "dep", "stored", "sourced"]);
    assert!(shared.printed(&["show", "stored"]).contains("Stored body."));

    let isolated = Scratch::new("library-isolated", ISOLATED);
    assert_eq!(isolated.listed(&[]), ["own", "dep"]);
    for skill in ["stored", "sourced"] {
        let shown = isolated.printed(&["show", skill]);
        assert!(!shown.contains("body."), "show {skill}: {shown}");
    }
    let found = isolated.printed(&["query", "(paragraph) @p"]);
    assert!(found.contains("Own body."), "{found}");
    assert!(!found.contains("Stored body."), "{found}");
}

#[test]
fn a_package_named_on_the_command_line_stays() {
    let isolated = Scratch::new("named-package", ISOLATED);
    let package = isolated.0.join("home/data/henia/sources/sourced");
    assert_eq!(
        isolated.listed(&["--package", &package.to_string_lossy()]),
        ["own", "dep", "sourced"]
    );
}

#[test]
fn the_local_config_overrides_isolation() {
    let opted_out = Scratch::new("local-out", ISOLATED);
    opted_out.put("project/henia.local.toml", "isolation = false\n");
    assert!(opted_out.listed(&[]).contains(&"stored".to_owned()));

    let opted_in = Scratch::new("local-in", SHARED);
    opted_in.put("project/henia.local.toml", "isolation = true\n");
    assert_eq!(opted_in.listed(&[]), ["own", "dep"]);
}

#[test]
fn a_broken_config_still_isolates() {
    let broken = Scratch::new("broken", "isolation = true\n[harness.claude\n");
    let listed = broken.listed(&[]);
    assert!(listed.contains(&"own".to_owned()), "{listed:?}");
    assert!(!listed.contains(&"stored".to_owned()), "{listed:?}");
}

#[test]
fn documents_expand_without_the_user_components() {
    for (name, config, user) in [
        ("component-shared", SHARED, true),
        ("component-isolated", ISOLATED, false),
    ] {
        let scratch = Scratch::new(name, config);
        scratch.skill("project/.henia", "own", "::note\n");
        for args in [&["show", "own"][..], &["build"]] {
            let printed = scratch.printed(args);
            assert_eq!(
                !printed.contains("unknown component note"),
                user,
                "{name} {args:?}: {printed}"
            );
        }
    }
}

#[test]
fn a_harness_names_no_user_profile() {
    for (name, config, builds) in [
        ("profile-shared", "", true),
        ("profile-isolated", "isolation = true\n", false),
    ] {
        let scratch = Scratch::new(
            name,
            &format!("{config}[harness.claude]\nprofile = \"mine\"\n"),
        );
        let output = scratch.run(&["build"]);
        assert_eq!(
            output.status.success(),
            builds,
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn lint_loads_no_user_module() {
    for (name, config, user) in [
        ("lint-shared", SHARED, true),
        ("lint-isolated", ISOLATED, false),
    ] {
        let printed = Scratch::new(name, config).printed(&["lint"]);
        assert_eq!(printed.contains("user rule"), user, "{name}: {printed}");
    }
}

#[test]
fn a_config_named_on_the_command_line_decides() {
    let scratch = Scratch::new("named-config", SHARED);
    scratch.put("project/other.toml", ISOLATED);
    let shared = scratch.printed(&["lint"]);
    assert!(shared.contains("user rule"), "{shared}");
    let isolated = scratch.printed(&["--config", "other.toml", "lint"]);
    assert!(!isolated.contains("user rule"), "{isolated}");
}

#[test]
fn the_user_preload_limits_hold_and_the_disclosure_does_not() {
    for (name, config, listed) in [
        ("runtime-shared", SHARED, false),
        ("runtime-isolated", ISOLATED, true),
    ] {
        let scratch = Scratch::new(name, config);
        scratch.put("project/.henia/skills/own/reference/more.md", "# More\n");
        scratch.skill("project/.henia", "own", "!`echo hi`\n");
        let shown = scratch.printed(&["show", "own"]);
        assert_eq!(shown.contains("## Resources"), listed, "{name}: {shown}");
        let refused = scratch.printed(&["preload", "--skill", "own", "echo hi"]);
        assert!(
            refused.contains("the user refuses echo"),
            "{name}: {refused}"
        );
    }
}

#[test]
fn a_global_install_ignores_the_project_isolation() {
    let isolated = Scratch::new("global-install", ISOLATED);
    let output = isolated.run(&["install", "--global"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(isolated.0.join("global/skills/stored/SKILL.md").is_file());
}
