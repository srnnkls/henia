use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{
    ArtifactKind, CatalogSkill, Config, Environment, Isolation, Layer, LayerOrigin, LocalOf,
    ResourceLinks, RuntimeSources, Selection, SlotSettings, merge, runtime, wire,
};
use crate::lint::{HubRevision, ModelSource, SemanticLint};
use crate::name::{HarnessName, SlotName};
use crate::profile::Extensions;
use crate::profile::wire::HarnessTable;
use crate::slots::Provision;

const PROJECT: &str = "/work/p/henia.toml";

fn env() -> Environment {
    Environment::new(PathBuf::from("/home/u"), BTreeMap::new())
}

fn project(text: &str) -> Layer {
    Layer::parse(LayerOrigin::Project(PathBuf::from(PROJECT)), text)
        .unwrap_or_else(|problems| panic!("the project layer parses: {problems:#?}"))
}

fn user(text: &str) -> Layer {
    Layer::parse(
        LayerOrigin::User(PathBuf::from("/home/u/.config/henia/henia.toml")),
        text,
    )
    .unwrap_or_else(|problems| panic!("the user layer parses: {problems:#?}"))
}

fn merged(layers: &[Layer]) -> Config {
    merge(layers, &env(), &Extensions::embedded()).unwrap_or_else(|problems| {
        panic!(
            "layers merge: {:#?}",
            problems.iter().map(ToString::to_string).collect::<Vec<_>>()
        )
    })
}

fn harness<'a>(config: &'a Config, name: &str) -> &'a HarnessTable {
    let name: HarnessName = name.parse().unwrap_or_else(|error| panic!("{error}"));
    config
        .harnesses()
        .tables()
        .get(&name)
        .unwrap_or_else(|| panic!("harness {name} is configured"))
}

fn names(config: &Config) -> Vec<&str> {
    config
        .harnesses()
        .tables()
        .keys()
        .map(HarnessName::as_str)
        .collect()
}

fn skill_reference(table: &HarnessTable) -> Option<&str> {
    table
        .references
        .as_ref()
        .and_then(|references| references.get("skill"))
        .map(String::as_str)
}

#[test]
fn build_only_config_keeps_profiles() {
    let config = merged(&[Layer::defaults(), project("[build]\noutput = 'dist'\n")]);
    assert_eq!(config.harnesses().selection(), Selection::AllPresets);
    assert_eq!(
        names(&config),
        [
            "agentskills",
            "chatgpt",
            "claude",
            "claude-upload",
            "codex",
            "cursor",
            "gemini",
            "github",
            "omp",
            "opencode",
            "pi"
        ],
        "a build setting keeps every preset"
    );
    let claude = harness(&config, "claude");
    assert_eq!(claude.profile.as_deref(), Some("claude"));
    assert_eq!(claude.directives.as_deref(), Some("xml"));
    assert_eq!(
        skill_reference(claude),
        Some("/{{ name }}"),
        "preset reference formats are minijinja"
    );
    assert_eq!(
        skill_reference(harness(&config, "pi")),
        Some("/skill:{{ name }}")
    );

    let explicit = merged(&[
        Layer::defaults(),
        project("[harness.claude]\nstrict = true\n"),
    ]);
    assert_eq!(names(&explicit), ["claude"]);
    let claude = harness(&explicit, "claude");
    assert_eq!(
        (
            claude.profile.as_deref(),
            claude.directives.as_deref(),
            claude.strict
        ),
        (Some("claude"), Some("xml"), Some(true)),
        "an explicit harness keeps its preset"
    );
}

#[test]
fn load_config() {
    let config = merged(&[project(
        "[build]\noutput='dist'\n[harness.claude]\nprofile='claude'\n",
    )]);
    assert_eq!(names(&config), ["claude"]);
    assert_eq!(
        harness(&config, "claude").profile.as_deref(),
        Some("claude")
    );
    assert_eq!(config.build().output().as_path(), Path::new("/work/p/dist"));

    let problems = Layer::parse(
        LayerOrigin::Project(PathBuf::from(PROJECT)),
        "[build]\nclean = yes\n",
    )
    .err()
    .unwrap_or_else(|| panic!("malformed TOML parses"));
    assert!(!problems.is_empty());
    for problem in &problems {
        let origin = problem.origin().to_string();
        assert!(
            origin.starts_with(&format!("{PROJECT}:2:")),
            "the problem points at its line: {origin}"
        );
    }
}

