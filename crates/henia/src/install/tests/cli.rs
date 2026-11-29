use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use meros::Force;
use serde_json::{Value, json};

use super::{
    Fixture, Run, conflicted, conflicts, digest, file_outcome, go_manifest, harness_build,
    harness_config, installed, package, parked_key, parsed, sha256, skill_md,
};
use crate::artifact::Source;
use crate::build::{self, InstallScope, RenderContext};
use crate::config::Environment;
use crate::host::System;
use crate::install::{
    ConflictCause, FileOutcome, InstallOutcome, InstallRecord, TargetScope, Trigger, targets,
    uninstall,
};
use crate::library::{self, Library, Package, PackageConfig, PackageSettings, Tier};
use crate::name::{HarnessName, SkillName};
use crate::profile::{ProfileLayers, Schemas};

fn built(names: &[&str]) -> BTreeSet<HarnessName> {
    names.iter().map(|name| parsed(name)).collect()
}

/// Each target as `harness=dir explicit`.
fn listed(targets: &[crate::install::HarnessTarget]) -> Vec<String> {
    targets
        .iter()
        .map(|target| {
            format!(
                "{}={} {}",
                target.harness.as_str(),
                target.dir.as_path().display(),
                target.explicit
            )
        })
        .collect()
}

fn rel(path: &Path, root: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
}

/// The project package, with `agents/helper.md`, and the dependency
/// `tropos` holding `library`.
fn project_library(f: &Fixture, skills: &[&str]) -> Library {
    let mut project = f.package(skills);
    project.1.push(Source::new(
        f.root().join(".henia/agents/helper.md"),
        "---\nname: helper\ndescription: Helper agent.\n---\n\nHelp.\n".to_owned(),
    ));
    library::open(vec![
        project,
        package("tropos", Tier::Dependency, &f.at("tropos"), &["library"]),
    ])
}

#[test]
fn apply_owns_only_what_it_installed() {
    let f = Fixture::project();
    let config = f.config("[harness.claude]\n");
    let both = f.library(&["a", "b"]);
    f.write("p/.claude/skills/mine/SKILL.md", "mine\n");
    let a = f.at("p/.claude/skills/a/SKILL.md");
    let b = f.at("p/.claude/skills/b/SKILL.md");

    let outcome = f.install("claude", "p/.claude", &config, &both, Force::Off);
    let report = installed(&outcome);
    assert_eq!(
        (file_outcome(report, &a), file_outcome(report, &b)),
        (Some(FileOutcome::Written), Some(FileOutcome::Written)),
        "first install: {report:?}"
    );
    installed(&f.install("claude", "p/.claude", &config, &both, Force::Off));

    f.write("p/.claude/skills/a/SKILL.md", "edited\n");
    let outcome = f.install("claude", "p/.claude", &config, &both, Force::Off);
    assert_eq!(
        file_outcome(conflicted(&outcome), &a),
        Some(FileOutcome::Conflict(ConflictCause::Edited))
    );
    assert_eq!(f.read("p/.claude/skills/a/SKILL.md"), "edited\n");
    let outcome = f.install("claude", "p/.claude", &config, &both, Force::On);
    assert_eq!(
        file_outcome(installed(&outcome), &a),
        Some(FileOutcome::Forced(ConflictCause::Edited))
    );
    assert_ne!(f.read("p/.claude/skills/a/SKILL.md"), "edited\n");

    std::fs::remove_file(&b).unwrap_or_else(|error| panic!("{b:?}: {error}"));
    std::os::unix::fs::symlink(f.at("p/.claude/skills/mine/SKILL.md"), &b)
        .unwrap_or_else(|error| panic!("{b:?}: {error}"));
    let outcome = f.install("claude", "p/.claude", &config, &both, Force::Off);
    assert_eq!(
        file_outcome(conflicted(&outcome), &b),
        Some(FileOutcome::Conflict(ConflictCause::Symlink)),
        "wrote through a symlink it does not own"
    );
    installed(&f.install("claude", "p/.claude", &config, &both, Force::On));
    assert_eq!(
        f.read("p/.claude/skills/mine/SKILL.md"),
        "mine\n",
        "symlink target overwritten"
    );

    let only_a = f.library(&["a"]);
    let outcome = f.install("claude", "p/.claude", &config, &only_a, Force::Off);
    assert_eq!(
        file_outcome(installed(&outcome), &b),
        Some(FileOutcome::Removed),
        "prune"
    );
    assert!(
        !f.exists("p/.claude/skills/b"),
        "pruned skill directory remains"
    );
    assert!(
        f.exists("p/.claude/skills/mine/SKILL.md"),
        "foreign skill removed"
    );
}

