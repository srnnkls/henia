//! Lint: rules, stages, findings and the semantic model settings.

pub mod wire;

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use crate::build::HarnessBuild;
use crate::config::Config;
use crate::library::Library;
use crate::name::{CommitId, HarnessName, NonEmpty, RuleId, grammar, text_name};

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

/// A lint module.
#[derive(Debug, Clone, PartialEq)]
pub struct Module {
    path: PathBuf,
    frontmatter: wire::ModuleFrontmatter,
    source: String,
}

/// A `[[lint.rules]]` rule.
#[derive(Debug, Clone, PartialEq)]
pub struct InlineRule {
    rule: wire::InlineRuleToml,
}

/// A `[lint.config.<rule>]` table.
#[derive(Debug, Clone, PartialEq)]
pub struct RuleConfig {
    severity: Option<Severity>,
    values: BTreeMap<String, serde_json::Value>,
}

/// The rules a lint run applies.
#[derive(Debug, Clone, PartialEq)]
pub struct RuleSet {
    modules: Vec<Module>,
    inline: Vec<InlineRule>,
    config: BTreeMap<RuleId, RuleConfig>,
    disabled: BTreeSet<RuleId>,
}

/// The result of a lint run.
#[derive(Debug, Clone, PartialEq)]
pub enum LintOutcome {
    /// No findings.
    Clean,
    /// At least one finding.
    Findings(NonEmpty<Finding>),
}

/// Lints the library, its config and the harness builds.
///
/// # Errors
///
/// When a rule cannot compile or a model cannot load.
#[expect(clippy::todo, reason = "ported in HRS-014")]
pub fn lint(
    library: &Library,
    config: &Config,
    builds: &[HarnessBuild],
    rules: &RuleSet,
) -> Result<LintOutcome, LintError> {
    let _ = (library, config, builds, rules);
    todo!()
}
