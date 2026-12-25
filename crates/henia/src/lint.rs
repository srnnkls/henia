//! Lint: rules, stages, findings and the semantic model settings.

mod components;
mod configs;
mod corpus;
mod deprecated;
mod rules;
mod tomlpos;
mod views;
pub mod wire;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use satz::similarity::Embed;

pub use self::rules::RuleSet;
use crate::artifact::Source;
use crate::build::HarnessBuild;
use crate::component::{Declaration, Diagnostic};
use crate::config::{Config, LayerOrigin, LocalOf};
use crate::library::{Library, Package, PackageSettings, Tier};
use crate::name::{CommitId, HarnessName, NonEmpty, RuleId, SlotName, grammar, text_name};
use crate::profile::ProfileLayers;

/// Why lint settings do not parse or lint cannot run.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum LintError {
    /// Both a Hub model and a local model.
    #[error("semantic.model and semantic.model_path are mutually exclusive")]
    ModelAndPath,
    /// A revision without a Hub model.
    #[error("semantic.revision requires semantic.model")]
    RevisionWithoutModel,
    /// A model that is not a Hugging Face repo id.
    #[error("semantic.model {0:?} is not a Hugging Face repo id (org/name)")]
    RepoId(String),
    /// Semantic checks enabled without a model.
    #[error(
        "semantic.model or semantic.model_path is required when semantic checks are enabled; name a Hugging Face repo id or a local Model2Vec model directory"
    )]
    ModelRequired,
    /// A rule, module or rule config that does not compile, or a rule that
    /// fails to run.
    #[error("{0}")]
    Rules(String),
}

text_name!(
    /// A Hugging Face repo id, `org/name`.
    HfRepoId,
    "Hugging Face repo id",
    |text| {
        let start = |c: char| c.is_ascii_alphanumeric();
        let rest = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-');
        !text.contains("..")
            && text
                .split_once('/')
                .is_some_and(|(org, name)| grammar(org, start, rest) && grammar(name, start, rest))
    }
);
text_name!(
    /// A model's name in diagnostics: `model[@revision]` or its directory.
    ModelName,
    "model name",
    |text| !text.is_empty()
);

/// A local `Model2Vec` model directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelDir(PathBuf);

impl ModelDir {
    /// The model in `dir`.
    #[must_use]
    pub fn new(dir: PathBuf) -> Self {
        Self(dir)
    }

    /// The directory.
    #[must_use]
    pub fn as_path(&self) -> &Path {
        &self.0
    }
}

/// When a rule runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stage {
    /// On the canonical sources.
    Source,
    /// On the component-expanded tree.
    Expanded(Reach),
    /// On the rendered output.
    Rendered(Reach),
    /// On the harness config.
    Config(Reach),
}

/// The harnesses a finding holds in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reach {
    /// Every built harness.
    EveryHarness,
    /// One harness.
    Harness(HarnessName),
}

/// A rule's stage as its module declares it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageDecl {
    /// The module declares it.
    Declared(StageKind),
    /// The module declares none; the rule runs at source and fails lint test.
    Undeclared,
}

/// The stages a module may declare.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageKind {
    /// `source`.
    Source,
    /// `expanded`.
    Expanded,
    /// `rendered`.
    Rendered,
}

pub use satz::lint::Severity;

/// One lint finding.
#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    rule: RuleId,
    severity: Severity,
    stage: Stage,
    /// The rule declares no stage, so findings print none.
    undeclared: bool,
    at: Location,
    message: String,
    evidence: Evidence,
    notes: Vec<Note>,
}

impl Finding {
    /// How the finding counts toward failing lint.
    #[must_use]
    pub fn severity(&self) -> Severity {
        self.severity
    }
}

/// A note on a finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note(String);

/// Where a finding is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Location {
    /// A line and column of a file.
    Point {
        /// The file.
        path: PathBuf,
        /// The line.
        line: NonZeroU32,
        /// The column.
        column: NonZeroU32,
    },
    /// A whole file.
    File(PathBuf),
    /// No file.
    Nowhere,
}

/// What supports a finding.
#[derive(Debug, Clone, PartialEq)]
pub enum Evidence {
    /// Nothing beyond the message.
    None,
    /// A related place.
    Related(Location),
    /// A similarity between two places.
    Similarity {
        /// The score.
        score: f64,
        /// How it was measured.
        method: Method,
        /// Shared phrases.
        shared: Vec<String>,
        /// The similar place.
        related: Option<Location>,
    },
}

