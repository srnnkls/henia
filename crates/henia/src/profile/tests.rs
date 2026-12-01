use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use super::wire::HarnessTable;
use super::{
    Arrays, ArtifactMode, ArtifactModes, ArtifactProfile, Catalog, Compiled, ConfigContent,
    ConfigInput, DirectiveFormat, EntryIdentity, Extensions, FileFormat, FileId, HarnessConfig,
    HarnessProfile, ProfileError, ProfileLayers, Profiling, RenderedConfig, Schemas, SkillMode,
    SkillModes, SkillTarget, Statusline, StatuslineSource, Strictness, StructuredFormat,
};
use crate::config::{ArtifactKind, ArtifactKinds};
use crate::name::{
    ArtifactName, CommandLine, DottedPath, FieldName, FileName, HarnessName, ProfileName, RelPath,
    SkillName,
};
use crate::reference::RefKindTag;

fn parsed<T: std::str::FromStr>(text: &str) -> T
where
    T::Err: std::fmt::Display,
{
    text.parse()
        .unwrap_or_else(|error| panic!("{text:?} parses: {error}"))
}

fn layer_map(entries: &[(&str, &str)]) -> BTreeMap<ProfileName, String> {
    entries
        .iter()
        .map(|(name, text)| (parsed(name), (*text).to_owned()))
        .collect()
}

fn layers(user: &[(&str, &str)], project: &[(&str, &str)]) -> ProfileLayers {
    ProfileLayers::new(layer_map(user), layer_map(project))
}

fn load(layers: &ProfileLayers, name: &str) -> HarnessProfile {
    layers
        .load(&parsed(name))
        .unwrap_or_else(|error| panic!("profile {name} loads: {error}"))
}

fn load_error(layers: &ProfileLayers, name: &str) -> String {
    match layers.load(&parsed(name)) {
        Ok(profile) => panic!("profile {name} loaded: {profile:?}"),
        Err(error) => error.to_string(),
    }
}

fn embedded(name: &str) -> HarnessProfile {
    load(&ProfileLayers::default(), name)
}

fn custom(layer: &str) -> HarnessProfile {
    load(&layers(&[], &[("test", layer)]), "test")
}

fn skill(profile: &HarnessProfile) -> &ArtifactProfile {
    profile
        .skill
        .as_ref()
        .unwrap_or_else(|| panic!("{:?} has a [skill] section", profile.name))
}

fn fields(profile: &ArtifactProfile) -> Vec<&str> {
    profile.fields.iter().map(FieldName::as_str).collect()
}

fn compile_fixture(profile: &str, input: &Value) -> Compiled {
    let ctx = json!({"profile": profile, "variables": {"model_strong": "opus"}, "tools": {"read": "Read"}});
    skill(&embedded(profile))
        .compile("example", input, &ctx)
        .unwrap_or_else(|error| panic!("{profile} compiles {input}: {error}"))
}

fn frontmatter(compiled: &Compiled) -> Value {
    Value::Object(compiled.frontmatter.clone())
}

fn config_input(shared: Value, harness: Value, native: Value, ctx: Value) -> ConfigInput {
    ConfigInput {
        shared,
        harness,
        native,
        ctx,
    }
}

fn render(profile: &HarnessProfile, input: &ConfigInput) -> Result<RenderedConfig, ProfileError> {
    profile.render_config(input, &Schemas::pinned(), Strictness::Warn)
}

fn rendered(profile: &HarnessProfile, input: &ConfigInput) -> RenderedConfig {
    render(profile, input).unwrap_or_else(|error| panic!("config renders: {error}"))
}

fn text<'a>(files: &'a BTreeMap<RelPath, String>, path: &str) -> &'a str {
    files
        .get(&parsed::<RelPath>(path))
        .unwrap_or_else(|| panic!("{path} is emitted among {:?}", files.keys()))
}

fn squeezed(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn toml_value(text: &str) -> Value {
    toml::from_str(text).unwrap_or_else(|error| panic!("{text:?} is TOML: {error}"))
}

fn content_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .filter(|line| !line.trim().is_empty() && !line.trim_start().starts_with('#'))
}

fn toml_keys(text: &str) -> Vec<&str> {
    content_lines(text)
        .map(|line| {
            let line = line.trim();
            if line.starts_with('[') {
                line
            } else {
                line.split_once('=').map_or(line, |(key, _)| key.trim())
            }
        })
        .collect()
}

fn yaml_outline(text: &str) -> Vec<(usize, &str)> {
    let mut open: Vec<(usize, bool)> = Vec::new();
    content_lines(text)
        .map(|line| {
            let content = line.trim_start();
            let indent = line.len() - content.len();
            let item = content.starts_with("- ");
            while open.last().is_some_and(|&(top, top_item)| {
                top > indent || top == indent && (!item || top_item)
            }) {
                open.pop();
            }
            let depth = open.len();
            open.push((indent, item));
            (depth, content.trim_end())
        })
        .collect()
}

fn assert_same_config(format: &str, got: &str, want: &str) {
    match format {
        "toml" => {
            assert_eq!(got.lines().next(), want.lines().next(), "toml header");
            assert_eq!(toml_value(got), toml_value(want), "toml value:\n{got}");
            assert_eq!(toml_keys(got), toml_keys(want), "toml key order:\n{got}");
        }
        "yaml" => {
            assert_eq!(got.lines().next(), want.lines().next(), "yaml header");
            assert_eq!(yaml_outline(got), yaml_outline(want), "yaml value:\n{got}");
        }
        _ => assert_eq!(got, want, "{format}"),
    }
}

