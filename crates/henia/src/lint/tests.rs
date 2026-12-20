use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use satz::similarity::{Embed, Model2Vec};

use super::wire::{FindingJson, SemanticToml};
use super::{
    LayerSource, LintEnv, LintOutcome, LintSettings, Module, RuleSet, SemanticModel,
    SemanticSettings, lint, test,
};
use crate::artifact::Source;
use crate::build::{self, RenderContext};
use crate::component::{self, DeclOrigin, Declaration};
use crate::config::{Config, Environment, Layer, LayerOrigin, LocalOf, merge};
use crate::host::System;
use crate::library::{self, Package, PackageManifest, PackageSettings, Tier};
use crate::name::PackageName;
use crate::profile::{Extensions, ProfileLayers};

const ROOT: &str = "/p";
const PROJECT_CONFIG: &str = "/p/henia.toml";
const USER_CONFIG: &str = "/home/u/.config/henia/henia.toml";

/// 2026-09-07, the day henia-go's stale-review test counts from.
fn today() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_hours(20_703 * 24)
}

fn parsed<T: std::str::FromStr>(text: &str) -> T
where
    T::Err: std::fmt::Display,
{
    text.parse()
        .unwrap_or_else(|error| panic!("{text:?} parses: {error}"))
}

/// henia-go's `skillFile`: the `SKILL.md` of `name` with a description, the
/// `frontmatter` lines, a blank line and the body.
fn skill_file(name: &str, frontmatter: &str, body: &str) -> String {
    format!("---\nname: {name}\ndescription: The {name} skill.\n{frontmatter}---\n\n{body}")
}

fn sources(root: &str, files: &[(String, String)]) -> Vec<Source> {
    files
        .iter()
        .map(|(path, text)| Source::new(Path::new(root).join(path), text.clone()))
        .collect()
}

fn owned(files: &[(&str, &str)]) -> Vec<(String, String)> {
    files
        .iter()
        .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
        .collect()
}

fn env() -> Environment {
    Environment::new(PathBuf::from("/home/u"), BTreeMap::new())
}

fn dependency_root(name: &str) -> String {
    format!("/deps/{name}")
}

/// An unconfigured dependency package `name` holding `files`.
fn dependency(name: &str, files: &[(&str, &str)]) -> (Package, Vec<Source>) {
    let root = dependency_root(name);
    (
        Package::new(
            parsed::<PackageName>(name),
            Tier::Dependency,
            PathBuf::from(&root),
            PackageSettings::Unconfigured,
        ),
        sources(&root, &owned(files)),
    )
}

/// The local semantic model fixture.
fn local_model() -> Arc<dyn Embed> {
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/lint/semantic/model");
    Arc::new(
        Model2Vec::load(&dir).unwrap_or_else(|error| panic!("{} loads: {error}", dir.display())),
    )
}

/// A project linted as `henia lint` lints it: its files below `/p`, its
/// `/p/henia.toml` over the user henia.toml, its `.henia/components`, its
/// lint modules, its dependencies and the semantic model the CLI loaded.
#[derive(Default)]
struct Project {
    files: Vec<(String, String)>,
    packages: Vec<(Package, Vec<Source>)>,
    config: String,
    user: String,
    components: Vec<(String, String)>,
    modules: Vec<(String, String)>,
    model: Option<(String, Arc<dyn Embed>)>,
    profiles: ProfileLayers,
}

impl Project {
    fn new(files: &[(&str, &str)]) -> Self {
        Self {
            files: owned(files),
            ..Self::default()
        }
    }

    fn config(mut self, text: &str) -> Self {
        text.clone_into(&mut self.config);
        self
    }

    fn user(mut self, text: &str) -> Self {
        text.clone_into(&mut self.user);
        self
    }

    fn component(mut self, name: &str, source: &str) -> Self {
        self.components.push((name.to_owned(), source.to_owned()));
        self
    }

    fn module(mut self, path: &str, text: &str) -> Self {
        self.modules.push((path.to_owned(), text.to_owned()));
        self
    }

    fn package(mut self, package: (Package, Vec<Source>)) -> Self {
        self.packages.push(package);
        self
    }

    fn model(mut self, name: &str, embed: Arc<dyn Embed>) -> Self {
        self.model = Some((name.to_owned(), embed));
        self
    }

    fn profiles(mut self, profiles: ProfileLayers) -> Self {
        self.profiles = profiles;
        self
    }

    /// The user layer, when set, then the project layer: merge order.
    fn layers(&self) -> Vec<(LayerOrigin, &str)> {
        let mut layers = Vec::new();
        if !self.user.is_empty() {
            layers.push((
                LayerOrigin::User(PathBuf::from(USER_CONFIG)),
                self.user.as_str(),
            ));
        }
        layers.push((
            LayerOrigin::Project(PathBuf::from(PROJECT_CONFIG)),
            self.config.as_str(),
        ));
        layers
    }

    fn merged(&self) -> Result<Config, String> {
        merged(self.layers())
    }

    /// The config the CLI builds lint's view with: the project's, building
    /// every document kind and no harness config, which lint renders itself.
    fn build_config(&self) -> Result<Config, String> {
        let mut layers = self.layers();
        layers.push((
            LayerOrigin::Local(LocalOf::Project(PathBuf::from("/p/henia.local.toml"))),
            "artifacts = [\"skills\", \"commands\", \"agents\"]\n",
        ));
        merged(layers)
    }

    /// The built-in components and the project's.
    fn declarations(&self) -> Vec<Declaration> {
        let (mut declarations, problems) = component::load(&System, None, None);
        assert!(problems.is_empty(), "built-ins load: {problems:?}");
        for (name, source) in &self.components {
            let path = PathBuf::from(format!("{ROOT}/.henia/components/{name}.md"));
            let declaration = Declaration::parse(parsed(name), DeclOrigin::Project(path), source)
                .unwrap_or_else(|problems| panic!("component {name} parses: {problems:?}"));
            declarations.push(declaration);
        }
        declarations
    }

    /// The findings, or the error that stops the run: config merge, rule
    /// compilation or lint itself.
    fn library(&self) -> library::Library {
        let project = Package::new(
            parsed::<PackageName>("project"),
            Tier::Project,
            PathBuf::from(ROOT),
            PackageSettings::Unconfigured,
        );
        let mut packages = vec![(project, sources(ROOT, &self.files))];
        packages.extend(self.packages.iter().cloned());
        library::open(packages)
    }

    /// The project built as the CLI builds lint's view.
    fn build(&self) -> Result<Vec<build::HarnessBuild>, build::BuildError> {
        let config = self
            .build_config()
            .unwrap_or_else(|error| panic!("the build config merges: {error}"));
        build::build(
            &self.library(),
            &config,
            &self.profiles,
            &self.declarations(),
            RenderContext::Build,
        )
    }

    fn run(&self) -> Result<Vec<FindingJson>, String> {
        let builds = self
            .build()
            .unwrap_or_else(|error| panic!("the build succeeds: {error}"));
        self.lint(&builds)
    }

    /// The findings of linting `builds`, or the error that stops the run.
    fn lint(&self, builds: &[build::HarnessBuild]) -> Result<Vec<FindingJson>, String> {
        let library = self.library();
        let config = self.merged()?;
        let declarations = self.declarations();
        let texts: Vec<LayerSource> = self
            .layers()
            .into_iter()
            .rev()
            .map(|(origin, text)| LayerSource::new(origin, text.to_owned()))
            .collect();
        let modules = self
            .modules
            .iter()
            .map(|(path, text)| Module::parse(Path::new(path), text))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?;
        let rules = RuleSet::new(modules, config.lint()).map_err(|error| error.to_string())?;
        let model = self
            .model
            .as_ref()
            .map(|(name, embed)| SemanticModel::new(parsed(name), Arc::clone(embed)));
        let outcome = lint(
            &library,
            &config,
            &texts,
            &declarations,
            builds,
            &rules,
            &LintEnv::new(today(), model, self.profiles.clone()),
        )
        .map_err(|error| error.to_string())?;
        Ok(match outcome {
            LintOutcome::Clean => Vec::new(),
            LintOutcome::Findings(found) => found.iter().map(FindingJson::from).collect(),
        })
    }

    fn findings(&self) -> Vec<FindingJson> {
        self.run()
            .unwrap_or_else(|error| panic!("lint runs: {error}"))
    }

    fn error(&self) -> String {
        match self.run() {
            Ok(findings) => panic!("lint fails, found {:#?}", described(&findings)),
            Err(error) => error,
        }
    }
}

fn merged(layers: Vec<(LayerOrigin, &str)>) -> Result<Config, String> {
    let layers = layers
        .into_iter()
        .map(|(origin, text)| Layer::parse(origin, text))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|problems| joined(&problems))?;
    merge(&layers, &env(), &Extensions::embedded()).map_err(|problems| joined(&problems))
}

fn joined<E: std::fmt::Display>(problems: &[E]) -> String {
    problems
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

fn described(findings: &[FindingJson]) -> Vec<String> {
    findings
        .iter()
        .map(|finding| {
            format!(
                "{} {} {}:{}:{} [{}] {}",
                finding.rule,
                finding.severity,
                finding.path,
                finding.line,
                finding.column,
                finding.harness.as_deref().unwrap_or(""),
                finding.message
            )
        })
        .collect()
}

fn with_rule<'a>(findings: &'a [FindingJson], rules: &[&str]) -> Vec<&'a FindingJson> {
    findings
        .iter()
        .filter(|finding| rules.contains(&finding.rule.as_str()))
        .collect()
}

fn rules_of(findings: &[FindingJson]) -> Vec<&str> {
    findings
        .iter()
        .map(|finding| finding.rule.as_str())
        .collect()
}

/// The finding's path below the project root.
fn relative(path: &str) -> &str {
    path.strip_prefix(&format!("{ROOT}/")).unwrap_or(path)
}

/// The directory name of the finding's file.
fn dir_name(path: &str) -> String {
    Path::new(path)
        .parent()
        .and_then(Path::file_name)
        .map_or_default(|name| name.to_string_lossy().into_owned())
}

fn harness_of(finding: &FindingJson) -> &str {
    finding.harness.as_deref().unwrap_or("")
}

// internal/lint/lint_test.go