/// How a similarity was measured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Method {
    /// Jaccard over shingles.
    Jaccard,
    /// Containment over shingles.
    Containment,
    /// Cosine over embeddings of a semantic model.
    Cosine {
        /// The model.
        model: ModelName,
    },
}

/// `[lint.semantic]`: the model semantic rules and queries use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticSettings {
    model: Option<ModelSource>,
    lint: SemanticLint,
}

/// Whether semantic lint rules run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemanticLint {
    /// They yield nothing.
    Disabled,
    /// They run.
    Enabled,
}

/// Where the semantic model comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelSource {
    /// A Hugging Face repo in the local hub cache.
    Hub {
        /// The repo.
        repo: HfRepoId,
        /// The revision.
        revision: HubRevision,
    },
    /// A local model directory.
    Local(ModelDir),
}

/// A Hub repo revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HubRevision {
    /// `main`.
    Main,
    /// A branch or tag.
    Ref(String),
    /// A commit.
    Commit(CommitId),
}

impl SemanticSettings {
    /// The model, whether or not semantic lint runs.
    #[must_use]
    pub fn model(&self) -> Option<&ModelSource> {
        self.model.as_ref()
    }

    /// Whether semantic lint rules run.
    #[must_use]
    pub fn lint(&self) -> SemanticLint {
        self.lint
    }
}

impl Default for SemanticSettings {
    fn default() -> Self {
        Self {
            model: None,
            lint: SemanticLint::Disabled,
        }
    }
}

impl TryFrom<wire::SemanticToml> for SemanticSettings {
    type Error = Vec<LintError>;

    fn try_from(wire: wire::SemanticToml) -> Result<Self, Vec<LintError>> {
        let set = |value: Option<String>| value.filter(|text| !text.trim().is_empty());
        let (model, path, revision) = (set(wire.model), set(wire.model_path), set(wire.revision));
        let lint = if wire.enabled.unwrap_or(false) {
            SemanticLint::Enabled
        } else {
            SemanticLint::Disabled
        };
        let mut problems = Vec::new();
        if model.is_some() && path.is_some() {
            problems.push(LintError::ModelAndPath);
        }
        if revision.is_some() && model.is_none() {
            problems.push(LintError::RevisionWithoutModel);
        }
        if lint == SemanticLint::Enabled && model.is_none() && path.is_none() {
            problems.push(LintError::ModelRequired);
        }
        let source = match (model, path) {
            (Some(model), _) => {
                if let Ok(repo) = model.parse::<HfRepoId>() {
                    Some(ModelSource::Hub {
                        repo,
                        revision: match revision {
                            None => HubRevision::Main,
                            Some(revision) if revision == "main" => HubRevision::Main,
                            Some(revision) => revision
                                .parse()
                                .map_or(HubRevision::Ref(revision), HubRevision::Commit),
                        },
                    })
                } else {
                    problems.push(LintError::RepoId(model));
                    None
                }
            }
            (None, Some(path)) => Some(ModelSource::Local(ModelDir(PathBuf::from(path)))),
            (None, None) => None,
        };
        if problems.is_empty() {
            Ok(Self {
                model: source,
                lint,
            })
        } else {
            Err(problems)
        }
    }
}

/// `[lint]` as the merged config carries it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LintSettings {
    semantic: SemanticSettings,
    rules: Vec<wire::InlineRuleToml>,
    config: BTreeMap<String, BTreeMap<String, serde_json::Value>>,
    disable: Vec<String>,
}

impl LintSettings {
    /// The semantic model settings.
    #[must_use]
    pub fn semantic(&self) -> &SemanticSettings {
        &self.semantic
    }

    /// Settings from the merged `[lint]` table.
    pub(crate) fn new(wire: wire::LintToml, semantic: SemanticSettings) -> Self {
        Self {
            semantic,
            rules: wire.rules.unwrap_or_default(),
            config: wire.config.unwrap_or_default(),
            disable: wire.disable.unwrap_or_default(),
        }
    }
}

/// A lint module: its path below its lint directory, its Markdown and the
/// file it was read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Module {
    path: String,
    text: String,
    file: Option<PathBuf>,
}

/// Where a henia.toml layer comes from and its text, for locating config
/// findings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerSource {
    origin: LayerOrigin,
    text: String,
}

