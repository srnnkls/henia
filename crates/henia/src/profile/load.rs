//! Profile layers: embedded, user and project `transform.toml`, merged and
//! parsed into a `HarnessProfile`.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use super::embedded::{self, Compute, EmbeddedValues};
use super::wire::{self, ArtifactProfileToml, ConfigFileToml};
use super::{
    AgentProfile, Arrays, ArtifactProfile, Builtins, ConfigContent, ConfigFile, ConfigRoot,
    Controls, DirectiveFormat, EMBEDDED, EntryIdentity, FileFormat, FileId, HarnessProfile,
    NamePattern, PreloadSupport, ProfileError, ProfileValue, SchemaUrl, Sidecar, StructuredFormat,
    merge,
};
use crate::name::{
    DottedPath, FieldName, FileMode, FileName, NonEmpty, PackageName, ProfileName, ProfileRef,
    RelPath, VarName,
};
use crate::template::{self, TemplateName};

/// The top-level keys of the flat profile form, read as `[skill]`.
const SKILL_KEYS: [&str; 7] = [
    "fields", "consume", "controls", "aliases", "computed", "files", "preloads",
];

/// The names an artifact profile's expressions read.
const ARTIFACT_NAMES: [&str; 4] = ["input", "settings", "native", "ctx"];

/// The names a config file's value reads.
const CONFIG_NAMES: [&str; 3] = ["shared", "harness", "ctx"];

/// The user (`<ConfigDir>/harnesses/<p>/transform.toml`) and project
/// (`.henia/harnesses/<p>/transform.toml`) profile layers over the embedded
/// profiles; the default has the embedded profiles only.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProfileLayers {
    user: BTreeMap<ProfileName, String>,
    project: BTreeMap<ProfileName, String>,
    packages: BTreeMap<PackageName, BTreeMap<ProfileName, String>>,
}

impl ProfileLayers {
    /// The layers whose `transform.toml` texts `user` and `project` hold.
    #[must_use]
    pub fn new(
        user: BTreeMap<ProfileName, String>,
        project: BTreeMap<ProfileName, String>,
    ) -> Self {
        Self {
            user,
            project,
            packages: BTreeMap::new(),
        }
    }

    /// The layers with the `transform.toml` texts of the profiles each
    /// package offers, which load only as `<package>:<profile>`.
    #[must_use]
    pub fn with_packages(
        self,
        packages: BTreeMap<PackageName, BTreeMap<ProfileName, String>>,
    ) -> Self {
        Self { packages, ..self }
    }

    /// The profile `profile` names: an offered package profile alone, or
    /// [`Self::load`].
    ///
    /// # Errors
    ///
    /// When the package does not offer the profile, or [`Self::load`]'s.
    pub fn load_ref(&self, profile: &ProfileRef) -> Result<HarnessProfile, ProfileError> {
        let Some(package) = profile.package() else {
            return self.load(profile.name());
        };
        let name = profile.name();
        let text = self
            .packages
            .get(package)
            .and_then(|offered| offered.get(name))
            .ok_or_else(|| {
                ProfileError::Unknown(format!(
                    "{profile}: package {package} offers no profile {name} in its [package] profiles"
                ))
            })?;
        let invalid = |message: String| ProfileError::Load {
            profile: name.clone(),
            message: format!("{package}:{name}: {message}"),
        };
        let table = toml::from_str::<Map<String, Value>>(text)
            .map_err(|error| error.to_string())
            .and_then(sectioned)
            .map_err(&invalid)?;
        let toml: wire::ProfileToml = serde_json::from_value(Value::Object(table))
            .map_err(|error| invalid(error.to_string()))?;
        parse(name, toml, &EmbeddedValues::default()).map_err(invalid)
    }

