//! Compiling canonical artifact metadata to a harness's frontmatter and
//! sidecar files.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use super::load::valid_path;
use super::{ArtifactProfile, Compiled, ComputeInput, FileFormat, ProfileError};
use crate::artifact::SkillFrontmatter;
use crate::name::RelPath;

/// A JSON table.
type Table = Map<String, Value>;

/// The `henia` keys a skill may set.
const HENIA_KEYS: [&str; 9] = [
    "auto_invoke",
    "user_invocable",
    "variables",
    "targets",
    "resources",
    "lint",
    "slots",
    "provides",
    "layout",
];

impl ArtifactProfile {
    /// Compiles canonical metadata `input` of the artifact in `directory`
    /// for the harness: aliases, computed fields, consumed keys, native
    /// overrides and sidecar files, over the render context `ctx`.
    ///
    /// # Errors
    ///
    /// When `input`'s `henia` settings or the output frontmatter are invalid,
    /// or a computed value or sidecar fails.
    pub fn compile(
        &self,
        directory: &str,
        input: &Value,
        ctx: &Value,
    ) -> Result<Compiled, ProfileError> {
        compile(self, directory, input, ctx).map_err(ProfileError::Compile)
    }
}

fn compile(
    profile: &ArtifactProfile,
    directory: &str,
    input: &Value,
    ctx: &Value,
) -> Result<Compiled, String> {
    let mut warnings = Vec::new();
    let (settings, native) = settings(profile, directory, input, ctx, &mut warnings)?;
    let mut frontmatter = object(Some(input), "frontmatter")?;
    frontmatter.remove("henia");
    for (canonical, alias) in &profile.aliases {
        let Some(value) = frontmatter.remove(canonical.as_str()) else {
            continue;
        };
        if frontmatter.contains_key(alias.as_str()) {
            return Err(format!("conflicting fields {canonical} and {alias}"));
        }
        frontmatter.insert(alias.to_string(), value);
    }
    let scope = ComputeInput {
        scope: json!({
            "input": input,
            "settings": settings,
            "native": native,
            "ctx": ctx,
        }),
    };
    for (key, value) in &profile.computed {
        if let Some(value) = value
            .eval(&scope)
            .map_err(|message| format!("computed {key}: {message}"))?
        {
            frontmatter.insert(key.to_string(), value);
        }
    }
    for key in &profile.consume {
        frontmatter.remove(key.as_str());
    }
    for (key, value) in object(native.get("frontmatter"), "target.frontmatter")? {
        if value.is_null() {
            frontmatter.remove(&key);
        } else {
            frontmatter.insert(key, value);
        }
    }
    let mut output = Map::new();
    for (key, value) in frontmatter {
        if profile.fields.iter().any(|field| field.as_str() == key) {
            output.insert(key, value);
        } else {
            warnings.push(format!("unsupported frontmatter {key}; omitted"));
        }
    }
    for key in ["allowed-tools", "disallowed-tools"] {
        if let Some(value) = output.get_mut(key) {
            *value =
                Value::String(tool_list(value, None).map_err(|error| format!("{key}: {error}"))?);
        }
    }
    validate(&output, directory)?;
    parse_canonical(&Value::Object(output.clone())).map_err(|error| format!("output: {error}"))?;

    let files = sidecars(profile, directory, &scope)?;
    Ok(Compiled {
        frontmatter: output,
        files,
        warnings,
    })
}

