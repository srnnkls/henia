//! `henia.slots`, `henia.provides` and `slots --json`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// `henia.slots`: slot name to type string, `null` for `keyed(list)`.
pub type Declarations = BTreeMap<String, Option<String>>;

/// `henia.provides`: slot name to offer, `null` for the whole skill.
pub type Provides = BTreeMap<String, Option<Offer>>;

/// One `henia.provides` entry.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    /// `force`, `normal` or `fallback`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<String>,
    /// A section of the skill.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    /// A command line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Literal text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// A file inside the skill.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// `henia slots --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolutionJson {
    /// Every declaration.
    pub declarations: Vec<DeclarationJson>,
    /// Every provider.
    pub providers: Vec<ProviderJson>,
    /// Every consumer.
    pub consumers: Vec<ConsumerJson>,
    /// Every problem.
    pub problems: Vec<ProblemJson>,
}

/// A slot declaration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeclarationJson {
    /// The slot.
    pub slot: String,
    /// The type string.
    #[serde(rename = "type")]
    pub ty: String,
    /// The declaring skill's path.
    pub path: String,
}

/// A provider row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderJson {
    /// The slot.
    pub slot: String,
    /// The providing skill.
    pub skill: String,
    /// The skill's path.
    pub path: String,
    /// The skill's tier.
    pub tier: String,
    /// The priority name.
    pub priority: String,
    /// Whether the entry wrote its priority.
    pub explicit: bool,
    /// `selected`, `shadowed`, `disabled`, `unknown` or `invalid`.
    pub status: String,
    /// A command, text or path payload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// The offered section.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    /// The provider's reference.
    #[serde(rename = "ref")]
    pub reference: String,
    /// Why the provider is unknown or invalid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The provider that shadows this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadowed_by: Option<Box<ProviderJson>>,
}

/// A consumer row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsumerJson {
    /// The slot.
    pub slot: String,
    /// The consuming skill.
    pub skill: String,
    /// The skill's path.
    pub path: String,
    /// The skill's tier.
    pub tier: String,
}

/// A problem row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProblemJson {
    /// The slot.
    pub slot: String,
    /// The problem kind.
    pub kind: String,
    /// Where the problem is.
    pub path: String,
    /// The problem's detail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}
