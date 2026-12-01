mod fake;
mod pipeline;
mod publish;
mod target;
mod transform;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde_json::Value;

use fake::Fake;

use super::{
    ArtifactId, DocumentOutcome, HarnessBuild, InstallScope, OutputContent, OutputFile,
    OutputOrigin, Published, RenderContext, build, expand_support,
};
use crate::artifact::{self, Artifact, Source};
use crate::component::{self, DeclOrigin, Declaration};
use crate::config::{ArtifactKinds, Config, Environment, Layer, LayerOrigin, merge};
use crate::host::{Host as _, System};
use crate::library::{self, Library, Package, PackageConfig, PackageSettings, SkillId, Tier};
use crate::name::{FileName, HarnessName, PackageName, RelPath};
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

/// The `[harness.X]` tables of the package config `text`, as written.
fn written_tables(text: &str) -> BTreeMap<HarnessName, HarnessTable> {
    toml::from_str::<crate::config::wire::HeniaToml>(text)
        .unwrap_or_else(|error| panic!("{text:?} parses: {error}"))
        .harness
        .unwrap_or_default()
        .into_iter()
        .map(|(name, table)| (parsed(&name), table))
        .collect()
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
    let dep_tables = harness("t", "", &[("tools", "bash = \"DepBash\"\n")]);
    let dep_build = merged(&[
        layer(
            LayerOrigin::Package(parsed("dep"), dep_config.clone()),
            &dep_tables,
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
            written_tables(&dep_tables),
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
        body(emitted(&builds, "t", "skills/local/SKILL.md")),
        "Run `ProjRead` and `DepBash`.\n",
        "a project skill takes the owning dependency's tools under the project's"
    );
    assert!(
        !harness_build(&builds, "t")
            .files
            .contains_key(&parsed::<RelPath>("skills/borrowed/SKILL.md")),
        "a dependency skill stays dynamic under the harness its package owns"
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

fn try_config_at(root: &str, text: &str) -> Result<Config, String> {
    let layer = Layer::parse(
        LayerOrigin::Project(Path::new(root).join("henia.toml")),
        text,
    )
    .map_err(|problems| format!("{problems:?}"))?;
    merge(&[layer], &env(), &Extensions::embedded()).map_err(|problems| {
        problems
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ")
    })
}

fn config_at(root: &str, text: &str) -> Config {
    try_config_at(root, text).unwrap_or_else(|problems| panic!("{text:?} merges: {problems}"))
}

fn output_to(output: &str, clean: bool) -> String {
    format!("[build]\noutput = \"{output}\"\nclean = {clean}\n\n")
}

fn package_at(name: &str, tier: Tier, root: &str) -> Package {
    Package::new(
        parsed(name),
        tier,
        PathBuf::from(root),
        PackageSettings::Unconfigured,
    )
}

fn put_all(fake: &Fake, root: &str, files: &[(String, String)]) {
    for (path, text) in files {
        fake.put(&format!("{root}/{path}"), text);
    }
}

fn project_at(root: &str, files: &[(String, String)]) -> (Library, Fake) {
    let fake = Fake::default();
    put_all(&fake, root, files);
    let library = library::open(vec![(
        package_at("project", Tier::Project, root),
        sources(root, files),
    )]);
    (library, fake)
}

fn attempt(
    fake: &Fake,
    library: &Library,
    config: &Config,
    layers: &ProfileLayers,
    declarations: &[Declaration],
    context: RenderContext,
) -> Result<(Vec<HarnessBuild>, Published), String> {
    let builds =
        build(library, config, layers, declarations, context).map_err(|error| error.to_string())?;
    let published = super::publish(fake, library, config, layers, &builds)
        .map_err(|error| error.to_string())?;
    Ok((builds, published))
}

fn run(fake: &Fake, library: &Library, root: &str, text: &str) -> Result<Published, String> {
    let config = try_config_at(root, text)?;
    attempt(
        fake,
        library,
        &config,
        &ProfileLayers::default(),
        &declarations(&[]),
        RenderContext::Build,
    )
    .map(|(_, published)| published)
}

fn ran(fake: &Fake, library: &Library, root: &str, text: &str) -> Published {
    run(fake, library, root, text).unwrap_or_else(|error| panic!("the build publishes: {error}"))
}

fn refused(fake: &Fake, library: &Library, root: &str, text: &str) -> String {
    match run(fake, library, root, text) {
        Ok(published) => panic!("published {:?}", published.written),
        Err(error) => error,
    }
}

fn written(published: &Published) -> usize {
    published.written.values().sum()
}

fn published_text(fake: &Fake, path: &str) -> String {
    fake.text(path)
        .unwrap_or_else(|| panic!("{path} is published"))
}

#[test]
fn artifact_render() {
    let (library, fake) = project_at(
        ROOT,
        &[file(
            "skills/code-test/SKILL.md",
            "---\nname: code-test\ndescription: TDD workflow\n---\n# Code Test\n\nContent.\n",
        )],
    );
    ran(
        &fake,
        &library,
        ROOT,
        &format!("{}{}", output_to("/out", false), harness("t", "", &[])),
    );
    assert_eq!(
        published_text(&fake, "/out/t/skills/code-test/SKILL.md"),
        "---\ndescription: TDD workflow\nname: code-test\n---\n\n# Code Test\n\nContent.\n"
    );
}

#[test]
fn artifact_render_empty_frontmatter() {
    let (library, fake) = project_at(ROOT, &[file("commands/test.md", "# Test\n")]);
    ran(
        &fake,
        &library,
        ROOT,
        &format!(
            "artifacts = [\"commands\"]\n{}{}",
            output_to("/out", false),
            harness("t", "artifacts = [\"commands\"]\n", &[])
        ),
    );
    assert_eq!(
        published_text(&fake, "/out/t/commands/test/COMMAND.md"),
        "# Test\n"
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "henia-go's TestBuildConfigArtifact, its cases in sequence"
)]
fn build_config_artifact() {
    let files = [skill("demo", "", "Body.\n")];
    let shared = "artifacts = [\"skills\", \"config\"]\n\n[shared.mcp.docs]\nurl = \"https://docs.example.com/mcp\"\n\n";
    let codex = |settings: &str, tables: &[(&str, &str)]| {
        harness(
            "codex",
            &format!("profile = \"codex\"\nartifacts = [\"skills\", \"config\"]\n{settings}"),
            tables,
        )
    };
    let (library, fake) = project_at(ROOT, &files);
    ran(
        &fake,
        &library,
        ROOT,
        &format!(
            "{shared}{}{}{}",
            output_to("/out", false),
            codex("", &[("config", "approval_policy = \"never\"\n")]),
            harness(
                "plain",
                "profile = \"codex\"\nartifacts = [\"skills\"]\n",
                &[]
            ),
        ),
    );
    let config: toml::Table = toml::from_str(&published_text(&fake, "/out/codex/config.toml"))
        .unwrap_or_else(|error| panic!("config.toml is TOML: {error}"));
    assert_eq!(
        config["approval_policy"].as_str(),
        Some("never"),
        "{config}"
    );
    assert!(
        config["mcp_servers"].get("docs").is_some(),
        "{config} lacks [mcp_servers.docs]"
    );
    assert!(
        !fake.exists("/out/plain/config.toml"),
        "config built without artifacts = [\"config\"]"
    );

    let (library, fake) = project_at(ROOT, &files);
    let collision = refused(
        &fake,
        &library,
        ROOT,
        &format!(
            "{shared}{}{}",
            output_to("/out", false),
            codex(
                "",
                &[
                    ("config", "approval_policy = \"never\"\n"),
                    (
                        "files",
                        "\"config.toml\" = { source = \"skills/demo/SKILL.md\" }\n"
                    ),
                ]
            ),
        ),
    );
    assert!(collision.contains("collision"), "{collision}");
    assert!(!fake.exists("/out"), "a collision wrote output");

    let strict = refused(
        &fake,
        &library,
        ROOT,
        &format!(
            "{shared}{}{}",
            output_to("/out", false),
            codex(
                "strict = true\n",
                &[("config", "approval_policy = \"sometimes\"\n")]
            ),
        ),
    );
    assert!(strict.contains("invalid config"), "{strict}");

    let (library, fake) = project_at(ROOT, &files);
    let config = config_at(
        ROOT,
        &format!(
            "{shared}{}{}",
            output_to("/out", false),
            harness(
                "claude",
                "profile = \"claude\"\nartifacts = [\"skills\", \"config\"]\n",
                &[("statusline", "script = \"echo hi\\n\"\n")]
            ),
        ),
    );
    let (builds, _) = attempt(
        &fake,
        &library,
        &config,
        &ProfileLayers::default(),
        &declarations(&[]),
        RenderContext::Build,
    )
    .unwrap_or_else(|error| panic!("the status line builds: {error}"));
    assert!(
        harness_build(&builds, "claude").warnings.is_empty(),
        "{:?}",
        harness_build(&builds, "claude").warnings
    );
    let published = fake.snapshot("/out/claude");
    let (script, mode) = &published["statusline.sh"];
    assert_eq!(script, "#!/bin/sh\necho hi\n");
    assert_eq!(mode.bits(), 0o755, "the status line script is executable");
    let settings = &published["settings.json"].0;
    assert!(
        !settings.contains(ROOT),
        "settings reference the source path: {settings}"
    );

    let (library, fake) = project_at(ROOT, &files);
    let config = config_at(
        ROOT,
        &format!(
            "{shared}{}{}",
            output_to("/out", false),
            codex("", &[("statusline", "command = \"echo hi\"\n")]),
        ),
    );
    let (builds, _) = attempt(
        &fake,
        &library,
        &config,
        &ProfileLayers::default(),
        &declarations(&[]),
        RenderContext::Build,
    )
    .unwrap_or_else(|error| panic!("codex builds with a status line: {error}"));
    let warnings = &harness_build(&builds, "codex").warnings;
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].to_string().contains("no status line"),
        "codex took a status line silently: {warnings:?}"
    );
}

#[test]
fn build_filters_by_harness_artifacts() {
    let (library, fake) = project_at(
        ROOT,
        &[
            skill("my-skill", "", "# My Skill\n"),
            file(
                "commands/my-command.md",
                "---\nname: my-command\n---\n# My Command\n",
            ),
        ],
    );
    let published = ran(
        &fake,
        &library,
        ROOT,
        &format!(
            "artifacts = [\"skills\", \"commands\"]\n{}{}",
            output_to("/out", false),
            harness("skills-only", "artifacts = [\"skills\"]\n", &[])
        ),
    );
    assert_eq!(written(&published), 1, "only the skill");
    assert!(fake.exists("/out/skills-only/skills/my-skill/SKILL.md"));
    assert!(
        !fake.exists("/out/skills-only/commands/my-command/COMMAND.md"),
        "the harness builds skills only"
    );
}

#[test]
fn build_local_source() {
    let (library, fake) = project_at(ROOT, &[skill("simple", "", "# Simple Skill\n")]);
    let published = ran(
        &fake,
        &library,
        ROOT,
        &format!("{}{}", output_to("/out", false), harness("claude", "", &[])),
    );
    assert_eq!(written(&published), 1);
    assert!(fake.exists("/out/claude/skills/simple/SKILL.md"));
}

#[test]
fn build_multiple_local_sources_and_harnesses() {
    let one = [skill("first", "", "# Canonical\n")];
    let two = [skill("second", "", "# Canonical\n")];
    let fake = Fake::default();
    put_all(&fake, "/r/one", &one);
    put_all(&fake, "/r/two", &two);
    let library = library::open(vec![
        (
            package_at("project", Tier::Project, "/r/one"),
            sources("/r/one", &one),
        ),
        (
            package_at("two", Tier::Dependency, "/r/two"),
            sources("/r/two", &two),
        ),
    ]);
    let published = ran(
        &fake,
        &library,
        "/r/one",
        &format!(
            "{}{}{}",
            output_to("/r/out", false),
            harness("claude", "", &[]),
            harness("codex", "", &[])
        ),
    );
    assert_eq!(written(&published), 4, "{:?}", published.written);
    assert!(published.failures.is_empty(), "{:?}", published.failures);
    for harness in ["claude", "codex"] {
        for skill in ["first", "second"] {
            let path = format!("/r/out/{harness}/skills/{skill}/SKILL.md");
            assert!(fake.exists(&path), "{path} is published");
        }
    }
}

#[test]
fn build_rejects_invalid_harness_and_cancellation() {
    for name in ["../escape", ".", "nested/name"] {
        assert!(
            try_config_at(ROOT, &format!("[harness.\"{name}\"]\n")).is_err(),
            "accepted harness {name:?}"
        );
    }
}

#[test]
fn build_transform_applied() {
    let (library, fake) = project_at(ROOT, &[skill("test", "model: strong\n", "# Test\n")]);
    let published = ran(
        &fake,
        &library,
        ROOT,
        &format!(
            "{}{}",
            output_to("/out", false),
            harness(
                "claude",
                "",
                &[
                    ("frontmatter.rename", "model = \"model_preference\"\n"),
                    ("frontmatter.values.model_preference", "strong = \"opus\"\n"),
                ]
            )
        ),
    );
    assert_eq!(written(&published), 1);
    let document = published_text(&fake, "/out/claude/skills/test/SKILL.md");
    assert_eq!(
        frontmatter(&document)["model_preference"],
        "opus",
        "{document}"
    );
}

#[test]
fn catalog() {
    let files = [
        skill("code", "", "# Code\n"),
        file(
            "skills/debate/SKILL.md",
            "---\nname: debate\ndescription: \"Debates\\n  across lines.\"\n---\n# Debate\n",
        ),
        file(
            "skills/loqui/SKILL.md",
            "---\nname: loqui\ndescription: Guides.\n---\n# Loqui\n",
        ),
        file(
            "agents/reviewer.md",
            "---\nname: reviewer\ndescription: Reviews.\n---\n# Reviewer\n",
        ),
    ];
    let static_code = ("skills", "static = [\"code\"]\n");
    let (library, fake) = project_at(ROOT, &files);
    ran(
        &fake,
        &library,
        ROOT,
        &format!(
            "artifacts = [\"skills\", \"agents\"]\n{}{}{}{}{}{}",
            output_to("/out", false),
            harness("claude", "profile = \"claude\"\n", &[static_code]),
            harness("codex", "profile = \"codex\"\n", &[static_code]),
            harness("all", "", &[]),
            harness(
                "off",
                "",
                &[("skills", "static = [\"code\"]\ncatalog = false\n")]
            ),
            harness("agents", "artifacts = [\"agents\"]\n", &[]),
        ),
    );
    let index = published_text(&fake, "/out/claude/skills/henia/SKILL.md");
    let (fields, text) = parts(&index);
    assert!(
        text.contains("- `debate`: Debates across lines.\n- `loqui`: Guides.\n")
            && !text.contains("`code`")
            && !text.contains("reviewer"),
        "body:\n{text}"
    );
    assert_eq!(fields["name"], "henia", "{fields}");
    assert_eq!(
        fields["allowed-tools"], "Bash(henia ls *), Bash(henia show *), Bash(henia query *)",
        "{fields}"
    );
    let codex = frontmatter(&published_text(&fake, "/out/codex/skills/henia/SKILL.md"));
    assert_eq!(
        codex.get("allowed-tools"),
        None,
        "allowed-tools set for a profile without the field: {codex}"
    );
    for (harness, why) in [
        ("all", "without dynamic skills"),
        ("off", "while turned off"),
        ("agents", "for a harness without skills"),
    ] {
        assert!(
            !fake.exists(&format!("/out/{harness}/skills/henia/SKILL.md")),
            "catalog built {why}"
        );
    }

    let mut clash = files.to_vec();
    clash.push(skill("henia", "", "# Mine\n"));
    let (library, fake) = project_at(ROOT, &clash);
    let error = refused(
        &fake,
        &library,
        ROOT,
        &format!(
            "{}{}",
            output_to("/out", false),
            harness("t", "", &[("skills", "static = [\"code\", \"henia\"]\n")])
        ),
    );
    assert!(error.contains("collides"), "collision: {error}");
    assert!(!fake.exists("/out"), "a collision wrote output");
}

#[test]
fn clean_build_cannot_replace_canonical_source() {
    let files = [skill("code", "", "Canonical.\n")];
    let canonical = &files[0].1;
    for output in [
        "/r/source",
        "/r",
        "/r/source/skills",
        "/r/source/skills/code",
    ] {
        let (library, fake) = project_at("/r/source", &files);
        let error = refused(
            &fake,
            &library,
            "/r/source",
            &format!("{}{}", output_to(output, true), harness("claude", "", &[])),
        );
        assert!(
            error.contains("contains canonical"),
            "unsafe clean output {output}: {error}"
        );
        assert_eq!(
            fake.text("/r/source/skills/code/SKILL.md").as_ref(),
            Some(canonical),
            "{output}"
        );
    }
}

#[test]
fn clean_build_prunes_and_keeps_previous_output_on_failure() {
    let source = "/r/source";
    let config = format!(
        "{}{}",
        output_to("/r/output", true),
        harness("claude", "", &[])
    );
    let fake = Fake::default();
    let build = |files: &[(String, String)]| {
        put_all(&fake, source, files);
        let library = library::open(vec![(
            package_at("project", Tier::Project, source),
            sources(source, files),
        )]);
        let published = run(&fake, &library, source, &config);
        assert_eq!(
            fake.children("/r"),
            BTreeSet::from(["output".to_owned(), "source".to_owned()]),
            "staging directories are removed"
        );
        published
    };
    let main = "/r/output/claude/skills/code/SKILL.md";

    let first = build(&[
        skill("code", "", "Original.\n"),
        file("skills/code/old.txt", "Resource.\n"),
    ])
    .unwrap_or_else(|error| panic!("the first build publishes: {error}"));
    assert!(first.failures.is_empty(), "{:?}", first.failures);
    let original = published_text(&fake, main);
    assert_eq!(body(&original), "Original.\n");
    assert_eq!(
        published_text(&fake, "/r/output/claude/skills/code/old.txt"),
        "Resource.\n"
    );

    let failed = build(&[
        skill("code", "", "::include{ref=\"missing\"}\n"),
        file("skills/code/old.txt", "Resource.\n"),
    ])
    .unwrap_or_else(|error| panic!("a failed document is reported: {error}"));
    let failures: Vec<(&str, &ArtifactId)> = failed
        .failures
        .iter()
        .map(|(harness, id, _)| (harness.as_str(), id))
        .collect();
    assert_eq!(failures, [("claude", &ArtifactId::Skill(skill_id("code")))]);
    assert_eq!(
        written(&failed),
        0,
        "a failed clean build publishes nothing"
    );
    assert_eq!(
        published_text(&fake, main),
        original,
        "a failed build changed published artifacts"
    );

    fake.remove(Path::new("/r/source/skills/code/old.txt"))
        .unwrap_or_else(|error| panic!("{error}"));
    build(&[skill("code", "", "Updated.\n")])
        .unwrap_or_else(|error| panic!("the update publishes: {error}"));
    assert_eq!(body(&published_text(&fake, main)), "Updated.\n");
    assert!(
        !fake.exists("/r/output/claude/skills/code/old.txt"),
        "stale resource survived"
    );

    fake.fail_writes_to("claude/skills/code/SKILL.md");
    assert!(
        build(&[skill("code", "", "Again.\n")]).is_err(),
        "a failed write published"
    );
    assert_eq!(
        body(&published_text(&fake, main)),
        "Updated.\n",
        "a failed write changed published artifacts"
    );
}

fn static_component(text: &str) -> String {
    format!("---\nform: text\nbody:\n  kind: none\n---\n{text}\n")
}

fn configured_dependency(
    root: &str,
    harness_text: &str,
    project_text: &str,
    components: &[(&str, &str)],
) -> Package {
    let config_path = PathBuf::from(format!("{root}/henia.toml"));
    let build = merged(&[
        layer(
            LayerOrigin::Package(parsed("dep"), config_path.clone()),
            harness_text,
        ),
        layer(
            LayerOrigin::ProjectOverride(PathBuf::from(PROJECT_CONFIG)),
            project_text,
        ),
    ]);
    let components = components
        .iter()
        .map(|(name, source)| {
            let path = PathBuf::from(format!("{root}/.henia/components/{name}.md"));
            Declaration::parse(parsed(name), DeclOrigin::Project(path), source)
                .unwrap_or_else(|problems| panic!("component {name} parses: {problems:?}"))
        })
        .collect();
    Package::new(
        parsed("dep"),
        Tier::Dependency,
        PathBuf::from(root),
        PackageSettings::Configured(Box::new(PackageConfig::new(
            config_path,
            build,
            written_tables(harness_text),
            BTreeMap::new(),
            components,
        ))),
    )
}

#[test]
fn dependency_components() {
    let dep_root = "/p/.henia/sources/dep";
    let own = [skill("own", "", ":intro[] :footer[]\n")];
    let borrowed = [skill("dep", "", ":intro[]\n")];
    let fake = Fake::default();
    put_all(&fake, ROOT, &own);
    put_all(&fake, dep_root, &borrowed);
    let project_text = format!("{}{}", output_to("/out", false), harness("claude", "", &[]));
    let dependency = configured_dependency(
        dep_root,
        "",
        &project_text,
        &[("intro", &static_component("Dependency static."))],
    );
    let library = library::open(vec![
        (project_package(), sources(ROOT, &own)),
        (dependency, sources(dep_root, &borrowed)),
    ]);
    let mut components = declarations(&[("intro", &static_component("Project static."))]);
    components.push(
        Declaration::parse(
            parsed("footer"),
            DeclOrigin::User(PathBuf::from("/home/u/.config/henia/components/footer.md")),
            &static_component("User footer."),
        )
        .unwrap_or_else(|problems| panic!("the user footer parses: {problems:?}")),
    );
    attempt(
        &fake,
        &library,
        &config(&project_text),
        &ProfileLayers::default(),
        &components,
        RenderContext::Build,
    )
    .unwrap_or_else(|error| panic!("the build publishes: {error}"));
    for (skill, want) in [
        ("own", "Project static. User footer."),
        ("dep", "Dependency static."),
    ] {
        let document = published_text(&fake, &format!("/out/claude/skills/{skill}/SKILL.md"));
        assert!(
            document.contains(want),
            "{skill}: {document:?} lacks {want:?}"
        );
    }
}

#[test]
fn dependency_harness_defaults() {
    let dep_root = "/p/.henia/sources/dep";
    let own = [skill("own", "", "Flavor: :flavor[].\n")];
    let borrowed = [skill("dep", "", "Flavor: :flavor[], mode: :mode[].\n")];
    let value = |name: &str| {
        format!(
            "---\nform: text\nbody:\n  kind: none\n---\n{{% if {name} is defined %}}{{{{ {name} }}}}{{% endif %}}\n"
        )
    };
    for (case, variables, own_text) in [
        ("dependency defaults", "", "Flavor: dependency."),
        (
            "project overrides",
            "flavor = \"project\"\n",
            "Flavor: project.",
        ),
    ] {
        let fake = Fake::default();
        put_all(&fake, ROOT, &own);
        put_all(&fake, dep_root, &borrowed);
        let project_text = format!(
            "{}{}",
            output_to("/out", false),
            harness("claude", "", &[("variables", variables)])
        );
        let dependency = configured_dependency(
            dep_root,
            &harness(
                "claude",
                "",
                &[("variables", "flavor = \"dependency\"\nmode = \"strict\"\n")],
            ),
            &project_text,
            &[("flavor", &value("flavor")), ("mode", &value("mode"))],
        );
        let library = library::open(vec![
            (project_package(), sources(ROOT, &own)),
            (dependency, sources(dep_root, &borrowed)),
        ]);
        attempt(
            &fake,
            &library,
            &config(&project_text),
            &ProfileLayers::default(),
            &declarations(&[("flavor", &value("flavor"))]),
            RenderContext::Build,
        )
        .unwrap_or_else(|error| panic!("{case}: the build publishes: {error}"));
        let document = published_text(&fake, "/out/claude/skills/own/SKILL.md");
        assert!(
            document.contains(own_text),
            "{case}: own: {document:?} lacks {own_text:?}"
        );
        assert!(
            !fake.exists("/out/claude/skills/dep/SKILL.md"),
            "{case}: a dependency skill stays dynamic under the harness its package owns"
        );
    }
}

#[test]
fn linked_source_tree_builds_like_real_tree() {
    let files = [
        skill("code", "", "Skill.\n"),
        file("skills/code/reference/guide.md", "Guide.\n"),
        file("skills/code/assets/template.txt", "Template.\n"),
        file("skills/code/run.sh", "#!/bin/sh\necho run\n"),
        file(
            "agents/tester.md",
            "---\nname: tester\ndescription: Prove failures.\n---\n\nRole contract.\n",
        ),
        file(
            "instructions/AGENTS.md",
            "Read [code](../skills/code/SKILL.md).\n",
        ),
    ];
    let fake = Fake::default();
    put_all(&fake, "/r/real", &files);
    fake.put_mode("/r/real/skills/code/run.sh", "#!/bin/sh\necho run\n", "755");
    fake.link("/r/linked/skills/code/assets", "/r/real/skills/code/assets");
    for (path, _) in &files {
        if !path.starts_with("skills/code/assets/") {
            fake.link(&format!("/r/linked/{path}"), &format!("/r/real/{path}"));
        }
    }
    let build = |root: &str| {
        let library = library::open(vec![(
            package_at("project", Tier::Project, root),
            sources(root, &files),
        )]);
        let output = format!("/r/output-{}", &root["/r/".len()..]);
        ran(
            &fake,
            &library,
            root,
            &format!(
                "artifacts = [\"skills\", \"agents\"]\n{}{}",
                output_to(&output, true),
                harness(
                    "claude",
                    "artifacts = [\"skills\", \"agents\"]\n",
                    &[
                        ("agents", "layout = \"flat\"\n"),
                        (
                            "files",
                            "\"CLAUDE.md\" = { source = \"instructions/AGENTS.md\", replace = { \"](../\" = \"](\" } }\n",
                        ),
                    ]
                )
            ),
        );
        fake.snapshot(&output)
    };
    let real = build("/r/real");
    let linked = build("/r/linked");
    assert_eq!(real.len(), 6, "{:?}", real.keys().collect::<Vec<_>>());
    assert_eq!(
        real["claude/skills/code/run.sh"].1.bits(),
        0o755,
        "a resource keeps its mode"
    );
    assert_eq!(linked, real);
}

#[test]
fn native_agents_and_supporting_documents() {
    let (library, fake) = project_at(
        ROOT,
        &[
            skill("code", "", "Skill.\n"),
            file(
                "agents/tester.md",
                "---\nname: tester\ndescription: Prove failures.\nhenia:\n  targets:\n    claude-agent:\n      frontmatter:\n        skills: [test]\n---\n\nRole contract.\n",
            ),
            file(
                "instructions/AGENTS.md",
                "Read [code](../skills/code/SKILL.md).\n",
            ),
        ],
    );
    let layers = ProfileLayers::new(
        BTreeMap::new(),
        BTreeMap::from([
            (
                parsed("claude-agent"),
                "fields = [\"name\", \"description\", \"skills\"]\n".to_owned(),
            ),
            (
                parsed("portable-agent"),
                "fields = [\"name\", \"description\"]\n".to_owned(),
            ),
        ]),
    );
    let mut text = format!(
        "artifacts = [\"skills\", \"agents\"]\n{}",
        output_to("/p/build", true)
    );
    for (name, profile, entry) in [
        ("claude", "claude-agent", "CLAUDE.md"),
        ("codex", "portable-agent", "AGENTS.md"),
    ] {
        text.push_str(&harness(
            name,
            &format!(
                "profile = \"{name}\"\nartifacts = [\"skills\", \"agents\"]\nstrict = true\n"
            ),
            &[
                (
                    "agents",
                    &format!("profile = \"{profile}\"\nlayout = \"flat\"\n"),
                ),
                (
                    "files",
                    &format!(
                        "\"instructions/AGENTS.md\" = {{ source = \"instructions/AGENTS.md\" }}\n\"{entry}\" = {{ source = \"instructions/AGENTS.md\", replace = {{ \"](../\" = \"](\" }} }}\n"
                    ),
                ),
            ],
        ));
    }
    let (_, published) = attempt(
        &fake,
        &library,
        &config(&text),
        &layers,
        &declarations(&[]),
        RenderContext::Build,
    )
    .unwrap_or_else(|error| panic!("the build publishes: {error}"));
    assert_eq!(written(&published), 4, "{:?}", published.written);
    for (name, entry) in [("claude", "CLAUDE.md"), ("codex", "AGENTS.md")] {
        let agent = published_text(&fake, &format!("/p/build/{name}/agents/tester.md"));
        let (fields, role) = parts(&agent);
        assert_eq!(
            fields.get("henia"),
            None,
            "canonical metadata leaked: {fields}"
        );
        assert_eq!(
            fields.get("skills").is_some(),
            name == "claude",
            "agent metadata for {name}: {fields}"
        );
        assert_eq!(role, "Role contract.\n", "role body changed");
        assert_eq!(
            published_text(&fake, &format!("/p/build/{name}/{entry}")),
            "Read [code](skills/code/SKILL.md).\n",
            "{name} entrypoint"
        );
        assert!(fake.exists(&format!("/p/build/{name}/skills/code/SKILL.md")));
    }
}

#[test]
fn output_alias_cannot_overwrite_source() {
    let files = [skill("example", "", "# Canonical\n")];
    let canonical = &files[0].1;
    let (library, fake) = project_at("/r/source", &files);
    fake.link("/r/alias/legacy", "/r/source");
    let error = refused(
        &fake,
        &library,
        "/r/source",
        &format!(
            "{}{}",
            output_to("/r/alias", false),
            harness("legacy", "", &[])
        ),
    );
    assert!(error.contains("overwrite canonical source"), "{error}");
    assert_eq!(
        fake.text("/r/source/skills/example/SKILL.md").as_ref(),
        Some(canonical),
        "changed canonical file"
    );
}

#[test]
fn output_collision() {
    let one = [skill("same", "", "# Skill\n")];
    let fake = Fake::default();
    put_all(&fake, "/r/one", &one);
    put_all(&fake, "/r/two", &one);
    let library = library::open(vec![
        (
            package_at("project", Tier::Project, "/r/one"),
            sources("/r/one", &one),
        ),
        (
            package_at("two", Tier::Dependency, "/r/two"),
            sources("/r/two", &one),
        ),
    ]);
    let error = refused(
        &fake,
        &library,
        "/r/one",
        &format!(
            "{}{}",
            output_to("/r/out", false),
            harness("claude", "", &[])
        ),
    );
    assert!(error.contains("collision"), "{error}");
    assert!(!fake.exists("/r/out"), "collision wrote output");

    let (library, fake) = project_at("/r/one", &one);
    fake.dir("/r/out/a");
    fake.link("/r/out/b", "/r/out/a");
    let error = refused(
        &fake,
        &library,
        "/r/one",
        &format!(
            "{}{}{}",
            output_to("/r/out", false),
            harness("a", "", &[]),
            harness("b", "", &[])
        ),
    );
    assert!(
        error.contains("collision"),
        "aliased harness outputs: {error}"
    );
    assert!(
        !fake.exists("/r/out/a/skills"),
        "an aliased collision wrote output"
    );
}

#[test]
fn output_inside_source() {
    let (library, fake) = project_at(ROOT, &[skill("example", "", "# Skill\n")]);
    let error = refused(
        &fake,
        &library,
        ROOT,
        &format!(
            "{}{}",
            output_to("/p/skills/example/output", false),
            harness("claude", "", &[])
        ),
    );
    assert!(error.contains("inside canonical"), "{error}");
    assert!(!fake.exists("/p/skills/example/output"));
}

#[test]
fn support_file_linked_outside_source_builds() {
    let (library, fake) = project_at("/r/source", &[skill("code", "", "Skill.\n")]);
    fake.put("/r/checkout/instructions/AGENTS.md", "Instructions.\n");
    fake.link(
        "/r/source/instructions/AGENTS.md",
        "/r/checkout/instructions/AGENTS.md",
    );
    ran(
        &fake,
        &library,
        "/r/source",
        &format!(
            "{}{}",
            output_to("/r/output", true),
            harness(
                "claude",
                "",
                &[(
                    "files",
                    "\"CLAUDE.md\" = { source = \"instructions/AGENTS.md\" }\n"
                )]
            )
        ),
    );
    assert_eq!(
        fake.snapshot("/r/output")["claude/CLAUDE.md"].0,
        "Instructions.\n",
        "the support file is a regular file holding its target's text"
    );
}

#[test]
fn support_file_reads_from_its_root() {
    let (library, fake) = project_at("/r/source", &[skill("code", "", "Skill.\n")]);
    fake.put("/home/u/.config/henia/claude/keys.json", "{}\n");
    let config = merged(&[
        layer(
            LayerOrigin::User(PathBuf::from("/home/u/.config/henia/henia.toml")),
            "[harness.claude.files]\n\"keys.json\" = { source = \"claude/keys.json\" }\n",
        ),
        layer(
            LayerOrigin::Project(PathBuf::from("/r/source/henia.toml")),
            &format!(
                "{}{}",
                output_to("/r/output", true),
                harness("claude", "", &[])
            ),
        ),
    ]);
    attempt(
        &fake,
        &library,
        &config,
        &ProfileLayers::default(),
        &declarations(&[]),
        RenderContext::Install(InstallScope::Global),
    )
    .unwrap_or_else(|error| panic!("the user file publishes: {error}"));
    assert_eq!(
        fake.text("/r/output/claude/keys.json").as_deref(),
        Some("{}\n")
    );
}

#[test]
fn support_file_source_cannot_leave_source() {
    for source in [
        "../outside.md",
        "instructions/../../outside.md",
        "/r/outside.md",
    ] {
        let (library, fake) = project_at("/r/source", &[skill("code", "", "Skill.\n")]);
        fake.put("/r/outside.md", "Outside.\n");
        let outcome = run(
            &fake,
            &library,
            "/r/source",
            &format!(
                "{}{}",
                output_to("/r/output", true),
                harness(
                    "claude",
                    "",
                    &[(
                        "files",
                        &format!("\"CLAUDE.md\" = {{ source = \"{source}\" }}\n")
                    )]
                )
            ),
        );
        assert!(
            outcome.is_err(),
            "source {source} outside the source directory accepted"
        );
        assert!(!fake.exists("/r/output"), "{source} wrote output");
    }
}

#[test]
fn supporting_documents_render_references() {
    let text = "Use `$code` for code.\n";
    let (library, fake) = project_at(
        ROOT,
        &[
            skill("code", "", "Skill.\n"),
            file("instructions/AGENTS.md", text),
            file("instructions/notes.txt", text),
        ],
    );
    let files = (
        "files",
        "\"AGENTS.md\" = { source = \"instructions/AGENTS.md\" }\n\"notes.txt\" = { source = \"instructions/notes.txt\" }\n",
    );
    ran(
        &fake,
        &library,
        ROOT,
        &format!(
            "{}{}{}",
            output_to("/p/build", true),
            harness(
                "claude",
                "",
                &[("references", "skill = \"/{{ name }}\"\n"), files]
            ),
            harness(
                "pi",
                "",
                &[("references", "skill = \"/skill:{{ name }}\"\n"), files]
            ),
        ),
    );
    for (name, want) in [
        ("claude", "Use `/code` for code.\n"),
        ("pi", "Use `/skill:code` for code.\n"),
    ] {
        assert_eq!(
            published_text(&fake, &format!("/p/build/{name}/AGENTS.md")),
            want,
            "{name} entrypoint"
        );
        assert_eq!(
            published_text(&fake, &format!("/p/build/{name}/notes.txt")),
            text,
            "{name} non-Markdown file changed"
        );
    }
}

#[test]
fn supporting_documents_resolve_directives() {
    let (library, fake) = project_at(
        ROOT,
        &[
            skill("code", "", "Skill.\n"),
            file(
                "AGENTS.md",
                "Style:\n\n:slot[code.style]{.inline}\n\nChecks:\n\n:slot[code.validation]\n\nDraft.\n",
            ),
            file("notes.txt", ":slot[code.style]{.inline}\n"),
        ],
    );
    ran(
        &fake,
        &library,
        ROOT,
        &format!(
            "{}{}",
            output_to("/p/build", true),
            harness(
                "claude",
                "",
                &[(
                    "files",
                    "\"CLAUDE.md\" = { source = \"AGENTS.md\", replace = { \"Draft.\" = \"Final.\" } }\n\"notes.txt\" = { source = \"notes.txt\" }\n"
                )]
            )
        ),
    );
    assert_eq!(
        published_text(&fake, "/p/build/claude/CLAUDE.md"),
        "Style:\n\n!`henia slots --inline code.style`\n\nChecks:\n\n!`henia slots --markdown code.validation`\n\nFinal.\n"
    );
    assert_eq!(
        published_text(&fake, "/p/build/claude/notes.txt"),
        ":slot[code.style]{.inline}\n",
        "non-Markdown file changed"
    );
}

#[test]
fn supporting_files_participate_in_preflight() {
    for output in ["../escape.md", "skills/code/SKILL.md"] {
        let (library, fake) = project_at(
            ROOT,
            &[
                skill("code", "", "Canonical.\n"),
                file("instructions.md", "Instructions.\n"),
            ],
        );
        let outcome = run(
            &fake,
            &library,
            ROOT,
            &format!(
                "{}{}",
                output_to("/p/build", true),
                harness(
                    "claude",
                    "",
                    &[(
                        "files",
                        &format!("\"{output}\" = {{ source = \"instructions.md\" }}\n")
                    )]
                )
            ),
        );
        assert!(outcome.is_err(), "{output}: unsafe output accepted");
        assert!(
            !fake.exists("/p/build"),
            "{output}: preflight failure wrote outputs"
        );
    }
}

#[test]
fn preloads_project_for_the_harness() {
    let builds = built(
        &format!(
            "artifacts = [\"skills\", \"commands\"]\n{}{}{}",
            harness("projected", "artifacts = [\"skills\", \"commands\"]\n", &[]),
            harness(
                "native",
                "profile = \"claude\"\nartifacts = [\"skills\", \"commands\"]\n",
                &[]
            ),
            harness(
                "native-commands",
                "profile = \"claude\"\nartifacts = [\"skills\", \"commands\"]\n",
                &[("commands", "profile = \"claude\"\n")]
            ),
        ),
        &[
            skill(
                "pre",
                "",
                "# Pre\n\nRun !`git status` now.\n\n!`git log -1`\n\n```!\ngit diff --stat\n```\n\n:slot[code.style]{.inline}\n",
            ),
            file(
                "commands/ship.md",
                "---\nname: ship\ndescription: Ships.\n---\n# Ship\n\nRun !`git status` now.\n",
            ),
        ],
        &[],
    );
    let skill_text = |harness: &str| emitted(&builds, harness, "skills/pre/SKILL.md");
    assert_eq!(
        body(skill_text("projected")),
        "# Pre\n\nRun the output of `henia preload --skill pre -- 'git status'` now.\n\nrun first: `henia preload --skill pre -- 'git log -1'`\n\nRun first:\n\n```bash\nhenia preload --skill pre -- 'git diff --stat'\n```\n\nrun first: `henia slots --inline code.style`\n"
    );
    assert_eq!(
        frontmatter(skill_text("projected")).get("allowed-tools"),
        None
    );
    assert_eq!(
        body(skill_text("native")),
        "# Pre\n\nRun !`henia preload --skill pre -- 'git status'` now.\n\n!`henia preload --skill pre -- 'git log -1'`\n\n```!\nhenia preload --skill pre -- 'git diff --stat'\n```\n\n!`henia slots --inline code.style`\n"
    );
    assert_eq!(
        frontmatter(skill_text("native"))["allowed-tools"],
        "Bash(henia preload *), Bash(henia slots *)"
    );
    let command = |harness: &str| emitted(&builds, harness, "commands/ship/COMMAND.md");
    for harness in ["projected", "native"] {
        assert_eq!(
            body(command(harness)),
            "# Ship\n\nRun the output of `henia preload --skill ship -- 'git status'` now.\n",
            "{harness}: a command without a profile projects its preloads"
        );
    }
    assert_eq!(
        body(command("native-commands")),
        "# Ship\n\nRun !`henia preload --skill ship -- 'git status'` now.\n",
        "a per-type command profile reaches preloads"
    );
    assert_eq!(
        frontmatter(command("native-commands"))["allowed-tools"],
        "Bash(henia preload *)"
    );
}

#[test]
fn a_preset_harness_is_a_known_target() {
    let builds = built(
        &harness("t", "", &[]),
        &[skill(
            "a",
            "",
            "# A\n\n:::when{target=\"codex\"}\nCodex only.\n:::\n\nShared.\n",
        )],
        &[],
    );
    let build = harness_build(&builds, "t");
    assert!(build.failures.is_empty(), "{:?}", build.failures);
    let text = emitted(&builds, "t", "skills/a/SKILL.md");
    assert!(
        text.contains("Shared.") && !text.contains("Codex only."),
        "{text}"
    );
}

#[test]
fn a_condition_reads_its_own_package_variables() {
    let dep_root = "/p/.henia/sources/dep";
    let project_text = harness("t", "", &[("variables", "mine = \"x\"\n")]);
    let when = "# A\n\n:::when{effort=\"high\"}\nDep only.\n:::\n\nShared.\n";
    let dependency = configured_dependency(
        dep_root,
        &harness("t", "", &[("variables", "effort = \"high\"\n")]),
        &project_text,
        &[],
    );
    let library = library::open(vec![
        (
            project_package(),
            sources(ROOT, &[skill("local", "", when)]),
        ),
        (
            dependency,
            sources(dep_root, &[skill("borrowed", "", when)]),
        ),
    ]);
    let builds = built_in(
        &library,
        &config(&project_text),
        &declarations(&[]),
        RenderContext::Build,
    );
    assert!(
        harness_build(&builds, "t").failures.is_empty(),
        "{:?}",
        harness_build(&builds, "t").failures
    );
    let local = emitted(&builds, "t", "skills/local/SKILL.md");
    assert!(
        local.contains("Shared.") && local.contains("Dep only."),
        "a project skill reads the owning dependency's variables: {local}"
    );
    assert!(
        !harness_build(&builds, "t")
            .files
            .contains_key(&parsed::<RelPath>("skills/borrowed/SKILL.md")),
        "a dependency skill stays dynamic under the harness its package owns"
    );
}

#[test]
fn project_skills_render_under_the_harness_a_dependency_owns() {
    let dep_root = "/p/.henia/sources/dep";
    let project_text = harness("claude", "", &[("tools", "read = \"ProjRead\"\n")]);
    let dependency = configured_dependency(
        dep_root,
        &harness(
            "claude",
            "",
            &[
                ("tools", "bash = \"DepBash\"\n"),
                ("variables", "model_strong = \"DEP\"\n"),
            ],
        ),
        &project_text,
        &[],
    );
    let text = "Run `!read` and `!bash`. Model: {{ model_strong }}.\n";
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
        &config(&project_text),
        &declarations(&[]),
        RenderContext::Build,
    );
    assert_eq!(
        body(emitted(&builds, "claude", "skills/local/SKILL.md")),
        "Run `ProjRead` and `DepBash`. Model: DEP.\n",
        "the first dependency that writes a harness owns it, the project's table over its own"
    );
}

#[test]
fn an_agent_profile_reads_its_own_targets() {
    let layers = ProfileLayers::new(
        BTreeMap::new(),
        BTreeMap::from([(
            parsed("pi-agent"),
            "fields = [\"name\", \"description\", \"model\"]\n".to_owned(),
        )]),
    );
    let library = library(&[file(
        "agents/scout.md",
        "---\nname: scout\ndescription: Scout ahead.\nhenia:\n  targets:\n    pi-agent:\n      frontmatter:\n        model: fast\n---\n\nScout.\n",
    )]);
    let config = config(&format!(
        "artifacts = [\"agents\"]\n{}",
        harness(
            "pi",
            "profile = \"pi\"\nartifacts = [\"agents\"]\n",
            &[("agents", "profile = \"pi-agent\"\nlayout = \"flat\"\n")]
        )
    ));
    let builds = built_with(
        &library,
        &config,
        &layers,
        &declarations(&[]),
        RenderContext::Build,
    );
    assert_eq!(
        frontmatter(emitted(&builds, "pi", "agents/scout.md"))["model"],
        "fast",
        "henia.targets.pi-agent applies"
    );
}
