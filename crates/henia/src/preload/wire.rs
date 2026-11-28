//! `[preload]` and the policy command's JSON.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `[preload]` in one henia.toml.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PreloadToml {
    /// A Go duration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<String>,
    /// A policy command line; user file only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy: Option<String>,
    /// A Go duration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy_timeout: Option<String>,
    /// The output byte limit; 0 means the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<i64>,
    /// `skip` or `run`; `run` in the user file only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsandboxed: Option<String>,
    /// `[[preload.refuse]]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refuse: Option<Vec<RefuseToml>>,
    /// Keys henia does not know.
    #[serde(flatten)]
    pub unknown: BTreeMap<String, Value>,
}

/// One `[[preload.refuse]]` rule.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RefuseToml {
    /// A command's basename.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// The refused subcommands; none refuses every one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcommands: Option<Vec<String>>,
    /// A regular expression over the command line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    /// The refusal reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Keys henia does not know.
    #[serde(flatten)]
    pub unknown: BTreeMap<String, Value>,
}

/// What the policy command reads on stdin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyRequest {
    /// The preload command.
    pub command: String,
    /// The skill.
    pub skill: String,
    /// The skill's package.
    pub package: String,
    /// The package tier.
    pub tier: String,
    /// The caller harness, empty when neutral.
    pub caller: String,
    /// The working directory.
    pub cwd: String,
}

/// What the policy command answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyResponse {
    /// `allow` or `deny`.
    #[serde(default)]
    pub decision: String,
    /// A replacement command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// The denying rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    /// The denial reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