fn table(text: &str) -> HarnessTable {
    toml::from_str(text).unwrap_or_else(|error| panic!("{text:?} is a harness table: {error}"))
}

fn harness(
    text: &str,
    layers: &ProfileLayers,
    user_files: &[&str],
) -> Result<HarnessConfig, Vec<ProfileError>> {
    let user_files: BTreeSet<String> = user_files.iter().map(|file| (*file).to_owned()).collect();
    HarnessConfig::try_from((
        parsed::<HarnessName>("claude"),
        table(text),
        layers,
        &user_files,
        &ArtifactKinds::default(),
    ))
}

fn messages(errors: &[ProfileError]) -> String {
    errors
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}

fn harness_ok(text: &str, layers: &ProfileLayers) -> HarnessConfig {
    harness(text, layers, &[])
        .unwrap_or_else(|errors| panic!("{text:?} parses: {}", messages(&errors)))
}

fn agent_fields(config: &HarnessConfig) -> Option<Vec<&str>> {
    config.agents.profile.as_ref().map(fields)
}

#[test]
fn all_skill_profiles() {
    let input = json!({
        "name": "example",
        "description": "Example skill",
        "metadata": {"owner": "team"},
        "henia": {"variables": {"priority": "high"}}
    });
    for profile in [
        "claude",
        "claude-upload",
        "codex",
        "chatgpt",
        "opencode",
        "gemini",
        "github",
        "cursor",
        "agentskills",
    ] {
        let compiled = compile_fixture(profile, &input);
        assert!(
            compiled.warnings.is_empty(),
            "{profile}: {:?}",
            compiled.warnings
        );
        assert!(compiled.files.is_empty(), "{profile}: {:?}", compiled.files);
        assert_eq!(
            compiled
                .frontmatter
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["description", "metadata", "name"],
            "{profile}"
        );
    }
}

#[test]
fn computed_vendor_mappings() {
    let compiled = compile_fixture(
        "claude",
        &json!({
            "name": "example",
            "description": "Example skill",
            "model_tier": "strong",
            "tools": ["read"],
            "henia": {"auto_invoke": false, "user_invocable": false}
        }),
    );
    assert_eq!(
        frontmatter(&compiled),
        json!({
            "name": "example",
            "description": "Example skill",
            "model": "opus",
            "allowed-tools": "Read",
            "disable-model-invocation": true,
            "user-invocable": false
        })
    );
    assert!(compiled.warnings.is_empty(), "{:?}", compiled.warnings);

    for profile in ["codex", "chatgpt"] {
        let compiled = compile_fixture(
            profile,
            &json!({
                "name": "example",
                "description": "Example skill",
                "henia": {
                    "auto_invoke": false,
                    "targets": {profile: {"openai": {"interface": {"display_name": "Example"}}}}
                }
            }),
        );
        let sidecar = text(&compiled.files, "skills/example/agents/openai.yaml");
        assert!(
            sidecar.contains("allow_implicit_invocation: false"),
            "{profile}: {sidecar}"
        );
        assert!(
            sidecar.contains("display_name: Example"),
            "{profile}: {sidecar}"
        );
        assert_eq!(
            compiled.frontmatter.len(),
            2,
            "{profile}: sidecar leaked into frontmatter: {:?}",
            compiled.frontmatter
        );
    }
}

#[test]
fn native_overrides_and_unsupported_fields() {
    let compiled = compile_fixture(
        "claude",
        &json!({
            "name": "example",
            "description": "Example",
            "henia": {
                "auto_invoke": false,
                "targets": {"claude": {"frontmatter": {"disable-model-invocation": false, "context": "fork"}}}
            }
        }),
    );
    assert_eq!(
        compiled.frontmatter.get("disable-model-invocation"),
        Some(&json!(false))
    );
    assert_eq!(compiled.frontmatter.get("context"), Some(&json!("fork")));

    let compiled = compile_fixture(
        "opencode",
        &json!({"name": "example", "description": "Example", "allowed_tools": ["read"]}),
    );
    assert_eq!(compiled.warnings.len(), 1, "{:?}", compiled.warnings);
    assert_eq!(compiled.frontmatter.len(), 2, "{:?}", compiled.frontmatter);
}

