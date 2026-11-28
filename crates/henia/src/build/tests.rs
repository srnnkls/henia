mod pipeline;
mod target;
mod transform;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{
    ArtifactId, DocumentOutcome, HarnessBuild, InstallScope, OutputContent, OutputFile,
    OutputOrigin, RenderContext, build, expand_support,
};
use crate::artifact::{self, Artifact, Source};
use crate::component::{self, DeclOrigin, Declaration};
use crate::config::{ArtifactKinds, Config, Environment, Layer, LayerOrigin, merge};
use crate::host::System;
use crate::library::{self, Library, Package, PackageConfig, PackageSettings, SkillId, Tier};
use crate::name::{FileName, PackageName, RelPath};
use crate::profile::wire::HarnessTable;
use crate::profile::{self, Extensions, FileId, HarnessConfig, ProfileLayers};
use crate::reference::{RefForm, RefTarget};

const ROOT: &str = "/p";
const PROJECT_CONFIG: &str = "/p/henia.toml";

/// `render: keep` components the ported henia-go bodies call.
const INSTRUCTION: &str = "---\nform: container\nattributes:\n  priority:\n    type: string\n  audience:\n    type: string\nbody:\n  kind: markdown\nrender: keep\n---\n";
const TERM: &str = "---\nform: text\nattributes:\n  abbr:\n    type: string\nbody:\n  kind: markdown\nrender: keep\n---\n";

fn parsed<T: std::str::FromStr>(text: &str) -> T
where
    T::Err: std::fmt::Display,
{
    text.parse()
        .unwrap_or_else(|error| panic!("{text:?} parses: {error}"))
}

/// The `SKILL.md` of `name`: its name, a description, the `frontmatter`
/// lines and the body.
fn skill(name: &str, frontmatter: &str, body: &str) -> (String, String) {
    (
        format!("skills/{name}/SKILL.md"),
        format!("---\nname: {name}\ndescription: The {name} skill.\n{frontmatter}---\n{body}"),
    )
}

/// A file of a skill or its package at `path` below the package root.
fn file(path: &str, text: &str) -> (String, String) {
    (path.to_owned(), text.to_owned())
}

fn sources(root: &str, files: &[(String, String)]) -> Vec<Source> {
    files
        .iter()
        .map(|(path, text)| Source::new(Path::new(root).join(path), text.clone()))
        .collect()
}

fn project_package() -> Package {
    Package::new(
        parsed::<PackageName>("project"),
        Tier::Project,
        PathBuf::from(ROOT),
        PackageSettings::Unconfigured,
    )
}

/// The project package holding `files`.
fn library(files: &[(String, String)]) -> Library {
    library::open(vec![(project_package(), sources(ROOT, files))])
}

fn env() -> Environment {
    Environment::new(PathBuf::from("/home/u"), BTreeMap::new())
}

fn layer(origin: LayerOrigin, text: &str) -> Layer {
    Layer::parse(origin, text).unwrap_or_else(|problems| panic!("{text:?} parses: {problems:#?}"))
}

fn merged(layers: &[Layer]) -> Config {
    merge(layers, &env(), &Extensions::embedded()).unwrap_or_else(|problems| {
        panic!(
            "layers merge: {:#?}",
            problems.iter().map(ToString::to_string).collect::<Vec<_>>()
        )
    })
}

/// The project config `text`, alone, so only the harnesses it names build.
fn config(text: &str) -> Config {
    merged(&[layer(
        LayerOrigin::Project(PathBuf::from(PROJECT_CONFIG)),
        text,
    )])
}

/// `[harness.<name>]` holding `settings`, then each `(table, body)` as
/// `[harness.<name>.<table>]`.
fn harness(name: &str, settings: &str, tables: &[(&str, &str)]) -> String {
    let mut text = format!("[harness.{name}]\n{settings}");
    for (table, body) in tables {
        let _ = write!(text, "[harness.{name}.{table}]\n{body}");
    }
    text
}