    /// The profile `name`, its layers merged: tables by key, arrays
    /// concatenated, each layer's flat keys moved under `[skill]`; its
    /// expressions, paths and config files checked.
    ///
    /// # Errors
    ///
    /// When no layer defines it, a layer does not parse, or the merged
    /// profile is invalid.
    pub fn load(&self, name: &ProfileName) -> Result<HarnessProfile, ProfileError> {
        let merged = self.merged(name)?;
        let invalid = |message: String| ProfileError::Load {
            profile: name.clone(),
            message,
        };
        let toml: wire::ProfileToml =
            serde_json::from_value(merged).map_err(|error| invalid(error.to_string()))?;
        parse(name, toml, &embedded::values(name.as_str())).map_err(invalid)
    }

    /// Every profile a layer defines.
    pub(super) fn names(&self) -> BTreeSet<ProfileName> {
        EMBEDDED
            .iter()
            .filter_map(|(name, _)| name.parse().ok())
            .chain(self.user.keys().cloned())
            .chain(self.project.keys().cloned())
            .collect()
    }

    /// The merged layers of `name` as a table.
    pub(super) fn merged(&self, name: &ProfileName) -> Result<Value, ProfileError> {
        let embedded = EMBEDDED
            .iter()
            .find(|(embedded, _)| *embedded == name.as_str())
            .map(|(_, text)| ("embedded", *text));
        let layers = [
            embedded,
            self.user.get(name).map(|text| ("user", text.as_str())),
            self.project
                .get(name)
                .map(|text| ("project", text.as_str())),
        ];
        let mut merged = None;
        for (layer, text) in layers.into_iter().flatten() {
            let table = toml::from_str::<Map<String, Value>>(text)
                .map_err(|error| error.to_string())
                .and_then(sectioned)
                .map_err(|message| ProfileError::Load {
                    profile: name.clone(),
                    message: format!("{layer} layer: {message}"),
                })?;
            merged = Some(match merged {
                Some(merged) => merge(merged, Value::Object(table), true),
                None => Value::Object(table),
            });
        }
        merged.ok_or_else(|| ProfileError::Unknown(name.to_string()))
    }
}

/// One layer with its flat skill keys moved under `[skill]`, so a flat user
/// layer merges over a sectioned embedded profile.
fn sectioned(mut layer: Map<String, Value>) -> Result<Map<String, Value>, String> {
    let flat: Vec<&str> = SKILL_KEYS
        .into_iter()
        .filter(|key| layer.contains_key(*key))
        .collect();
    if flat.is_empty() {
        return Ok(layer);
    }
    if layer.contains_key("skill") {
        return Err(format!(
            "top-level {} next to [skill]; move them under [skill]",
            flat.join(", ")
        ));
    }
    let skill: Map<String, Value> = flat
        .into_iter()
        .filter_map(|key| layer.remove_entry(key))
        .collect();
    layer.insert("skill".to_owned(), Value::Object(skill));
    Ok(layer)
}

/// The profile a merged table describes, its embedded values under the
/// layers' expressions.
fn parse(
    name: &ProfileName,
    toml: wire::ProfileToml,
    embedded: &EmbeddedValues,
) -> Result<HarnessProfile, String> {
    let directives = match toml.directives.as_deref() {
        Some(text) => directive_format(text)?,
        None => DirectiveFormat::Xml,
    };
    if toml.command.is_some_and(|command| !command.is_empty()) {
        return Err("[command] is reserved; commands are not mapped through profiles".to_owned());
    }
    let skill = toml
        .skill
        .map(|skill| artifact_profile(name, "skill", skill, embedded))
        .transpose()?;
    let none = EmbeddedValues::default();
    let agent = match toml.agent {
        Some(agent) => AgentProfile::Own(artifact_profile(name, "agent", agent, &none)?),
        None if skill.is_some() => AgentProfile::SkillProfile,
        None => AgentProfile::Unmapped,
    };
    let files = toml
        .config
        .and_then(|config| config.files)
        .unwrap_or_default();
    let mut config_files = BTreeMap::new();
    let mut writers: BTreeMap<RelPath, String> = BTreeMap::new();
    for (id, file) in files {
        let file = config_file(name, &id, file, embedded.config(&id))
            .map_err(|message| format!("config file {id}: {message}"))?;
        if let Some(other) = writers.insert(file.path.clone(), id.clone()) {
            return Err(format!(
                "config files {other} and {id} both write {}",
                file.path
            ));
        }
        config_files.insert(file_id(&id)?, file);
    }
    Ok(HarnessProfile {
        name: name.clone(),
        directives,
        builtin: Builtins {
            commands: toml.commands.unwrap_or_default(),
            agents: toml.agents.unwrap_or_default(),
        },
        skill,
        agent,
        config_files,
    })
}