#[test]
fn profile_extended_arrays_keep_every_layers_items_once() {
    let config = merged(&[
        Layer::defaults(),
        user(
            r#"[harness.claude.config]
model = "sonnet"
[harness.claude.config.hooks]
PreToolUse = [{ hooks = [{ command = "fas" }] }, { hooks = [{ command = "peer" }] }]
Stop = [{ hooks = [{ command = "fas" }] }]
[harness.claude.config.permissions]
allow = ["Read"]
"#,
        ),
        project(
            r#"[harness.claude.config]
model = "opus"
[harness.claude.config.hooks]
PreToolUse = [{ hooks = [{ command = "peer" }] }, { hooks = [{ command = "limen" }] }]
[harness.claude.config.permissions]
allow = ["Bash"]
"#,
        ),
    ]);
    let native = serde_json::to_value(&harness(&config, "claude").config)
        .unwrap_or_else(|error| panic!("{error}"));
    let hook = |command: &str| json!({"hooks": [{"command": command}]});
    assert_eq!(
        native["hooks"]["PreToolUse"],
        Value::Array(vec![hook("fas"), hook("peer"), hook("limen")]),
        "the profile's extended array keeps every layer's items once"
    );
    assert_eq!(native["hooks"]["Stop"], json!([hook("fas")]));
    assert_eq!(native["model"], json!("opus"));
    assert_eq!(
        native["permissions"]["allow"],
        json!(["Bash"]),
        "other config arrays replace"
    );
}

const USER_ROOT: &str = "/home/u/.config/henia";

fn layer(origin: LayerOrigin, text: &str) -> Layer {
    Layer::parse(origin, text).unwrap_or_else(|problems| panic!("the layer parses: {problems:#?}"))
}

fn local_project(text: &str) -> Layer {
    layer(
        LayerOrigin::Local(LocalOf::Project(PathBuf::from("/work/p/henia.local.toml"))),
        text,
    )
}

fn rejected(layers: &[Layer]) -> String {
    match merge(layers, &env(), &Extensions::embedded()) {
        Ok(_) => panic!("the layers merge"),
        Err(problems) => problems
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

fn slot<'a>(config: &'a Config, name: &str) -> &'a SlotSettings {
    let name: SlotName = name.parse().unwrap_or_else(|error| panic!("{error}"));
    config
        .slots()
        .get(&name)
        .unwrap_or_else(|| panic!("slot {name} is configured"))
}

fn disabled(config: &Config, name: &str) -> Vec<String> {
    slot(config, name)
        .disable
        .iter()
        .map(ToString::to_string)
        .collect()
}

fn provisions(entries: &[&str]) -> Vec<Provision> {
    entries
        .iter()
        .map(|entry| entry.parse().unwrap_or_else(|error| panic!("{error}")))
        .collect()
}

fn model(config: &Config) -> Option<&ModelSource> {
    config.lint().semantic().model()
}

fn local_model(config: &Config) -> &Path {
    match model(config) {
        Some(ModelSource::Local(dir)) => dir.as_path(),
        other => panic!("want a local model, got {other:?}"),
    }
}

fn variable<'a>(table: &'a HarnessTable, name: &str) -> Option<&'a str> {
    table
        .variables
        .as_ref()
        .and_then(|variables| variables.get(name))
        .map(String::as_str)
}

#[test]
fn config_data_replaces_arrays_across_layers() {
    let config = merged(&[
        Layer::defaults(),
        user(
            r#"artifacts = ["skills", "agents"]
[shared.mcp.github]
command = "gh-mcp"
args = ["user"]
[harness.codex]
artifacts = ["skills"]
[harness.codex.config]
notify = ["user"]
[harness.codex.variables]
keep = "user"
"#,
        ),
        project(
            r#"artifacts = ["config"]
[shared.mcp.github]
args = ["project"]
[harness.codex]
artifacts = ["config"]
[harness.codex.config]
notify = ["project"]
"#,
        ),
    ]);
    let kinds = [
        ArtifactKind::Skills,
        ArtifactKind::Commands,
        ArtifactKind::Agents,
        ArtifactKind::Config,
    ];
    assert_eq!(
        kinds.map(|kind| config.artifacts().contains(kind)),
        [false, false, false, true],
        "artifacts replace"
    );
    let codex = harness(&config, "codex");
    assert_eq!(codex.artifacts.as_deref(), Some(&["config".to_owned()][..]));
    assert_eq!(
        config.shared().as_map().get("mcp"),
        Some(&json!({"github": {"command": "gh-mcp", "args": ["project"]}})),
        "[shared] merges tables and replaces arrays"
    );
    assert_eq!(
        codex
            .config
            .as_ref()
            .and_then(|config| config.get("notify")),
        Some(&json!(["project"]))
    );
    assert_eq!(variable(codex, "keep"), Some("user"));
}

