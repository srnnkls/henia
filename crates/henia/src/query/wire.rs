//! The query row JSON.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One row of `henia query --json`: capture name, or `match` for an unnamed
/// capture, to a node, nodes, a value, values or `null`.
pub type RowJson = BTreeMap<String, Value>;

/// A captured node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeJson {
    /// The node's address.
    pub address: String,
    /// The node type.
    #[serde(rename = "type")]
    pub ty: String,
    /// The node's attributes.
    pub attrs: BTreeMap<String, Value>,
    /// The first and last line; omitted for skill and file nodes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<[u32; 2]>,
    /// The node text; omitted for skill and file nodes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}
