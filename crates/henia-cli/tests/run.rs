//! `henia run` against the built binary, with a stand-in `claude` that
//! records its arguments, under an isolated HOME.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

const ISOLATED: &str = "isolation = true\n[harness.claude]\n";

/// A `home` with a project at `work/app` below it, and a `bin` whose harness
/// programs write their arguments to `argv`, one per line, and exit 3.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str, config: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("run")
            .join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("home/work/app")).unwrap_or_else(|err| panic!("app: {err}"));
        let scratch =
            Self(fs::canonicalize(&dir).unwrap_or_else(|err| panic!("{}: {err}", dir.display())));
        scratch.put("home/work/app/henia.toml", config);
        for program in ["claude", "codex"] {
            let path = scratch.put(
                &format!("bin/{program}"),
                &format!(
                    "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\necho launched\nexit 3\n",
                    scratch.0.join("argv").display()
                ),
            );
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
                .unwrap_or_else(|err| panic!("{program}: {err}"));
        }
        scratch
    }

    fn put(&self, relative: &str, text: &str) -> PathBuf {
        let path = self.0.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap_or_else(|err| panic!("{}: {err}", parent.display()));
        }
        fs::write(&path, text).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
        path
    }

    fn run_with(&self, args: &[&str], vars: &[(&str, &str)]) -> Output {
        let path = std::env::var("PATH").unwrap_or_default();
        Command::new(env!("CARGO_BIN_EXE_henia"))
            .arg("run")
            .args(args)
            .current_dir(self.0.join("home/work/app"))
            .env_clear()
            .env("PATH", format!("{}:{path}", self.0.join("bin").display()))
            .env("HOME", self.0.join("home"))
            .env("GIT_CEILING_DIRECTORIES", &self.0)
            .envs(vars.iter().copied())
            .output()
            .unwrap_or_else(|err| panic!("henia run {args:?} did not start: {err}"))
    }

    fn run(&self, args: &[&str]) -> Output {
        self.run_with(args, &[])
    }

    /// The arguments the launched program got; none when it did not start.
    fn argv(&self) -> Vec<String> {
        fs::read_to_string(self.0.join("argv"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// The `--settings` Claude got, its only one.
    fn settings(&self) -> Value {
        let argv = self.argv();
        let given: Vec<&String> = argv
            .iter()
            .zip(argv.iter().skip(1))
            .filter(|(flag, _)| *flag == "--settings")
            .map(|(_, value)| value)
            .collect();
        let [value] = given[..] else {
            panic!("want one --settings: {argv:?}");
        };
        serde_json::from_str(value).unwrap_or_else(|err| panic!("{value}: {err}"))
    }

    fn excludes(&self) -> Vec<String> {
        self.settings()["claudeMdExcludes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|glob| glob.as_str().map(str::to_owned))
            .collect()
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn an_isolated_claude_loses_the_user_setup_and_keeps_its_arguments() {
    let scratch = Scratch::new("claude", ISOLATED);
    let output = scratch.run(&["claude", "--", "-p", "hi there"]);
    assert_eq!(output.status.code(), Some(3), "{}", stderr(&output));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "launched\n");
    assert_eq!(stderr(&output), "");

    let argv = scratch.argv();
    assert_eq!(
        argv[..3],
        ["--setting-sources", "project,local", "--settings"]
    );
    assert_eq!(argv[4..], ["-p", "hi there"]);
    assert_eq!(scratch.settings()["disableClaudeAiConnectors"], json!(true));
    let excludes = scratch.excludes();
    let home = scratch.0.join("home").display().to_string();
    for file in [
        ".claude/CLAUDE.md",
        ".claude/rules/**",
        "CLAUDE.md",
        "work/CLAUDE.md",
        "work/CLAUDE.local.md",
        "work/.claude/CLAUDE.md",
        "work/.claude/rules/**",
    ] {
        let glob = format!("{home}/{file}");
        assert!(excludes.contains(&glob), "{glob}: {excludes:?}");
    }
    assert!(
        !excludes.iter().any(|glob| glob.contains("/work/app")),
        "the project's own instructions stay: {excludes:?}"
    );
}

#[test]
fn a_project_that_is_not_isolated_launches_untouched() {
    for (name, config) in [
        ("shared", "[harness.claude]\n"),
        (
            "opted-out",
            "isolation = true\n[harness.claude]\nisolation = false\n",
        ),
    ] {
        let scratch = Scratch::new(name, config);
        scratch.put(
            "home/.claude/settings.json",
            r#"{"hooks": {"PreToolUse": [{"hooks": []}]}}"#,
        );
        let output = scratch.run(&["claude", "--", "--setting-sources", "user"]);
        assert_eq!(scratch.argv(), ["--setting-sources", "user"], "{name}");
        assert_eq!(stderr(&output), "", "{name}");
    }
}

#[test]
fn the_config_directory_moves_with_its_variable() {
    let scratch = Scratch::new("config-dir", ISOLATED);
    scratch.run_with(&["claude"], &[("CLAUDE_CONFIG_DIR", "/elsewhere/claude")]);
    let excludes = scratch.excludes();
    for glob in ["/elsewhere/claude/CLAUDE.md", "/elsewhere/claude/rules/**"] {
        assert!(excludes.contains(&glob.to_owned()), "{excludes:?}");
    }
}

#[test]
fn special_characters_in_a_path_match_as_any_character() {
    let scratch = Scratch::new("glob", ISOLATED);
    scratch.run_with(&["claude"], &[("CLAUDE_CONFIG_DIR", "/é a/b[1]{x,y}!")]);
    let excludes = scratch.excludes();
    assert!(
        excludes.contains(&"/é a/b?1??x?y??/CLAUDE.md".to_owned()),
        "{excludes:?}"
    );
}

#[test]
fn the_caller_settings_join_the_isolation() {
    let inline = r#"{"sandbox": {"enabled": false}, "claudeMdExcludes": ["/mine"]}"#;
    let joined = format!("--settings={inline}");
    let scratch = Scratch::new("settings", ISOLATED);
    scratch.put("home/work/app/mine.json", inline);
    for given in [
        &["--settings", inline][..],
        &[&joined],
        &["--settings", "mine.json"],
    ] {
        scratch.run(&[&["claude", "--", "-p"], given, &["hi"]].concat());
        let settings = scratch.settings();
        assert_eq!(settings["sandbox"]["enabled"], json!(false), "{given:?}");
        let excludes = scratch.excludes();
        assert_eq!(excludes[0], "/mine", "{given:?}");
        assert!(excludes.len() > 1, "{given:?}: {excludes:?}");
        assert_eq!(scratch.argv()[4..], ["-p", "hi"], "{given:?}");
    }
}

#[test]
fn arguments_that_undo_the_isolation_start_nothing() {
    for (name, args, problem) in [
        (
            "sources",
            &["--setting-sources", "user"][..],
            "undo the project's isolation",
        ),
        (
            "sources-joined",
            &["--setting-sources=user"],
            "undo the project's isolation",
        ),
        (
            "settings-missing",
            &["--settings", "none.json"],
            "no such file",
        ),
        ("settings-broken", &["--settings", "{"], "--settings:"),
        ("settings-alone", &["--settings"], "needs a file"),
    ] {
        let scratch = Scratch::new(name, ISOLATED);
        let output = scratch.run(&[&["claude", "--"], args].concat());
        assert_eq!(output.status.code(), Some(2), "{name}");
        assert!(
            stderr(&output).contains(problem),
            "{name}: {}",
            stderr(&output)
        );
        assert_eq!(scratch.argv(), [""; 0], "{name}");
    }
}

#[test]
fn servers_above_the_project_are_disabled_by_name() {
    let scratch = Scratch::new("servers", ISOLATED);
    scratch.put(
        "home/work/.mcp.json",
        r#"{"mcpServers": {"outside": {}, "both": {}}}"#,
    );
    scratch.put(
        "home/work/app/.mcp.json",
        r#"{"mcpServers": {"own": {}, "both": {}}}"#,
    );
    scratch.run(&["claude"]);
    assert_eq!(
        scratch.settings()["disabledMcpjsonServers"],
        json!(["outside"])
    );
}

/// A user with a hook in the settings, a plugin that ships one, a plugin that
/// ships none and a disabled plugin.
fn hooked(name: &str) -> Scratch {
    let scratch = Scratch::new(name, ISOLATED);
    scratch.put(
        "home/.claude/settings.json",
        r#"{"hooks": {"PreToolUse": [{"hooks": []}], "Stop": []},
            "enabledPlugins": {"guard@m": true, "plain@m": true, "off@m": false}}"#,
    );
    let mut installed = json!({"version": 2, "plugins": {}});
    for plugin in ["guard", "plain", "off"] {
        let root = scratch.put(&format!("home/plugins/{plugin}/README.md"), "");
        installed["plugins"][format!("{plugin}@m")] = json!([{"installPath": root.parent()}]);
        if plugin != "plain" {
            scratch.put(
                &format!("home/plugins/{plugin}/hooks/hooks.json"),
                r#"{"hooks": {"Stop": [{"hooks": []}]}}"#,
            );
        }
    }
    scratch.put(
        "home/.claude/plugins/installed_plugins.json",
        &installed.to_string(),
    );
    scratch
}

#[test]
fn global_hooks_warn_and_still_launch() {
    let scratch = hooked("hooks");
    let output = scratch.run(&["claude"]);
    assert_eq!(output.status.code(), Some(3));
    let warning = stderr(&output);
    let file = scratch.0.join("home/.claude/settings.json");
    assert!(
        warning.contains(&format!(
            "do not run: {} (PreToolUse), plugin guard@m; set HENIA_NO_HOOKS_WARNING=1",
            file.display()
        )),
        "{warning}"
    );
}

#[test]
fn the_variable_hides_the_hooks_warning() {
    let scratch = hooked("hooks-hidden");
    let hidden = scratch.run_with(&["claude"], &[("HENIA_NO_HOOKS_WARNING", "1")]);
    assert_eq!(stderr(&hidden), "");
    let empty = scratch.run_with(&["claude"], &[("HENIA_NO_HOOKS_WARNING", "")]);
    assert!(stderr(&empty).contains("Warning:"), "{}", stderr(&empty));

    scratch.put(
        "home/.claude/settings.json",
        r#"{"disableAllHooks": true, "hooks": {"PreToolUse": [{"hooks": []}]}}"#,
    );
    assert_eq!(stderr(&scratch.run(&["claude"])), "", "no hooks run anyway");
}

#[test]
fn a_harness_henia_cannot_isolate_starts_only_when_opted_out() {
    let refused = Scratch::new("codex", "isolation = true\n");
    let output = refused.run(&["codex"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("cannot isolate codex yet"),
        "{}",
        stderr(&output)
    );
    assert_eq!(refused.argv(), [""; 0]);

    let opted_out = Scratch::new(
        "codex-out",
        "isolation = true\n[harness.codex]\nisolation = false\n",
    );
    assert_eq!(opted_out.run(&["codex", "--", "-x"]).status.code(), Some(3));
    assert_eq!(opted_out.argv(), ["-x"]);
}

#[test]
fn a_launch_that_cannot_start_fails() {
    let broken = Scratch::new("broken", "isolation = true\n[harness\n");
    assert_eq!(broken.run(&["claude"]).status.code(), Some(2));
    assert_eq!(broken.argv(), [""; 0], "a broken config launches nothing");

    let scratch = Scratch::new("missing", ISOLATED);
    let unknown = scratch.run(&["agentskills"]);
    assert_eq!(unknown.status.code(), Some(2));
    assert!(stderr(&unknown).contains("nothing to launch"));
    let empty = scratch.0.join("empty").display().to_string();
    let absent = scratch.run_with(&["claude"], &[("PATH", &empty)]);
    assert_eq!(absent.status.code(), Some(2));
    assert!(
        stderr(&absent).contains("launch claude: no such file or directory"),
        "{}",
        stderr(&absent)
    );
}