/// The built-in components and the project components `name = source`.
fn declarations(project: &[(&str, &str)]) -> Vec<Declaration> {
    let (mut declarations, problems) = component::load(&System, None, None);
    assert!(problems.is_empty(), "built-ins load: {problems:?}");
    for (name, source) in project {
        let path = PathBuf::from(format!("{ROOT}/.henia/components/{name}.md"));
        let declaration = Declaration::parse(parsed(name), DeclOrigin::Project(path), source)
            .unwrap_or_else(|problems| panic!("component {name} parses: {problems:?}"));
        declarations.push(declaration);
    }
    declarations
}

fn built_in(
    library: &Library,
    config: &Config,
    declarations: &[Declaration],
    context: RenderContext,
) -> Vec<HarnessBuild> {
    built_with(
        library,
        config,
        &ProfileLayers::default(),
        declarations,
        context,
    )
}

fn built_with(
    library: &Library,
    config: &Config,
    layers: &ProfileLayers,
    declarations: &[Declaration],
    context: RenderContext,
) -> Vec<HarnessBuild> {
    build(library, config, layers, declarations, context)
        .unwrap_or_else(|error| panic!("the build succeeds: {error}"))
}

/// A build of the project `files` for the harnesses `config` names.
fn built(
    config_text: &str,
    files: &[(String, String)],
    components: &[(&str, &str)],
) -> Vec<HarnessBuild> {
    built_in(
        &library(files),
        &config(config_text),
        &declarations(components),
        RenderContext::Build,
    )
}

fn harness_build<'a>(builds: &'a [HarnessBuild], harness: &str) -> &'a HarnessBuild {
    builds
        .iter()
        .find(|build| build.harness.as_str() == harness)
        .unwrap_or_else(|| {
            let names: Vec<&str> = builds.iter().map(|build| build.harness.as_str()).collect();
            panic!("harness {harness} builds among {names:?}")
        })
}

fn output<'a>(builds: &'a [HarnessBuild], harness: &str, path: &str) -> &'a OutputFile {
    let files = &harness_build(builds, harness).files;
    files.get(&parsed::<RelPath>(path)).unwrap_or_else(|| {
        panic!(
            "{harness} emits {path} among {:?}",
            files.keys().collect::<Vec<_>>()
        )
    })
}

fn text(file: &OutputFile) -> &str {
    match &file.content {
        OutputContent::Bytes(bytes) => {
            std::str::from_utf8(bytes).unwrap_or_else(|error| panic!("output is UTF-8: {error}"))
        }
        OutputContent::Support { source, .. } => {
            panic!("{} is a support file, read at publish", source.display())
        }
        OutputContent::Copy { source } => {
            panic!("{} is a resource, copied at publish", source.display())
        }
    }
}

/// The text `harness` emits at `path`.
fn emitted<'a>(builds: &'a [HarnessBuild], harness: &str, path: &str) -> &'a str {
    text(output(builds, harness, path))
}

/// The source `file` copies at publish.
fn copied(file: &OutputFile) -> &Path {
    match &file.content {
        OutputContent::Copy { source } => source,
        other => panic!("{:?} is copied at publish, not {other:?}", file.origin),
    }
}

/// The source the file `harness` emits at `path` copies, below the project
/// root.
fn copied_from<'a>(builds: &'a [HarnessBuild], harness: &str, path: &str) -> &'a Path {
    let source = copied(output(builds, harness, path));
    source.strip_prefix(ROOT).unwrap_or(source)
}

/// A rendered document's frontmatter, as data, and its body.
fn parts(document: &str) -> (Value, &str) {
    let rest = document
        .strip_prefix("---\n")
        .unwrap_or_else(|| panic!("{document:?} opens with frontmatter"));
    let end = rest
        .find("\n---\n")
        .unwrap_or_else(|| panic!("{document:?} closes its frontmatter"));
    let frontmatter = serde_norway::from_str(&rest[..=end])
        .unwrap_or_else(|error| panic!("{document:?} frontmatter is YAML: {error}"));
    let body = &rest[end + "\n---\n".len()..];
    (frontmatter, body.strip_prefix('\n').unwrap_or(body))
}