#[test]
fn rules_and_positions() {
    let paragraph = "These twelve or more words explain how to execute the same repeated workflow safely and consistently.";
    let text = format!(
        "---\nname: example\nlast_verified: 2020-01-01\n---\n\n# Repeated\n\n{paragraph}\n\n# Repeated\n\n{paragraph}\n\n[Guide](missing.md) and `$missing`. Use `legacy-model`.\n"
    );
    let found = Project::new(&[("skills/example/SKILL.md", &text)])
        .config("[lint]\ndisable = [\"deprecated-reference\"]\n\n[lint.config.large-skill]\nmax-lines = 4\n\n[lint.config.outdated-reference.outdated]\nlegacy-model = \"current-model\"\n")
        .findings();
    for finding in &found {
        assert!(
            finding.line >= 1 && finding.column >= 1,
            "every finding has a position: {:#?}",
            described(&found)
        );
        if finding.rule == "broken-link" {
            assert_eq!(
                finding.line,
                14,
                "the link's line: {:#?}",
                described(&found)
            );
        }
    }
    let mut rules = rules_of(&found);
    rules.sort_unstable();
    let mut want = vec![
        "metadata",
        "stale-review",
        "large-skill",
        "duplicate-heading",
        "duplicate-content",
        "broken-link",
        "missing-reference",
        "outdated-reference",
        "relative-skill-link",
    ];
    want.sort_unstable();
    assert_eq!(rules, want, "{:#?}", described(&found));
}

#[test]
fn dependency_and_builtin_references_resolve() {
    let one = "---\nname: one\ndescription: First skill\n---\n\nUse `$vendored`, `/plan` and `$absent`, see `henia show vendored#steps`, not `henia show vendored#gone`.\n";
    let found = Project::new(&[("skills/one/SKILL.md", one)])
        .config("[lint]\ndisable = [\"deprecated-reference\"]\n\n[harness.claude]\nprofile = \"claude\"\n")
        .package(dependency(
            "gestalt",
            &[(
                "skills/vendored/SKILL.md",
                "---\nname: vendored\ndescription: A dependency\n---\n\n# Vendored\n\n## Steps\n\n[broken](absent.md)\n",
            )],
        ))
        .findings();
    assert!(
        found.len() == 2
            && found[0].rule == "missing-reference"
            && found[0].message.contains("\"absent\"")
            && found[1].rule == "broken-link"
            && found[1].message.contains("vendored#gone"),
        "a missing reference and a broken anchor, nothing from the dependency nor the claude builtin /plan: {:#?}",
        described(&found)
    );
}

#[test]
fn dependency_slot_declarations_count() {
    let one = "---\nname: one\ndescription: First skill\nhenia:\n  slots:\n    code.style: unique\n  provides:\n    git.commits:\n    review.criteria:\n---\n\n# One\n\n:slot[code.style]\n";
    let git = "---\nname: git\ndescription: A dependency\nhenia:\n  slots:\n    git.commits:\n    code.style:\n    unused.here:\n  provides:\n    nowhere.declared:\n---\n\n# Git\n";
    let found = Project::new(&[("skills/one/SKILL.md", one)])
        .package(dependency("tropos", &[("skills/git/SKILL.md", git)]))
        .findings();
    let got: Vec<String> = found
        .iter()
        .map(|finding| format!("{} {}", finding.rule, finding.message))
        .collect();
    assert_eq!(
        got,
        [
            "invalid-slot slot code.style is declared with conflicting types keyed(list), unique",
            "unprovided-slot slot code.style is declared but no provider is selected for it",
            "unknown-slot \"review.criteria\" is not declared by any scanned document",
        ]
    );
}

const NOTE_KEEP: &str = "---\nform: container\nbody:\n  kind: markdown\nrender: keep\n---\n";

#[test]
fn references_resolve_and_examples_are_ignored() {
    let one = "---\nname: one\ndescription: First skill\n---\n\n:::note\nSee `$two`, [Guide](reference/guide.md), `#reference/guide.md`.\n:::\n\n```md\n:x[bad\n[broken](absent.md) `$absent` legacy-model\n```\n";
    let found = Project::new(&[
        ("skills/one/SKILL.md", one),
        (
            "skills/one/reference/guide.md",
            "# Guide\n\nWorking guide.\n",
        ),
        (
            "skills/two/SKILL.md",
            "---\nname: two\ndescription: Second skill\n---\n\nA second skill.\n",
        ),
    ])
    .component("note", NOTE_KEEP)
    .config("[lint]\ndisable = [\"deprecated-reference\", \"relative-skill-link\"]\n\n[lint.config.outdated-reference.outdated]\nlegacy-model = \"current-model\"\n")
    .findings();
    assert!(found.is_empty(), "{:#?}", described(&found));
}

#[test]
fn empty_headings_are_ignored() {
    let found = Project::new(&[(
        "skills/one/SKILL.md",
        "---\nname: one\ndescription: First skill\n---\n\n###\n\nBody.\n\n### \n",
    )])
    .findings();
    assert!(found.is_empty(), "{:#?}", described(&found));
}

#[test]
fn duplicate_names_and_cross_file_content() {
    let content = "---\nname: same\ndescription: Example\n---\n\nThis is a long paragraph which contains enough words to detect a copy across two different skills.\n";
    let project = Project::new(&[
        ("skills/a/SKILL.md", content),
        ("skills/b/SKILL.md", content),
    ]);
    let found = project.findings();
    let mut rules = rules_of(&found);
    rules.sort_unstable();
    assert_eq!(
        rules,
        ["duplicate-content", "duplicate-skill"],
        "a name and a paragraph duplicate: {:#?}",
        described(&found)
    );
    assert_eq!(found, project.findings(), "lint is deterministic");
}

#[test]
fn configuration_and_failures() {
    let broken = Project::new(&[("skills/one/SKILL.md", "---\nname: one\n---\n\n:::broken\n")])
        .config("[lint]\ndisable = [\"metadata\"]\n");
    let found = broken.findings();
    let mut rules = rules_of(&found);
    rules.sort_unstable();
    assert_eq!(
        rules,
        ["unclosed-directive", "unknown-component"],
        "the unclosed directive reports as the metadata parity block does: {:#?}",
        described(&found)
    );
    assert!(
        found
            .iter()
            .all(|finding| finding.severity == "error" && finding.line == 5),
        "located errors: {:#?}",
        described(&found)
    );

    let error = Project::new(&[("skills/one/SKILL.md", "---\nname: one\n---\n\n:::broken\n")])
        .config("[lint]\ndisable = [\"typo\"]\n")
        .error();
    assert!(error.contains("\"typo\""), "an unknown rule fails: {error}");

    let malformed =
        Project::new(&[("skills/one/SKILL.md", "---\nname: [invalid YAML\n---\n")]).findings();
    assert!(
        malformed.len() == 1
            && malformed[0].rule == "metadata"
            && malformed[0].severity == "error"
            && malformed[0].line == 1,
        "malformed YAML is one metadata error: {:#?}",
        described(&malformed)
    );
}

#[test]
fn body_templates() {
    let note = "---\nform: container\nattributes:\n  priority:\n    type: string\nbody:\n  kind: markdown\nrender: keep\n---\n";
    let rules = |body: &str| {
        let text = format!(
            "---\nname: example\ndescription: Example\nhenia:\n  variables:\n    enabled: true\n    priority: high\n---\n\n{body}"
        );
        Project::new(&[("skills/example/SKILL.md", &text)])
            .component("note", note)
            .findings()
    };
    let found = rules(
        "{% if enabled %}\n:::note{priority=\"{{ priority }}\"}\nText.\n:::\n{% endif %}\nLiteral `{{ priority }}`.\n",
    );
    assert!(found.is_empty(), "templated body: {:#?}", described(&found));
    for body in [
        "{% if enabled %}\n:::note\n:::\n",
        "Value {{ undeclared }}.\n",
    ] {
        let found = rules(body);
        assert!(
            rules_of(&found).contains(&"invalid-template"),
            "{body:?}: {:#?}",
            described(&found)
        );
    }
}

#[test]
fn heading_references() {
    let found = Project::new(&[
        (
            "skills/guide/SKILL.md",
            "---\nname: guide\ndescription: Guide skill\n---\n\n# Guide\n",
        ),
        (
            "skills/guide/guide.md",
            "# Current Heading\n\n[valid](#current-heading) [stale](#renamed-heading) [external](https://example.invalid/old)\n",
        ),
    ])
    .findings();
    assert!(
        found.len() == 1
            && found[0].rule == "broken-link"
            && found[0].path == "/p/skills/guide/guide.md",
        "one stale anchor: {:#?}",
        described(&found)
    );
}

#[test]
fn shown_section_links() {
    let found = Project::new(&[
        (
            "skills/guide/SKILL.md",
            "---\nname: guide\ndescription: Guide skill\n---\n\n# Guide\n\n## Go\n\nText.\n",
        ),
        ("skills/guide/ref.md", "# Ref\n\n## Errors\n"),
        (
            "skills/user/SKILL.md",
            "---\nname: user\ndescription: User skill\n---\n\n# User\n\nRead `henia show guide#go`, `henia show guide#rust`, `henia show tropos:guide/ref.md#errors`,\n`henia show guide/ref.md#panics`, `henia show guide/missing.md` and `henia show elsewhere#x`.\n",
        ),
    ])
    .findings();
    let got: Vec<String> = with_rule(&found, &["broken-link"])
        .iter()
        .map(|finding| format!("{}:{}", finding.line, finding.message))
        .collect();
    assert_eq!(
        got,
        [
            "8:henia show guide#rust: guide SKILL.md has no section \"rust\"",
            "9:henia show guide/ref.md#panics: guide ref.md has no section \"panics\"",
            "9:henia show guide/missing.md: guide has no file missing.md",
            "9:henia show elsewhere#x: no skill named elsewhere",
        ]
    );
    assert!(
        with_rule(&found, &["broken-link"])
            .iter()
            .all(|finding| finding.severity == "error"),
        "{:#?}",
        described(&found)
    );
}