#[test]
fn install_targets() {
    let f = Fixture::global();
    let config =
        f.config("[install.omp]\nenabled = false\n[install.custom]\npath = \"~/agents/custom\"\n");
    let home = PathBuf::from("/home/u");
    let env = Environment::new(
        home.clone(),
        BTreeMap::from([("CODEX_HOME".to_owned(), "/srv/codex".to_owned())]),
    );
    let present = BTreeSet::from([home.join(".claude"), PathBuf::from("/srv/codex")]);
    let found = targets(
        config.install(),
        &env,
        TargetScope::Global(&present),
        &built(&["claude", "codex", "pi", "omp", "gemini"]),
    )
    .unwrap_or_else(|error| panic!("targets resolve: {error}"));
    assert_eq!(
        listed(&found),
        [
            "claude=/home/u/.claude false",
            "codex=/srv/codex false",
            "custom=/home/u/agents/custom true",
        ]
    );

    let gemini = f.config("[install.gemini]\n");
    assert!(
        targets(
            gemini.install(),
            &env,
            TargetScope::Global(&BTreeSet::new()),
            &BTreeSet::new()
        )
        .is_err(),
        "a listed harness without a known home needs a path"
    );
}

#[test]
fn project_targets() {
    let f = Fixture::project();
    let env = Environment::new(PathBuf::from("/home/u"), BTreeMap::new());
    let config = f.config(
        "[install.codex]\npath = \".henia/codex\"\n[install.omp]\nenabled = false\n[install.abs]\npath = \"/srv/abs\"\n",
    );
    let found = targets(
        config.install(),
        &env,
        TargetScope::Project(Path::new("/p")),
        &built(&["claude", "codex", "omp", "chatgpt", "abs", "github"]),
    )
    .unwrap_or_else(|error| panic!("targets resolve: {error}"));
    assert_eq!(
        listed(&found),
        [
            "abs=/srv/abs true",
            "claude=/p/.claude false",
            "codex=/p/.henia/codex true",
            "github=/p/.github false",
        ]
    );

    let pi = f.config("[install.pi]\n");
    assert!(
        targets(
            pi.install(),
            &env,
            TargetScope::Project(Path::new("/p")),
            &built(&["claude"])
        )
        .is_err(),
        "a listed harness the build does not produce"
    );
    let custom = f.config("[install.custom]\n");
    assert!(
        targets(
            custom.install(),
            &env,
            TargetScope::Project(Path::new("/p")),
            &built(&["custom"])
        )
        .is_err(),
        "a listed harness without a project directory needs a path"
    );
}