fn body(document: &str) -> &str {
    parts(document).1
}

fn frontmatter(document: &str) -> Value {
    parts(document).0
}

fn skill_id(name: &str) -> SkillId {
    SkillId::new(parsed("project"), parsed(name))
}

/// The `[harness.<name>]` table `table` parsed against the embedded profiles.
fn harness_config(name: &str, table: &str) -> HarnessConfig {
    let table: HarnessTable = toml::from_str(table)
        .unwrap_or_else(|error| panic!("{table:?} is a harness table: {error}"));
    HarnessConfig::try_from((
        parsed(name),
        table,
        &ProfileLayers::default(),
        &BTreeSet::new(),
        &ArtifactKinds::default(),
    ))
    .unwrap_or_else(|errors| panic!("harness {name} parses: {errors:?}"))
}

/// The skill `name` of `library` compiled for `harness`.
fn compiled(library: &Library, name: &str, harness: &HarnessConfig) -> Artifact {
    let skill = library
        .skill(&skill_id(name))
        .unwrap_or_else(|| panic!("the library holds {name}"));
    let skill = artifact::compile(skill, harness).unwrap_or_else(|problems| {
        panic!(
            "{name} compiles: {:?}",
            problems.iter().map(ToString::to_string).collect::<Vec<_>>()
        )
    });
    Artifact::Skill(Box::new(skill))
}

/// The command or agent document at `path` below the package root.
fn document(path: &str, text: &str) -> Artifact {
    let kind = artifact::kind_from_path(Path::new(path))
        .unwrap_or_else(|| panic!("{path} names an artifact kind"));
    artifact::parse_document(
        Source::new(Path::new(ROOT).join(path), text.to_owned()),
        kind,
    )
    .unwrap_or_else(|problems| {
        panic!(
            "{path} parses: {:?}",
            problems.iter().map(ToString::to_string).collect::<Vec<_>>()
        )
    })
}

/// The files `artifact` renders to for `harness` in a build.
fn projected(artifact: &Artifact, harness: &HarnessConfig) -> BTreeMap<RelPath, OutputFile> {
    match profile::project(artifact, harness, RenderContext::Build) {
        DocumentOutcome::Rendered(files) => files.into_iter().collect(),
        other => panic!("the document renders: {other:?}"),
    }
}

fn projected_text<'a>(files: &'a BTreeMap<RelPath, OutputFile>, path: &str) -> &'a str {
    text(files.get(&parsed::<RelPath>(path)).unwrap_or_else(|| {
        panic!(
            "{path} is rendered among {:?}",
            files.keys().collect::<Vec<_>>()
        )
    }))
}

#[test]
fn config_files_render_for_their_root() {
    let library = library(&[skill("a", "", "# A\n")]);
    let config = config(
        "artifacts = [\"skills\", \"config\"]\n\n[harness.claude]\nprofile = \"claude\"\nartifacts = [\"skills\", \"config\"]\n\n[shared.mcp.docs]\nurl = \"https://docs.example.com/mcp\"\n",
    );
    let ids = |context: RenderContext| -> BTreeSet<String> {
        let builds = built_in(&library, &config, &declarations(&[]), context);
        harness_build(&builds, "claude")
            .files
            .values()
            .filter_map(|file| match &file.origin {
                OutputOrigin::Config(FileId::Named(name)) => Some(name.as_str().to_owned()),
                _ => None,
            })
            .filter(|name| name == "mcp" || name == "user")
            .collect()
    };
    let set = |names: &[&str]| {
        names
            .iter()
            .map(|name| (*name).to_owned())
            .collect::<BTreeSet<_>>()
    };
    assert_eq!(ids(RenderContext::Build), set(&["mcp", "user"]), "build");
    assert_eq!(
        ids(RenderContext::Install(InstallScope::Project {
            dir: PathBuf::from(".claude"),
        })),
        set(&["mcp"]),
        "project install keeps the project-root file only"
    );
    assert_eq!(
        ids(RenderContext::Install(InstallScope::Global)),
        set(&["user"]),
        "global install keeps the home-root file only"
    );
}