#[test]
fn profile_resolution_and_custom_expressions() {
    let layers = layers(
        &[(
            "custom",
            "fields = [\"name\", \"description\", \"enabled\"]\n[computed]\nenabled = \"false\"\n",
        )],
        &[(
            "custom",
            r#"[computed]
enabled = 'input.description == "Example"'
[files.manifest]
path = "manifest/{name}.json"
format = "json"
value = '{"skill": input.name}'
"#,
        )],
    );
    let profile = load(&layers, "custom");
    let compiled = skill(&profile)
        .compile(
            "example",
            &json!({"name": "example", "description": "Example"}),
            &json!({"profile": "custom"}),
        )
        .unwrap_or_else(|error| panic!("custom compiles: {error}"));
    assert_eq!(compiled.frontmatter.get("enabled"), Some(&json!(true)));
    let manifest = text(&compiled.files, "manifest/example.json");
    assert!(manifest.contains(r#""skill": "example""#), "{manifest}");
}

#[test]
fn text_sidecar_renders_its_value() {
    let profile = custom(
        "fields = [\"name\", \"description\"]\n[files.notes]\npath = \"notes/{name}.txt\"\nformat = \"text\"\nvalue = '\"about \" ~ input.name'\n",
    );
    let compiled = skill(&profile)
        .compile(
            "example",
            &json!({"name": "example", "description": "Example"}),
            &json!({}),
        )
        .unwrap_or_else(|error| panic!("a text sidecar compiles: {error}"));
    assert_eq!(text(&compiled.files, "notes/example.txt"), "about example");

    let profile = custom(
        "fields = [\"name\", \"description\"]\n[files.notes]\npath = \"notes.txt\"\nformat = \"text\"\nvalue = '{\"a\": 1}'\n",
    );
    match skill(&profile).compile(
        "example",
        &json!({"name": "example", "description": "Example"}),
        &json!({}),
    ) {
        Ok(compiled) => panic!("a text sidecar took a table: {:?}", compiled.files),
        Err(error) => assert_eq!(error.to_string(), "text file notes must evaluate to string"),
    }
    assert_eq!(
        load_error(
            &layers(
                &[],
                &[(
                    "invalid",
                    "fields = [\"name\"]\n[files.x]\npath = \"x\"\nformat = \"ini\"\nvalue = '\"x\"'\n"
                )]
            ),
            "invalid"
        ),
        "profile invalid: file x: format must be yaml, json or text"
    );
}

#[test]
fn profile_rejects_invalid_expressions_and_paths() {
    for layer in [
        "fields = [\"name\"]\n[computed]\nname = \"unknown.field\"\n",
        "fields = [\"name\"]\n[files.escape]\npath = \"../escape\"\nformat = \"text\"\nvalue = '\"bad\"'\n",
        "fields = [\"name\"]\n[files.escape]\npath = \"a/../escape\"\nformat = \"text\"\nvalue = '\"bad\"'\n",
    ] {
        load_error(&layers(&[], &[("invalid", layer)]), "invalid");
    }
}

#[test]
fn profile_rejects_non_data_and_invalid_output_types() {
    for layer in [
        "fields = [\"name\", \"description\", \"custom\"]\n[computed]\ncustom = \"toolNames\"\n",
        "fields = [\"name\", \"description\", \"enabled\"]\n[computed]\nenabled = \"'false'\"\n",
        "fields = [\"name\", \"description\"]\n[files.invalid]\npath = \"output.yaml\"\nformat = \"yaml\"\nvalue = \"toolNames\"\n",
    ] {
        let profile = load(&layers(&[], &[("invalid", layer)]), "invalid");
        let compiled = skill(&profile).compile(
            "example",
            &json!({"name": "example", "description": "Example"}),
            &json!({}),
        );
        assert!(
            compiled.is_err(),
            "accepted invalid output of {layer:?}: {compiled:?}"
        );
    }
}

#[test]
fn resources_setting() {
    let profile = embedded("claude");
    let compile = |resources: Value| {
        skill(&profile).compile(
            "example",
            &json!({"name": "example", "description": "Example", "henia": {"resources": resources}}),
            &json!({"profile": "claude"}),
        )
    };
    let compiled = compile(json!({"disclosure": false}))
        .unwrap_or_else(|error| panic!("disclosure compiles: {error}"));
    assert!(
        !compiled.frontmatter.contains_key("henia"),
        "henia settings reached the output"
    );
    if let Err(error) = compile(json!({"package": {"languages/": "languages/"}})) {
        panic!("package resources: {error}");
    }
    for bad in [
        json!({"disclosure": "no"}),
        json!({"toc": false}),
        json!("off"),
        json!({"package": {"languages/": "../languages/"}}),
    ] {
        assert!(compile(bad.clone()).is_err(), "accepted {bad}");
    }
}

#[test]
fn sectioned_profile_layers() {
    let layers = layers(
        &[("codex", "fields = [\"license\"]\n")],
        &[
            ("codex", "[config.files.main]\narrays = \"concat\"\n"),
            ("mixed", "fields = [\"name\"]\n[skill]\ncontrols = []\n"),
            ("commands", "[command]\nfields = [\"name\"]\n"),
            ("badxml", "directives = \"html\"\n"),
        ],
    );
    let codex = load(&layers, "codex");
    assert_eq!(codex.directives, DirectiveFormat::Keep);
    assert_eq!(
        fields(skill(&codex)),
        [
            "name",
            "description",
            "license",
            "compatibility",
            "metadata",
            "license"
        ],
        "flat user layer did not merge into [skill]"
    );
    let main = codex
        .config_files
        .get(&FileId::Main)
        .unwrap_or_else(|| panic!("project [config] override lost the main file"));
    assert_eq!(main.arrays, Arrays::Concat);
    assert_eq!(main.path.as_str(), "config.toml");
    let openai = skill(&codex)
        .sidecars
        .get(&parsed::<FileName>("openai"))
        .unwrap_or_else(|| panic!("project [config] override lost the openai sidecar"));
    assert_eq!(openai.path.0, "skills/{name}/agents/openai.yaml");

    let mixed = load_error(&layers, "mixed");
    assert!(mixed.contains("[skill]"), "{mixed}");
    load_error(&layers, "commands");
    load_error(&layers, "badxml");
}

#[test]
fn profile_sections() {
    let layers = layers(
        &[],
        &[
            ("custom", "[skill]\nfields = [\"name\"]\n"),
            (
                "both",
                "[skill]\nfields = [\"name\"]\n[agent]\nfields = [\"description\"]\n",
            ),
        ],
    );
    assert_eq!(
        agent_fields(&harness_ok("profile = \"custom\"\n", &layers)),
        None,
        "a harness profile without [agent] mapped agents"
    );
    assert_eq!(
        agent_fields(&harness_ok("[agents]\nprofile = \"custom\"\n", &layers)),
        Some(vec!["name"]),
        "a per-type profile did not map agents through its skill section"
    );
    assert_eq!(
        agent_fields(&harness_ok("profile = \"both\"\n", &layers)),
        Some(vec!["description"]),
        "[agent] did not win"
    );
    assert_eq!(
        agent_fields(&harness_ok("[agents]\nprofile = \"both\"\n", &layers)),
        Some(vec!["description"]),
        "[agent] did not win for a per-type profile"
    );
    let commands = harness_ok("[commands]\nprofile = \"custom\"\n", &layers);
    assert!(commands.commands.profile.is_none(), "commands were mapped");
}

#[test]
fn per_type_profiles_validate_at_load() {
    let layers = layers(
        &[],
        &[("claude-agent", "fields = [\"name\", \"description\"]\n")],
    );
    assert!(
        harness(
            "profile = \"claude\"\n[agents]\nprofile = \"missing-profile\"\n",
            &layers,
            &[]
        )
        .is_err(),
        "accepted an unknown per-type profile"
    );
    match harness(
        "profile = \"claude\"\n[skills]\nlayout = \"flat\"\n",
        &layers,
        &[],
    ) {
        Ok(_) => panic!("accepted a skill profile with a flat skills layout"),
        Err(errors) => assert!(
            messages(&errors).contains("skill profiles require the nested layout"),
            "{}",
            messages(&errors)
        ),
    }
    if let Err(errors) = harness(
        "profile = \"claude\"\n[agents]\nprofile = \"claude-agent\"\nlayout = \"flat\"\n",
        &layers,
        &[],
    ) {
        panic!("rejected a flat agent profile: {}", messages(&errors));
    }
}

#[test]
fn harness_config_parses_tables() {
    let config = match harness(
        r#"profile = "claude"
strict = true
directives = "md"
[skills]
default = "dynamic"
hybrid = ["a"]
static = ["b"]
catalog = false
[agents]
default = "dynamic"
static = ["x"]
[references]
skill = "/skill:{{ name }}"
[files."x.md"]
source = "/src/a.md"
[files."y.md"]
source = "/src/b.md"
[statusline]
command = "starship statusline"
padding = 1
"#,
        &ProfileLayers::default(),
        &["x.md"],
    ) {
        Ok(config) => config,
        Err(errors) => panic!("the claude table parses: {}", messages(&errors)),
    };
    assert_eq!(config.strictness, Strictness::Fail);
    assert_eq!(config.directives, DirectiveFormat::Markdown);
    match &config.profiling {
        Profiling::Profiled {
            profile,
            statusline,
            ..
        } => {
            assert_eq!(profile.name.as_str(), "claude");
            assert_eq!(
                statusline.as_ref(),
                Some(&Statusline {
                    source: StatuslineSource::Command(parsed::<CommandLine>("starship statusline")),
                    padding: Some(1),
                    refresh_interval: None,
                    hide_vim_mode: None,
                })
            );
        }
        Profiling::Unprofiled => panic!("a claude table parsed unprofiled"),
    }
    match &config.skills {
        SkillTarget::Profiled { modes, catalog, .. } => {
            assert_eq!(
                modes,
                &SkillModes {
                    default: SkillMode::Dynamic,
                    listed: BTreeMap::from([
                        (parsed::<SkillName>("a"), SkillMode::Hybrid),
                        (parsed::<SkillName>("b"), SkillMode::Static),
                    ]),
                }
            );
            assert_eq!(*catalog, Catalog::Skip);
        }
        SkillTarget::Unprofiled { .. } => panic!("claude skills parsed unprofiled"),
    }
    assert_eq!(
        config.agents.modes,
        ArtifactModes {
            default: ArtifactMode::Dynamic,
            listed: BTreeMap::from([(parsed::<ArtifactName>("x"), ArtifactMode::Static)]),
        }
    );
    let reference = config
        .references
        .get(&RefKindTag::Skill)
        .unwrap_or_else(|| panic!("the skill reference format parses"));
    assert!(
        format!("{reference:?}").contains("/skill:{{ name }}"),
        "{reference:?}"
    );
    let origin = |path: &str| {
        let file = config
            .files
            .get(&parsed::<RelPath>(path))
            .unwrap_or_else(|| panic!("support file {path} parses"));
        format!("{file:?}")
    };
    assert!(
        origin("x.md").contains("origin: User"),
        "{}",
        origin("x.md")
    );
    assert!(
        origin("y.md").contains("origin: Project"),
        "{}",
        origin("y.md")
    );
}

#[test]
fn unprofiled_harness_needs_a_profile_for_config_and_statusline() {
    let layers = ProfileLayers::default();
    for text in [
        "[config]\nmodel = \"opus\"\n",
        "[statusline]\ncommand = \"starship statusline\"\n",
    ] {
        match harness(text, &layers, &[]) {
            Ok(config) => panic!("accepted {text:?} without a profile: {config:?}"),
            Err(errors) => assert!(
                messages(&errors)
                    .contains("config and statusline need a profile with [config] files"),
                "{}",
                messages(&errors)
            ),
        }
    }
    let plain = harness_ok("layout = \"flat\"\n", &layers);
    assert!(matches!(plain.profiling, Profiling::Unprofiled));
}

#[test]
fn extensions_merge_across_layers() {
    let extensions = Extensions::layered(&layers(
        &[(
            "custom",
            "[config.files.main]\npath = \"c.json\"\nformat = \"json\"\nextend = [\"hooks\"]\n",
        )],
        &[(
            "claude",
            "[config.files.main]\nextend = [\"permissions.allow\"]\n",
        )],
    ));
    let paths = |name: &str| -> Vec<String> {
        extensions
            .paths(&parsed(name))
            .iter()
            .map(DottedPath::to_string)
            .collect()
    };
    assert_eq!(
        paths("claude"),
        [
            "hooks",
            "main.hooks",
            "main.permissions.allow",
            "permissions.allow"
        ]
    );
    assert_eq!(paths("custom"), ["hooks", "main.hooks"]);
    assert_eq!(paths("codex"), Vec::<String>::new());
}

#[test]
fn embedded_entries_declare_their_identity() {
    let by_shape = |paths: &[&str]| -> BTreeMap<DottedPath, EntryIdentity> {
        paths
            .iter()
            .map(|path| (parsed(path), EntryIdentity::ByShape))
            .collect()
    };
    let content = |profile: &str, id: &str| -> ConfigContent {
        let file_id = if id == "main" {
            FileId::Main
        } else {
            FileId::Named(parsed(id))
        };
        embedded(profile)
            .config_files
            .get(&file_id)
            .unwrap_or_else(|| panic!("{profile} has config file {id}"))
            .content
            .clone()
    };
    let merged = |format, paths: &[&str]| ConfigContent::Merged {
        format,
        entries: by_shape(paths),
    };
    assert_eq!(
        content("claude", "main"),
        merged(
            StructuredFormat::Json,
            &["permissions.allow", "permissions.deny", "permissions.ask"]
        )
    );
    assert_eq!(
        content("claude", "user"),
        merged(StructuredFormat::Json, &["mcpServers"])
    );
    assert_eq!(
        content("claude", "mcp"),
        ConfigContent::Whole {
            format: FileFormat::Json
        }
    );
    assert_eq!(
        content("claude", "statusline"),
        ConfigContent::Whole {
            format: FileFormat::Text
        }
    );
    assert_eq!(
        content("codex", "main"),
        merged(StructuredFormat::Toml, &["mcp_servers"])
    );
    assert_eq!(content("omp", "main"), merged(StructuredFormat::Yaml, &[]));
    assert_eq!(
        content("omp", "mcp"),
        merged(StructuredFormat::Json, &["mcpServers"])
    );
    assert_eq!(content("pi", "main"), merged(StructuredFormat::Json, &[]));
    assert_eq!(
        content("pi", "mcp"),
        merged(StructuredFormat::Json, &["mcpServers"])
    );
}

#[test]
fn config_native_arrays() {
    for (arrays, want) in [
        ("", r#"["native"]"#),
        ("arrays = \"replace\"\n", r#"["native"]"#),
        ("arrays = \"concat\"\n", r#"["generated","native"]"#),
    ] {
        let profile = custom(&format!(
            "[config.files.main]\npath = \"c.json\"\nformat = \"json\"\n{arrays}value = '{{\"list\": [\"generated\"]}}'\n"
        ));
        let output = rendered(
            &profile,
            &config_input(
                json!({}),
                json!({}),
                json!({"list": ["native"]}),
                json!({"name": "test"}),
            ),
        );
        let got: String = text(&output.files, "c.json").split_whitespace().collect();
        assert!(
            got.contains(&format!(r#""list":{want}"#)),
            "arrays {arrays:?}: {got}"
        );
    }
}

#[test]
fn config_omits_empty_files() {
    let profile = custom(
        r#"[config.files.mcp]
path = "mcp.json"
format = "json"
value = '{"mcpServers": shared.mcp | default(none)}'
[config.files.main]
path = "settings.json"
format = "json"
"#,
    );
    let empty = rendered(
        &profile,
        &config_input(json!({}), json!({}), json!({}), json!({"name": "test"})),
    );
    assert!(empty.files.is_empty(), "emitted {:?}", empty.files);
    let filled = rendered(
        &profile,
        &config_input(
            json!({}),
            json!({}),
            json!({"model": "opus"}),
            json!({"name": "test"}),
        ),
    );
    assert_eq!(
        filled.files.keys().map(RelPath::as_str).collect::<Vec<_>>(),
        ["settings.json"],
        "native data did not fill the main file"
    );
}

#[test]
fn config_native_addresses_files_by_id() {
    let profile = custom(
        "[config.files.main]\npath = \"main.yaml\"\nformat = \"yaml\"\n[config.files.models]\npath = \"models.yaml\"\nformat = \"yaml\"\n",
    );
    let output = rendered(
        &profile,
        &config_input(
            json!({}),
            json!({}),
            json!({"theme": "dark", "models": {"fast": "small"}}),
            json!({"name": "test"}),
        ),
    );
    assert_eq!(text(&output.files, "main.yaml"), "theme: dark\n");
    assert_eq!(text(&output.files, "models.yaml"), "fast: small\n");

    let without_main = custom("[config.files.mcp]\npath = \"mcp.json\"\nformat = \"json\"\n");
    assert!(
        render(
            &without_main,
            &config_input(json!({}), json!({}), json!({"theme": "dark"}), json!({}))
        )
        .is_err(),
        "accepted native keys without a main file"
    );
}

#[test]
fn config_formats_are_deterministic() {
    let value = r#"{"zeta": 1, "alpha": {"beta": true, "aleph": "x"}, "list": [2, 1]}"#;
    for (format, expected) in [
        (
            "json",
            "{\n  \"$schema\": \"https://example.com/s.json\",\n  \"alpha\": {\n    \"aleph\": \"x\",\n    \"beta\": true\n  },\n  \"list\": [\n    2,\n    1\n  ],\n  \"zeta\": 1\n}\n",
        ),
        (
            "yaml",
            "# yaml-language-server: $schema=https://example.com/s.json\nalpha:\n    aleph: x\n    beta: true\nlist:\n    - 2\n    - 1\nzeta: 1\n",
        ),
        (
            "toml",
            "#:schema https://example.com/s.json\n\nlist = [2, 1]\nzeta = 1\n\n[alpha]\naleph = 'x'\nbeta = true\n",
        ),
    ] {
        let path = format!("c.{format}");
        for _ in 0..5 {
            let profile = custom(&format!(
                "[config.files.main]\npath = \"{path}\"\nformat = \"{format}\"\nschema = \"https://example.com/s.json\"\nvalue = '{value}'\n"
            ));
            let output = rendered(
                &profile,
                &config_input(json!({}), json!({}), json!({}), json!({})),
            );
            assert_same_config(format, text(&output.files, &path), expected);
        }
    }
}

#[test]
fn config_extensions_address_native_keys() {
    let extensions = Extensions::layered(&layers(
        &[],
        &[(
            "test",
            "[config.files.main]\npath = \"c.json\"\nformat = \"json\"\nextend = [\"hooks\"]\n[config.files.mcp]\npath = \"m.json\"\nformat = \"json\"\nextend = [\"servers.list\"]\n",
        )],
    ));
    let paths: Vec<String> = extensions
        .paths(&parsed("test"))
        .iter()
        .map(DottedPath::to_string)
        .collect();
    assert_eq!(paths, ["hooks", "main.hooks", "mcp.servers.list"]);
}

#[test]
fn config_rejects_invalid_definitions() {
    for layer in [
        "[config.files.a]\npath = \"c.ini\"\nformat = \"ini\"\n",
        "[config.files.a]\npath = \"c.json\"\nformat = \"json\"\narrays = \"merge\"\n",
        "[config.files.a]\npath = \"../c.json\"\nformat = \"json\"\n",
        "[config.files.a]\npath = \"c.json\"\nformat = \"json\"\n[config.files.b]\npath = \"c.json\"\nformat = \"json\"\n",
        "[config.files.a]\npath = \"c.json\"\nformat = \"json\"\nvalue = \"input.name\"\n",
        "[config.files.a]\npath = \"c.json\"\nformat = \"json\"\nextend = [\"hooks.\"]\n",
    ] {
        load_error(&layers(&[], &[("invalid", layer)]), "invalid");
    }
    let text_file =
        custom("[config.files.main]\npath = \"c.txt\"\nformat = \"text\"\nvalue = '\"x\"'\n");
    assert!(
        render(
            &text_file,
            &config_input(json!({}), json!({}), json!({"a": 1}), json!({}))
        )
        .is_err(),
        "text file accepted native data"
    );
}

#[test]
fn bundled_mcp_headers() {
    let shared = json!({"mcp": {"docs": {"url": "https://docs.example.com/mcp", "headers": {
        "Authorization": "Bearer $DOCS_TOKEN", "X-Team": "$TEAM_ID", "X-Client": "henia"
    }}}});
    let render_bundled = |name: &str| {
        render(
            &embedded(name),
            &config_input(
                shared.clone(),
                json!({}),
                json!({}),
                json!({"name": name, "profile": name}),
            ),
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"))
    };
    for (name, file, fragments) in [
        (
            "claude",
            ".mcp.json",
            [
                r#""Authorization": "Bearer ${DOCS_TOKEN}""#,
                r#""X-Team": "${TEAM_ID}""#,
                r#""X-Client": "henia""#,
            ],
        ),
        (
            "pi",
            "mcp.json",
            [
                r#""Authorization": "Bearer ${DOCS_TOKEN}""#,
                r#""X-Team": "${TEAM_ID}""#,
                r#""X-Client": "henia""#,
            ],
        ),
        (
            "omp",
            "mcp.json",
            [
                r#""Authorization": "!printf 'Bearer %s' \"$DOCS_TOKEN\"""#,
                r#""X-Team": "TEAM_ID""#,
                r#""X-Client": "henia""#,
            ],
        ),
    ] {
        let output = render_bundled(name);
        let out = text(&output.files, file);
        for fragment in fragments {
            assert!(
                out.contains(fragment),
                "{name} {file} lacks {fragment}:\n{out}"
            );
        }
        assert!(
            output.warnings.is_empty(),
            "{name} warnings = {:?}",
            output.warnings
        );
    }

    let codex = render_bundled("codex");
    let config = toml_value(text(&codex.files, "config.toml"));
    for (pointer, want) in [
        ("/mcp_servers/docs/bearer_token_env_var", "DOCS_TOKEN"),
        ("/mcp_servers/docs/env_http_headers/X-Team", "TEAM_ID"),
        ("/mcp_servers/docs/http_headers/X-Client", "henia"),
    ] {
        assert_eq!(
            config.pointer(pointer),
            Some(&json!(want)),
            "codex config.toml {pointer}:\n{config}"
        );
    }
    assert!(
        codex.warnings.is_empty(),
        "codex warnings = {:?}",
        codex.warnings
    );
}

#[test]
fn bundled_config_sections() {
    let shared = json!({"mcp": {
        "github": {"command": "gh-mcp", "env": {"GITHUB_TOKEN": "$GITHUB_TOKEN", "LOG_LEVEL": "debug"}},
        "docs": {"url": "https://docs.example.com/mcp"}
    }});
    let render_with = |name: &str, shared: Value, native: Value| {
        render(
            &embedded(name),
            &config_input(
                shared,
                json!({}),
                native,
                json!({"name": name, "profile": name}),
            ),
        )
    };

    let claude = render_with(
        "claude",
        shared.clone(),
        json!({"permissions": {"allow": ["Read"]}}),
    )
    .unwrap_or_else(|error| panic!("claude: {error}"));
    let mcp = text(&claude.files, ".mcp.json");
    for fragment in [
        r#""GITHUB_TOKEN": "${GITHUB_TOKEN}""#,
        r#""LOG_LEVEL": "debug""#,
        r#""type": "http""#,
    ] {
        assert!(mcp.contains(fragment), "{mcp} lacks {fragment}");
    }
    assert!(claude.warnings.is_empty(), "{:?}", claude.warnings);

    let codex = render_with("codex", shared, json!({"approval_policy": "never"}))
        .unwrap_or_else(|error| panic!("codex: {error}"));
    let toml = toml_value(text(&codex.files, "config.toml"));
    assert_eq!(
        toml.pointer("/mcp_servers/github/env_vars"),
        Some(&json!(["GITHUB_TOKEN"])),
        "{toml}"
    );
    assert_eq!(
        toml.pointer("/mcp_servers/github/env/LOG_LEVEL"),
        Some(&json!("debug")),
        "{toml}"
    );
    assert!(codex.warnings.is_empty(), "{:?}", codex.warnings);

    let invalid = render_with("codex", json!({}), json!({"approval_policy": "sometimes"}))
        .unwrap_or_else(|error| panic!("a schema violation failed the render: {error}"));
    assert_eq!(
        invalid.warnings.len(),
        1,
        "schema violation not reported: {:?}",
        invalid.warnings
    );

    let renamed = json!({"mcp": {"x": {"command": "x", "env": {"TOKEN": "$OTHER"}}}});
    match render_with("codex", renamed, json!({})) {
        Ok(output) => panic!("codex accepted a renamed env reference: {:?}", output.files),
        Err(error) => assert!(error.to_string().contains("by name only"), "{error}"),
    }
}

#[test]
fn schema_unavailable_is_reported() {
    match Schemas::pinned().validate("https://example.com/unknown.json", &json!({})) {
        Ok(()) => panic!("validated against an unknown schema"),
        Err(error) => assert!(error.to_string().contains("unavailable"), "{error}"),
    }
}

#[test]
fn claude_status_line() {
    let profile = embedded("claude");
    let render_line = |statusline: &Value| {
        render(
            &profile,
            &config_input(
                json!({}),
                json!({"statusline": statusline}),
                json!({}),
                json!({}),
            ),
        )
    };
    for (statusline, want) in [
        (
            json!({"command": "starship statusline", "padding": 1}),
            r#""command": "starship statusline", "padding": 1,"#,
        ),
        (
            json!({"script": "echo hi", "content": "#!/bin/sh\necho hi", "refresh_interval": 5}),
            r#""command": "\"${CLAUDE_CONFIG_DIR:-$HOME/.claude}/statusline.sh\"", "refreshInterval": 5,"#,
        ),
        (
            json!({"file": "/src/line.sh", "content": "#!/bin/sh\necho hi"}),
            r#""command": "\"${CLAUDE_CONFIG_DIR:-$HOME/.claude}/statusline.sh\"","#,
        ),
    ] {
        let output =
            render_line(&statusline).unwrap_or_else(|error| panic!("{statusline}: {error}"));
        let settings = squeezed(text(&output.files, "settings.json"));
        assert!(settings.contains(want), "{statusline}: {settings}");
        assert!(
            settings.contains(r#""type": "command""#),
            "{statusline}: {settings}"
        );
        assert!(
            output.warnings.is_empty(),
            "{statusline}: {:?}",
            output.warnings
        );
        let script = output.files.get(&parsed::<RelPath>("statusline.sh"));
        match statusline.get("content").and_then(Value::as_str) {
            Some(content) => {
                assert_eq!(script.map(String::as_str), Some(content), "{statusline}");
                assert_eq!(
                    output
                        .modes
                        .get(&parsed::<RelPath>("statusline.sh"))
                        .map(|mode| mode.bits()),
                    Some(0o755),
                    "{statusline}"
                );
            }
            None => assert!(script.is_none(), "{statusline}: deployed {script:?}"),
        }
    }
    for bad in [json!({}), json!({"command": "a", "script": "b"})] {
        assert!(render_line(&bad).is_err(), "accepted {bad}");
    }
}

#[test]
fn config_drops_nil_array_items() {
    let profile = custom(
        "[config.files.main]\npath = \"c.toml\"\nformat = \"toml\"\nvalue = '{\"args\": [none, \"kept\"]}'\n",
    );
    let output = rendered(
        &profile,
        &config_input(json!({}), json!({}), json!({}), json!({})),
    );
    assert_eq!(
        toml_value(text(&output.files, "c.toml")),
        json!({"args": ["kept"]})
    );
}

#[test]
fn pi_and_omp_profiles() {
    let shared =
        json!({"mcp": {"gh": {"command": "gh-mcp", "env": {"GITHUB_TOKEN": "$GITHUB_TOKEN"}}}});
    for (name, want) in [
        ("pi", r#""GITHUB_TOKEN": "${GITHUB_TOKEN}""#),
        ("omp", r#""GITHUB_TOKEN": "GITHUB_TOKEN""#),
    ] {
        let profile = embedded(name);
        let ctx = json!({"name": name, "profile": name});
        let output = render(
            &profile,
            &config_input(shared.clone(), json!({}), json!({}), ctx.clone()),
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"));
        let mcp = text(&output.files, "mcp.json");
        assert!(mcp.contains(want), "{name}: {mcp}");
        assert!(output.warnings.is_empty(), "{name}: {:?}", output.warnings);

        let compiled = skill(&profile)
            .compile(
                "demo",
                &json!({"name": "demo", "description": "Demo.", "henia": {"auto_invoke": false}}),
                &ctx,
            )
            .unwrap_or_else(|error| panic!("{name} skill: {error}"));
        assert_eq!(
            compiled.frontmatter.get("disable-model-invocation"),
            Some(&json!(true)),
            "{name}"
        );
        assert!(
            compiled.warnings.is_empty(),
            "{name}: {:?}",
            compiled.warnings
        );
    }
}

#[test]
fn harness_artifacts_fall_back_to_the_config_artifacts() {
    let configured = ArtifactKinds(
        crate::name::NonEmptySet::new(BTreeSet::from([ArtifactKind::Skills, ArtifactKind::Agents]))
            .expect("two kinds"),
    );
    let parse = |text: &str| {
        HarnessConfig::try_from((
            parsed::<HarnessName>("claude"),
            table(text),
            &ProfileLayers::default(),
            &BTreeSet::new(),
            &configured,
        ))
        .unwrap_or_else(|errors| panic!("{text:?} parses: {}", messages(&errors)))
    };

    for text in [
        "profile = \"claude\"\n",
        "profile = \"claude\"\nartifacts = []\n",
    ] {
        assert_eq!(parse(text).artifacts, configured, "{text}");
    }
    let own = parse("profile = \"claude\"\nartifacts = [\"commands\"]\n");
    assert_eq!(
        own.artifacts,
        ArtifactKinds(crate::name::NonEmptySet::from_one(ArtifactKind::Commands))
    );
}

#[test]
fn strict_harness_fails_on_a_schema_violation() {
    let input = config_input(
        json!({}),
        json!({}),
        json!({"approval_policy": "sometimes"}),
        json!({"name": "codex", "profile": "codex"}),
    );
    let codex = embedded("codex");

    let warned = codex
        .render_config(&input, &Schemas::pinned(), Strictness::Warn)
        .unwrap_or_else(|error| panic!("a warned schema violation failed: {error}"));
    assert_eq!(warned.warnings.len(), 1, "{:?}", warned.warnings);

    match codex.render_config(&input, &Schemas::pinned(), Strictness::Fail) {
        Ok(output) => panic!(
            "a strict render accepted a schema violation: {:?}",
            output.files
        ),
        Err(error) => assert_eq!(
            error.to_string(),
            format!("invalid config: {}", warned.warnings[0])
        ),
    }
}

#[test]
fn project() {
    let preloads = crate::build::text::preloads;
    let body = "Status: !`git status --short`\n\n- Log:\n\n  ```!\n  echo 'a'\n  git log -1\n  ```\n\nShown, not run: `` !`date` ``\n";
    let native = "Status: !`henia preload --skill s -- 'git status --short'`\n\n- Log:\n\n  ```!\n  henia preload --skill s -- 'echo '\\''a'\\''\n  git log -1'\n  ```\n\nShown, not run: `` !`date` ``\n";
    let run_first = "Status: the output of `henia preload --skill s -- 'git status --short'`\n\n- Log:\n\n  Run first:\n\n  ```bash\n  henia preload --skill s -- 'echo '\\''a'\\''\n  git log -1'\n  ```\n\nShown, not run: `` !`date` ``\n";
    let own = "Commits:\n\n!`henia slots --markdown git.commits`\n\nTone !`henia slots --inline release.tone` here.\n\n!`henia show s --toc`\n";
    let own_run_first = "Commits:\n\nrun first: `henia slots --markdown git.commits`\n\nTone the output of `henia slots --inline release.tone` here.\n\nrun first: `henia show s --toc`\n";
    let cases = [
        ("native", body, true, native),
        ("run first", body, false, run_first),
        (
            "backticks",
            "!`` echo `x` ``\n",
            true,
            "!`` henia preload --skill s -- 'echo `x`' ``\n",
        ),
        ("own native", own, true, own),
        ("own run first", own, false, own_run_first),
        ("unchanged", "plain\n", true, "plain\n"),
    ];
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|(name, body, native, want)| {
            let got = preloads(body, "s", *native).0;
            (got != *want).then(|| format!("{name}:\n  got  {got:?}\n  want {want:?}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert_eq!(
        preloads(&format!("{own}!`date`\n"), "s", true).1,
        [
            "Bash(henia slots *)",
            "Bash(henia show *)",
            "Bash(henia preload *)"
        ],
        "tools"
    );
}