impl LayerSource {
    /// The layer read from `origin` with `text`.
    #[must_use]
    pub fn new(origin: LayerOrigin, text: String) -> Self {
        Self { origin, text }
    }

    /// The file the layer was read from.
    fn path(&self) -> Option<&Path> {
        match &self.origin {
            LayerOrigin::Defaults => None,
            LayerOrigin::User(path)
            | LayerOrigin::Project(path)
            | LayerOrigin::Package(_, path)
            | LayerOrigin::Local(LocalOf::User(path) | LocalOf::Project(path)) => Some(path),
        }
    }
}

/// The semantic model the CLI loaded and the name findings report it by.
#[derive(Debug, Clone)]
pub struct SemanticModel {
    name: ModelName,
    embed: Arc<dyn Embed>,
}

impl SemanticModel {
    /// `embed`, reported as `name`.
    #[must_use]
    pub fn new(name: ModelName, embed: Arc<dyn Embed>) -> Self {
        Self { name, embed }
    }
}

/// What a lint run reads besides its inputs: the day, the model, the
/// harness profiles and the documents named to lint.
#[derive(Debug, Clone)]
pub struct LintEnv {
    today: SystemTime,
    model: Option<SemanticModel>,
    profiles: ProfileLayers,
    documents: Vec<Source>,
    loaded: Vec<Diagnostic>,
    exists: fn(&Path) -> bool,
    instructions: BTreeSet<PathBuf>,
    fills: BTreeSet<SlotName>,
}

impl LintEnv {
    /// Counting review ages from `today`, comparing meaning with `model`,
    /// rendering harnesses with `profiles`.
    #[must_use]
    pub fn new(today: SystemTime, model: Option<SemanticModel>, profiles: ProfileLayers) -> Self {
        Self {
            today,
            model,
            profiles,
            documents: Vec::new(),
            loaded: Vec::new(),
            exists: |_| false,
            instructions: BTreeSet::new(),
            fills: BTreeSet::new(),
        }
    }

    /// Linting only `documents`: the library members among them as
    /// members, the others as documents no package owns. Without any,
    /// lint reads every library member.
    #[must_use]
    pub fn with_documents(mut self, documents: Vec<Source>) -> Self {
        self.documents = documents;
        self
    }

    /// Reporting `diagnostics`, which loading the components raised, at the
    /// source stage.
    #[must_use]
    pub fn with_load_diagnostics(mut self, diagnostics: Vec<Diagnostic>) -> Self {
        self.loaded = diagnostics;
        self
    }

    /// Resolving a local link outside the library when `exists` holds for
    /// its path.
    #[must_use]
    pub fn with_exists(mut self, exists: fn(&Path) -> bool) -> Self {
        self.exists = exists;
        self
    }

    /// Reading `instructions`, the named documents in a skill's directory
    /// and the sources of harness files, as instructions to agents even when
    /// no package owns them.
    #[must_use]
    pub fn with_instructions(mut self, instructions: BTreeSet<PathBuf>) -> Self {
        self.instructions = instructions;
        self
    }

    /// Taking the slots `fills` and their sub-slots as declared by the
    /// package's consumers.
    #[must_use]
    pub fn with_fills(mut self, fills: BTreeSet<SlotName>) -> Self {
        self.fills = fills;
        self
    }
}

/// The result of a lint run.
#[derive(Debug, Clone, PartialEq)]
pub enum LintOutcome {
    /// No findings.
    Clean,
    /// At least one finding.
    Findings(NonEmpty<Finding>),
}

/// A rule's example that does not hold, or a rule `lint test` rejects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExampleFailure {
    rule: RuleId,
    module: String,
    fault: Fault,
}

/// What is wrong with a rule's examples.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fault {
    /// The rule declares no stage.
    NoStage,
    /// A Matches example at this line reports nothing.
    Silent(u32),
    /// A Passes example at this line reports this many findings.
    Reported(u32, usize),
}

impl fmt::Display for ExampleFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (rule, module) = (&self.rule, &self.module);
        match self.fault {
            Fault::NoStage => write!(
                f,
                "{module}: {rule} declares no stage; set stage: source, expanded, rendered in the module frontmatter"
            ),
            Fault::Silent(line) => write!(
                f,
                "{module}:{line}: {rule} should report this example, but did not"
            ),
            Fault::Reported(line, found) => write!(
                f,
                "{module}:{line}: {rule} should pass this example, but reported {found} diagnostics"
            ),
        }
    }
}