#[test]
fn profile_compile_rejects_a_missing_description() {
    let harness = harness_config("claude", "profile = \"claude\"\n");
    let library = library(&[file(
        "skills/bare/SKILL.md",
        "---\nname: bare\n---\n# Bare\n",
    )]);
    match profile::project(
        &compiled(&library, "bare", &harness),
        &harness,
        RenderContext::Build,
    ) {
        DocumentOutcome::Failed { error, .. } => assert!(
            error
                .to_string()
                .contains("skill description must be a nonempty string of at most 1024 characters"),
            "{error}"
        ),
        other => panic!("rendered a skill without a description: {other:?}"),
    }
}

#[test]
fn references_record_their_source_spans() {
    let builds = built(
        &harness("t", "", &[("references", "skill = \"/{{ name }}\"\n")]),
        &[
            skill("scope", "", "Use :$review now.\n"),
            skill("review", "", "# Review\n"),
        ],
        &[],
    );
    let main = emitted(&builds, "t", "skills/scope/SKILL.md");
    assert_eq!(body(main), "Use `/review` now.\n");
    let at = main
        .find("`/review`")
        .unwrap_or_else(|| panic!("{main:?} holds the rendered reference"));
    let records = &harness_build(&builds, "t").records;
    let sources: Vec<_> = records
        .iter()
        .filter_map(|record| record.source_at(at + 1))
        .collect();
    assert_eq!(sources.len(), 1, "one record maps the rendered reference");
    let source = sources[0];
    assert_eq!(source.form(), RefForm::Sugar);
    assert!(
        matches!(source.target(), RefTarget::Skill(address) if address.to_string() == "review"),
        "{:?}",
        source.target()
    );
    let before = main
        .find("Use ")
        .unwrap_or_else(|| panic!("{main:?} holds its text"));
    assert!(
        records
            .iter()
            .all(|record| record.source_at(before).is_none()),
        "plain text maps to no reference"
    );
}

#[test]
fn includes_resolve_through_the_library_per_harness() {
    let builds = built(
        &format!("{}{}", harness("one", "", &[]), harness("two", "", &[])),
        &[
            skill(
                "b",
                "",
                "# B\n\n## Usage\n\n:::when{target=\"one\"}\nOne usage.\n:::\n\n:::when{target=\"two\"}\nTwo usage.\n:::\n\n## Other\n\nOther text.\n",
            ),
            skill("a", "", "# A\n\n::include{ref=\"b#usage\"}\n"),
        ],
        &[],
    );
    let lines = |harness: &str| -> Vec<String> {
        body(emitted(&builds, harness, "skills/a/SKILL.md"))
            .lines()
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect()
    };
    assert_eq!(lines("one"), ["# A", "## Usage", "One usage."]);
    assert_eq!(lines("two"), ["# A", "## Usage", "Two usage."]);
}