/// `input`'s `henia` settings with the target's invocation overrides, and
/// the native target table of `ctx.profile`, both checked.
fn settings(
    profile: &ArtifactProfile,
    directory: &str,
    input: &Value,
    ctx: &Value,
    warnings: &mut Vec<String>,
) -> Result<(Table, Table), String> {
    let mut settings = object(input.get("henia"), "henia")?;
    object(settings.get("variables"), "henia.variables")?;
    let targets = object(settings.get("targets"), "henia.targets")?;
    let target = ctx
        .get("profile")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let native = object(targets.get(target), &format!("henia.targets.{target}"))?;
    for (key, mapped) in [
        ("auto_invoke", profile.controls.auto_invoke),
        ("user_invocable", profile.controls.user_invocable),
    ] {
        if let Some(value) = native.get(key) {
            settings.insert(key.to_owned(), value.clone());
        }
        match settings.get(key) {
            None | Some(Value::Null) => {}
            Some(Value::Bool(_)) if mapped => {}
            Some(Value::Bool(_)) => warnings.push(format!("no mapping for {key}; omitted")),
            Some(_) => return Err(format!("{key} must be a boolean")),
        }
    }
    let resources = object(settings.get("resources"), "henia.resources")?;
    if resources
        .iter()
        .any(|(key, value)| key != "package" && (key != "disclosure" || !value.is_boolean()))
    {
        return Err("henia.resources accepts only disclosure, a boolean, and package".to_owned());
    }
    if let Some(package) = resources.get("package") {
        let declared = json!({"name": directory, "henia": {"resources": {"package": package}}});
        parse_canonical(&declared)?;
    }
    if let Some(key) = settings
        .keys()
        .find(|key| !HENIA_KEYS.contains(&key.as_str()))
    {
        return Err(format!("unknown henia field {key:?}"));
    }
    if let Some(key) = native.keys().find(|key| {
        !matches!(
            key.as_str(),
            "frontmatter" | "auto_invoke" | "user_invocable"
        ) && !profile
            .sidecars
            .keys()
            .any(|id| id.as_str() == key.as_str())
    }) {
        return Err(format!("unknown target option {key:?}"));
    }
    Ok((settings, native))
}

/// The sidecar files the profile emits for the artifact in `directory`.
fn sidecars(
    profile: &ArtifactProfile,
    directory: &str,
    scope: &ComputeInput,
) -> Result<BTreeMap<RelPath, String>, String> {
    let mut files = BTreeMap::new();
    for (id, sidecar) in &profile.sidecars {
        let Some(value) = sidecar
            .value
            .eval(scope)
            .map_err(|message| format!("file {id}: {message}"))?
        else {
            continue;
        };
        if value.as_object().is_some_and(Map::is_empty) {
            continue;
        }
        let path = sidecar.path.0.replace("{name}", directory);
        let path = valid_path(&path)?;
        if path.as_str().ends_with("/agents/openai.yaml") {
            validate_openai(&value)?;
        }
        let text = match sidecar.format {
            FileFormat::Yaml => yaml(&value)?,
            FileFormat::Json => json(&value),
            FileFormat::Toml => toml::to_string(&value).map_err(|error| error.to_string())?,
            FileFormat::Text => value
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("text file {id} must evaluate to string"))?,
        };
        if files.insert(path.clone(), text).is_some() {
            return Err(format!("duplicate emitted file {path}"));
        }
    }
    Ok(files)
}

/// `value` as YAML.
pub(super) fn yaml(value: &Value) -> Result<String, String> {
    serde_norway::to_string(value).map_err(|error| error.to_string())
}

/// `value` as indented JSON with a final newline.
pub(super) fn json(value: &Value) -> String {
    let mut text = serde_json::to_string_pretty(value)
        .unwrap_or_else(|_| unreachable!("JSON values serialize"));
    text.push('\n');
    text
}

/// The canonical and `henia.resources.package` rules over `frontmatter`.
fn parse_canonical(frontmatter: &Value) -> Result<(), String> {
    let map: crate::artifact::wire::Frontmatter = frontmatter
        .as_object()
        .map(|map| map.clone().into_iter().collect())
        .unwrap_or_default();
    SkillFrontmatter::try_from(map)
        .map(drop)
        .map_err(|errors: Vec<_>| {
            errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; ")
        })
}

/// `value` as a table; an empty one when unset.
fn object(value: Option<&Value>, path: &str) -> Result<Map<String, Value>, String> {
    match value {
        None | Some(Value::Null) => Ok(Map::new()),
        Some(Value::Object(table)) => Ok(table.clone()),
        Some(_) => Err(format!("{path} must be a mapping")),
    }
}

/// A tool name or list of tool names, translated through `mapping` and
/// joined by spaces; a name with spaces stays a vendor expression.
pub(crate) fn tool_list(value: &Value, mapping: Option<&Value>) -> Result<String, String> {
    let names: Vec<&str> = match value {
        Value::String(name) => vec![name],
        Value::Array(items) => items
            .iter()
            .map(|item| item.as_str().ok_or("must contain only strings"))
            .collect::<Result<_, _>>()?,
        _ => return Err("must be a string or list of strings".to_owned()),
    };
    Ok(names
        .into_iter()
        .map(|name| {
            mapping
                .and_then(|mapping| mapping.get(name))
                .and_then(Value::as_str)
                .unwrap_or(name)
        })
        .collect::<Vec<_>>()
        .join(" "))
}