/// A component diagnostic in a document's coordinates.
#[derive(Debug, Clone)]
struct Raised {
    rule: String,
    severity: Severity,
    origin: satz::Origin,
    message: String,
    notes: Vec<String>,
}

impl From<&Diagnostic> for Raised {
    fn from(diagnostic: &Diagnostic) -> Self {
        Self {
            rule: diagnostic.id().as_str().to_owned(),
            severity: diagnostic.severity(),
            origin: diagnostic.origin().clone(),
            message: diagnostic.message().to_owned(),
            notes: diagnostic.notes().to_vec(),
        }
    }
}

impl Raised {
    fn finding(self, stage: Stage) -> Option<Finding> {
        Some(Finding {
            rule: self.rule.parse().ok()?,
            severity: self.severity,
            stage,
            undeclared: false,
            at: match self.origin.position() {
                Some(_) => located(self.origin.file(), &self.origin),
                None => Location::File(PathBuf::from(self.origin.file())),
            },
            message: self.message,
            evidence: Evidence::None,
            notes: self.notes.into_iter().map(Note).collect(),
        })
    }
}

/// The location of `origin`, reported in `file`: line and column 1 for a
/// whole file.
fn located(file: &str, origin: &satz::Origin) -> Location {
    let one = NonZeroU32::MIN;
    let (line, column) = origin.position().map_or((one, one), |at| {
        (
            NonZeroU32::new(at.line()).unwrap_or(one),
            NonZeroU32::new(at.column()).unwrap_or(one),
        )
    });
    Location::Point {
        path: PathBuf::from(file),
        line,
        column,
    }
}

impl Finding {
    /// What identifies a finding across harnesses.
    fn key(&self) -> FindingKey {
        let (path, line, column) = match &self.at {
            Location::Point { path, line, column } => (path.clone(), line.get(), column.get()),
            Location::File(path) => (path.clone(), 0, 0),
            Location::Nowhere => (PathBuf::new(), 0, 0),
        };
        (
            self.rule.to_string(),
            path,
            line,
            column,
            self.message.clone(),
        )
    }

    fn harness(&self) -> Option<&HarnessName> {
        match &self.stage {
            Stage::Source => None,
            Stage::Expanded(reach) | Stage::Rendered(reach) | Stage::Config(reach) => match reach {
                Reach::EveryHarness => None,
                Reach::Harness(name) => Some(name),
            },
        }
    }

    fn reached(mut self, reach: Reach) -> Self {
        self.stage = match self.stage {
            Stage::Source => Stage::Source,
            Stage::Expanded(_) => Stage::Expanded(reach),
            Stage::Rendered(_) => Stage::Rendered(reach),
            Stage::Config(_) => Stage::Config(reach),
        };
        self
    }
}

/// What identifies a finding across harnesses: rule, path, line, column
/// and message.
type FindingKey = (String, PathBuf, u32, u32, String);

/// Findings each harness reports, merged where every harness reports one.
#[derive(Default)]
struct PerHarness {
    order: Vec<FindingKey>,
    found: BTreeMap<FindingKey, (Finding, BTreeSet<HarnessName>)>,
}

impl PerHarness {
    fn add(&mut self, harness: &HarnessName, findings: Vec<Finding>) {
        for finding in findings {
            let key = finding.key();
            let entry = self.found.entry(key.clone()).or_insert_with(|| {
                self.order.push(key);
                (finding, BTreeSet::new())
            });
            entry.1.insert(harness.clone());
        }
    }

    fn findings(mut self, harnesses: usize) -> Vec<Finding> {
        let mut out = Vec::new();
        for key in self.order {
            let Some((finding, reached)) = self.found.remove(&key) else {
                continue;
            };
            if reached.len() == harnesses {
                out.push(finding.reached(Reach::EveryHarness));
                continue;
            }
            for harness in reached {
                out.push(finding.clone().reached(Reach::Harness(harness)));
            }
        }
        out
    }
}

/// The rules lint ran that component checks supersede in the files they
/// check.
const SUPERSEDED: [&str; 2] = ["invalid-markup", "invalid-template"];