#[test]
fn dependency_skills_render_with_their_package_settings() {
    let dep_root = "/deps/dep";
    let dep_config = PathBuf::from(format!("{dep_root}/henia.toml"));
    let project_tables = harness("t", "", &[("tools", "read = \"ProjRead\"\n")]);
    let dep_build = merged(&[
        layer(
            LayerOrigin::Package(parsed("dep"), dep_config.clone()),
            &harness("t", "", &[("tools", "bash = \"DepBash\"\n")]),
        ),
        layer(
            LayerOrigin::ProjectOverride(PathBuf::from(PROJECT_CONFIG)),
            &project_tables,
        ),
    ]);
    let dependency = Package::new(
        parsed("dep"),
        Tier::Dependency,
        PathBuf::from(dep_root),
        PackageSettings::Configured(Box::new(PackageConfig::new(
            dep_config,
            dep_build,
            BTreeMap::new(),
            BTreeMap::new(),
            Vec::new(),
        ))),
    );
    let text = "Run `!read` and `!bash`.\n";
    let library = library::open(vec![
        (
            project_package(),
            sources(ROOT, &[skill("local", "", text)]),
        ),
        (
            dependency,
            sources(dep_root, &[skill("borrowed", "", text)]),
        ),
    ]);
    let builds = built_in(
        &library,
        &config(&project_tables),
        &declarations(&[]),
        RenderContext::Build,
    );
    assert_eq!(
        body(emitted(&builds, "t", "skills/borrowed/SKILL.md")),
        "Run `ProjRead` and `DepBash`.\n",
        "a dependency skill takes its package's tools under the project's"
    );
    assert_eq!(
        body(emitted(&builds, "t", "skills/local/SKILL.md")),
        "Run `ProjRead` and `!bash`.\n",
        "a dependency's tools stay out of project skills"
    );
}

#[test]
fn sidecars_render_beside_their_skill() {
    let builds = built(
        "[harness.codex]\nprofile = \"codex\"\n",
        &[skill(
            "example",
            "henia:\n  auto_invoke: false\n",
            "# Example\n",
        )],
        &[],
    );
    let sidecar = output(&builds, "codex", "skills/example/agents/openai.yaml");
    assert_eq!(
        sidecar.origin,
        OutputOrigin::Sidecar(
            ArtifactId::Skill(skill_id("example")),
            FileId::Named(parsed::<FileName>("openai"))
        )
    );
    assert!(
        text(sidecar).contains("allow_implicit_invocation: false"),
        "{}",
        text(sidecar)
    );
}

#[test]
fn catalog_lists_served_skills() {
    let builds = built(
        &harness("t", "", &[("skills", "dynamic = [\"dispatch\"]\n")]),
        &[
            skill("scope", "", "# Scope\n"),
            file(
                "skills/dispatch/SKILL.md",
                "---\nname: dispatch\ndescription: Dispatch work.\n---\n# Dispatch\n",
            ),
        ],
        &[],
    );
    let catalog = output(&builds, "t", "skills/henia/SKILL.md");
    assert_eq!(catalog.origin, OutputOrigin::Catalog);
    let catalog = text(catalog);
    assert!(
        catalog.contains("- `dispatch`: Dispatch work."),
        "{catalog}"
    );
    assert!(
        !catalog.contains("`scope`"),
        "a projected skill is listed: {catalog}"
    );
    assert!(
        !harness_build(&builds, "t")
            .files
            .contains_key(&parsed::<RelPath>("skills/dispatch/SKILL.md")),
        "a dynamic skill is projected"
    );
}

/// The `(source, replacements)` of the support file `harness` emits at `path`.
fn support<'a>(
    builds: &'a [HarnessBuild],
    harness: &str,
    path: &str,
) -> (&'a Path, BTreeMap<&'a str, &'a str>) {
    let file = output(builds, harness, path);
    assert_eq!(file.origin, OutputOrigin::Support, "{path}");
    match &file.content {
        OutputContent::Support {
            source,
            replacements,
        } => (
            source,
            replacements
                .iter()
                .map(|(old, new)| (old.as_str(), new.as_str()))
                .collect(),
        ),
        OutputContent::Bytes(_) | OutputContent::Copy { .. } => {
            panic!("{path} carries no support source")
        }
    }
}

#[test]
fn support_files_carry_their_source_and_replacements() {
    let builds = built(
        &harness(
            "t",
            "",
            &[(
                "files",
                "\"bin/run.sh\" = { source = \"support/run.sh\", replace = { \"@ROOT@\" = \"/opt\", \"@NAME@\" = \"henia\" } }\n",
            )],
        ),
        &[skill("a", "", "# A\n")],
        &[],
    );
    let (source, replacements) = support(&builds, "t", "bin/run.sh");
    assert!(
        source.ends_with("support/run.sh"),
        "{} names the declared source",
        source.display()
    );
    assert_eq!(
        replacements,
        BTreeMap::from([("@NAME@", "henia"), ("@ROOT@", "/opt")])
    );
}