#[test]
fn explicit_harness_keeps_its_preset() {
    let config = merged(&[
        Layer::defaults(),
        project("[harness.claude]\nstrict = true\n"),
    ]);
    let claude = harness(&config, "claude");
    assert_eq!(claude.profile.as_deref(), Some("claude"));
    assert_eq!(claude.directives.as_deref(), Some("xml"));
    assert_eq!(claude.strict, Some(true));
}

#[test]
fn harness_config_errors() {
    for (config, want) in [
        ("[harness.claude]\nexclude = [\"a\"]\n", "exclude"),
        (
            "[harness.claude.artifact_mappings.agents]\nprofile = \"x\"\n",
            "artifact_mappings",
        ),
        ("[sources]\nx = 1\n", "sources"),
    ] {
        let problems = rejected(&[Layer::defaults(), project(config)]);
        assert!(problems.contains(want), "{config:?}: {problems}");
    }
}

#[test]
fn harness_tables_resolve_status_line_against_their_file() {
    let config = merged(&[project("[harness.claude.statusline]\nfile = \"line.sh\"\n")]);
    assert_eq!(
        harness(&config, "claude").statusline,
        Some(BTreeMap::from([(
            "file".to_owned(),
            json!("/work/p/line.sh")
        )]))
    );
}

#[test]
fn harnesses_rejects_unknown_keys() {
    let problems = rejected(&[project(
        "[build]\noutput = \"x\"\n[harness.pi]\ninclude = [\"a\"]\n",
    )]);
    assert!(problems.contains("harness.pi.include"), "{problems}");
    let config = merged(&[project(
        "[build]\noutput = \"x\"\n[harness.pi.skills]\nstatic = [\"a\"]\n",
    )]);
    let skills = harness(&config, "pi").skills.as_ref();
    assert_eq!(
        skills
            .and_then(|skills| skills.static_names.as_ref())
            .map(Vec::len),
        Some(1)
    );
}

#[test]
fn install_henia_skill() {
    for (text, want) in [
        (
            "[install.claude]\npath = \"~/.claude\"\n",
            CatalogSkill::Install,
        ),
        ("install_henia_skill = false\n", CatalogSkill::Skip),
    ] {
        let config = merged(&[Layer::defaults(), project(text)]);
        assert_eq!(config.catalog_skill, want, "{text:?}");
    }
}

#[test]
fn isolation_reads_the_project_and_its_local() {
    for (project, local, want) in [
        (None, None, Isolation::Shared),
        (Some("[harness.claude]\n"), None, Isolation::Shared),
        (Some("isolation = true\n"), None, Isolation::Isolated),
        (Some("isolation = false\n"), None, Isolation::Shared),
        (None, Some("isolation = true\n"), Isolation::Isolated),
        (
            Some("isolation = true\n"),
            Some("isolation = false\n"),
            Isolation::Shared,
        ),
        (
            Some("isolation = true\n"),
            Some("[build]\n"),
            Isolation::Isolated,
        ),
        (
            Some("[harness.claude]\nisolation = true\n"),
            None,
            Isolation::Shared,
        ),
    ] {
        assert_eq!(Isolation::of(project, local), want, "{project:?} {local:?}");
    }
}

#[test]
fn isolation_holds_while_the_config_is_broken() {
    for (text, want) in [
        ("isolation = true\n[harness\n", Isolation::Isolated),
        ("artifacts = [\nisolation = true\n", Isolation::Shared),
        ("isolation = true\nartifacts = = 1\n", Isolation::Isolated),
        ("isolation = \"yes\"\n", Isolation::Isolated),
        ("broken = = 1\n", Isolation::Shared),
    ] {
        assert_eq!(Isolation::of(Some(text), None), want, "{text:?}");
    }
}

#[test]
fn a_user_config_sets_no_isolation() {
    let local = LayerOrigin::Local(LocalOf::User(PathBuf::from("/home/u/config.local.toml")));
    for layer in [
        user("isolation = true\n"),
        user("isolation = false\n"),
        layer(local, "isolation = true\n"),
        user("[harness.claude]\nisolation = false\n"),
    ] {
        let problem = rejected(&[Layer::defaults(), layer]);
        assert!(
            problem.contains("isolation: only a project's henia.toml"),
            "{problem}"
        );
    }
    merged(&[
        Layer::defaults(),
        project("isolation = true\n"),
        local_project("isolation = false\n"),
    ]);
}