#[test]
fn shown_names_resolve_across_packages() {
    let user = "---\nname: user\ndescription: User skill\n---\n\n# User\n\nRead `henia show 'x#one'`, `henia show 'one:x#one'`, `henia show 'two:x#one'`,\n`henia show 'three:x'`, `henia show 'solo#solo'` and `henia show 'one:solo'`.\n";
    let found = Project::new(&[("skills/user/SKILL.md", user)])
        .package(dependency(
            "one",
            &[
                ("skills/x/SKILL.md", &skill_file("x", "", "# X\n\n## One\n")),
                ("skills/solo/SKILL.md", &skill_file("solo", "", "# Solo\n")),
            ],
        ))
        .package(dependency(
            "two",
            &[("skills/x/SKILL.md", &skill_file("x", "", "# X\n\n## Two\n"))],
        ))
        .findings();
    let got: Vec<String> = with_rule(&found, &["broken-link"])
        .iter()
        .map(|finding| format!("{}:{}", finding.line, finding.message))
        .collect();
    assert_eq!(
        got,
        [
            "8:henia show x#one: skill x is ambiguous across packages one, two; qualify it as one:x",
            "8:henia show two:x#one: x SKILL.md has no section \"one\"",
            "9:henia show three:x: package three has no skill x",
        ]
    );
}

