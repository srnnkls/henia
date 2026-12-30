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
        for program in [
            "claude", "codex", "pi", "omp", "opencode", "gemini", "copilot",
        ] {
            let path = scratch.put(
                &format!("bin/{program}"),
                &format!(
                    "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\nenv > '{}'\necho launched\nexit 3\n",
                    scratch.0.join("argv").display(),
                    scratch.0.join("env").display()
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
        self.output(
            Command::new(env!("CARGO_BIN_EXE_henia"))
                .arg("run")
                .args(args),
            vars,
        )
    }

    /// `command` in the project, with nothing but the scratch home and `vars`.
    fn output(&self, command: &mut Command, vars: &[(&str, &str)]) -> Output {
        let path = std::env::var("PATH").unwrap_or_default();
        command
            .current_dir(self.0.join("home/work/app"))
            .env_clear()
            .env("PATH", format!("{}:{path}", self.0.join("bin").display()))
            .env("HOME", self.0.join("home"))
            .env("GIT_CEILING_DIRECTORIES", &self.0)
            .envs(vars.iter().copied())
            .output()
            .unwrap_or_else(|err| panic!("{command:?} did not start: {err}"))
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

    /// The variable `name` the launched program got.
    fn var(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.0.join("env"))
            .unwrap_or_default()
            .lines()
            .find_map(|line| Some(line.strip_prefix(name)?.strip_prefix('=')?.to_owned()))
    }

    /// The directory `name` names, below henia's state.
    fn isolated(&self, name: &str) -> PathBuf {
        let dir = PathBuf::from(
            self.var(name)
                .unwrap_or_else(|| panic!("{name} is not set")),
        );
        let state = self.0.join("home/.local/state/henia/isolation");
        assert!(dir.starts_with(&state), "{name}: {}", dir.display());
        dir
    }

    fn text(path: &Path) -> String {
        fs::read_to_string(path).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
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
    let refused = Scratch::new("cursor", "isolation = true\n");
    let output = refused.run(&["cursor"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("cannot isolate cursor"),
        "{}",
        stderr(&output)
    );

    let opted_out = Scratch::new(
        "codex-out",
        "isolation = true\n[harness.codex]\nisolation = false\n",
    );
    assert_eq!(opted_out.run(&["codex", "--", "-x"]).status.code(), Some(3));
    assert_eq!(opted_out.argv(), ["-x"]);
    assert_eq!(opted_out.var("CODEX_HOME"), None);
}

/// Each harness that gets a directory of its own, the variable naming it, and
/// a hook file of the user's.
const MOVED: [(&str, &str, &str, &str); 6] = [
    (
        "codex",
        "CODEX_HOME",
        ".codex/hooks.json",
        r#"{"hooks": {"Stop": [{}]}}"#,
    ),
    (
        "gemini",
        "GEMINI_CLI_HOME",
        ".gemini/settings.json",
        r#"{"hooks": {"BeforeTool": [{}]}}"#,
    ),
    ("github", "COPILOT_HOME", ".copilot/hooks/guard.json", "{}"),
    (
        "opencode",
        "OPENCODE_CONFIG_DIR",
        ".config/opencode/plugins/guard.ts",
        "",
    ),
    (
        "pi",
        "PI_CODING_AGENT_DIR",
        ".pi/agent/extensions/guard.ts",
        "",
    ),
    (
        "omp",
        "PI_CODING_AGENT_DIR",
        ".omp/agent/extensions/guard.ts",
        "",
    ),
];

#[test]
fn a_moved_harness_gets_a_private_directory_and_names_the_hooks_it_loses() {
    use std::os::unix::fs::MetadataExt as _;

    for (harness, var, hook, text) in MOVED {
        let scratch = Scratch::new(&format!("moved-{harness}"), "isolation = true\n");
        let output = scratch.run(&[harness, "--", "-p", "hi"]);
        assert_eq!(
            output.status.code(),
            Some(3),
            "{harness}: {}",
            stderr(&output)
        );
        assert_eq!(stderr(&output), "", "{harness}");
        assert_eq!(scratch.argv(), ["-p", "hi"], "{harness}");
        let dir = scratch.isolated(var);
        let mode = fs::metadata(&dir)
            .unwrap_or_else(|err| panic!("{harness}: {err}"))
            .mode();
        assert_eq!(mode & 0o777, 0o700, "{harness}");

        let hook = scratch.put(&format!("home/{hook}"), text);
        let warned = stderr(&scratch.run(&[harness]));
        assert!(
            warned.contains(&format!(
                "your global {harness} hooks do not run: {}",
                hook.display()
            )),
            "{harness}: {warned}"
        );
    }
}

#[test]
fn a_moved_harness_shares_the_login_and_nothing_else() {
    for (harness, var, user, own) in [
        ("codex", "CODEX_HOME", ".codex/auth.json", "auth.json"),
        (
            "gemini",
            "GEMINI_CLI_HOME",
            ".gemini/oauth_creds.json",
            ".gemini/oauth_creds.json",
        ),
        (
            "pi",
            "PI_CODING_AGENT_DIR",
            ".pi/agent/auth.json",
            "auth.json",
        ),
        (
            "omp",
            "PI_CODING_AGENT_DIR",
            ".omp/agent/agent.db",
            "agent.db",
        ),
    ] {
        let scratch = Scratch::new(&format!("login-{harness}"), "isolation = true\n");
        scratch.run(&[harness]);
        let login = scratch.isolated(var).join(own);
        assert!(
            fs::symlink_metadata(&login).is_err(),
            "{harness}: no login yet"
        );

        let global = scratch.put(&format!("home/{user}"), "global");
        let beside = global.with_file_name("AGENTS.md");
        fs::write(&beside, "global").unwrap_or_else(|err| panic!("{harness}: {err}"));
        scratch.run(&[harness]);
        assert_eq!(Scratch::text(&login), "global", "{harness}");
        assert!(!login.with_file_name("AGENTS.md").exists(), "{harness}");

        // A launch from inside the isolated harness still finds the user's.
        let dir = scratch.isolated(var).display().to_string();
        let kept = format!("HENIA_USER_{var}");
        let before = scratch.var(&kept).unwrap_or_default();
        scratch.run_with(&[harness], &[(var, &dir), (&kept, &before)]);
        assert_eq!(
            scratch.isolated(var).display().to_string(),
            dir,
            "{harness}"
        );
        assert_eq!(Scratch::text(&login), "global", "{harness}: nested");

        fs::remove_file(&global).unwrap_or_else(|err| panic!("{harness}: {err}"));
        scratch.run(&[harness]);
        assert!(
            fs::symlink_metadata(&login).is_err(),
            "{harness}: logged out"
        );

        fs::write(&login, "own").unwrap_or_else(|err| panic!("{harness}: {err}"));
        scratch.put(&format!("home/{user}"), "global");
        scratch.run(&[harness]);
        assert_eq!(
            Scratch::text(&login),
            "own",
            "{harness}: a login of its own stays"
        );
    }
}

#[test]
fn codex_disables_each_shared_skill() {
    let scratch = Scratch::new("codex-skills", "isolation = true\n");
    let skill = "---\nname: a\ndescription: A.\n---\n";
    let plain = scratch.put("home/.agents/skills/a \"b\"/SKILL.md", skill);
    let nested = scratch.put("home/.agents/skills/group/c/SKILL.md", skill);
    scratch.put("elsewhere/d/SKILL.md", skill);
    let link = scratch.0.join("home/.agents/skills/d");
    std::os::unix::fs::symlink(scratch.0.join("elsewhere/d"), &link)
        .unwrap_or_else(|err| panic!("link: {err}"));
    std::os::unix::fs::symlink(scratch.0.join("home/.agents"), link.with_file_name("loop"))
        .unwrap_or_else(|err| panic!("loop: {err}"));
    scratch.run(&["codex", "--", "exec", "hi"]);
    let argv = scratch.argv();
    assert_eq!(argv[0], "-c");
    assert_eq!(argv[2..], ["exec", "hi"]);
    let config: toml::Table = argv[1]
        .parse()
        .unwrap_or_else(|err| panic!("{argv:?}: {err}"));
    let disabled: Vec<&str> = config["skills"]["config"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| entry["enabled"].as_bool() == Some(false))
        .filter_map(|entry| entry["path"].as_str())
        .collect();
    for path in [plain, link.join("SKILL.md"), nested] {
        assert!(disabled.contains(&&*path.to_string_lossy()), "{disabled:?}");
    }
}

#[test]
fn gemini_keeps_the_way_the_user_logs_in() {
    let scratch = Scratch::new("gemini-auth", "isolation = true\n");
    scratch.put(
        "home/.gemini/settings.json",
        r#"{"security": {"auth": {"selectedType": "oauth-personal"}}, "mcpServers": {"m": {}}}"#,
    );
    scratch.run(&["gemini"]);
    let settings = scratch
        .isolated("GEMINI_CLI_HOME")
        .join(".gemini/settings.json");
    let seeded: Value = serde_json::from_str(&Scratch::text(&settings))
        .unwrap_or_else(|err| panic!("settings: {err}"));
    assert_eq!(
        seeded,
        json!({"security": {"auth": {"selectedType": "oauth-personal"}}})
    );
    fs::write(&settings, "{}").unwrap_or_else(|err| panic!("settings: {err}"));
    scratch.run(&["gemini"]);
    assert_eq!(
        Scratch::text(&settings),
        "{}",
        "what Gemini wrote since stays"
    );
}

#[test]
fn opencode_leaves_the_config_of_other_programs_in_reach() {
    let scratch = Scratch::new("opencode-config", "isolation = true\n");
    scratch.put("home/.config/git/config", "[user]\n");
    scratch.put("home/.config/opencode/opencode.json", "{}");
    scratch.run_with(
        &["opencode"],
        &[("OPENCODE_CONFIG", "/elsewhere/opencode.json")],
    );
    let config = scratch.isolated("XDG_CONFIG_HOME");
    assert_eq!(Scratch::text(&config.join("git/config")), "[user]\n");
    assert!(!config.join("opencode/opencode.json").exists());
    assert_eq!(scratch.var("OPENCODE_CONFIG"), None);
    assert_eq!(
        scratch.var("HOME"),
        Some(scratch.0.join("home").display().to_string())
    );

    fs::remove_dir_all(scratch.0.join("home/.config/git")).unwrap_or_else(|err| panic!("{err}"));
    let own = scratch
        .0
        .join("home/work/app/opencode.json")
        .display()
        .to_string();
    scratch.run_with(&["opencode"], &[("OPENCODE_CONFIG", &own)]);
    assert!(
        fs::symlink_metadata(config.join("git")).is_err(),
        "a stale link goes"
    );
    assert_eq!(
        scratch.var("OPENCODE_CONFIG"),
        Some(own),
        "the project's own config stays"
    );
}

#[test]
fn pi_takes_the_project_instructions_when_others_lie_above() {
    let scratch = Scratch::new("pi", "isolation = true\n");
    scratch.put("home/work/app/AGENTS.md", "ours\n");
    scratch.run(&["pi", "--", "hi"]);
    assert_eq!(scratch.argv(), ["hi"], "nothing above the project");
    let home = scratch.isolated("PI_CODING_AGENT_DIR");
    let settings = home.join("settings.json");
    fs::write(&settings, r#"{"theme": "dark", "skills": ["mine"]}"#)
        .unwrap_or_else(|err| panic!("settings: {err}"));

    scratch.put("home/work/CLAUDE.md", "theirs\n");
    scratch.put("home/work/app/.pi/APPEND_SYSTEM.md", "appended\n");
    scratch.run(&["pi", "--", "hi"]);
    let argv = scratch.argv();
    assert_eq!(argv[..2], ["--no-context-files", "--append-system-prompt"]);
    assert!(argv[2].ends_with("app/.pi/APPEND_SYSTEM.md"), "{argv:?}");
    assert_eq!(argv[3], "--append-system-prompt");
    let context = Scratch::text(Path::new(&argv[4]));
    assert!(
        context.contains("ours") && !context.contains("theirs"),
        "{context}"
    );
    assert_eq!(argv[5..], ["hi"]);
    let settings: Value = serde_json::from_str(&Scratch::text(&settings))
        .unwrap_or_else(|err| panic!("settings: {err}"));
    assert_eq!(
        settings,
        json!({"theme": "dark", "skills": ["mine", "!**"]})
    );

    for args in [&["install", "npm:x"][..], &["-nc", "hi"]] {
        scratch.run(&[&["pi", "--"], args].concat());
        assert_eq!(scratch.argv(), args);
    }
}

#[test]
fn omp_imports_the_project_instructions_when_others_lie_above() {
    let scratch = Scratch::new("omp", "isolation = true\n");
    scratch.put("home/work/app/AGENTS.md", "ours\n");
    scratch.put(
        "home/work/app/.omp/config.yml",
        "# ours\ndisabledProviders: [cursor]\n",
    );
    scratch.put("home/work/app/.agents/skills/a/SKILL.md", "");
    let overlay = |scratch: &Scratch| -> Value {
        let path = scratch.var("PI_CONFIG_FILES").unwrap_or_default();
        serde_json::from_str(&Scratch::text(Path::new(&path)))
            .unwrap_or_else(|err| panic!("overlay: {err}"))
    };
    scratch.run_with(&["omp"], &[("OMP_PROFILE", "work")]);
    let home = scratch.isolated("PI_CODING_AGENT_DIR");
    assert_eq!(scratch.var("OMP_PROFILE"), None);
    assert!(
        home.join("config.yml").is_file(),
        "old settings stay in the database"
    );
    assert!(!home.join("AGENTS.md").exists());
    let project = scratch.0.join("home/work/app").display().to_string();
    assert_eq!(
        overlay(&scratch),
        json!({
            "disabledProviders": ["cursor", "agents"],
            "skills": {"customDirectories": [format!("{project}/.agents/skills")]},
        })
    );

    scratch.put("home/work/CLAUDE.md", "theirs\n");
    scratch.run(&["omp"]);
    assert_eq!(
        Scratch::text(&home.join("AGENTS.md")),
        format!("@{project}/AGENTS.md\n\n")
    );
    assert_eq!(
        overlay(&scratch)["disabledProviders"],
        json!(["cursor", "agents", "agents-md", "claude-md"])
    );

    let refused = scratch.run(&["omp", "--", "--profile", "work"]);
    assert_eq!(refused.status.code(), Some(2));
    assert!(stderr(&refused).contains("--profile would undo"));
}

/// The environment the launched program got, without what a shell adds.
fn environment(scratch: &Scratch) -> Vec<String> {
    let mut vars: Vec<String> = Scratch::text(&scratch.0.join("env"))
        .lines()
        .filter(|line| {
            !["_=", "SHLVL=", "PWD=", "OLDPWD="]
                .iter()
                .any(|name| line.starts_with(name))
        })
        .map(str::to_owned)
        .collect();
    vars.sort();
    vars
}

#[test]
fn env_gives_a_shell_the_environment_of_a_launch() {
    let henia = env!("CARGO_BIN_EXE_henia");
    for (harness, program) in [
        ("omp", "omp"),
        ("opencode", "opencode"),
        ("gemini", "gemini"),
        ("github", "copilot"),
    ] {
        let scratch = Scratch::new(&format!("env-{harness}"), "isolation = true\n");
        // A value the script has to quote.
        let state = scratch.0.join("it's state").display().to_string();
        let vars = [
            ("OPENCODE_CONFIG", "/elsewhere"),
            ("OMP_PROFILE", "work"),
            ("XDG_STATE_HOME", &*state),
        ];
        scratch.run_with(&[harness], &vars);
        let launched = environment(&scratch);

        // Twice, since a shell may evaluate it again.
        let evaluated = format!("eval \"$('{henia}' env {harness})\"\n");
        let script = format!("set -e\n{evaluated}{evaluated}{program}");
        let output = scratch.output(Command::new("sh").args(["-c", &script]), &vars);
        assert_eq!(
            output.status.code(),
            Some(3),
            "{harness}: {}",
            stderr(&output)
        );
        assert_eq!(environment(&scratch), launched, "{harness}");
    }
}

#[test]
fn env_prints_nothing_it_cannot_keep() {
    let env = |scratch: &Scratch, harness: &str| {
        scratch.output(
            Command::new(env!("CARGO_BIN_EXE_henia")).args(["env", harness]),
            &[],
        )
    };
    let isolated = Scratch::new("env-refused", "isolation = true\n");
    for (harness, why) in [
        ("claude", "variables alone do not isolate claude"),
        ("codex", "variables alone do not isolate codex"),
        ("pi", "variables alone do not isolate pi"),
        ("cursor", "cannot isolate cursor"),
        ("vim", "unknown harness"),
    ] {
        let output = env(&isolated, harness);
        assert_eq!(output.status.code(), Some(2), "{harness}");
        assert!(output.stdout.is_empty(), "{harness}");
        assert!(stderr(&output).contains(why), "{}", stderr(&output));
    }
    for (name, config, harness) in [
        ("env-shared", "[harness.claude]\n", "claude"),
        (
            "env-out",
            "isolation = true\n[harness.gemini]\nisolation = false\n",
            "gemini",
        ),
    ] {
        let output = env(&Scratch::new(name, config), harness);
        assert_eq!(output.status.code(), Some(0), "{name}: {}", stderr(&output));
        assert!(output.stdout.is_empty(), "{name}");
    }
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