/// henia-go's `filepath.Join`: a relative or `~/` path is cleaned
/// lexically, an absolute one kept as written.
#[test]
fn target_paths_are_cleaned_as_henia_go_joins_them() {
    let f = Fixture::project();
    let env = Environment::new(PathBuf::from("/home/u"), BTreeMap::new());
    let config = f.config(
        "[install.claude]\npath = \".claude/\"\n[install.codex]\npath = \"./x\"\n[install.pi]\npath = \"../pi\"\n[install.omp]\npath = \"~/.omp/\"\n[install.abs]\npath = \"/srv/./abs\"\n",
    );
    let found = targets(
        config.install(),
        &env,
        TargetScope::Project(Path::new("/p")),
        &built(&["claude", "codex", "pi", "omp", "abs"]),
    )
    .unwrap_or_else(|error| panic!("targets resolve: {error}"));
    assert_eq!(
        listed(&found),
        [
            "abs=/srv/./abs true",
            "claude=/p/.claude true",
            "codex=/p/x true",
            "omp=/home/u/.omp true",
            "pi=/pi true",
        ]
    );
    let global = Fixture::global().config("[install.claude]\npath = \"~/./agents/../.claude/\"\n");
    let found = targets(
        global.install(),
        &env,
        TargetScope::Global(&BTreeSet::new()),
        &built(&["claude"]),
    )
    .unwrap_or_else(|error| panic!("targets resolve: {error}"));
    assert_eq!(listed(&found), ["claude=/home/u/.claude true"]);
}

#[test]
fn stale_head() {
    let f = Fixture::global();
    let claude: HarnessName = parsed("claude");
    let none = InstallRecord::read(&System, claude.clone(), f.location())
        .unwrap_or_else(|error| panic!("a missing record reads: {error}"));
    assert!(none.active().is_none(), "a record without an install");

    let route = "# Route\n";
    let manifest = go_manifest(
        &f.at("home/.claude"),
        &[],
        &[("route", digest(route).as_str())],
    );
    let path = f.record("claude.json");
    f.write(&rel(&path, &f.scratch.0), &manifest);
    let record = InstallRecord::read(&System, claude, f.location())
        .unwrap_or_else(|error| panic!("henia-go's manifest reads: {error}"));
    let revisions = record
        .active()
        .unwrap_or_else(|| panic!("the manifest is the active set"))
        .revisions();
    assert_eq!(
        revisions.get(&parsed::<SkillName>("route")),
        Some(&digest(route))
    );
}

#[test]
fn project_install() {
    let f = Fixture::project();
    f.write("p/AGENTS.md", "# Instructions\n");
    f.write("p/.claude/settings.json", "{}\n");
    f.write("p/elsewhere/projects/keep", "keep\n");
    std::os::unix::fs::symlink(f.at("p/elsewhere/projects"), f.at("p/.claude/projects"))
        .unwrap_or_else(|error| panic!("symlink: {error}"));
    f.write("p/.henia/codex/auth.json", "{}\n");
    let config = f.config(
        "[harness.claude]\nartifacts = ['skills', 'agents']\n[harness.claude.files]\n'CLAUDE.md' = { source = 'AGENTS.md' }\n[harness.codex]\n[install.codex]\npath = '.henia/codex'\n",
    );
    let env = Environment::new(f.home(), BTreeMap::new());
    let found = targets(
        config.install(),
        &env,
        TargetScope::Project(&f.root()),
        &built(&["claude", "codex"]),
    )
    .unwrap_or_else(|error| panic!("targets resolve: {error}"));
    let run = |library: &Library| {
        for target in &found {
            let harness = target.harness.as_str();
            let dir = rel(target.dir.as_path(), &f.scratch.0);
            installed(&f.install(harness, &dir, &config, library, Force::Off));
        }
    };

    let library = project_library(&f, &["own"]);
    run(&library);
    for (harness, dir) in [("claude", "p/.claude"), ("codex", "p/.henia/codex")] {
        let dir_path = f.at(dir);
        let build = harness_build(&library, &config, harness, f.context(&dir_path));
        for path in build.files().keys() {
            let rel = format!("{dir}/{}", path.as_str());
            assert!(f.exists(&rel), "{rel} not installed");
        }
    }
    for path in [
        "p/.claude/skills/own/SKILL.md",
        "p/.henia/codex/skills/own/SKILL.md",
        "p/.henia/state/install/claude.json",
        "p/.henia/state/install/codex.json",
    ] {
        assert!(f.exists(path), "{path} missing");
    }
    assert_eq!(f.read("p/.claude/CLAUDE.md"), "# Instructions\n");
    assert_eq!(
        f.read("p/.henia/codex/auth.json"),
        "{}\n",
        "foreign file changed"
    );
    assert!(
        !f.exists("p/.codex"),
        "codex installed into its default directory despite its path"
    );
    assert_eq!(
        std::fs::read_link(f.at("p/.claude/projects")).ok(),
        Some(f.at("p/elsewhere/projects")),
        "symlink changed"
    );
    run(&library);

    run(&project_library(&f, &[]));
    assert!(!f.exists("p/.claude/skills/own"), "stale skill kept");
    assert_eq!(
        f.read("p/.claude/settings.json"),
        "{}\n",
        "foreign file changed"
    );

    let outcome = uninstall(&System, &harness_config(&config, "claude"), &f.location())
        .unwrap_or_else(|error| panic!("claude uninstalls: {error}"));
    assert!(
        matches!(outcome, InstallOutcome::Uninstalled { removed } if removed > 0),
        "{outcome:?}"
    );
    assert!(
        !f.exists("p/.claude/skills"),
        "disabled harness kept its files"
    );
    assert!(
        f.exists("p/.claude/settings.json"),
        "disabling removed a foreign file"
    );
    assert!(
        !f.exists("p/.henia/state/install/claude.json"),
        "uninstall kept the record"
    );
}