/// `xml`, `markdown`, `md` or `keep`.
pub(super) fn directive_format(text: &str) -> Result<DirectiveFormat, String> {
    match text {
        "xml" => Ok(DirectiveFormat::Xml),
        "markdown" | "md" => Ok(DirectiveFormat::Markdown),
        "keep" => Ok(DirectiveFormat::Keep),
        other => Err(format!(
            "directives must be xml, markdown, md or keep, got {other:?}"
        )),
    }
}

/// A config file id: `main` or another file name.
pub(super) fn file_id(id: &str) -> Result<FileId, String> {
    if id == "main" {
        return Ok(FileId::Main);
    }
    id.parse()
        .map(FileId::Named)
        .map_err(|error: crate::name::NameError| error.to_string())
}

fn artifact_profile(
    profile: &ProfileName,
    section: &str,
    toml: ArtifactProfileToml,
    embedded: &EmbeddedValues,
) -> Result<ArtifactProfile, String> {
    let fields = NonEmpty::new(field_names(&toml.fields.unwrap_or_default())?)
        .ok_or("profile requires a nonempty fields list")?;
    let controls = toml.controls.unwrap_or_default();
    let mut computed: BTreeMap<FieldName, ProfileValue> = embedded
        .computed
        .iter()
        .filter_map(|(key, compute)| Some((key.parse().ok()?, ProfileValue::Embedded(*compute))))
        .collect();
    for (key, source) in toml.computed.unwrap_or_default() {
        let label = format!("{profile}.{section}.computed.{key}");
        let value = expression(&label, source, &ARTIFACT_NAMES)
            .map_err(|message| format!("computed {key}: {message}"))?;
        computed.insert(parse_name(&key)?, value);
    }
    if let Some(key) = computed
        .keys()
        .find(|key| !fields.iter().any(|field| field == *key))
    {
        return Err(format!(
            "computed field {:?} is not in profile fields",
            key.as_str()
        ));
    }
    let mut sidecars = BTreeMap::new();
    for (id, file) in toml.files.unwrap_or_default() {
        let format = match file.format.as_deref() {
            Some("yaml") => FileFormat::Yaml,
            Some("json") => FileFormat::Json,
            Some("text") => FileFormat::Text,
            _ => return Err(format!("file {id}: format must be yaml, json or text")),
        };
        let path = file.path.unwrap_or_default();
        valid_path(&path.replace("{name}", "skill"))?;
        let value = match (file.value, embedded.sidecar(&id)) {
            (Some(source), _) => {
                let label = format!("{profile}.{section}.files.{id}");
                expression(&label, source, &ARTIFACT_NAMES)
                    .map_err(|message| format!("file {id}: {message}"))?
            }
            (None, Some(compute)) => ProfileValue::Embedded(compute),
            (None, None) => return Err(format!("file {id}: value is required")),
        };
        sidecars.insert(
            parse_name::<FileName>(&id)?,
            Sidecar {
                path: NamePattern(path),
                format,
                value,
            },
        );
    }
    Ok(ArtifactProfile {
        fields,
        consume: field_names(&toml.consume.unwrap_or_default())?,
        controls: Controls {
            auto_invoke: controls.iter().any(|control| control == "auto_invoke"),
            user_invocable: controls.iter().any(|control| control == "user_invocable"),
        },
        aliases: toml
            .aliases
            .unwrap_or_default()
            .iter()
            .map(|(canonical, alias)| Ok((parse_name(canonical)?, parse_name(alias)?)))
            .collect::<Result<_, String>>()?,
        computed,
        sidecars,
        preloads: if toml.preloads == Some(true) {
            PreloadSupport::Native
        } else {
            PreloadSupport::Projected
        },
    })
}