#[test]
fn walk_lints_artifacts_and_skill_resources() {
    let broken = "[broken](absent.md)\n";
    let found = Project::new(&[
        (
            "skills/one/SKILL.md",
            "---\nname: one\ndescription: First skill\n---\n\n[broken](absent.md)\n",
        ),
        ("skills/one/reference/guide.md", broken),
        ("commands/run.md", broken),
        ("docs/notes.md", broken),
        ("README.md", broken),
    ])
    .findings();
    let mut paths: Vec<&str> = Vec::new();
    for finding in &found {
        let path = relative(&finding.path);
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    assert_eq!(
        paths,
        [
            "commands/run.md",
            "skills/one/SKILL.md",
            "skills/one/reference/guide.md"
        ],
        "only library members are linted"
    );
}

#[test]
fn rule_without_stage_fails_lint_test() {
    let module = "## shouting\n\n```hq\n(rule shouting :message \"m\" (heading) @h)\n```\n\n### Matches\n\n```md\n# Loud\n```\n";
    let reported: Vec<String> = match Module::parse(Path::new("team/headings.md"), module)
        .and_then(|module| RuleSet::new(vec![module], &LintSettings::default()))
        .and_then(|rules| test(&rules))
    {
        Ok(failures) => failures.iter().map(ToString::to_string).collect(),
        Err(error) => vec![error.to_string()],
    };
    assert!(
        reported
            .iter()
            .any(|text| text.contains("shouting") && text.contains("stage")),
        "lint test reports rule shouting and its missing stage: {reported:?}"
    );
}

#[test]
fn configured_providers_are_linted() {
    let one = "---\nname: one\ndescription: First skill\nhenia:\n  slots:\n    code.style:\n---\n\n# One\n\n:slot[code.style]\n\n## Go\n";
    let found = Project::new(&[("skills/one/SKILL.md", one)])
        .config("[slots.\"code.style.go\"]\nprovide = [\"project:one#go\"]\n\n[slots.\"code.style.rust\"]\nprovide = [\"project:one#rust\"]\n\n[slots.\"git.commits\"]\nprovide = [\"project:one\"]\n")
        .findings();
    let got: Vec<String> = found
        .iter()
        .map(|finding| format!("{} {}", finding.rule, finding.message))
        .collect();
    assert_eq!(
        got,
        [
            "missing-section slot code.style.rust offers section #rust, which the skill does not render",
            "unknown-slot \"git.commits\" is not declared by any scanned document",
        ]
    );
}

#[test]
fn dependency_providers_count_for_declared_slots() {
    let one = "---\nname: one\ndescription: First skill\nhenia:\n  slots:\n    code.style:\n---\n\n# One\n\n:slot[code.style]\n";
    let loqui = "---\nname: loqui\ndescription: A dependency\nhenia:\n  provides:\n    code.style.go:\n---\n\n# Loqui\n";
    let found = Project::new(&[("skills/one/SKILL.md", one)])
        .package(dependency("loqui", &[("skills/loqui/SKILL.md", loqui)]))
        .findings();
    assert!(found.is_empty(), "{:#?}", described(&found));
}

// internal/lint/components_test.go

const NOTE_COMPONENT: &str = "---\nform: container\nattributes:\n  title:\n    type: string\n    required: true\nbody:\n  kind: markdown\n---\n{{ title }}\n\n::body\n";
const TAGS_COMPONENT: &str = "---\nform: leaf\nattributes:\n  slots:\n    type: list\n    of: slot\nbody:\n  kind: none\n---\n{{ slots }}\n";
const ROWS_COMPONENT: &str = "---\nform: leaf\nattributes:\n  items:\n    type: list\nbody:\n  kind: none\n---\n{% for item in items %}{{ item.label }}{% endfor %}\n{{nope}}\n";
const TITLE_COMPONENT: &str = "---\nform: leaf\nattributes:\n  title:\n    type: string\nbody:\n  kind: none\n---\n# {{ title }}\n";
const BAD_COMPONENT: &str = "---\nform: leaf\nbody:\n  kind: none\n---\n::include{component=\"title\" title=\"X\" nope=1}\n";

fn component_project() -> Vec<FindingJson> {
    let skills = [
        ("dup", "", "intro\n\n:x[a]{k=1 k=2}\n"),
        ("note", "", ":::note{title=a bogus=1}\ntext\n:::\n"),
        ("git", "henia:\n  slots:\n    git.commits: list\n", "Git.\n"),
        ("tagged", "", "::tags{slots=\"git.commits nope\"}\n"),
        ("target", "", ":::when{target=\"clod\"}\nx\n:::\n"),
        ("variable", "", ":::when{nope=true}\nx\n:::\n"),
        ("gen", "", "intro\n\n::bad\n"),
    ];
    let files: Vec<(String, String)> = skills
        .iter()
        .map(|(name, frontmatter, body)| {
            (
                format!("skills/{name}/SKILL.md"),
                skill_file(name, frontmatter, body),
            )
        })
        .collect();
    let mut project = Project {
        files,
        ..Project::default()
    };
    for (name, source) in [
        ("note", NOTE_COMPONENT),
        ("tags", TAGS_COMPONENT),
        ("rows", ROWS_COMPONENT),
        ("title", TITLE_COMPONENT),
        ("bad", BAD_COMPONENT),
    ] {
        project = project.component(name, source);
    }
    project.findings()
}

fn placed(finding: &FindingJson) -> String {
    format!(
        "{} {} {}:{}:{}",
        finding.rule,
        finding.stage.as_deref().unwrap_or(""),
        relative(&finding.path),
        finding.line,
        finding.column
    )
}

fn ruled(findings: &[FindingJson], rule: &str, file: &str) -> Vec<String> {
    findings
        .iter()
        .filter(|finding| finding.rule == rule && finding.path.ends_with(file))
        .map(placed)
        .collect()
}

#[test]
fn source_stage_component_diagnostics() {
    let found = component_project();
    for (rule, file, want) in [
        (
            "duplicate-attribute",
            "skills/dup/SKILL.md",
            "duplicate-attribute source skills/dup/SKILL.md:8:11",
        ),
        (
            "unknown-field",
            ".henia/components/rows.md",
            "unknown-field source .henia/components/rows.md:10:3",
        ),
        (
            "invalid-attribute",
            "skills/tagged/SKILL.md",
            "invalid-attribute source skills/tagged/SKILL.md:6:1",
        ),
    ] {
        assert_eq!(ruled(&found, rule, file), [want], "{rule}");
    }
    for finding in with_rule(&found, &["invalid-attribute"]) {
        assert!(
            finding.message.contains("nope") && !finding.message.contains("git.commits"),
            "invalid-attribute names nope and not the declared git.commits: {}",
            finding.message
        );
    }
    let note = ruled(&found, "unknown-attribute", "skills/note/SKILL.md");
    assert!(
        note.len() == 1 && note[0].ends_with("skills/note/SKILL.md:6:1"),
        "the authored call's unknown-attribute, once: {note:?}"
    );
}

#[test]
fn expanded_stage_component_diagnostics() {
    let found = component_project();
    for (rule, file, want) in [
        (
            "unknown-target",
            "skills/target/SKILL.md",
            "unknown-target expanded skills/target/SKILL.md:6:1",
        ),
        (
            "unknown-variable",
            "skills/variable/SKILL.md",
            "unknown-variable expanded skills/variable/SKILL.md:6:1",
        ),
        (
            "unknown-attribute",
            "skills/gen/SKILL.md",
            "unknown-attribute expanded skills/gen/SKILL.md:8:1",
        ),
    ] {
        let got = ruled(&found, rule, file);
        assert!(
            !got.is_empty() && got.iter().all(|placed| placed == want),
            "{rule} = {got:?}, want only {want:?}"
        );
    }
    for finding in with_rule(&found, &["unknown-attribute"]) {
        if finding.path.ends_with("skills/gen/SKILL.md") {
            let notes = finding.notes.clone().unwrap_or_default();
            assert!(
                notes
                    .iter()
                    .any(|note| note.contains(".henia/components/bad.md:6")),
                "the generated call's notes name the component line: {notes:?}"
            );
        }
    }
}

// internal/lint/config_test.go

const CONFIG_RULES: [&str; 5] = [
    "mcp-transport",
    "mcp-header",
    "config-invalid",
    "config-schema",
    "config-unused",
];

/// henia-go's `configProject`: the project henia.toml is `toml`, the user
/// henia.toml builds skills and config for `harnesses`.
fn config_project(toml: &str, harnesses: &str) -> Vec<FindingJson> {
    let found = Project::new(&[("skills/a/SKILL.md", &skill_file("a", "", "# A\n"))])
        .user(&format!(
            "artifacts = [\"skills\", \"config\"]\n\n{harnesses}"
        ))
        .config(toml)
        .findings();
    with_rule(&found, &CONFIG_RULES)
        .into_iter()
        .cloned()
        .collect()
}

const CLAUDE_AND_CODEX: &str =
    "[harness.claude]\nprofile = \"claude\"\n\n[harness.codex]\nprofile = \"codex\"\n";

#[test]
fn mcp_transport_needs_exactly_one_of_command_and_url() {
    let toml = "[shared.mcp.docs]\nargs = [\"x\"]\n\n[shared.mcp.both]\ncommand = \"srv\"\nurl = \"https://x.example/mcp\"\n\n[shared.mcp.ok]\ncommand = \"srv\"\n";
    let found = config_project(toml, CLAUDE_AND_CODEX);
    for finding in &found {
        assert!(
            finding.harness.is_none()
                && finding.stage.as_deref() == Some("config")
                && finding.severity == "error"
                && finding.path == PROJECT_CONFIG,
            "one harness-independent config-stage error in henia.toml: {:#?}",
            described(&found)
        );
    }
    let got: Vec<String> = found
        .iter()
        .map(|finding| format!("{}@{}:{}", finding.rule, finding.line, finding.message))
        .collect();
    assert_eq!(
        got,
        [
            "mcp-transport@1:MCP server docs sets neither command nor url",
            "mcp-transport@4:MCP server both sets both command and url",
        ]
    );
}

#[test]
fn config_checks_only_harnesses_that_build_config() {
    let found = config_project(
        "[shared.mcp.docs]\n",
        "[harness.claude]\nprofile = \"claude\"\nartifacts = [\"skills\"]\n",
    );
    assert!(
        found.is_empty(),
        "claude builds no config: {:#?}",
        described(&found)
    );
}

#[test]
fn config_rules_can_be_disabled() {
    let found = config_project(
        "[shared.mcp.docs]\n\n[lint]\ndisable = [\"mcp-transport\"]\n",
        "[harness.claude]\nprofile = \"claude\"\n",
    );
    assert!(
        found.is_empty(),
        "mcp-transport is disabled: {:#?}",
        described(&found)
    );
}

#[test]
fn config_schema_and_unused_inputs_are_per_harness() {
    let toml = "[harness.codex.statusline]\ncommand = \"echo hi\"\n\n[harness.codex.config.main]\napproval_policy = \"sometimes\"\n";
    let found = config_project(toml, CLAUDE_AND_CODEX);
    assert_eq!(
        found.len(),
        2,
        "one config-schema and one config-unused finding: {:#?}",
        described(&found)
    );
    let mut lines = BTreeMap::new();
    for finding in &found {
        assert!(
            finding.harness.as_deref() == Some("codex") && finding.severity == "warning",
            "codex warnings: {:#?}",
            described(&found)
        );
        lines.insert(finding.rule.as_str(), finding.line);
    }
    assert!(
        lines.get("config-schema") == Some(&1) && lines.get("config-unused") == Some(&1),
        "config-schema and config-unused at the codex tables: {:#?}",
        described(&found)
    );
}

#[test]
fn config_render_failure_is_invalid() {
    let found = config_project(
        "[shared.mcp.docs]\ncommand = \"srv\"\nenv = { TOKEN = \"$OTHER\" }\n",
        "[harness.codex]\nprofile = \"codex\"\n",
    );
    assert!(
        found.len() == 1
            && found[0].rule == "config-invalid"
            && found[0].severity == "error"
            && found[0].harness.is_none(),
        "one config-invalid error: {:#?}",
        described(&found)
    );
}

#[test]
fn config_keys_locate_in_precedence_order() {
    let found = Project::new(&[("skills/a/SKILL.md", &skill_file("a", "", "# A\n"))])
        .config("artifacts = [\"config\"]\n")
        .user("[shared]\nmcp.docs.args = [\"x\"]\n\n[harness.claude]\nprofile = \"claude\"\n")
        .findings();
    let found = with_rule(&found, &["mcp-transport"]);
    assert!(
        found.len() == 1
            && found[0].path == USER_CONFIG
            && found[0].line == 2
            && found[0].message.contains("docs"),
        "docs located at {USER_CONFIG}:2: {found:#?}"
    );
}

#[test]
fn mcp_headers_take_only_forms_every_harness_carries() {
    let toml = "[shared.mcp.docs]\nurl = \"https://docs.example/mcp\"\n\n[shared.mcp.docs.headers]\nAuthorization = \"Bearer $TOKEN\"\nX-Team = \"$TEAM\"\nX-Client = \"henia\"\nX-Key = \"key-$KEY\"\nX-Auth = \"Bearer $TOKEN\"\n\n[shared.mcp.local]\ncommand = \"srv\"\nheaders = { X-Team = \"$TEAM\" }\n";
    let found = config_project(toml, "[harness.claude]\nprofile = \"claude\"\n");
    let got: Vec<String> = with_rule(&found, &["mcp-header"])
        .iter()
        .map(|finding| format!("{}:{}", finding.line, finding.message))
        .collect();
    assert_eq!(
        got,
        [
            "8:MCP server docs header X-Key references a variable as neither $NAME nor Bearer $NAME",
            "9:MCP server docs header X-Auth uses Bearer $NAME outside Authorization",
            "13:MCP server local sets headers without url",
        ]
    );
}

// internal/lint/group_test.go

fn linked_library() -> Project {
    Project::new(&[
        (
            "skills/a/SKILL.md",
            "---\nname: a\ndescription: Skill a\n---\n\n# A\n\nRead `henia show b`.\n",
        ),
        (
            "skills/b/SKILL.md",
            "---\nname: b\ndescription: Skill b\n---\n\n# B\n\nRead `henia show c`.\n",
        ),
        (
            "skills/c/SKILL.md",
            "---\nname: c\ndescription: Skill c\n---\n\n# C\n\nText.\n",
        ),
    ])
}

fn rule_findings(project: &Project, rule: &str) -> Vec<String> {
    with_rule(&project.findings(), &[rule])
        .iter()
        .map(|finding| format!("{}:{}:{}", finding.path, finding.line, finding.message))
        .collect()
}

#[test]
fn grouped_module_rule_reports_unreferenced_skill() {
    let module = "---\nparams:\n  min-inbound: 1\n---\n\n## unreferenced-skill\n\n```hq\n(rule unreferenced-skill\n  :message \"{@t.id} has {@n} inbound links; under {$min-inbound}\"\n  :at @t\n  (skill :id ?s) @t\n  (skill :id (not ?s) (link :target ?s) @l)?\n  (group @t (count @l @n (< $min-inbound))))\n```\n";
    let project = linked_library().module("team/inbound.md", module);
    assert_eq!(
        rule_findings(&project, "unreferenced-skill"),
        ["/p/skills/a/SKILL.md:1:a has 0 inbound links; under 1"]
    );
}

#[test]
fn grouped_rule_locates_collected_capture_with_configured_threshold() {
    let module = "---\nparams:\n  min-inbound: 1\n---\n\n## weakly-referenced-skill\n\n```hq\n(rule weakly-referenced-skill\n  :message \"{@t.id} has {@n} inbound links; under {$min-inbound}\"\n  :at @l\n  (skill :id ?s) @t\n  (skill :id (not ?s) (link :target ?s) @l)\n  (group @t (count @l @n (< $min-inbound))))\n```\n";
    let project = linked_library().module("team/inbound.md", module);
    let got = rule_findings(&project, "weakly-referenced-skill");
    assert!(
        got.is_empty(),
        "the module's default min-inbound 1: {got:?}"
    );
    let project = project.config("[lint.config.weakly-referenced-skill]\nmin-inbound = 2\n");
    assert_eq!(
        rule_findings(&project, "weakly-referenced-skill"),
        [
            "/p/skills/a/SKILL.md:8:b has 1 inbound links; under 2",
            "/p/skills/b/SKILL.md:8:c has 1 inbound links; under 2",
        ]
    );
}

// internal/lint/pipeline_test.go

#[test]
fn lint_resolves_includes_as_build() {
    let found = Project::new(&[
        (
            "skills/a/SKILL.md",
            &skill_file("a", "", "::include{ref=\"dep:a\"}\n"),
        ),
        (
            "skills/foo/SKILL.md",
            &skill_file("foo", "", "# Foo\n\n## Part\n\nFoo part.\n"),
        ),
        (
            "commands/foo.md",
            "---\ndescription: The foo command.\n---\n\nCommand.\n",
        ),
        (
            "skills/bar/SKILL.md",
            &skill_file("bar", "", "::include{ref=\"foo#part\"}\n"),
        ),
        (
            "skills/amb/SKILL.md",
            &skill_file("amb", "", "::include{ref=\"x\"}\n"),
        ),
    ])
    .package(dependency(
        "dep",
        &[("skills/a/SKILL.md", &skill_file("a", "", "Dep A.\n"))],
    ))
    .package(dependency(
        "one",
        &[("skills/x/SKILL.md", &skill_file("x", "", "One.\n"))],
    ))
    .package(dependency(
        "two",
        &[("skills/x/SKILL.md", &skill_file("x", "", "Two.\n"))],
    ))
    .findings();
    let found = with_rule(&found, &["include-cycle", "missing-include"]);
    assert!(
        found.len() == 1
            && found[0].path == "/p/skills/amb/SKILL.md"
            && found[0].message.contains("ambiguous"),
        "only an ambiguous missing-include in amb: {found:#?}"
    );
}

const PRESETS: [&str; 11] = [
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
    "pi",
];

#[test]
fn lint_expands_dependencies_under_the_consumer_harnesses() {
    let root = dependency_root("dep");
    let path = PathBuf::from(format!("{root}/henia.toml"));
    let mut tables = String::new();
    for name in PRESETS.iter().chain(&["extra"]) {
        let _ = write!(tables, "[harness.{name}.variables]\nflavor = \"dep\"\n\n");
    }
    let own = Layer::parse(LayerOrigin::Package(parsed("dep"), path.clone()), &tables)
        .unwrap_or_else(|problems| panic!("the dependency config parses: {problems:#?}"));
    let manifest = PackageManifest::parse(path, &own)
        .unwrap_or_else(|problems| panic!("the dependency config is a manifest: {problems:#?}"));
    let dependency = Package::new(
        parsed("dep"),
        Tier::Dependency,
        PathBuf::from(&root),
        PackageSettings::Manifest(Box::new(manifest)),
    );
    let d = skill_file("d", "", ":::when{flavor=dep}\n## Part\n\nDep part.\n:::\n");
    let p = skill_file(
        "p",
        "",
        "::include{ref=\"dep:d#part\"}\n\n:::when{target=\"extra\"}\nx\n:::\n\n:::when{flavor=dep}\ny\n:::\n",
    );
    let found = Project::new(&[("skills/p/SKILL.md", &p)])
        .package((
            dependency,
            sources(&root, &owned(&[("skills/d/SKILL.md", &d)])),
        ))
        .findings();
    let at_p = |rule: &str| {
        found
            .iter()
            .any(|finding| finding.rule == rule && relative(&finding.path) == "skills/p/SKILL.md")
    };
    assert!(
        at_p("unknown-target") && at_p("unknown-variable"),
        "the dependency's harness tables declare no target or variable for the consumer: {:#?}",
        described(&found)
    );
}

#[test]
fn expanded_stage_rules_see_component_output() {
    let found = Project::new(&[("skills/s/SKILL.md", &skill_file("s", "", "Intro.\n\n::title\n"))])
        .component("title", "---\nform: leaf\nbody:\n  kind: none\n---\n# Generated\n")
        .module(
            "team/headings.md",
            "---\nstage: expanded\n---\n\n## any-heading\n\n```hq\n(rule any-heading :message \"heading\" (heading) @h)\n```\n",
        )
        .findings();
    let found = with_rule(&found, &["any-heading"]);
    assert!(
        found.len() == 1 && found[0].line == 8 && found[0].stage.as_deref() == Some("expanded"),
        "one expanded finding at the ::title call on line 8: {found:#?}"
    );
}

#[test]
fn slot_attributes_follow_slot_types() {
    let found = Project::new(&[
        (
            "skills/git/SKILL.md",
            &skill_file("git", "henia:\n  slots:\n    git.commits: list\n", "Git.\n"),
        ),
        (
            "skills/nested/SKILL.md",
            &skill_file("nested", "", "::tags{slots=\"git.commits.nope\"}\n"),
        ),
        (
            "skills/forward/SKILL.md",
            &skill_file(
                "forward",
                "",
                "::include{component=\"tags\" slots=\"nope\"}\n",
            ),
        ),
        (
            "skills/literal/SKILL.md",
            &skill_file("literal", "", ":::verbatim\n::tags{slots=\"nope\"}\n:::\n"),
        ),
    ])
    .component("tags", TAGS_COMPONENT)
    .component(
        "verbatim",
        "---\nform: container\nbody:\n  kind: text\n---\nVerbatim.\n",
    )
    .findings();
    let got: Vec<String> = with_rule(&found, &["invalid-attribute"])
        .iter()
        .map(|finding| dir_name(&finding.path))
        .collect();
    assert_eq!(got, ["forward", "nested"]);
}

#[test]
fn distinct_diagnostics_at_one_position_survive() {
    let found = Project::new(&[("skills/gen/SKILL.md", &skill_file("gen", "", "::twice\n"))])
        .component("title", TITLE_COMPONENT)
        .component(
            "twice",
            "---\nform: leaf\nbody:\n  kind: none\n---\n::include{component=\"title\" extra=1 nope=2}\n",
        )
        .findings();
    let got: Vec<&str> = with_rule(&found, &["unknown-attribute"])
        .iter()
        .filter(|finding| finding.path.ends_with("gen/SKILL.md"))
        .map(|finding| finding.message.as_str())
        .collect();
    let all = got.join(" ");
    assert!(
        got.len() == 2 && all.contains("extra") && all.contains("nope"),
        "one unknown-attribute for extra and one for nope at the call: {got:?}"
    );
}

#[test]
fn included_dependency_errors_surface() {
    let found = Project::new(&[(
        "skills/a/SKILL.md",
        &skill_file("a", "", "::include{ref=\"dep:b\"}\n"),
    )])
    .package(dependency(
        "dep",
        &[("skills/b/SKILL.md", &skill_file("b", "", "::gone\n"))],
    ))
    .findings();
    let found = with_rule(&found, &["unknown-component"]);
    assert!(
        found.len() == 1
            && found[0].path.ends_with("b/SKILL.md")
            && found[0]
                .notes
                .iter()
                .flatten()
                .any(|note| note.contains("included from")),
        "the dependency's error with an included-from note: {found:#?}"
    );
}

/// henia-go reports an error in a document that only a component's output
/// includes, noted with the call site that reaches it.
#[test]
fn errors_a_component_includes_surface() {
    let found = Project::new(&[
        ("skills/a/SKILL.md", &skill_file("a", "", "# A\n\n::wrap\n")),
        ("skills/b/SKILL.md", &skill_file("b", "", "# B\n")),
        ("skills/b/reference/bad.md", "# Bad\n\n::rotues\n"),
    ])
    .component(
        "wrap",
        "---\nform: leaf\nbody:\n  kind: none\n---\n::include{ref=\"b/reference/bad.md\"}\n",
    )
    .config("[harness.claude]\nprofile = \"claude\"\nartifacts = [\"skills\"]\n")
    .findings();
    let found: Vec<(String, u32, u32, &str, Vec<String>)> =
        with_rule(&found, &["unknown-component"])
            .iter()
            .map(|finding| {
                (
                    relative(&finding.path).to_owned(),
                    finding.line,
                    finding.column,
                    finding.message.as_str(),
                    finding.notes.clone().unwrap_or_default(),
                )
            })
            .collect();
    assert_eq!(
        found,
        [(
            "skills/b/reference/bad.md".to_owned(),
            3,
            1,
            "unknown component rotues",
            vec![format!("included from {ROOT}/skills/a/SKILL.md:8:1")],
        )]
    );
}

/// A dotted name in the harness's skill syntax is a skill reference, as
/// henia-go's `ReferenceSyntax` reads it.
#[test]
fn rendered_skill_syntax_reads_dotted_names() {
    let found = Project::new(&[(
        "skills/a/SKILL.md",
        &skill_file("a", "", "# A\n\nRun `/release.notes` now.\n"),
    )])
    .config("[harness.claude]\nprofile = \"claude\"\n\n[harness.claude.references]\nskill = \"/{{ name }}\"\n")
    .findings();
    let found: Vec<(u32, u32, &str)> = with_rule(&found, &["missing-reference"])
        .iter()
        .map(|finding| (finding.line, finding.column, finding.message.as_str()))
        .collect();
    assert_eq!(
        found,
        [(
            8,
            6,
            "skill reference \"release.notes\" is absent from scanned artifacts"
        )]
    );
}

/// A component output that does not parse reports henia-go's
/// `component <name> output: <line>:<column>: …`, without the component path.
#[test]
fn component_output_that_does_not_parse_is_invalid_markup() {
    let found = Project::new(&[(
        "skills/a/SKILL.md",
        &skill_file("a", "", "# A\n\n::broken{fence=\":::note\"}\n"),
    )])
    .component(
        "broken",
        "---\nform: leaf\nattributes:\n  fence:\n    type: string\n    required: true\nbody:\n  kind: none\n---\n{{ fence }}\n",
    )
    .config("[harness.claude]\nprofile = \"claude\"\nartifacts = [\"skills\"]\n")
    .findings();
    let found: Vec<(String, u32, u32, &str, &str)> = with_rule(&found, &["invalid-markup"])
        .iter()
        .map(|finding| {
            (
                relative(&finding.path).to_owned(),
                finding.line,
                finding.column,
                finding.stage.as_deref().unwrap_or(""),
                finding.message.as_str(),
            )
        })
        .collect();
    assert_eq!(
        found,
        [(
            "skills/a/SKILL.md".to_owned(),
            8,
            1,
            "expanded",
            "component broken output: 1:1: unclosed-directive: directive note is not closed"
        )]
    );
}

/// An unresolved skill reference earlier on the line leaves a link's column
/// at its source position, as henia-go reports it.
#[test]
fn broken_link_column_follows_an_unresolved_reference() {
    let found = Project::new(&[(
        "skills/a/SKILL.md",
        &skill_file(
            "a",
            "",
            "# A\n\nUse `$nope` and [x](gone.md).\n\nUse `$nope`, `$other` and [x](gone.md).\n",
        ),
    )])
    .config("[harness.claude]\nprofile = \"claude\"\nartifacts = [\"skills\"]\n")
    .findings();
    let found: Vec<(u32, u32)> = with_rule(&found, &["broken-link"])
        .iter()
        .map(|finding| (finding.line, finding.column))
        .collect();
    assert_eq!(found, [(8, 18), (10, 28)]);
}

#[test]
fn known_values_are_package_wide() {
    let found = Project::new(&[
        (
            "skills/sibling/SKILL.md",
            &skill_file("sibling", "extra: x\n", "Sibling.\n"),
        ),
        ("skills/one/SKILL.md", &skill_file("one", "", "::show\n")),
    ])
    .component(
        "show",
        "---\nform: leaf\nbody:\n  kind: none\n---\n{{ extra }}\n",
    )
    .findings();
    let found = with_rule(&found, &["unknown-field", "invalid-template"]);
    assert!(
        found.is_empty(),
        "a sibling skill declares extra: {found:#?}"
    );
}

// internal/lint/rendered_test.go

/// Asserts at least one finding names `reported` and none names `silent`.
fn split_by_harness(found: &[&FindingJson], reported: &str, silent: &str) {
    assert!(
        found.iter().all(|finding| harness_of(finding) != silent),
        "reported for {silent}: {found:#?}"
    );
    assert!(
        found.iter().any(|finding| harness_of(finding) == reported),
        "at least one naming harness {reported}: {found:#?}"
    );
}

#[test]
fn unused_slot_is_checked_per_harness() {
    let found = Project::new(&[(
        "skills/git/SKILL.md",
        &skill_file("git", "henia:\n  slots:\n    git.commits:\n", "# Git\n\n::context\n"),
    )])
    .component(
        "context",
        "---\nform: leaf\nbody:\n  kind: none\n---\n:::when{target=\"claude\"}\n:slot[git.commits]\n:::\n",
    )
    .config("[harness.claude]\nprofile = \"claude\"\n\n[harness.codex]\nprofile = \"codex\"\n")
    .findings();
    let found = with_rule(&found, &["unused-slot"]);
    split_by_harness(&found, "codex", "claude");
    for finding in &found {
        assert_eq!(finding.stage.as_deref(), Some("rendered"), "{finding:#?}");
    }
}

#[test]
fn rendered_stage_covers_only_configured_harnesses_and_full_hybrid_bodies() {
    let found = Project::new(&[
        (
            "skills/foo/SKILL.md",
            &skill_file("foo", "", "# Foo\n\n:::when{flavor=on}\n## Part\n\nFoo part.\n:::\n"),
        ),
        (
            "skills/bar/SKILL.md",
            &skill_file("bar", "", "# Bar\n\n::include{ref=\"foo#part\"}\n"),
        ),
        (
            "skills/scope/SKILL.md",
            &skill_file(
                "scope",
                "henia:\n  slots:\n    scope.templates:\n  provides:\n    scope.templates: {section: templates}\n",
                "# Scope\n\n:::head\nCreate and review scopes.\n:::\n\n:slot[scope.templates]\n\n## Templates\n\nScope templates.\n",
            ),
        ),
    ])
    .config("[harness.codex]\nprofile = \"codex\"\n\n[harness.codex.variables]\nflavor = \"on\"\n\n[harness.codex.skills]\nhybrid = [\"scope\"]\n")
    .findings();
    let found = with_rule(
        &found,
        &["missing-include", "missing-section", "unknown-variable"],
    );
    assert!(
        found.is_empty(),
        "only codex builds, it sets flavor, and #templates renders outside the hybrid head: {found:#?}"
    );
}

#[test]
fn hybrid_head_size_is_checked_per_harness() {
    let found = Project::new(&[(
        "skills/big/SKILL.md",
        &skill_file(
            "big",
            "",
            "# Big\n\n::::head\nShared head line.\n\n:::when{target=\"claude\"}\nOne.\n\nTwo.\n\nThree.\n\nFour.\n\nFive.\n:::\n::::\n\n## Detail\n\nMore.\n",
        ),
    )])
    .config("[harness.claude]\nprofile = \"claude\"\n\n[harness.claude.skills]\nhybrid = [\"big\"]\n\n[harness.codex]\nprofile = \"codex\"\n\n[harness.codex.skills]\nhybrid = [\"big\"]\n\n[lint.config.large-head]\nmax-head-lines = 4\n")
    .findings();
    split_by_harness(&with_rule(&found, &["large-head"]), "claude", "codex");
}

fn positions(found: &[&FindingJson]) -> Vec<String> {
    found
        .iter()
        .map(|finding| {
            format!(
                "{} {}:{}:{} {}",
                finding.rule,
                dir_name(&finding.path),
                finding.line,
                finding.column,
                harness_of(finding)
            )
        })
        .collect()
}

#[test]
fn rendered_positions_follow_item_origins() {
    let found = Project::new(&[(
        "skills/dup/SKILL.md",
        &skill_file(
            "dup",
            "",
            "## Dup\n\n:::when{target=\"claude\"}\n## Kept\n\nText.\n:::\n\n## Dup\n",
        ),
    )])
    .config("[harness.claude]\nprofile = \"claude\"\n")
    .findings();
    assert_eq!(
        positions(&with_rule(&found, &["duplicate-heading"])),
        ["duplicate-heading dup:14:4 "]
    );
}

#[test]
fn rendered_stage_uses_harness_rendering() {
    let found = Project::new(&[(
        "skills/tools/SKILL.md",
        &skill_file(
            "tools",
            "henia:\n  slots:\n    tools.fetch:\n  provides:\n    tools.fetch: {section: read-file}\n",
            "# Tools\n\n:slot[tools.fetch]\n\n## `!read`\n\nUse `!bash` here.\n\n## `read_file`\n",
        ),
    )])
    .config("[harness.codex]\nprofile = \"codex\"\ndirectives = \"md\"\n\n[harness.codex.tools]\nread = \"read_file\"\nbash = \"OldBash\"\n\n[lint.config.outdated-reference.outdated]\nOldBash = \"Bash\"\n")
    .findings();
    assert_eq!(
        positions(&with_rule(
            &found,
            &["duplicate-heading", "missing-section", "outdated-reference"]
        )),
        [
            "outdated-reference tools:17:6 ",
            "duplicate-heading tools:19:4 "
        ]
    );
}

#[test]
fn hybrid_head_renders_with_harness_directives() {
    let found = Project::new(&[(
        "skills/big/SKILL.md",
        &skill_file(
            "big",
            "",
            "# Big\n\n::::head\nOne.\n\n:::note\nTwo.\n:::\n::::\n\n## Detail\n\nMore.\n",
        ),
    )])
    .component("note", NOTE_KEEP)
    .config("[harness.codex]\nprofile = \"codex\"\ndirectives = \"md\"\n\n[harness.codex.skills]\nhybrid = [\"big\"]\n\n[lint.config.large-head]\nmax-head-lines = 4\n")
    .findings();
    let found = with_rule(&found, &["large-head"]);
    assert!(
        found.is_empty(),
        "with directives = md the rendered head has four lines: {found:#?}"
    );
}

#[test]
fn rendered_references_come_from_rendered_bodies() {
    let found = Project::new(&[
        (
            "skills/foo/SKILL.md",
            &skill_file("foo", "", "# Foo\n\n::part\n"),
        ),
        (
            "skills/bar/SKILL.md",
            &skill_file(
                "bar",
                "",
                "# Bar\n\nRun `henia show foo#part`.\n\n::guide\n",
            ),
        ),
    ])
    .component(
        "guide",
        "---\nform: leaf\nbody:\n  kind: none\n---\nSee [guide](missing.md) and `$missing`.\n",
    )
    .component(
        "part",
        "---\nform: leaf\nbody:\n  kind: none\n---\n## Part\n\nFoo part.\n",
    )
    .config("[harness.claude]\nprofile = \"claude\"\n")
    .findings();
    assert_eq!(
        positions(&with_rule(&found, &["broken-link", "missing-reference"])),
        ["broken-link bar:10:1 ", "missing-reference bar:10:1 "]
    );
}

#[test]
fn rendered_skill_references_follow_harness_syntax() {
    let harness = |name: &str, skill: &str| {
        format!(
            "[harness.{name}]\nprofile = \"{name}\"\n\n[harness.{name}.references]\nskill = \"{skill}\"\n\n"
        )
    };
    let config = [
        harness("claude", "/{{ name }}"),
        harness("pi", "/skill:{{ name }}"),
        harness("omp", "/skill:{{ name }}"),
        harness("codex", "${{ name }}"),
    ]
    .concat();
    let found = Project::new(&[
        (
            "skills/other/SKILL.md",
            &skill_file("other", "", "# Other\n"),
        ),
        (
            "skills/user/SKILL.md",
            &skill_file(
                "user",
                "",
                "# User\n\nUse `$other`, then `$nope`, then `/help`.\n",
            ),
        ),
    ])
    .config(&config)
    .findings();
    let found = with_rule(&found, &["missing-reference"]);
    assert!(!found.is_empty(), "skill nope is reported");
    let mut harnesses = BTreeSet::new();
    for finding in &found {
        assert!(
            finding.message == "skill reference \"nope\" is absent from scanned artifacts"
                && finding.line == 8
                && harnesses.insert(harness_of(finding)),
            "one skill nope report per rendered position: {found:#?}"
        );
    }
}

#[test]
fn rendered_skill_syntax_yields_to_resolving_command() {
    let found = Project::new(&[
        ("commands/deploy.md", "---\ndescription: Deploy.\n---\nDeploy.\n"),
        (
            "skills/user/SKILL.md",
            &skill_file("user", "", "# User\n\nRun `/deploy`.\n"),
        ),
    ])
    .config("[harness.claude]\nprofile = \"claude\"\n\n[harness.claude.references]\nskill = \"/{{ name }}\"\n")
    .findings();
    let found = with_rule(&found, &["missing-reference"]);
    assert!(
        found.is_empty(),
        "/deploy resolves as a command: {found:#?}"
    );
}

// internal/lint/rules_test.go

#[test]
fn stdlib_examples() {
    let rules = RuleSet::new(Vec::new(), &LintSettings::default())
        .unwrap_or_else(|error| panic!("the std rules compile: {error}"));
    let failures = test(&rules).unwrap_or_else(|error| panic!("lint test runs: {error}"));
    let failures: Vec<String> = failures.iter().map(ToString::to_string).collect();
    assert!(failures.is_empty(), "{failures:#?}");
}

const INSTRUCTION: &str = "---\nform: container\nattributes:\n  priority:\n    type: string\nbody:\n  kind: markdown\nrender: keep\n---\n";

#[test]
fn inline_rules() {
    let skill = "---\nname: example\ndescription: Example\n---\n\n:::instruction{priority=low}\nText.\n:::instruction{priority=high}\nNested.\n:::\n:::\n\n:::instruction\nmissing\n:::\n\n```md\n:::instruction\n:::\n```\n\n:::instruction{priority=critical}\nTyped.\n:::\n";
    let rule = "[[lint.rules]]\nid = \"instruction-priority\"\nmessage = \"Invalid priority {@d.priority}\"\nquery = '(directive :name \"instruction\" :priority (not /^(normal|high|critical)$/)) @d'\n";
    let project = |lint: &str| {
        Project::new(&[("skills/example/SKILL.md", skill)])
            .component("instruction", INSTRUCTION)
            .config(&format!("{lint}\n{rule}"))
            .findings()
    };
    let got: Vec<String> = project("[lint]\ndisable = [\"metadata\"]\n")
        .iter()
        .map(|finding| {
            format!(
                "{}:{}:{}:{}:{}",
                finding.rule,
                finding.message,
                finding.severity,
                Path::new(&finding.path)
                    .file_name()
                    .map_or_default(|name| name.to_string_lossy().into_owned()),
                finding.line
            )
        })
        .collect();
    assert_eq!(
        got.join(" "),
        "instruction-priority:Invalid priority low:warning:SKILL.md:6 instruction-priority:Invalid priority :warning:SKILL.md:13"
    );
    let disabled = project("[lint]\ndisable = [\"metadata\", \"instruction-priority\"]\n");
    assert!(
        disabled.is_empty(),
        "disabled rule: {:#?}",
        described(&disabled)
    );
    let raised = project(
        "[lint]\ndisable = [\"metadata\"]\n\n[lint.config.instruction-priority]\nseverity = \"error\"\n",
    );
    assert!(
        raised
            .first()
            .is_some_and(|finding| finding.severity == "error"),
        "severity override: {:#?}",
        described(&raised)
    );
}

#[test]
fn modules_compose() {
    let guide = "---\nname: guide\ndescription: A guide skill for tests.\n---\n\n# Guide\n\n## Usage\n\nText.\n\n## Usage\n\nMore.\n";
    let headings = "---\ndata:\n  banned: [usage]\n---\n\n## repeated-usage\n\n```hq\n(import std/structure)\n(rule repeated-usage\n  :message \"{@h.text} repeats; first on line {@first.line}\"\n  :at @h\n  (repeated-heading @first @h ?text)\n  (row :table banned :value ?text))\n```\n";
    let project =
        Project::new(&[("skills/guide/SKILL.md", guide)]).module("team/headings.md", headings);
    let found = project
        .clone_with_config("[lint]\ndisable = [\"duplicate-heading\"]\n")
        .findings();
    assert!(
        found.len() == 1
            && found[0].rule == "repeated-usage"
            && found[0].message == "Usage repeats; first on line 8"
            && found[0].line == 12,
        "{:#?}",
        described(&found)
    );
    let error = project
        .module(
            "team/clash.md",
            "## duplicate-heading\n\n```hq\n(rule duplicate-heading :message \"m\" (heading) @h)\n```\n",
        )
        .error();
    assert!(
        error.contains("lint rule duplicate-heading is defined in std/structure and team/clash"),
        "shadowing a std rule: {error}"
    );
}

impl Project {
    fn clone_with_config(&self, config: &str) -> Self {
        Self {
            files: self.files.clone(),
            packages: self.packages.clone(),
            config: config.to_owned(),
            user: self.user.clone(),
            components: self.components.clone(),
            modules: self.modules.clone(),
            model: self.model.clone(),
            profiles: self.profiles.clone(),
        }
    }
}

#[test]
fn invalid_rules() {
    let inline = |fields: &str| format!("[[lint.rules]]\n{fields}");
    for (config, message) in [
        (
            inline("id = \"bad\"\nmessage = \"m\"\nquery = \"(headng) @h\"\n"),
            "unknown type \"headng\"",
        ),
        (
            inline("id = \"Bad\"\nmessage = \"m\"\nquery = \"(heading) @h\"\n"),
            "lowercase letters",
        ),
        (
            inline("id = \"x\"\nmessage = \"{@y}\"\nquery = \"(heading) @h\"\n"),
            "uses @y",
        ),
        (
            inline("id = \"x\"\nmessage = \"m\"\nseverity = \"fatal\"\nquery = \"(heading) @h\"\n"),
            "warning or error",
        ),
        (
            inline("id = \"large-skill\"\nmessage = \"m\"\nquery = \"(heading) @h\"\n"),
            "is defined in henia/structure and henia.toml",
        ),
        (
            "[lint]\ndisable = [\"no-such-rule\"]\n".to_owned(),
            "unknown lint rule \"no-such-rule\"",
        ),
        (
            "[lint.config.large-skill]\nseverity = \"fatal\"\n".to_owned(),
            "severity must be warning or error",
        ),
        (
            "[lint.config.large-skill]\nmax-line = 2\n".to_owned(),
            "lint.config.large-skill: large-skill has no param or data \"max-line\"; did you mean max-lines?",
        ),
        (
            "[lint.config.similar-content]\nsimilarity = \"high\"\n".to_owned(),
            "lint.config.similar-content.similarity: \"high\" is not a number",
        ),
        (
            "[lint.config.outdated-reference]\noutdated = \"x\"\n".to_owned(),
            "lint.config.outdated-reference.outdated: must be a table or a list",
        ),
        (
            "[lint.config.missing-reference]\nexternal = [\"skill:x\"]\n".to_owned(),
            "missing-reference has no param or data \"external\"",
        ),
        (
            "[lint.config.outdated-reference]\noutdated = [\"a\"]\n".to_owned(),
            "lint.config.outdated-reference.outdated must be a table",
        ),
        (
            "[lint.config.large-skil]\n".to_owned(),
            "no lint rule \"large-skil\"; did you mean large-skill?",
        ),
        (
            inline("id = \"limit\"\nmessage = \"m\"\nquery = \"(file :lines (> $limit)) @f\"\n"),
            "lint rule limit uses $limit, which henia.toml does not define under params",
        ),
        (
            inline(
                "id = \"limit\"\nmessage = \"m\"\nquery = \"(file :lines (> $limit)) @f\"\nparams = { limit = \"many\" }\n",
            ),
            "lint rule limit compares $limit as a number, but it is \"many\"",
        ),
    ] {
        let error = Project::new(&[("skills/guide/SKILL.md", "# Guide\n")])
            .config(&config)
            .error();
        assert!(
            error.contains(message),
            "{config:?}: error {error:?}, want {message:?}"
        );
    }
}

#[test]
fn skill_disables_rule() {
    let found = Project::new(&[
        (
            "skills/guide/SKILL.md",
            "---\nname: guide\ndescription: A guide skill for tests.\nhenia:\n  lint:\n    disable: [duplicate-heading]\n---\n\n# Guide\n\n## Usage\n\n## Usage\n",
        ),
        (
            "skills/other/SKILL.md",
            "---\nname: other\ndescription: Another skill for tests.\n---\n\n# Other\n\n## Usage\n\n## Usage\n",
        ),
    ])
    .findings();
    assert!(
        found.len() == 1 && found[0].rule == "duplicate-heading" && found[0].path.contains("other"),
        "{:#?}",
        described(&found)
    );
}

// internal/lint/similarity_test.go

/// henia-go's `paragraphFiles`: a skill whose resources each hold one
/// instruction paragraph, `a.md` first.
fn paragraph_files(texts: &[&str]) -> Project {
    let mut files = vec![(
        "skills/paragraphs/SKILL.md".to_owned(),
        "---\nname: paragraphs\ndescription: Paragraph fixtures\n---\n".to_owned(),
    )];
    for (letter, text) in ('a'..).zip(texts) {
        files.push((
            format!("skills/paragraphs/{letter}.md"),
            format!(":::instruction\n{text}\n:::\n"),
        ));
    }
    Project {
        files,
        ..Project::default()
    }
}

const PARAGRAPH: &str = "Inspect every changed function and report concrete failures with enough context to reproduce the problem.";

#[test]
fn lexical_thresholds_and_disabling() {
    let edited = PARAGRAPH.replacen("every", "each", 1);
    let project = paragraph_files(&[PARAGRAPH, &edited]);
    let similar = |config: &str| {
        let found = project
            .clone_with_config(&format!("[lint.config.similar-content]\n{config}"))
            .findings();
        with_rule(&found, &["similar-content"]).len()
    };
    assert_eq!(
        similar("similarity = 0.7\n"),
        1,
        "an edited copy at similarity 0.7"
    );
    for config in [
        "",
        "similarity = 1\n",
        "similarity = 0.7\nmin-words = 100\n",
    ] {
        assert_eq!(similar(config), 0, "{config:?}");
    }
    let disabled = project
        .clone_with_config("[lint]\ndisable = [\"similar-content\"]\n\n[lint.config.similar-content]\nsimilarity = 0.7\n")
        .findings();
    assert!(disabled.is_empty(), "disabled: {:#?}", described(&disabled));
}

const SEMANTIC_LOCAL: &str = "[lint.semantic]\nenabled = true\nmodel_path = \"testdata/model\"\n\n[lint.config.duplicate-content]\nmin-words = 1\n\n[lint.config.semantic-content]\nmin-words = 1\nthreshold = 0.85\n";

#[test]
fn semantic_local_model() {
    let found = paragraph_files(&[
        "Repair broken program.",
        "Fix faulty code.",
        "Simmer vegetable soup.",
        "Repair broken program.",
    ])
    .config(SEMANTIC_LOCAL)
    .model("testdata/model", local_model())
    .findings();
    assert_eq!(found.len(), 2, "{:#?}", described(&found));
    let semantic = &found[0];
    let related = semantic.related.as_deref().unwrap_or_default();
    assert!(
        semantic.rule == "semantic-content"
            && semantic.method.as_deref() == Some("cosine")
            && semantic.model.as_deref() == Some("testdata/model")
            && semantic
                .similarity
                .is_some_and(|score| (score - 1.0).abs() <= 1e-9)
            && related.len() == 1
            && related[0].path == "/p/skills/paragraphs/a.md"
            && semantic.path == "/p/skills/paragraphs/b.md"
            && semantic.line == 2,
        "{semantic:#?}"
    );
    assert_eq!(
        found[1].rule,
        "duplicate-content",
        "{:#?}",
        described(&found)
    );
}

const HUB_MODEL: &str = "minishlab/potion-retrieval-32M";
const HUB_REVISION: &str = "6fc8051fab2a1e0ee76689cf08c853792ac285e7";

#[test]
fn semantic_hub_model() {
    let name = format!("{HUB_MODEL}@{HUB_REVISION}");
    let found = paragraph_files(&["Repair broken program.", "Fix faulty code."])
        .config(&format!(
            "[lint.semantic]\nenabled = true\nmodel = \"{HUB_MODEL}\"\nrevision = \"{HUB_REVISION}\"\n\n[lint.config.semantic-content]\nmin-words = 1\nthreshold = 0.8\n"
        ))
        .model(&name, local_model())
        .findings();
    assert!(
        found.len() == 1 && found[0].model.as_deref() == Some(name.as_str()),
        "{found:#?}"
    );
}

#[test]
fn semantic_model_loading() {
    let enabled_without_model = SemanticToml {
        enabled: Some(true),
        ..SemanticToml::default()
    };
    assert!(
        SemanticSettings::try_from(enabled_without_model).is_err(),
        "a missing model configuration is rejected"
    );
    for semantic in [
        SemanticToml {
            model: Some(HUB_MODEL.to_owned()),
            model_path: Some("models/potion".to_owned()),
            ..SemanticToml::default()
        },
        SemanticToml {
            revision: Some("main".to_owned()),
            model_path: Some("models/potion".to_owned()),
            ..SemanticToml::default()
        },
        SemanticToml {
            model: Some("potion".to_owned()),
            ..SemanticToml::default()
        },
    ] {
        let shown = format!("{semantic:?}");
        assert!(
            SemanticSettings::try_from(semantic).is_err(),
            "rejects {shown}"
        );
    }
    let found = paragraph_files(&["repair broken program", "fix faulty code"])
        .config("[lint.semantic]\nmodel_path = \"testdata/model\"\n\n[lint.config.semantic-content]\nmin-words = 1\nthreshold = 0.8\n")
        .model("testdata/model", local_model())
        .findings();
    assert!(
        found.is_empty(),
        "semantic checks are off: {:#?}",
        described(&found)
    );
}

// internal/lint/table_test.go

const CONVENTIONS_MODULE: &str = r#"---
stage: source
data:
  axes: [Errors, Effects]
---

## missing-axis

A scope lists every axis in its Conventions table.

~~~hq
(rule missing-axis :message "Conventions has no {?axis} row" :at @s
  (row :table axes :value ?axis)
  (file :path ?p (frontmatter :issue_type /^(Initiative|Feature|Task)$/) (section :title "Conventions") @s)
  (not (file :path ?p (section :title "Conventions" (table (row (cell :column "Axis" :text ?axis)))))))
~~~

### Matches

~~~md
---
issue_type: Task
---

## Conventions

| Axis | Rule |
| --- | --- |
| Errors | Wrap them. |
~~~

### Passes

~~~md
---
issue_type: Task
---

## Conventions

| Axis | Rule |
| --- | --- |
| Errors | Wrap them. |
| Effects | Name them. |
~~~

## unchecked-invariant

Every invariant names its check.

~~~hq
(rule unchecked-invariant :message "invariant has no check" :at @r
  (section :title "Invariants" (table (row (cell :column "Check" :text "")) @r)))
~~~

### Matches

~~~md
## Invariants

| Invariant | Check |
| --- | --- |
| Lines exact |  |
~~~

### Passes

~~~md
## Invariants

| Invariant | Check |
| --- | --- |
| Lines exact | go test |
~~~
"#;

#[test]
fn table_rules_through_negation() {
    let module = Module::parse(Path::new("team/conventions.md"), CONVENTIONS_MODULE)
        .unwrap_or_else(|error| panic!("the module parses: {error}"));
    let rules = RuleSet::new(vec![module], &LintSettings::default())
        .unwrap_or_else(|error| panic!("the rules compile: {error}"));
    let failures: Vec<String> = test(&rules)
        .unwrap_or_else(|error| panic!("lint test runs: {error}"))
        .iter()
        .map(ToString::to_string)
        .collect();
    assert!(failures.is_empty(), "{failures:#?}");

    let partial = "---\nissue_type: Task\n---\n\n# X\n\n## Conventions\n\n| Axis | Rule |\n| --- | --- |\n| Errors | Wrap them. |\n\n## Invariants\n\n| Invariant | Check |\n| --- | --- |\n| Rows bound | go test |\n| Lines exact |  |\n";
    let complete = "---\nissue_type: Feature\n---\n\n# Y\n\n## Conventions\n\n| Axis | Rule |\n| --- | --- |\n| Errors | Wrap them. |\n| Effects | Name them. |\n";
    let found = Project::new(&[
        (
            "skills/draft/SKILL.md",
            "---\nname: draft\ndescription: Draft scopes.\n---\n\n# Draft\n",
        ),
        ("skills/draft/x/scope.md", partial),
        ("skills/draft/y/scope.md", complete),
    ])
    .module("team/conventions.md", CONVENTIONS_MODULE)
    .findings();
    let got: Vec<String> = with_rule(&found, &["missing-axis", "unchecked-invariant"])
        .iter()
        .map(|finding| {
            format!(
                "{}:{}:{}:{}",
                finding.path, finding.line, finding.column, finding.message
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            "/p/skills/draft/x/scope.md:7:1:Conventions has no Effects row",
            "/p/skills/draft/x/scope.md:18:1:invariant has no check",
        ]
    );
}

#[test]
fn a_dependency_harness_that_does_not_parse_reaches_neither_build_nor_lint() {
    let root = dependency_root("dep");
    let path = PathBuf::from(format!("{root}/henia.toml"));
    let own = Layer::parse(
        LayerOrigin::Package(parsed("dep"), path.clone()),
        "[harness.claude.skills]\ndefault = \"bogus\"\n",
    )
    .unwrap_or_else(|problems| panic!("the dependency config parses: {problems:#?}"));
    let manifest = PackageManifest::parse(path, &own)
        .unwrap_or_else(|problems| panic!("the dependency config is a manifest: {problems:#?}"));
    let dependency = Package::new(
        parsed("dep"),
        Tier::Dependency,
        PathBuf::from(&root),
        PackageSettings::Manifest(Box::new(manifest)),
    );
    let d = skill_file("d", "", "# D\n");
    let project = Project::new(&[("skills/p/SKILL.md", &skill_file("p", "", "# P\n"))])
        .config("[harness.claude]\nprofile = \"claude\"\n")
        .package((
            dependency,
            sources(&root, &owned(&[("skills/d/SKILL.md", &d)])),
        ));
    if let Err(error) = project.build() {
        panic!("the dependency's own claude table failed the consumer's build: {error}");
    }
    let found = project
        .lint(&[])
        .unwrap_or_else(|error| panic!("lint runs: {error}"));
    assert!(
        with_rule(&found, &["config-invalid"]).is_empty(),
        "the dependency's own claude table reached the consumer's lint: {:#?}",
        described(&found)
    );
}

#[test]
fn project_profiles_reach_lint() {
    let layers = ProfileLayers::new(
        BTreeMap::new(),
        BTreeMap::from([(
            parsed("mine"),
            "[skill]\nfields = [\"name\", \"description\"]\n".to_owned(),
        )]),
    );
    let found = Project::new(&[(
        "skills/a/SKILL.md",
        &skill_file("a", "", "# A\n\n:::when{target=\"nowhere\"}\nx\n:::\n"),
    )])
    .user("artifacts = [\"skills\", \"config\"]\n\n[harness.mine]\nprofile = \"mine\"\n")
    .profiles(layers)
    .findings();
    assert!(
        with_rule(&found, &["config-invalid"]).is_empty(),
        "the project profile loads: {:#?}",
        described(&found)
    );
    let targets = with_rule(&found, &["unknown-target"]);
    assert!(
        targets.len() == 1 && targets[0].stage.as_deref() == Some("expanded"),
        "the harness expands with the project profile: {:#?}",
        described(&found)
    );
}

#[test]
fn inline_rules_run_at_the_source_stage() {
    let rule = "[[lint.rules]]\nid = \"no-fixme\"\nquery = '(paragraph :text /FIXME/) @p'\nmessage = \"FIXME left in {@p.text}\"\nseverity = \"error\"\n";
    let found = Project::new(&[(
        "skills/a/SKILL.md",
        &skill_file("a", "", "# A\n\nFIXME: remove this.\n"),
    )])
    .config(rule)
    .findings();
    let fixme = with_rule(&found, &["no-fixme"]);
    assert!(
        fixme.len() == 1 && fixme[0].stage.as_deref() == Some("source"),
        "no-fixme reports at the source stage: {:#?}",
        described(&found)
    );
    let config = merged(vec![(
        LayerOrigin::Project(PathBuf::from(PROJECT_CONFIG)),
        rule,
    )])
    .unwrap_or_else(|error| panic!("the config merges: {error}"));
    let rules = RuleSet::new(Vec::new(), config.lint())
        .unwrap_or_else(|error| panic!("the rules compile: {error}"));
    let failures: Vec<String> = test(&rules)
        .unwrap_or_else(|error| panic!("lint test runs: {error}"))
        .iter()
        .map(ToString::to_string)
        .collect();
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn backticked_references_are_deprecated() {
    let found = Project::new(&[
        (
            "skills/one/SKILL.md",
            &skill_file("one", "", "Use `$helper` first.\n"),
        ),
        (
            "skills/helper/SKILL.md",
            &skill_file("helper", "", "# Helper\n"),
        ),
    ])
    .findings();
    let deprecated = with_rule(&found, &["deprecated-reference"]);
    assert!(
        deprecated.len() == 1
            && deprecated[0].severity == "warning"
            && deprecated[0].stage.as_deref() == Some("source")
            && relative(&deprecated[0].path) == "skills/one/SKILL.md"
            && (deprecated[0].line, deprecated[0].column) == (6, 5)
            && deprecated[0].message.contains(":$helper"),
        "one deprecated-reference warning at the code span: {:#?}",
        described(&found)
    );
}

#[test]
fn backticked_examples_are_not_deprecated() {
    let body = "Use `$helper` first.\n\nThe old form reads `` `$helper` ``.\n\n```md\nSee `$helper`.\n```\n";
    let found = Project::new(&[
        ("skills/one/SKILL.md", &skill_file("one", "", body)),
        (
            "skills/helper/SKILL.md",
            &skill_file("helper", "", "# Helper\n"),
        ),
    ])
    .findings();
    let lines: Vec<u32> = with_rule(&found, &["deprecated-reference"])
        .iter()
        .map(|finding| finding.line)
        .collect();
    assert_eq!(
        lines,
        [6],
        "only the reference outside examples is deprecated: {:#?}",
        described(&found)
    );
}

#[test]
fn templated_slot_labels_apply_no_slot() {
    let module = "---\nstage: source\n---\n\n## applies\n\n```hq\n(rule applies :message \"applies {@s.slot}\" (slot :role apply) @s)\n```\n";
    let found = Project::new(&[(
        "skills/a/SKILL.md",
        &skill_file(
            "a",
            "",
            "# A\n\n:slot[code.style]\n\n:slot[code.style.{{ language }}]\n",
        ),
    )])
    .module("team/applies.md", module)
    .findings();
    let messages: Vec<&str> = with_rule(&found, &["applies"])
        .iter()
        .map(|finding| finding.message.as_str())
        .collect();
    assert_eq!(messages, ["applies code.style"], "{:#?}", described(&found));
}

#[test]
fn bare_provide_entries_resolve_alike_in_slots_and_lint() {
    let one = "---\nname: one\ndescription: First skill\nhenia:\n  slots:\n    code.style:\n---\n\n# One\n\n:slot[code.style]\n";
    let two = skill_file("two", "", "# Two\n");
    let toml = "[slots.\"code.style\"]\nprovide = [\"two\"]\n";
    let project =
        Project::new(&[("skills/one/SKILL.md", one), ("skills/two/SKILL.md", &two)]).config(toml);
    let config = project
        .merged()
        .unwrap_or_else(|error| panic!("the config merges: {error}"));
    let resolution = crate::slots::resolve(&project.library(), &config, Path::new(PROJECT_CONFIG));
    let unresolved = crate::slots::select(&resolution, &[])
        .into_iter()
        .any(|row| {
            matches!(
                row,
                crate::slots::Row::Problem(crate::slots::SlotProblem::Invalid {
                    cause: crate::slots::InvalidCause::NoSkill(_),
                    ..
                })
            )
        });
    assert!(unresolved, "slots names no skill two");
    let found = project.findings();
    assert!(
        with_rule(&found, &["unprovided-slot"]).len() == 1,
        "lint selects no provider either: {:#?}",
        described(&found)
    );
}

#[test]
fn reference_columns_count_characters() {
    let found = Project::new(&[(
        "skills/one/SKILL.md",
        &skill_file("one", "", "é :$absent\n"),
    )])
    .findings();
    let missing = with_rule(&found, &["missing-reference"]);
    assert!(
        missing.len() == 1 && (missing[0].line, missing[0].column) == (6, 3),
        "the reference after é is at column 3: {:#?}",
        described(&found)
    );
}
