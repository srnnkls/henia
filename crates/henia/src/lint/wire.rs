//! `[lint]`, lint module frontmatter and the finding JSON.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `[lint]` in henia.toml.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LintToml {
    /// `[[lint.rules]]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<Vec<InlineRuleToml>>,
    /// `[lint.config.<rule>]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<BTreeMap<String, BTreeMap<String, Value>>>,
    /// Rule ids to disable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disable: Option<Vec<String>>,
    /// `[lint.semantic]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub semantic: Option<SemanticToml>,
    /// Keys henia does not know.
    #[serde(flatten)]
    pub unknown: BTreeMap<String, Value>,
}

/// One `[[lint.rules]]` entry.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct InlineRuleToml {
    /// The rule id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// The query.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    /// The finding message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// `warning` or `error`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub severity: Option<String>,
    /// The capture that locates a finding.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// The capture that locates the related place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub related: Option<String>,
    /// Rule parameters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<BTreeMap<String, Value>>,
    /// Rule data tables.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<BTreeMap<String, Value>>,
    /// Keys henia does not know.
    #[serde(flatten)]
    pub unknown: BTreeMap<String, Value>,
}

/// `[lint.semantic]`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SemanticToml {
    /// Whether semantic rules run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// A Hugging Face repo id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The repo revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    /// A local `Model2Vec` model directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_path: Option<String>,
    /// Keys henia does not know.
    #[serde(flatten)]
    pub unknown: BTreeMap<String, Value>,
}

/// A lint module's frontmatter.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ModuleFrontmatter {
    /// One stage for every rule, or a map from rule id to stage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<Value>,
    /// The module's parameters and data.
    #[serde(flatten)]
    pub rest: BTreeMap<String, Value>,
}

/// One finding as `henia lint --json` prints it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FindingJson {
    /// The file.
    pub path: String,
    /// The line, 0 when absent.
    pub line: u32,
    /// The column, 0 when absent.
    pub column: u32,
    /// `warning` or `error`.
    pub severity: String,
    /// The rule id.
    pub rule: String,
    /// The message.
    pub message: String,
    /// The related place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub related: Option<Vec<LocationJson>>,
    /// The similarity score.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub similarity: Option<f64>,
    /// The similarity method.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// Shared phrases.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_phrases: Option<Vec<String>>,
    /// The semantic model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The stage, omitted for a rule that declares none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    /// The harness, omitted for a finding in every harness.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<String>,
    /// Notes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<Vec<String>>,
}

/// A related place of a finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocationJson {
    /// The file.
    pub path: String,
    /// The line.
    pub line: u32,
    /// The column.
    pub column: u32,
}

impl From<&super::Finding> for FindingJson {
    fn from(finding: &super::Finding) -> Self {
        use super::{Evidence, Location, Method, Reach, Stage};
        let place = |at: &Location| match at {
            Location::Point { path, line, column } => (
                path.to_string_lossy().into_owned(),
                line.get(),
                column.get(),
            ),
            Location::File(path) => (path.to_string_lossy().into_owned(), 0, 0),
            Location::Nowhere => (String::new(), 0, 0),
        };
        let related = |at: &Location| {
            let (path, line, column) = place(at);
            vec![LocationJson { path, line, column }]
        };
        let (path, line, column) = place(&finding.at);
        let (stage, reach) = match &finding.stage {
            Stage::Source => ("source", None),
            Stage::Expanded(reach) => ("expanded", Some(reach)),
            Stage::Rendered(reach) => ("rendered", Some(reach)),
            Stage::Config(reach) => ("config", Some(reach)),
        };
        let mut json = Self {
            path,
            line,
            column,
            severity: finding.severity.to_string(),
            rule: finding.rule.to_string(),
            message: finding.message.clone(),
            related: None,
            similarity: None,
            method: None,
            shared_phrases: None,
            model: None,
            stage: (!finding.undeclared).then(|| stage.to_owned()),
            harness: match reach {
                Some(Reach::Harness(name)) => Some(name.to_string()),
                Some(Reach::EveryHarness) | None => None,
            },
            notes: (!finding.notes.is_empty())
                .then(|| finding.notes.iter().map(|note| note.0.clone()).collect()),
        };
        match &finding.evidence {
            Evidence::None => {}
            Evidence::Related(at) => json.related = Some(related(at)),
            Evidence::Similarity {
                score,
                method,
                shared,
                related: at,
            } => {
                json.related = at.as_ref().map(related);
                json.similarity = Some(*score);
                json.shared_phrases = (!shared.is_empty()).then(|| shared.clone());
                let (name, model) = match method {
                    Method::Jaccard => ("jaccard", None),
                    Method::Containment => ("containment", None),
                    Method::Cosine { model } => ("cosine", Some(model.to_string())),
                };
                json.method = Some(name.to_owned());
                json.model = model;
            }
        }
        json
    }
}