#[test]
fn layered_config_preserves_false_and_merges_tables() {
    let config = merged(&[
        Layer::defaults(),
        user(
            r#"[harness.claude]
profile = "claude"
strict = true
[harness.claude.skills]
static = ["one"]
[harness.claude.variables]
custom = "user"
[harness.claude.tools]
read = "UserRead"
"#,
        ),
        project(
            r#"[harness.claude]
strict = false
[harness.claude.skills]
static = ["two"]
[harness.claude.variables]
custom = "project"
"#,
        ),
    ]);
    assert_eq!(names(&config), ["claude"], "explicit config selects");
    let claude = harness(&config, "claude");
    assert_eq!(claude.strict, Some(false));
    assert_eq!(variable(claude, "custom"), Some("project"));
    assert_eq!(variable(claude, "model_strong"), Some("opus"));
    assert_eq!(
        claude.tools.as_ref().and_then(|tools| tools.get("read")),
        Some(&"UserRead".to_owned())
    );
    assert_eq!(
        claude
            .skills
            .as_ref()
            .and_then(|skills| skills.static_names.clone()),
        Some(vec!["one".to_owned(), "two".to_owned()])
    );
}

#[test]
fn links_resources_layers_the_local_file_over_the_package() {
    let file = |text: &str| {
        Some(toml::from_str::<wire::RuntimeToml>(text).unwrap_or_else(|error| panic!("{error}")))
    };
    let link = "[resources]\nlink = true\n";
    for (committed, local, want) in [
        ("", "", ResourceLinks::Copied),
        (link, "", ResourceLinks::Linked),
        (link, "[resources]\nlink = false\n", ResourceLinks::Copied),
        ("", link, ResourceLinks::Linked),
    ] {
        let settings = runtime(RuntimeSources::new(
            file(link),
            file(committed),
            file(local),
        ));
        assert_eq!(
            settings.links(),
            want,
            "committed {committed:?}, local {local:?}"
        );
    }
}

#[test]
fn local_harness_over_project_without_harness() {
    let config = merged(&[
        project("artifacts = [\"skills\"]\n"),
        local_project("[harness.claude]\nstrict = true\n"),
    ]);
    assert_eq!(harness(&config, "claude").strict, Some(true));
}

#[test]
fn preset_directives_survive_a_custom_profile() {
    let config = merged(&[
        Layer::defaults(),
        project("[harness.claude]\nprofile = \"mine\"\n[harness.custom]\nprofile = \"claude\"\n"),
    ]);
    assert_eq!(
        harness(&config, "claude").directives.as_deref(),
        Some("xml")
    );
}

#[test]
fn rule_config_rejects_unknown_keys() {
    let problems = rejected(&[project(
        r#"[[lint.rules]]
id = "example"
select = "document"
assert = "true"
message = "Test"
severty = "error"
"#,
    )]);
    assert!(problems.contains("severty"), "{problems}");
}

#[test]
fn semantic_model_and_model_path_conflict() {
    let problems = rejected(&[user(
        "[lint.semantic]\nmodel='minishlab/potion-retrieval-32M'\nmodel_path='models/potion'\n",
    )]);
    assert!(problems.contains("mutually exclusive"), "{problems}");
}

#[test]
fn semantic_model_path_expansion() {
    let env = Environment::new(
        PathBuf::from("/home/u"),
        BTreeMap::from([("HENIA_MODELS".to_owned(), "/opt/models".to_owned())]),
    );
    for (path, want) in [
        ("~/models/potion", "/home/u/models/potion"),
        ("$HENIA_MODELS/potion", "/opt/models/potion"),
        ("${HENIA_MODELS}/x", "/opt/models/x"),
        ("/abs/potion", "/abs/potion"),
        ("$HENIA_UNSET/potion", "/potion"),
        ("rel/$HENIA_MODELS_DIR", "/home/u/.config/henia/rel"),
    ] {
        let config = merge(
            &[user(&format!("[lint.semantic]\nmodel_path='{path}'\n"))],
            &env,
            &Extensions::embedded(),
        )
        .unwrap_or_else(|problems| panic!("{path}: {problems:#?}"));
        assert_eq!(local_model(&config), Path::new(want), "{path}");
    }
}