#[test]
fn project_sync_installs() {
    let f = Fixture::project();
    let config = f.config("[harness.claude]\n[harness.codex]\n");
    let library = project_library(&f, &["own"]);
    for (harness, target) in [("claude", "p/.claude"), ("codex", "p/.codex")] {
        let outcome = f
            .run(&Run {
                harness,
                target: f.at(target),
                config: &config,
                library: &library,
                force: Force::Off,
                trigger: Trigger::Sync,
                schemas: Schemas::pinned(),
            })
            .unwrap_or_else(|error| panic!("sync installs {harness}: {error}"));
        installed(&outcome);
    }
    for path in [
        "p/.claude/skills/own/SKILL.md",
        "p/.codex/skills/library/SKILL.md",
    ] {
        assert!(f.exists(path), "{path} missing");
    }
}

#[test]
fn apply_refuses_symlinked_directories() {
    let f = Fixture::project();
    std::fs::create_dir_all(f.at("outside")).unwrap_or_else(|error| panic!("outside: {error}"));
    std::fs::create_dir_all(f.at("p/.claude")).unwrap_or_else(|error| panic!(".claude: {error}"));
    std::os::unix::fs::symlink(f.at("outside"), f.at("p/.claude/skills"))
        .unwrap_or_else(|error| panic!("symlink: {error}"));
    let config = f.config("[harness.claude]\n");
    let library = f.library(&["a"]);
    let result = f.run(&Run {
        harness: "claude",
        target: f.at("p/.claude"),
        config: &config,
        library: &library,
        force: Force::On,
        trigger: Trigger::Explicit,
        schemas: Schemas::pinned(),
    });
    assert!(
        !matches!(result, Ok(InstallOutcome::Installed(_))),
        "wrote through a symlinked directory: {result:?}"
    );
    let entries = std::fs::read_dir(f.at("outside"))
        .unwrap_or_else(|error| panic!("outside: {error}"))
        .count();
    assert_eq!(entries, 0, "wrote into the symlink target");
}

