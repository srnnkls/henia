//! Artifact frontmatter as read.

use std::collections::BTreeMap;

use serde_json::Value;

/// A frontmatter YAML mapping as read.
pub type Frontmatter = BTreeMap<String, Value>;