#[test]
fn semantic_model_path_follows_declaring_layer() {
    let declared = "[lint.semantic]\nenabled=true\nmodel_path='models/potion'\n";
    let config = merged(&[
        user(declared),
        project("[lint.config.semantic-content]\nthreshold=0.5\n"),
    ]);
    assert_eq!(
        local_model(&config),
        Path::new(USER_ROOT).join("models/potion")
    );
    let config = merged(&[
        user(declared),
        project("[lint.semantic]\nmodel_path='local-model'\nenabled=false\n"),
    ]);
    assert_eq!(local_model(&config), Path::new("/work/p/local-model"));
    assert_eq!(config.lint().semantic().lint(), SemanticLint::Disabled);
}

#[test]
fn semantic_model_source_follows_latest_layer() {
    let hub = |config: &Config| match model(config) {
        Some(ModelSource::Hub { repo, revision }) => (repo.as_str().to_owned(), revision.clone()),
        other => panic!("want a hub model, got {other:?}"),
    };
    let config = merged(&[
        user("[lint.semantic]\nenabled=true\nmodel_path='models/potion'\n"),
        project("[lint.semantic]\nmodel='minishlab/potion-retrieval-32M'\n"),
    ]);
    assert_eq!(
        hub(&config),
        (
            "minishlab/potion-retrieval-32M".to_owned(),
            HubRevision::Main
        )
    );
    assert_eq!(config.lint().semantic().lint(), SemanticLint::Enabled);

    let pinned = "[lint.semantic]\nmodel='minishlab/potion-retrieval-32M'\nrevision='v1'\n";
    let config = merged(&[
        user(pinned),
        project("[lint.semantic]\nmodel_path='local-model'\n"),
    ]);
    assert_eq!(local_model(&config), Path::new("/work/p/local-model"));

    let config = merged(&[user(pinned), project("[lint.semantic]\nenabled=true\n")]);
    assert_eq!(
        hub(&config),
        (
            "minishlab/potion-retrieval-32M".to_owned(),
            HubRevision::Ref("v1".to_owned())
        )
    );
}

#[test]
fn slot_options() {
    let config = merged(&[
        user("[slots.\"code.style\"]\ndisable = [\"loqui:loqui\"]\n"),
        project(
            "[slots.\"implement.approach\"]\nprovide = [\"ponytail:ponytail\", \"tropos:loqui#tdd\"]\n",
        ),
    ]);
    assert_eq!(config.slots().len(), 2);
    assert_eq!(disabled(&config, "code.style"), ["loqui:loqui"]);
    assert_eq!(slot(&config, "code.style").provide(), []);
    assert_eq!(
        slot(&config, "implement.approach").provide(),
        provisions(&["ponytail:ponytail", "tropos:loqui#tdd"])
    );
    assert_eq!(disabled(&config, "implement.approach"), [] as [String; 0]);
}

#[test]
fn slot_options_local_layer_uses_either_spelling() {
    let config = merged(&[
        project("[slots.\"code.style\"]\ndisable = [\"a:a\"]\n"),
        local_project("[slots.code.style]\ndisable = [\"b:b\"]\n"),
    ]);
    assert_eq!(disabled(&config, "code.style"), ["a:a", "b:b"]);
}

#[test]
fn slot_options_nested_tables() {
    let config = merged(&[
        user(
            "[slots.code.style]\ndisable = [\"loqui:loqui\"]\n[slots.code.style.python]\ndisable = [\"loqui:py\"]\n",
        ),
        project(
            "[slots.implement.approach]\nprovide = [\"ponytail:ponytail\"]\n[slots.\"code.style\"]\ndisable = [\"tropos:style\"]\n",
        ),
    ]);
    assert_eq!(
        disabled(&config, "code.style"),
        ["loqui:loqui", "tropos:style"]
    );
    assert_eq!(disabled(&config, "code.style.python"), ["loqui:py"]);
    assert_eq!(
        slot(&config, "implement.approach").provide(),
        provisions(&["ponytail:ponytail"])
    );
}

#[test]
fn slot_options_rejects_both_spellings_in_one_layer() {
    let problems = rejected(&[project(
        "[slots.\"code.style\"]\ndisable = [\"a:a\"]\n[slots.code.style]\nprovide = [\"b:b\"]\n",
    )]);
    assert!(
        problems.contains("slots.code.style: configured twice"),
        "{problems}"
    );
}