#[test]
fn global_install_keeps_harness_strictness_to_its_owner() {
    let f = Fixture::global();
    let owner = f.config_layers(vec![
        f.package_layer("tropos", "[harness.claude]\nstrict = true\n"),
    ]);
    let tropos = Package::new(
        parsed("tropos"),
        Tier::Global,
        f.at("tropos"),
        PackageSettings::Configured(Box::new(PackageConfig::new(
            f.at("tropos/henia.toml"),
            owner.clone(),
            owner.harnesses().tables().clone(),
            BTreeMap::new(),
            Vec::new(),
        ))),
    );
    let mut imp = package("imp", Tier::Global, &f.at("imp"), &[]);
    imp.1.push(Source::new(
        f.at("imp/skills/ext/SKILL.md"),
        "---\nname: ext\ndescription: External skill.\nversion: 1.0.0\n---\n\n# Ext\n".to_owned(),
    ));
    let library = library::open(vec![
        (
            tropos,
            vec![Source::new(
                f.at("tropos/skills/pinned/SKILL.md"),
                skill_md("pinned"),
            )],
        ),
        imp,
    ]);

    let lenient = f.config("install_henia_skill = false\n[harness.claude]\n");
    installed(&f.install("claude", "home/.claude", &lenient, &library, Force::Off));
    assert!(
        f.exists("home/.claude/skills/ext/SKILL.md"),
        "another package's unsupported frontmatter failed the owner's strict harness"
    );

    let strict = f.config("install_henia_skill = false\n[harness.claude]\nstrict = true\n");
    let result = f.run(&Run {
        harness: "claude",
        target: f.at("home/.claude"),
        config: &strict,
        library: &library,
        force: Force::Off,
        trigger: Trigger::Explicit,
        schemas: Schemas::pinned(),
    });
    match result {
        Err(error) => assert!(
            error.to_string().contains("version"),
            "the failure names the frontmatter: {error}"
        ),
        Ok(outcome) => {
            panic!("unsupported frontmatter passed the user's strict table: {outcome:?}")
        }
    }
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
fn global_install_layers_user_config_over_the_configuring_package() {
    let f = Fixture::global();
    let config = f.config_layers(vec![
        f.package_layer(
            "tropos",
            &format!("artifacts = [\"skills\", \"config\"]\n{PACKAGE_HOOKS}"),
        ),
        f.layer(&format!("install_henia_skill = false\n{USER_HOOKS}")),
    ]);
    installed(&f.install(
        "claude",
        "home/.claude",
        &config,
        &f.library(&["pinned"]),
        Force::Off,
    ));
    let settings = f.json("home/.claude/settings.json");
    assert_eq!(
        (&settings["model"], &settings["effortLevel"]),
        (&json!("opus"), &json!("high")),
        "scalars: {settings}"
    );
    for (event, want) in [
        ("SessionStart", vec!["fas", "limen"]),
        ("PreToolUse", vec!["fas", "peer", "limen"]),
        ("Stop", vec!["limen"]),
    ] {
        assert_eq!(hook_commands(&settings, event), want, "{event} hooks");
    }
}

#[test]
fn global_install_config() {
    let f = Fixture::global();
    let config = f.config_layers(vec![
        f.package_layer(
            "tropos",
            "artifacts = [\"skills\", \"config\"]\n[shared.mcp.github]\ncommand = \"gh-mcp\"\n[harness.claude.statusline]\ncommand = \"starship statusline\"\n",
        ),
        f.layer("install_henia_skill = false\n"),
    ]);
    f.write(
        "home/.claude.json",
        r#"{"numStartups": 9007199254740993, "mcpServers": {"mine": {"command": "mine"}}}"#,
    );
    f.write("home/.claude/settings.json", r#"{"model": "opus"}"#);
    installed(&f.install(
        "claude",
        "home/.claude",
        &config,
        &f.library(&["pinned"]),
        Force::Off,
    ));
    let state = f.read("home/.claude.json");
    for want in ["9007199254740993", "\"mine\"", "\"github\""] {
        assert!(state.contains(want), "home config lacks {want}: {state}");
    }
    let settings = f.json("home/.claude/settings.json");
    assert_eq!(
        (&settings["model"], &settings["statusLine"]["command"]),
        (&json!("opus"), &json!("starship statusline")),
        "settings: {settings}"
    );
    assert!(
        !f.exists("home/.claude/.mcp.json"),
        "a global install wrote a project MCP file"
    );
}

#[test]
fn global_install_into_another_target_keeps_the_first() {
    let f = Fixture::global();
    let config = f.config_layers(vec![
        f.package_layer(
            "tropos",
            "artifacts = [\"skills\", \"config\"]\n[harness.claude.statusline]\ncommand = \"starship statusline\"\n",
        ),
        f.layer("install_henia_skill = false\n[harness.claude.config]\nmodel = 'opus'\n"),
    ]);
    let library = f.library(&["pinned"]);
    f.write("home/.claude/settings.json", r#"{"theme": "dark"}"#);
    installed(&f.install("claude", "home/.claude", &config, &library, Force::Off));
    installed(&f.install("claude", "scratch/claude", &config, &library, Force::Off));

    let doc = f.json("home/.claude/settings.json");
    assert!(
        doc["theme"] == "dark" && doc["model"] == "opus" && !doc["statusLine"].is_null(),
        "an install into another target stripped the first: {doc}"
    );
    assert!(
        f.exists("home/.claude/skills/pinned/SKILL.md"),
        "an install into another target removed the first's skill"
    );
    assert_eq!(f.json("scratch/claude/settings.json")["model"], "opus");
    let parked = f.record(&format!(
        "claude@{}.json",
        parked_key(&f.at("home/.claude"))
    ));
    assert!(
        parked.exists(),
        "the first install's records are not parked at {parked:?}"
    );

    installed(&f.install("claude", "home/.claude", &config, &library, Force::Off));
    let doc = f.json("home/.claude/settings.json");
    assert!(
        doc["theme"] == "dark" && doc["model"] == "opus",
        "settings after returning: {doc}"
    );
}

#[test]
fn project_install_config() {
    let f = Fixture::project();
    f.write("p/line.sh", "echo hi\n");
    let config = f.config(
        "artifacts = [\"skills\", \"config\"]\n[shared.mcp.github]\ncommand = \"gh-mcp\"\n[harness.claude.statusline]\nfile = \"line.sh\"\n[harness.claude.config]\npermissions = { allow = [\"Read\"] }\n",
    );
    let settings = "p/.claude/settings.json";
    f.write(
        settings,
        r#"{"theme": "dark", "permissions": {"allow": ["Bash(ls)"]}}"#,
    );
    installed(&f.install(
        "claude",
        "p/.claude",
        &config,
        &f.library(&["own"]),
        Force::Off,
    ));
    let doc = f.json(settings);
    let command = doc["statusLine"]["command"].as_str().unwrap_or_default();
    assert!(
        doc["theme"] == "dark"
            && doc["permissions"]["allow"].as_array().map(Vec::len) == Some(2)
            && command.contains("CLAUDE_PROJECT_DIR")
            && command.contains("/.claude/statusline.sh"),
        "settings: {doc}"
    );
    assert!(
        f.exists("p/.mcp.json"),
        "project MCP not at the project root"
    );
    assert!(
        !f.exists("p/.claude/.mcp.json"),
        "MCP installed into .claude"
    );
    assert!(
        !f.exists("home/.claude.json"),
        "a project install wrote the home config"
    );
    assert_eq!(
        f.read("p/.henia/state/install/claude.project.json"),
        go_manifest(
            &f.root(),
            &[(".mcp.json", &sha256(f.read("p/.mcp.json").as_bytes()))],
            &[]
        ),
        "the project-root files are recorded in henia-go's sibling"
    );

    f.edit(settings, |doc| doc["statusLine"]["padding"] = json!(3));
    let outcome = f.install(
        "claude",
        "p/.claude",
        &config,
        &f.library(&["own", "second"]),
        Force::Off,
    );
    assert_eq!(
        conflicts(conflicted(&outcome), &f.at(settings)),
        super::names(&["statusLine"]),
        "an edited owned key installed"
    );
    assert!(
        !f.exists("p/.claude/skills/second"),
        "a conflict left a partial install"
    );
    installed(&f.install(
        "claude",
        "p/.claude",
        &config,
        &f.library(&["own", "second"]),
        Force::On,
    ));
    assert_eq!(
        f.json(settings)["statusLine"].get("padding"),
        None,
        "--force kept the edited value"
    );

    let outcome = uninstall(&System, &harness_config(&config, "claude"), &f.location())
        .unwrap_or_else(|error| panic!("claude uninstalls: {error}"));
    assert!(
        matches!(outcome, InstallOutcome::Uninstalled { .. }),
        "{outcome:?}"
    );
    let doc = f.json(settings);
    assert!(
        doc.get("statusLine").is_none() && doc["theme"] == "dark",
        "uninstall: {doc}"
    );
    assert!(
        !f.exists("p/.mcp.json"),
        "uninstall kept the project MCP file"
    );
}

#[test]
fn project_install_default_config() {
    let f = Fixture::project();
    let config = f.config(
        "artifacts = [\"skills\", \"config\"]\n[harness.claude.config]\nenv = { A = \"1\" }\n[harness.claude.default_config]\ntheme = \"auto\"\nmodel = \"opus\"\nenv = { A = \"2\" }\nmodelSettings = { opus = { effortLevel = \"medium\" }, fable = { effortLevel = \"low\" } }\n",
    );
    let library = f.library(&["own"]);
    let settings = "p/.claude/settings.json";
    f.write(
        settings,
        r#"{"theme": "dark", "modelSettings": {"opus": {"effortLevel": "high"}}}"#,
    );
    installed(&f.install("claude", "p/.claude", &config, &library, Force::Off));
    let doc = f.json(settings);
    assert!(
        doc["theme"] == "dark"
            && doc["model"] == "opus"
            && doc["env"]["A"] == "1"
            && doc["modelSettings"]["opus"]["effortLevel"] == "high"
            && doc["modelSettings"]["fable"]["effortLevel"] == "low",
        "defaults: {doc}"
    );

    f.edit(settings, |doc| doc["model"] = json!("sonnet"));
    installed(&f.install("claude", "p/.claude", &config, &library, Force::Off));
    assert_eq!(
        f.json(settings)["model"],
        "sonnet",
        "an install overwrote an edited default"
    );
    installed(&f.install("claude", "p/.claude", &config, &library, Force::On));
    let doc = f.json(settings);
    assert!(
        doc["model"] == "sonnet" && doc["theme"] == "dark" && doc["env"]["A"] == "1",
        "--force: {doc}"
    );
}

#[test]
fn default_config_needs_merged_file() {
    let f = Fixture::project();
    let config = f.config(
        "artifacts = [\"skills\", \"config\"]\n[harness.claude.default_config.statusline]\nx = 1\n",
    );
    let error = build::build(
        &f.library(&["own"]),
        &config,
        &ProfileLayers::default(),
        &super::declarations(),
        RenderContext::Install(InstallScope::Project {
            dir: PathBuf::from(".claude"),
        }),
    )
    .err()
    .unwrap_or_else(|| panic!("default_config for an unmerged file installed"))
    .to_string();
    assert!(
        error.contains("default_config.statusline") && error.contains("merge"),
        "{error}"
    );
}

#[test]
fn project_install_head_not_stale() {
    let f = Fixture::project();
    let global = f.write(
        "state/henia/install/codex.json",
        &go_manifest(
            &f.at("home/.codex"),
            &[],
            &[("library", digest("another revision\n").as_str())],
        ),
    );
    let before = std::fs::read(&global).unwrap_or_else(|error| panic!("{global:?}: {error}"));
    let config = f.config("[harness.codex]\n");
    installed(&f.install(
        "codex",
        "p/.codex",
        &config,
        &project_library(&f, &["own"]),
        Force::Off,
    ));
    assert!(
        f.exists("p/.codex/skills/library/SKILL.md"),
        "dependency skill not installed"
    );
    let record = InstallRecord::read(&System, parsed("codex"), f.location())
        .unwrap_or_else(|error| panic!("the project record reads: {error}"));
    let revisions = record
        .active()
        .unwrap_or_else(|| panic!("the install is recorded"))
        .revisions();
    assert_eq!(
        revisions.get(&parsed::<SkillName>("library")),
        Some(&digest(&skill_md("library"))),
        "the project record holds the installed revision"
    );
    assert_eq!(
        std::fs::read(&global).ok(),
        Some(before),
        "a project install changed the global record"
    );
}
