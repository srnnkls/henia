//! Config-stage checks: the MCP servers of `[shared]` and each harness
//! config a harness builds.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};

use super::tomlpos::KeyLocator;
use super::views::Tables;
use super::{Evidence, Finding, LayerSource, PerHarness, Reach, RuleSet, Severity, Stage};
use crate::build::{BuildError, RenderContext, harness_config};
use crate::config::{ArtifactKind, Config};
use crate::name::HarnessName;
use crate::profile::{ProfileLayers, deciding_profile};

/// A header value every harness carries: a whole `$NAME`, or `Bearer $NAME`.
static HEADER_REFERENCE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(Bearer )?\$[A-Za-z_][A-Za-z0-9_]*$")
        .unwrap_or_else(|_| unreachable!("the header pattern compiles"))
});

/// The commands and agents built into the harnesses lint renders for, as
/// `command:<name>` and `agent:<name>`: those of each harness's
/// [`deciding_profile`].
pub(super) fn builtins(tables: &Tables, layers: &ProfileLayers) -> Vec<String> {
    let mut builtins: Vec<String> = tables
        .project
        .iter()
        .filter_map(|(name, table)| deciding_profile(name.as_str(), table.profile.as_deref()))
        .filter_map(|profile| layers.load_ref(&profile).ok())
        .flat_map(|profile| profile.builtins())
        .collect();
    builtins.sort();
    builtins.dedup();
    builtins
}

/// A config finding of `rule` at a henia.toml key.
type At<'a> = dyn Fn(&str, &str, String) -> Finding + 'a;

/// The config findings of every harness that builds its config.
pub(super) fn findings(
    config: &Config,
    texts: &[LayerSource],
    tables: &Tables,
    layers: &ProfileLayers,
    rules: &RuleSet,
) -> Vec<Finding> {
    let names: Vec<_> = tables
        .project
        .iter()
        .filter(|(_, table)| match &table.artifacts {
            Some(kinds) => kinds.iter().any(|kind| kind == "config"),
            None => config.artifacts().contains(ArtifactKind::Config),
        })
        .collect();
    if names.is_empty() {
        return Vec::new();
    }
    let keys = KeyLocator::new(texts);
    let at = |key: &str, severity, rule: &str, message: String, reach: Reach| Finding {
        rule: rule
            .parse()
            .unwrap_or_else(|_| unreachable!("config check ids are rule ids")),
        severity,
        stage: Stage::Config(reach),
        undeclared: false,
        at: keys.locate(key),
        message,
        evidence: Evidence::None,
        notes: Vec::new(),
    };
    let mut out = mcp_servers(config.shared().as_map(), &|key, rule, message| {
        at(key, Severity::Error, rule, message, Reach::EveryHarness)
    });
    let shared: Map<String, Value> = config.shared().as_map().clone().into_iter().collect();
    let mut specific = PerHarness::default();
    for (name, table) in &names {
        let output = config.build().output().as_path().join(name.as_str());
        let output = output.to_string_lossy();
        let key = format!("harness.{name}");
        let reach = || Reach::Harness((*name).clone());
        let rendered = harness_config(name, table, config, layers)
            .map_err(|error| match error {
                BuildError::Harness { message, .. } => message,
                other => other.to_string(),
            })
            .and_then(|harness| harness.config_files(&shared, &RenderContext::Build, &output));
        let (_, warnings, omitted) = match rendered {
            Ok(rendered) => rendered,
            Err(message) => {
                let invalid = at(&key, Severity::Error, "config-invalid", message, reach());
                specific.add(name, vec![invalid]);
                continue;
            }
        };
        let profile = deciding_profile(name.as_str(), table.profile.as_deref())
            .map(|profile| profile.to_string())
            .unwrap_or_default();
        let found = warnings
            .into_iter()
            .map(|warning| at(&key, Severity::Warning, "config-schema", warning, reach()))
            .chain(omitted.into_iter().map(|input| {
                at(
                    &format!("{key}.{input}"),
                    Severity::Warning,
                    "config-unused",
                    format!("profile {profile} reads no {input}"),
                    reach(),
                )
            }))
            .collect();
        specific.add(name, found);
    }
    out.extend(specific.findings(names.len()));
    out.retain(|finding| !rules.disabled(finding.rule.as_str()));
    out
}

/// A `config-invalid` error per harness whose plan fails, at its table.
pub(super) fn failed_plans(
    texts: &[LayerSource],
    failed: Vec<(HarnessName, String)>,
    rules: &RuleSet,
) -> Vec<Finding> {
    if rules.disabled("config-invalid") {
        return Vec::new();
    }
    let keys = KeyLocator::new(texts);
    failed
        .into_iter()
        .map(|(name, message)| Finding {
            rule: "config-invalid"
                .parse()
                .unwrap_or_else(|_| unreachable!("config check ids are rule ids")),
            severity: Severity::Error,
            at: keys.locate(&format!("harness.{name}")),
            stage: Stage::Config(Reach::Harness(name)),
            undeclared: false,
            message,
            evidence: Evidence::None,
            notes: Vec::new(),
        })
        .collect()
}

/// Each MCP server's transport and headers.
fn mcp_servers(shared: &BTreeMap<String, Value>, at: &At<'_>) -> Vec<Finding> {
    let Some(Value::Object(servers)) = shared.get("mcp") else {
        return Vec::new();
    };
    let empty = Map::new();
    let mut out = Vec::new();
    for (name, server) in servers {
        let server = server.as_object().unwrap_or(&empty);
        let (command, url) = (server.contains_key("command"), server.contains_key("url"));
        let problem = match (command, url) {
            (false, false) => Some("sets neither command nor url"),
            (true, true) => Some("sets both command and url"),
            _ => None,
        };
        if let Some(problem) = problem {
            out.push(at(
                &format!("shared.mcp.{name}"),
                "mcp-transport",
                format!("MCP server {name} {problem}"),
            ));
        }
        out.extend(mcp_headers(name, server, url, at));
    }
    out
}

/// The header values every harness can carry: a literal, a whole
/// `$NAME`, or `Bearer $NAME` on Authorization.
fn mcp_headers(name: &str, server: &Map<String, Value>, url: bool, at: &At<'_>) -> Vec<Finding> {
    let Some(Value::Object(headers)) = server.get("headers") else {
        return Vec::new();
    };
    if headers.is_empty() {
        return Vec::new();
    }
    let key = format!("shared.mcp.{name}.headers");
    if !url {
        let message = format!("MCP server {name} sets headers without url");
        return vec![at(&key, "mcp-header", message)];
    }
    headers
        .iter()
        .filter_map(|(header, value)| {
            let value = value.as_str().unwrap_or_default();
            let problem = if !value.contains('$') {
                return None;
            } else if !HEADER_REFERENCE.is_match(value) {
                "references a variable as neither $NAME nor Bearer $NAME"
            } else if value.starts_with("Bearer ") && !header.eq_ignore_ascii_case("Authorization")
            {
                "uses Bearer $NAME outside Authorization"
            } else {
                return None;
            };
            Some(at(
                &format!("{key}.{header}"),
                "mcp-header",
                format!("MCP server {name} header {header} {problem}"),
            ))
        })
        .collect()
}