/// Lints the library, its config and the harness builds.
///
/// `builds` name the harnesses lint renders for, every preset when there
/// are none; lint renders harness config itself, so they leave it out.
///
/// # Errors
///
/// When a rule's query fails.
pub fn lint(
    library: &Library,
    config: &Config,
    texts: &[LayerSource],
    declarations: &[Declaration],
    builds: &[HarnessBuild],
    rules: &RuleSet,
    env: &LintEnv,
) -> Result<LintOutcome, LintError> {
    let names: Vec<HarnessName> = builds.iter().map(|build| build.harness().clone()).collect();
    let tables = views::Tables::new(config, &names);
    let (views, failed) = views::views(library, config, declarations, &tables, &env.profiles);
    let project_config = texts
        .iter()
        .find(|text| matches!(text.origin, LayerOrigin::Project(_)))
        .and_then(LayerSource::path)
        .map_or_else(|| PathBuf::from("henia.toml"), Path::to_owned);
    let (docs, known) = corpus::Base::named(library, &env.documents);
    let base = corpus::Base {
        library,
        docs,
        known,
        mapped: corpus::Base::mapped(library),
        exists: env.exists,
        instructions: &env.instructions,
        slots: corpus::SlotFacts::new(library, config, &project_config, &env.fills),
        builtin: configs::builtins(&tables, &env.profiles),
        declarations,
        today: env.today,
        embed: env
            .model
            .as_ref()
            .filter(|_| rules.semantic())
            .map(|model| Arc::clone(&model.embed)),
    };
    let model = env.model.as_ref().map(|model| &model.name);
    let (checks, checked) = components::findings(
        library,
        declarations,
        &env.loaded,
        &base,
        &tables,
        &views,
        rules,
    );
    let source = base.corpus(&BTreeMap::new());
    let mut findings = run(rules, StageKind::Source, &source, &Stage::Source, model)?;
    findings.extend(deprecated::findings(&base, rules));
    for (kind, stage) in [
        (StageKind::Expanded, Stage::Expanded as fn(Reach) -> Stage),
        (StageKind::Rendered, Stage::Rendered),
    ] {
        if views.is_empty() {
            findings.extend(run(
                rules,
                kind,
                &source,
                &stage(Reach::EveryHarness),
                model,
            )?);
            continue;
        }
        let mut specific = PerHarness::default();
        for view in &views {
            let staged = match kind {
                StageKind::Expanded => &view.expanded,
                StageKind::Source | StageKind::Rendered => &view.rendered,
            };
            let built = base.corpus(staged);
            let stage = stage(Reach::Harness(view.name.clone()));
            specific.add(&view.name, run(rules, kind, &built, &stage, model)?);
        }
        findings.extend(specific.findings(views.len()));
    }
    findings.retain(|finding| {
        !SUPERSEDED.contains(&finding.rule.as_str())
            || !matches!(&finding.at, Location::Point { path, .. } if checked.contains(path))
    });
    findings.extend(checks);
    findings.extend(configs::findings(
        config,
        texts,
        &tables,
        &env.profiles,
        rules,
    ));
    findings.extend(configs::failed_plans(texts, failed, rules));
    findings.sort_by(|a, b| {
        let order = |finding: &Finding| {
            let (rule, path, line, column, message) = finding.key();
            (path, line, column, rule, message)
        };
        order(a)
            .cmp(&order(b))
            .then_with(|| a.harness().cmp(&b.harness()))
    });
    findings.dedup_by(|a, b| a.key() == b.key() && a.harness() == b.harness());
    Ok(NonEmpty::new(findings).map_or(LintOutcome::Clean, LintOutcome::Findings))
}