#[test]
fn user_support_files_render_only_for_global_installs() {
    let config = merged(&[
        layer(
            LayerOrigin::User(PathBuf::from("/home/u/.config/henia/henia.toml")),
            "[harness.t.files]\n\"a.sh\" = { source = \"claude/a.sh\" }\n",
        ),
        layer(
            LayerOrigin::Project(PathBuf::from(PROJECT_CONFIG)),
            "[harness.t.files]\n\"b.sh\" = { source = \"own/b.sh\" }\n",
        ),
    ]);
    let library = library(&[skill("a", "", "# A\n")]);
    let supports = |context: RenderContext| -> Vec<(String, PathBuf)> {
        let builds = built_in(&library, &config, &declarations(&[]), context);
        harness_build(&builds, "t")
            .files
            .iter()
            .filter_map(|(path, file)| match &file.content {
                OutputContent::Support { source, .. } => {
                    Some((path.as_str().to_owned(), source.clone()))
                }
                OutputContent::Bytes(_) | OutputContent::Copy { .. } => None,
            })
            .collect()
    };
    for context in [
        RenderContext::Build,
        RenderContext::Install(InstallScope::Project {
            dir: PathBuf::from(".t"),
        }),
    ] {
        let files = supports(context.clone());
        let outputs: Vec<&str> = files.iter().map(|(path, _)| path.as_str()).collect();
        assert_eq!(
            outputs,
            ["b.sh"],
            "{context:?} renders the project file only"
        );
    }
    let global = supports(RenderContext::Install(InstallScope::Global));
    let user = global
        .iter()
        .find(|(path, _)| path == "a.sh")
        .unwrap_or_else(|| panic!("a global install renders the user file among {global:?}"));
    assert_eq!(
        user.1,
        PathBuf::from("/home/u/.config/henia/claude/a.sh"),
        "the user file is rooted in the user directory"
    );
}

#[test]
fn support_replacements_replace_each_match_once() {
    let harness = harness_config("t", "");
    let library = library(&[]);
    let forward = [
        ("A".to_owned(), "B".to_owned()),
        ("B".to_owned(), "C".to_owned()),
    ];
    let backward = [
        ("B".to_owned(), "C".to_owned()),
        ("A".to_owned(), "B".to_owned()),
    ];
    for replacements in [&forward, &backward] {
        assert_eq!(
            String::from_utf8_lossy(&expand_support(
                Path::new("notes.txt"),
                b"A B A",
                replacements,
                &harness,
                &library
            )),
            "B C B",
            "{replacements:?}: a replacement's output is not replaced again"
        );
    }
}

/// tests/build.md's `simple-source` fixture.
fn simple_source() -> Vec<(String, String)> {
    vec![
        skill("test-skill", "", "# Test Skill\n"),
        file(
            "commands/test-command/COMMAND.md",
            "---\nname: test-command\ndescription: \"Test command using {{ model_weak }}\"\n---\n\n# Test Command\n\nExecute test command using :!bash tool.\n",
        ),
        file(
            "agents/test-agent/AGENT.md",
            "---\nname: test-agent\ndescription: Test agent for validation\nmodel: \"{{ model_weak }}\"\n---\n\n# Test Agent\n\nThis agent validates test results.\n",
        ),
    ]
}