/// The harness frontmatter rules of the Agent Skills specification.
fn validate(frontmatter: &Map<String, Value>, directory: &str) -> Result<(), String> {
    let name = frontmatter.get("name").and_then(Value::as_str);
    let valid_name = |name: &str| {
        name.len() <= 64
            && name == directory
            && name.split('-').all(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            })
    };
    if !name.is_some_and(valid_name) {
        return Err(format!(
            "skill name must match directory {directory:?} and contain 1–64 lowercase letters, digits or single hyphens"
        ));
    }
    let description = frontmatter.get("description").and_then(Value::as_str);
    if !description.is_some_and(|text| !text.trim().is_empty() && text.chars().count() <= 1024) {
        return Err(
            "skill description must be a nonempty string of at most 1024 characters".to_owned(),
        );
    }
    for key in [
        "license",
        "compatibility",
        "model",
        "context",
        "agent",
        "effort",
        "argument-hint",
        "when_to_use",
        "shell",
        "icon",
        "color",
    ] {
        if let Some(value) = frontmatter.get(key) {
            let text = value.as_str().ok_or(format!("{key} must be a string"))?;
            if key == "compatibility" && text.chars().count() > 500 {
                return Err("compatibility exceeds 500 characters".to_owned());
            }
        }
    }
    for key in ["disable-model-invocation", "user-invocable", "background"] {
        if frontmatter
            .get(key)
            .is_some_and(|value| !value.is_boolean())
        {
            return Err(format!("{key} must be a boolean"));
        }
    }
    for (key, value) in object(frontmatter.get("metadata"), "metadata")? {
        if !value.is_string() {
            return Err(format!("metadata.{key} must be a string"));
        }
    }
    for key in ["paths", "arguments", "allowed-tools", "disallowed-tools"] {
        if let Some(value) = frontmatter.get(key) {
            tool_list(value, None).map_err(|error| format!("{key}: {error}"))?;
        }
    }
    object(frontmatter.get("hooks"), "hooks").map(drop)
}

/// The keys `agents/openai.yaml` accepts.
fn validate_openai(value: &Value) -> Result<(), String> {
    let value = object(Some(value), "openai sidecar")?;
    if let Some(key) = value
        .keys()
        .find(|key| !matches!(key.as_str(), "interface" | "policy" | "dependencies"))
    {
        return Err(format!("unknown openai field {key:?}"));
    }
    for (key, value) in object(value.get("interface"), "openai.interface")? {
        if !matches!(
            key.as_str(),
            "display_name"
                | "short_description"
                | "icon_small"
                | "icon_large"
                | "brand_color"
                | "default_prompt"
        ) {
            return Err(format!("unknown openai.interface field {key:?}"));
        }
        if !value.is_string() {
            return Err(format!("openai.interface.{key} must be a string"));
        }
    }
    for (key, value) in object(value.get("policy"), "openai.policy")? {
        if key != "allow_implicit_invocation" {
            return Err(format!("unknown openai.policy field {key:?}"));
        }
        if !value.is_boolean() {
            return Err(format!("openai.policy.{key} must be a boolean"));
        }
    }
    for (key, value) in object(value.get("dependencies"), "openai.dependencies")? {
        if key != "tools" {
            return Err(format!("unknown openai.dependencies field {key:?}"));
        }
        let tools = value
            .as_array()
            .ok_or("openai.dependencies.tools must be a list")?;
        for tool in tools {
            let tool = object(Some(tool), "dependency tool")?;
            for (key, value) in &tool {
                if !matches!(
                    key.as_str(),
                    "type" | "value" | "description" | "transport" | "url"
                ) {
                    return Err(format!("unknown dependency tool field {key:?}"));
                }
                if !value.is_string() {
                    return Err(format!("dependency tool {key} must be a string"));
                }
            }
            for key in ["type", "value"] {
                if tool
                    .get(key)
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty)
                {
                    return Err(format!("dependency tool requires {key}"));
                }
            }
        }
    }
    Ok(())
}