/// The findings of the rules of stage `kind` over `built`.
fn run(
    rules: &RuleSet,
    kind: StageKind,
    built: &corpus::Built,
    stage: &Stage,
    model: Option<&ModelName>,
) -> Result<Vec<Finding>, LintError> {
    let selected = rules.at(kind);
    if selected.is_empty() {
        return Ok(Vec::new());
    }
    let diagnostics = rules
        .plan()
        .run(&built.corpus, &satz::lint::Selection::Only(selected))
        .map_err(|error| LintError::Rules(format!("{error}: {}", source_text(&error))))?;
    Ok(diagnostics
        .iter()
        .filter_map(|diagnostic| {
            let file = built.file(diagnostic.origin());
            if built.dependency(file) {
                return None;
            }
            let related = diagnostic
                .related()
                .first()
                .map(|origin| located(built.file(origin), origin));
            let evidence = match (diagnostic.score(), related) {
                (Some(score), related) => Evidence::Similarity {
                    score: score.value(),
                    method: match score {
                        satz::lint::Score::Jaccard { .. } => Method::Jaccard,
                        satz::lint::Score::Containment { .. } => Method::Containment,
                        _ => Method::Cosine {
                            model: model.cloned().or_else(|| match score {
                                satz::lint::Score::Cosine { model, .. } => model.parse().ok(),
                                _ => None,
                            })?,
                        },
                    },
                    shared: match score {
                        satz::lint::Score::Jaccard { shared, .. }
                        | satz::lint::Score::Containment { shared, .. } => shared.clone(),
                        _ => Vec::new(),
                    },
                    related,
                },
                (None, Some(related)) => Evidence::Related(related),
                (None, None) => Evidence::None,
            };
            Some(Finding {
                rule: diagnostic.rule().clone(),
                severity: diagnostic.severity(),
                stage: stage.clone(),
                undeclared: rules.stage(diagnostic.rule()) == StageDecl::Undeclared,
                at: located(file, diagnostic.origin()),
                message: diagnostic.message().to_owned(),
                evidence,
                notes: Vec::new(),
            })
        })
        .collect())
}

fn source_text(error: &satz::lint::RunError) -> String {
    std::error::Error::source(error).map_or_else(String::new, ToString::to_string)
}

/// Runs every rule's examples, and reports each rule without a stage.
///
/// # Errors
///
/// When an example's rule fails to run.
pub fn test(rules: &RuleSet) -> Result<Vec<ExampleFailure>, LintError> {
    let mut failures = Vec::new();
    for meta in rules.plan().rules() {
        if rules.stage(&meta.id) == StageDecl::Undeclared {
            failures.push(ExampleFailure {
                rule: meta.id.clone(),
                module: rules.file(&meta.module),
                fault: Fault::NoStage,
            });
        }
    }
    for example in rules.plan().examples() {
        let built = example_corpus(&example.text, SystemTime::now());
        let outcome = rules
            .plan()
            .run_example(example, &built.corpus)
            .map_err(|error| LintError::Rules(format!("{error}: {}", source_text(&error))))?;
        if let satz::lint::Outcome::Fail { found } = outcome {
            failures.push(ExampleFailure {
                rule: example.rule.clone(),
                module: rules.file(&example.module),
                fault: if example.expect == satz::lint::Expect::Matches {
                    Fault::Silent(example.line)
                } else {
                    Fault::Reported(example.line, found)
                },
            });
        }
    }
    Ok(failures)
}

/// How many checks [`test`] runs: each example, and each rule without a
/// stage.
#[must_use]
pub fn checks(rules: &RuleSet) -> usize {
    let undeclared = rules
        .plan()
        .rules()
        .iter()
        .filter(|meta| rules.stage(&meta.id) == StageDecl::Undeclared)
        .count();
    undeclared + rules.plan().examples().len()
}

/// The source-stage corpus of an example: a project holding the one skill
/// `example` with `text` as its `SKILL.md`.
fn example_corpus(text: &str, today: SystemTime) -> corpus::Built {
    let root = PathBuf::from("/example");
    let package = Package::new(
        "example"
            .parse()
            .unwrap_or_else(|_| unreachable!("example is a package name")),
        Tier::Project,
        root.clone(),
        PackageSettings::Unconfigured,
    );
    let main = Source::new(root.join("skills/example/SKILL.md"), text.to_owned());
    let library = crate::library::open(vec![(package, vec![main])]);
    let config = crate::config::merge(
        &[],
        &crate::config::Environment::default(),
        &crate::profile::Extensions::embedded(),
    )
    .unwrap_or_else(|_| unreachable!("no layers merge"));
    let base = corpus::Base {
        library: &library,
        docs: corpus::Base::documents(&library),
        known: corpus::Base::known(&library),
        mapped: corpus::Base::mapped(&library),
        exists: |_| false,
        instructions: &BTreeSet::new(),
        slots: corpus::SlotFacts::new(
            &library,
            &config,
            &root.join("henia.toml"),
            &BTreeSet::new(),
        ),
        builtin: Vec::new(),
        declarations: &[],
        today,
        embed: None,
    };
    base.corpus(&BTreeMap::new())
}

#[cfg(test)]
mod tests;