fn config_file(
    profile: &ProfileName,
    id: &str,
    toml: ConfigFileToml,
    embedded: Option<Compute>,
) -> Result<ConfigFile, String> {
    let format = match toml.format.as_deref() {
        Some("json") => FileFormat::Json,
        Some("toml") => FileFormat::Toml,
        Some("yaml") => FileFormat::Yaml,
        Some("text") => FileFormat::Text,
        _ => return Err("format must be yaml, json, toml or text".to_owned()),
    };
    let arrays = match toml.arrays.as_deref() {
        None | Some("replace") => Arrays::Replace,
        Some("concat") => Arrays::Concat,
        Some(_) => return Err("arrays must be replace or concat".to_owned()),
    };
    let path = valid_path(toml.path.as_deref().unwrap_or_default())?;
    let mode = toml
        .mode
        .as_deref()
        .map_or(Ok(FileMode::default()), str::parse)
        .map_err(|error: crate::name::NameError| error.to_string())?;
    let root = match toml.root.as_deref() {
        None | Some("harness") => ConfigRoot::Harness,
        Some("project") => ConfigRoot::Project,
        Some("home") => ConfigRoot::Home,
        Some(_) => return Err("root must be harness, project or home".to_owned()),
    };
    let extend = toml
        .extend
        .unwrap_or_default()
        .iter()
        .map(|path| {
            path.parse()
                .map_err(|_| format!("extend path {path:?} is not a dotted path"))
        })
        .collect::<Result<Vec<DottedPath>, _>>()?;
    let entries = toml.entries.unwrap_or_default();
    let content = if toml.merge == Some(true) {
        let format = match format {
            FileFormat::Json => StructuredFormat::Json,
            FileFormat::Toml => StructuredFormat::Toml,
            FileFormat::Yaml => StructuredFormat::Yaml,
            FileFormat::Text => return Err("merge needs the json, toml or yaml format".to_owned()),
        };
        let entries = entries
            .iter()
            .map(|path| Ok((parse_name(path)?, EntryIdentity::ByShape)))
            .collect::<Result<_, String>>()?;
        ConfigContent::Merged { format, entries }
    } else if entries.is_empty() {
        ConfigContent::Whole { format }
    } else {
        return Err("entries need merge".to_owned());
    };
    let value = match (toml.value, embedded) {
        (Some(source), _) => Some(expression(
            &format!("{profile}.config.files.{id}"),
            source,
            &CONFIG_NAMES,
        )?),
        (None, compute) => compute.map(ProfileValue::Embedded),
    };
    Ok(ConfigFile {
        path,
        root,
        schema: toml.schema.filter(|url| !url.is_empty()).map(SchemaUrl),
        mode,
        value,
        arrays,
        extend,
        content,
    })
}

/// A layer's expression, reading only `names` and the helpers.
fn expression(label: &str, source: String, names: &[&str]) -> Result<ProfileValue, String> {
    let template = template::parse_expression(TemplateName::new(label.to_owned()), source)
        .map_err(|problem| problem.kind().to_string())?;
    let unknown: Vec<&str> = template
        .undeclared()
        .iter()
        .map(VarName::as_str)
        .filter(|name| !names.contains(name))
        .collect();
    if unknown.is_empty() {
        Ok(ProfileValue::Expression(template))
    } else {
        Err(format!(
            "unknown name {}; expressions read {}",
            unknown.join(", "),
            names.join(", ")
        ))
    }
}

/// A path an artifact or config file is emitted at: relative, normalized,
/// inside its root.
pub(super) fn valid_path(path: &str) -> Result<RelPath, String> {
    path.parse()
        .map_err(|_| format!("invalid emitted file path {path:?}"))
}

fn field_names(names: &[String]) -> Result<Vec<FieldName>, String> {
    names.iter().map(|name| parse_name(name)).collect()
}

fn parse_name<T: std::str::FromStr<Err = crate::name::NameError>>(text: &str) -> Result<T, String> {
    text.parse()
        .map_err(|error: crate::name::NameError| error.to_string())
}