#[test]
fn commands_and_agents_build_from_the_library() {
    let claude = "artifacts = [\"skills\", \"commands\", \"agents\"]\n\n[harness.claude]\nartifacts = [\"skills\", \"commands\", \"agents\"]\nlayout = \"nested\"\n\n[harness.claude.variables]\nmodel_strong = \"opus\"\nmodel_normal = \"sonnet\"\nmodel_weak = \"haiku\"\n\n[harness.claude.tools]\nbash = \"Bash\"\nread = \"Read\"\nwrite = \"Write\"\n\n[harness.claude.references]\nskill = \"/{{ name }}\"\ncommand = \"/{{ name }}\"\n";
    let flat = "artifacts = [\"skills\", \"commands\", \"agents\"]\n\n[harness.flat-agent]\nlayout = \"flat\"\n\n[harness.flat-agent.frontmatter.rename]\nallowed_tools = \"tools\"\n\n[harness.flat-agent.variables]\nmodel_strong = \"anthropic/claude-sonnet-4-5\"\nmodel_weak = \"anthropic/claude-haiku-4-5\"\n\n[harness.flat-agent.tools]\nbash = \"bash\"\nread = \"read\"\nwrite = \"write\"\n\n[harness.flat-agent.references]\nskill = \"@{{ name }}\"\n";
    let command = ArtifactId::Command(parsed("test-command"));
    let agent = ArtifactId::Agent(parsed("test-agent"));
    for (config_text, harness, [command_path, agent_path], model, tool) in [
        (
            claude,
            "claude",
            [
                "commands/test-command/COMMAND.md",
                "agents/test-agent/AGENT.md",
            ],
            "haiku",
            "Bash",
        ),
        (
            flat,
            "flat-agent",
            ["commands/test-command.md", "agents/test-agent.md"],
            "anthropic/claude-haiku-4-5",
            "bash",
        ),
    ] {
        let builds = built(config_text, &simple_source(), &[]);
        let main = |path: &str, id: &ArtifactId| -> &str {
            let file = output(&builds, harness, path);
            assert_eq!(
                &file.origin,
                &OutputOrigin::Main(id.clone()),
                "{harness} {path}"
            );
            text(file)
        };
        let command_file = main(command_path, &command);
        assert_eq!(
            frontmatter(command_file),
            serde_json::json!({"name": "test-command", "description": format!("Test command using {model}")}),
            "{harness}"
        );
        assert_eq!(
            body(command_file),
            format!("# Test Command\n\nExecute test command using `{tool}` tool.\n"),
            "{harness}"
        );
        let agent_file = main(agent_path, &agent);
        assert_eq!(
            frontmatter(agent_file),
            serde_json::json!({"name": "test-agent", "description": "Test agent for validation", "model": model}),
            "{harness}"
        );
        assert_eq!(
            body(agent_file),
            "# Test Agent\n\nThis agent validates test results.\n",
            "{harness}"
        );
    }
}

#[test]
fn failed_documents_are_reported_and_the_rest_still_builds() {
    let builds = built(
        &harness("t", "", &[]),
        &[
            skill("a", "", "# A\n\n::include{ref=\"missing\"}\n"),
            skill("b", "", "# B\n\n::rotues\n"),
            skill("c", "", "# C\n\nFine.\n"),
        ],
        &[],
    );
    let build = harness_build(&builds, "t");
    let failures: Vec<(&ArtifactId, Vec<&str>)> = build
        .failures
        .iter()
        .map(|(id, outcome)| match outcome {
            DocumentOutcome::Stopped(diagnostics) => (
                id,
                diagnostics
                    .iter()
                    .map(|diagnostic| diagnostic.id().as_str())
                    .collect(),
            ),
            other => panic!("{id:?} stops on its diagnostics: {other:?}"),
        })
        .collect();
    assert_eq!(
        failures,
        [
            (&ArtifactId::Skill(skill_id("a")), vec!["missing-include"]),
            (&ArtifactId::Skill(skill_id("b")), vec!["unknown-component"]),
        ]
    );
    assert_eq!(
        body(emitted(&builds, "t", "skills/c/SKILL.md")),
        "# C\n\nFine.\n"
    );
    assert!(
        !build
            .files
            .contains_key(&parsed::<RelPath>("skills/a/SKILL.md")),
        "a failed skill is not rendered"
    );
}

