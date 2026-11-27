//! Rendering a harness profile's config files.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use super::compile::{json, yaml};
use super::{
    Arrays, ComputeInput, ConfigContent, ConfigFile, ConfigInput, ConfigRoot, FileFormat, FileId,
    HarnessProfile, ProfileError, RenderedConfig, Schemas, Strictness, merge,
};
use crate::name::FileMode;

impl HarnessProfile {
    /// Renders every config file and merges the harness's native data over
    /// it; a file whose result is empty is not emitted, and a schema
    /// violation warns, or fails the render with [`Strictness::Fail`].
    ///
    /// # Errors
    ///
    /// When native keys name no config file, a value fails, a result does
    /// not encode in its file's format, or a strict render violates a schema.
    pub fn render_config(
        &self,
        input: &ConfigInput,
        schemas: &Schemas,
        strictness: Strictness,
    ) -> Result<RenderedConfig, ProfileError> {
        let rendered = self.render(input, schemas).map_err(ProfileError::Render)?;
        if strictness == Strictness::Fail && !rendered.warnings.is_empty() {
            return Err(ProfileError::Render(format!(
                "invalid config: {}",
                rendered.warnings.join("; ")
            )));
        }
        Ok(rendered)
    }

    fn render(&self, input: &ConfigInput, schemas: &Schemas) -> Result<RenderedConfig, String> {
        let mut natives = self.natives(&input.native)?;
        let scope = ComputeInput {
            scope: json!({"shared": input.shared, "harness": input.harness, "ctx": input.ctx}),
        };
        let install = input.ctx.get("install").and_then(Value::as_str);
        let mut rendered = RenderedConfig::default();
        for (id, file) in &self.config_files {
            let label = match id {
                FileId::Main => "main",
                FileId::Named(name) => name.as_str(),
            };
            let skipped = match file.root {
                ConfigRoot::Project => install == Some("global"),
                ConfigRoot::Home => install == Some("project"),
                ConfigRoot::Harness => false,
            };
            if skipped {
                continue;
            }
            let generated = file
                .value
                .as_ref()
                .map(|value| value.eval(&scope))
                .transpose()
                .map_err(|message| format!("config file {label}: {message}"))?
                .flatten()
                .map(pruned);
            let native = natives.remove(id);
            let value = match (file_format(file), native) {
                (FileFormat::Text, Some(_)) => {
                    return Err(format!(
                        "config file {label}: text files take no native data"
                    ));
                }
                (_, Some(native)) if !native.is_empty() => {
                    if generated.as_ref().is_some_and(|value| !value.is_object()) {
                        return Err(format!(
                            "config file {label}: value must be a table to take native data"
                        ));
                    }
                    let base = generated.unwrap_or_else(|| json!({}));
                    Some(merge(
                        base,
                        Value::Object(native),
                        file.arrays == Arrays::Concat,
                    ))
                }
                _ => generated,
            };
            let Some(value) = value.filter(|value| !empty(value)) else {
                continue;
            };
            if let Some(schema) = &file.schema
                && let Err(error) = schemas.validate(&schema.0, &value)
            {
                rendered
                    .warnings
                    .push(format!("config file {}: {error}", file.path));
            }
            let text =
                encode(file, value).map_err(|message| format!("config file {label}: {message}"))?;
            rendered.files.insert(file.path.clone(), text);
            if file.mode != FileMode::default() {
                rendered.modes.insert(file.path.clone(), file.mode);
            }
        }
        Ok(rendered)
    }

    /// Native data split by config file: a key naming a config file
    /// addresses it, and the other keys, `main`'s table merged in, address
    /// the main file.
    pub(super) fn natives(
        &self,
        native: &Value,
    ) -> Result<BTreeMap<FileId, Map<String, Value>>, String> {
        let native = match native {
            Value::Null => Map::new(),
            Value::Object(native) => native.clone(),
            _ => return Err("config must be a table".to_owned()),
        };
        let mut files = BTreeMap::new();
        let mut rest = Map::new();
        for (key, value) in native {
            let id = super::load::file_id(&key)
                .ok()
                .filter(|id| *id != FileId::Main && self.config_files.contains_key(id));
            match (id, value) {
                (Some(id), Value::Object(table)) => {
                    files.insert(id, table);
                }
                (Some(_), _) => return Err(format!("config.{key} must be a table")),
                (None, value) => {
                    rest.insert(key, value);
                }
            }
        }
        if let Some(Value::Object(main)) = rest.get("main").cloned() {
            rest.remove("main");
            let Value::Object(merged) = merge(Value::Object(rest), Value::Object(main), true)
            else {
                unreachable!("tables merge to a table")
            };
            rest = merged;
        }
        if !rest.is_empty() {
            if !self.config_files.contains_key(&FileId::Main) {
                let keys: Vec<&str> = rest.keys().map(String::as_str).collect();
                return Err(format!(
                    "config keys [{}] name no config file",
                    keys.join(" ")
                ));
            }
            files.insert(FileId::Main, rest);
        }
        Ok(files)
    }
}

fn file_format(file: &ConfigFile) -> FileFormat {
    match &file.content {
        ConfigContent::Whole { format } => *format,
        ConfigContent::Merged { format, .. } => match format {
            super::StructuredFormat::Json => FileFormat::Json,
            super::StructuredFormat::Toml => FileFormat::Toml,
            super::StructuredFormat::Yaml => FileFormat::Yaml,
        },
    }
}

/// None, empty text or an empty table.
fn empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::Object(table) => table.is_empty(),
        _ => false,
    }
}

/// `value` without null table entries and array items, nor empty tables
/// inside tables.
fn pruned(value: Value) -> Value {
    match value {
        Value::Object(table) => Value::Object(
            table
                .into_iter()
                .map(|(key, item)| (key, pruned(item)))
                .filter(|(_, item)| !item.is_null() && !item.as_object().is_some_and(Map::is_empty))
                .collect(),
        ),
        Value::Array(items) => Value::Array(
            items
                .into_iter()
                .map(pruned)
                .filter(|item| !item.is_null())
                .collect(),
        ),
        other => other,
    }
}

/// `value` in `file`'s format, with its schema header.
fn encode(file: &ConfigFile, value: Value) -> Result<String, String> {
    let schema = file.schema.as_ref().map(|schema| schema.0.as_str());
    match file_format(file) {
        FileFormat::Text => value
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| "text must evaluate to a string".to_owned()),
        FileFormat::Json => {
            let value = match (value, schema) {
                (Value::Object(mut table), Some(schema)) => {
                    table
                        .entry("$schema")
                        .or_insert_with(|| Value::String(schema.to_owned()));
                    Value::Object(table)
                }
                (value, _) => value,
            };
            Ok(json(&value))
        }
        FileFormat::Yaml => {
            let header = schema
                .map(|schema| format!("# yaml-language-server: $schema={schema}\n"))
                .unwrap_or_default();
            Ok(header + &yaml(&value)?)
        }
        FileFormat::Toml => {
            if !value.is_object() {
                return Err("toml must evaluate to a table".to_owned());
            }
            let header = schema
                .map(|schema| format!("#:schema {schema}\n\n"))
                .unwrap_or_default();
            Ok(header + &toml::to_string(&value).map_err(|error| error.to_string())?)
        }
    }
}
