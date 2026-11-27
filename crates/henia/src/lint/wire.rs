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