#[test]
fn profile_layers_reach_the_build() {
    let layers = ProfileLayers::new(
        BTreeMap::new(),
        BTreeMap::from([
            (
                parsed("custom"),
                "[skill]\nfields = [\"name\", \"description\"]\n".to_owned(),
            ),
            (
                parsed("claude"),
                "[skill]\nfields = [\"custom-field\"]\n".to_owned(),
            ),
        ]),
    );
    let config =
        config("[harness.mine]\nprofile = \"custom\"\n\n[harness.claude]\nprofile = \"claude\"\n");
    let library = library(&[skill("a", "custom-field: kept\n", "# A\n")]);
    let builds = built_with(
        &library,
        &config,
        &layers,
        &declarations(&[]),
        RenderContext::Build,
    );
    assert_eq!(
        frontmatter(emitted(&builds, "mine", "skills/a/SKILL.md")),
        serde_json::json!({"name": "a", "description": "The a skill."}),
        "a project-layer profile builds"
    );
    assert_eq!(
        frontmatter(emitted(&builds, "claude", "skills/a/SKILL.md"))["custom-field"],
        "kept",
        "a project overlay of an embedded profile takes effect"
    );
}

#[test]
fn unknown_skill_references_render_their_label() {
    let builds = built(
        &harness("t", "", &[("references", "skill = \"/{{ name }}\"\n")]),
        &[
            skill("a", "", "Use :$nosuch and :$b.\n"),
            skill("b", "", "# B\n"),
        ],
        &[],
    );
    assert_eq!(
        body(emitted(&builds, "t", "skills/a/SKILL.md")),
        "Use nosuch and `/b`.\n"
    );
}

#[test]
fn agent_and_command_files_are_projected_beside_them() {
    let builds = built(
        "artifacts = [\"skills\", \"commands\", \"agents\"]\n\n[harness.t]\nartifacts = [\"skills\", \"commands\", \"agents\"]\nlayout = \"nested\"\n",
        &[
            file(
                "agents/reviewer/AGENT.md",
                "---\nname: reviewer\ndescription: Reviews.\n---\n# Reviewer\n",
            ),
            file("agents/reviewer/notes.md", "# Notes\n"),
            file(
                "commands/plan/COMMAND.md",
                "---\nname: plan\ndescription: Plans.\n---\n# Plan\n",
            ),
            file("commands/plan/scripts/run.sh", "#!/bin/sh\n"),
        ],
        &[],
    );
    assert_eq!(
        output(&builds, "t", "agents/reviewer/notes.md").origin,
        OutputOrigin::Resource(
            ArtifactId::Agent(parsed("reviewer")),
            parsed::<RelPath>("notes.md")
        )
    );
    for path in ["agents/reviewer/notes.md", "commands/plan/scripts/run.sh"] {
        assert_eq!(copied_from(&builds, "t", path), Path::new(path));
    }
}

#[test]
fn support_files_render_directives_and_references_only_in_markdown() {
    let harness = harness_config("t", "[references]\nskill = \"/{{ name }}\"\n");
    let library = library(&[skill("code", "", "Skill.\n")]);
    let source = "Use `$code` for code.\n\n:slot[code.style]{.inline}\n\nDraft.\n";
    let expanded = |path: &str| {
        String::from_utf8_lossy(&expand_support(
            Path::new(path),
            source.as_bytes(),
            &[("Draft.".to_owned(), "Final.".to_owned())],
            &harness,
            &library,
        ))
        .into_owned()
    };
    assert_eq!(
        expanded("instructions/AGENTS.md"),
        "Use `/code` for code.\n\n!`henia slots --inline code.style`\n\nFinal.\n"
    );
    assert_eq!(
        expanded("instructions/notes.txt"),
        "Use `$code` for code.\n\n:slot[code.style]{.inline}\n\nFinal.\n"
    );
}