#[test]
fn slot_options_rejects_unknown_option() {
    let problems = rejected(&[project("[slots.code.style]\ndisbale = [\"a:a\"]\n")]);
    assert!(problems.contains("disbale"), "{problems}");
}

#[test]
fn status_line_resolves_and_replaces_per_layer() {
    let config = merged(&[user("[harness.claude.statusline]\nfile = \"line.sh\"\n")]);
    assert_eq!(
        harness(&config, "claude").statusline,
        Some(BTreeMap::from([(
            "file".to_owned(),
            json!(format!("{USER_ROOT}/line.sh"))
        )]))
    );
    let config = merged(&[
        user("[harness.claude.statusline]\nfile = \"line.sh\"\npadding = 1\n"),
        project("[harness.claude.statusline]\ncommand = \"echo hi\"\n"),
    ]);
    assert_eq!(
        harness(&config, "claude").statusline,
        Some(BTreeMap::from([("command".to_owned(), json!("echo hi"))])),
        "the project status line replaces the user's"
    );
}

#[test]
fn user_local_layers_over_the_user_config() {
    let config = merged(&[
        Layer::defaults(),
        user("[harness.claude.variables]\nshared = \"user\"\nkept = \"user\"\n"),
        layer(
            LayerOrigin::Local(LocalOf::User(PathBuf::from(format!(
                "{USER_ROOT}/henia.local.toml"
            )))),
            "[harness.claude.variables]\nshared = \"local\"\n",
        ),
        project("[harness.claude]\nprofile = \"claude\"\n"),
    ]);
    let claude = harness(&config, "claude");
    assert_eq!(variable(claude, "shared"), Some("local"));
    assert_eq!(variable(claude, "kept"), Some("user"));
}

fn user_files<'a>(config: &'a Config, name: &str) -> Option<&'a BTreeSet<String>> {
    let name: HarnessName = name.parse().unwrap_or_else(|error| panic!("{error}"));
    config.harnesses().user_files().get(&name)
}

fn file_source<'a>(table: &'a HarnessTable, file: &str) -> Option<&'a str> {
    table
        .files
        .as_ref()
        .and_then(|files| files.get(file))
        .and_then(|file| file.source.as_deref())
}

#[test]
fn user_files_stay_out_of_project_builds() {
    let config = merged(&[
        Layer::defaults(),
        user(
            "[harness.claude.files]\n\"a.sh\" = { source = \"claude/a.sh\" }\n\"b.sh\" = { source = \"claude/b.sh\" }\n",
        ),
        project("[harness.claude.files]\n\"b.sh\" = { source = \"own/b.sh\" }\n"),
    ]);

    assert_eq!(
        user_files(&config, "claude"),
        Some(&BTreeSet::from(["a.sh".to_owned()])),
        "only the file no later layer redeclares stays the user's"
    );
    assert_eq!(
        file_source(harness(&config, "claude"), "b.sh"),
        Some("own/b.sh")
    );
}

#[test]
fn user_files_resolve_in_the_user_layer_for_home_installs() {
    let config = merged(&[
        Layer::defaults(),
        layer(
            LayerOrigin::Package(
                "pkg".parse().unwrap_or_else(|error| panic!("{error}")),
                PathBuf::from("/pkgs/pkg/henia.toml"),
            ),
            "[harness.claude.files]\n\"b.sh\" = { source = \"own/b.sh\" }\n",
        ),
        user("[harness.claude.files]\n\"a.sh\" = { source = \"claude/a.sh\" }\n"),
    ]);

    assert_eq!(
        user_files(&config, "claude"),
        Some(&BTreeSet::from(["a.sh".to_owned()]))
    );
    assert_eq!(
        file_source(harness(&config, "claude"), "b.sh"),
        Some("own/b.sh"),
        "the package file is not the user's"
    );
}

#[test]
fn harness_name_problem_points_at_its_layer() {
    let Err(problems) = merge(
        &[
            user("[harness.Bad]\nprofile = \"claude\"\n"),
            project("[harness.claude]\nprofile = \"claude\"\n"),
        ],
        &env(),
        &Extensions::embedded(),
    ) else {
        panic!("an invalid harness name merges");
    };

    let origins: Vec<String> = problems
        .iter()
        .filter(|problem| problem.to_string().contains("harness.Bad"))
        .map(|problem| problem.origin().to_string())
        .collect();
    assert_eq!(origins, [format!("{USER_ROOT}/henia.toml")]);
}
