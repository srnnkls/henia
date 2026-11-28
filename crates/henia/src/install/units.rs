//! A profile's merged config files as meros targets (design.md, Install
//! mapping).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use meros::{Declaration, Format, Identity, Policy, Record, Schema, Target, Value};

use super::{AbsDir, AbsPath, InstallError, RecordSet, Roots, Units, meros_error};
use crate::build::{HarnessBuild, OutputContent, OutputOrigin};
use crate::name::DottedPath;
use crate::profile::{
    ConfigContent, ConfigRoot, EntryIdentity, FileId, HarnessConfig, StructuredFormat,
};

/// A merged config file an install reaches.
pub(super) struct MergedFile<'a> {
    id: &'a FileId,
    pub(super) path: PathBuf,
    pub(super) schema: Option<&'a str>,
    pub(super) format: StructuredFormat,
    entries: &'a BTreeMap<DottedPath, EntryIdentity>,
}

/// The harness's merged config files at their paths for an install into
/// `target`; project-root files only in a project install, home-root files
/// only in a global one.
pub(super) fn merged_files<'a>(
    config: &'a HarnessConfig,
    target: &AbsDir,
    roots: &Roots,
) -> Vec<MergedFile<'a>> {
    let Some(files) = config.config_layout() else {
        return Vec::new();
    };
    files
        .iter()
        .filter_map(|(id, file)| {
            let ConfigContent::Merged { format, entries } = file.content() else {
                return None;
            };
            let dir = match file.root() {
                ConfigRoot::Harness => target,
                ConfigRoot::Project => roots.project.as_ref()?,
                ConfigRoot::Home if roots.project.is_none() => &roots.home,
                ConfigRoot::Home => return None,
            };
            Some(MergedFile {
                id,
                path: dir.as_path().join(file.path().as_path()),
                schema: file.schema(),
                format: *format,
                entries,
            })
        })
        .collect()
}

/// The meros targets of an install into `previous`'s target: each merged
/// config file the build renders or the harness gives defaults for,
/// declaring its values `Enforce` and its default leaves `CreateOnly`, and
/// each file `previous` holds units of that nothing declares any more, with
/// an empty declaration.
///
/// # Errors
///
/// When a rendered config file does not parse in its format, or a path
/// does not form a meros path.
pub fn config_targets(
    config: &HarnessConfig,
    build: &HarnessBuild,
    previous: &RecordSet,
    roots: &Roots,
) -> Result<Vec<Target>, InstallError> {
    let none = BTreeMap::new();
    let records = match &previous.units {
        Units::Meros(records) => records,
        Units::None | Units::Legacy(_) => &none,
    };
    let defaults = config.default_config();
    let mut targets = Vec::new();
    let mut covered = BTreeSet::new();
    for file in merged_files(config, &previous.target, roots) {
        let declared = build
            .files()
            .values()
            .filter(|output| matches!(output.origin(), OutputOrigin::Config(id) if id == file.id))
            .find_map(|output| match output.content() {
                OutputContent::Bytes(bytes) => Some(bytes),
                OutputContent::Copy { .. } | OutputContent::Support { .. } => None,
            })
            .map(|bytes| {
                parse(file.format, bytes).map_err(|reason| {
                    InstallError::Build(format!("{}: {reason}", file.path.display()))
                })
            })
            .transpose()?;
        let label = match file.id {
            FileId::Main => "main",
            FileId::Named(name) => name.as_str(),
        };
        let default = defaults
            .and_then(|defaults| defaults.iter().find(|(name, _)| name.as_str() == label))
            .map(|(_, value)| from_json(value));
        let record = records.get(&AbsPath(file.path.clone()));
        if declared.is_none() && default.is_none() && record.is_none() {
            continue;
        }
        covered.insert(file.path.clone());
        targets.push(target(
            file.path,
            file.format,
            file.entries,
            declared.as_ref(),
            default.as_ref(),
            record.cloned().unwrap_or_default(),
        )?);
    }
    for (file, record) in records {
        if !covered.contains(file.as_path()) {
            targets.push(retired(config, file, record.clone())?);
        }
    }
    Ok(targets)
}

/// The target retiring `file`: an empty declaration under the schema of
/// the profile file it is, else of its record.
pub(super) fn retired(
    config: &HarnessConfig,
    file: &AbsPath,
    record: Record,
) -> Result<Target, InstallError> {
    let none = BTreeMap::new();
    let (format, entries) = profiled(config, file);
    target(
        file.as_path().to_owned(),
        format,
        entries.unwrap_or(&none),
        None,
        None,
        record,
    )
}

/// The format and entries paths of the profile file `file` is; the format
/// of its extension and none when it is no profile file.
pub(super) fn profiled<'a>(
    config: &'a HarnessConfig,
    file: &AbsPath,
) -> (
    StructuredFormat,
    Option<&'a BTreeMap<DottedPath, EntryIdentity>>,
) {
    config
        .config_layout()
        .and_then(|files| {
            files.values().find_map(|profile| match profile.content() {
                ConfigContent::Merged { format, entries }
                    if file.as_path().ends_with(profile.path().as_path()) =>
                {
                    Some((*format, Some(entries)))
                }
                _ => None,
            })
        })
        .unwrap_or_else(|| (format_of(file.as_path()), None))
}

pub(super) fn meros_format(format: StructuredFormat) -> Format {
    match format {
        StructuredFormat::Json => Format::Json,
        StructuredFormat::Toml => Format::Toml,
        StructuredFormat::Yaml => Format::Yaml,
    }
}

fn target(
    file: PathBuf,
    format: StructuredFormat,
    entries: &BTreeMap<DottedPath, EntryIdentity>,
    declared: Option<&Value>,
    defaults: Option<&Value>,
    record: Record,
) -> Result<Target, InstallError> {
    let entry_paths: Vec<Vec<String>> = entries.keys().map(segments).collect();
    let containers: Vec<(Vec<String>, Identity)> = entries
        .iter()
        .zip(&entry_paths)
        .filter_map(|((_, identity), path)| {
            Some((path.clone(), container(path, identity, declared, &record)?))
        })
        .collect();
    let mut declaration = Vec::new();
    if let Some(Value::Map(declared)) = declared {
        owned(declared, &[], &entry_paths, &containers, &mut declaration);
    }
    if let Some(Value::Map(defaults)) = defaults {
        let mut seeded = Vec::new();
        leaves(defaults, &[], &mut seeded);
        // shortcut: a default leaf below a members entry fails meros's read, truncate it to the member once a profile seeds one.
        for (path, value) in seeded {
            if !declaration
                .iter()
                .any(|(owned, _, _): &(Vec<String>, _, _)| overlaps(owned, &path))
            {
                declaration.push((path, value, Policy::CreateOnly));
            }
        }
    }
    let schema = containers
        .into_iter()
        .map(|(path, identity)| Ok((meros_path(&path)?, identity)))
        .collect::<Result<Schema, InstallError>>()?;
    let declaration = declaration
        .into_iter()
        .map(|(path, value, policy)| Ok((meros_path(&path)?, value, policy)))
        .collect::<Result<Declaration, InstallError>>()?;
    Ok(Target {
        file,
        format: meros_format(format),
        schema,
        declaration,
        record,
    })
}

/// The identity of an entries path: the declared field, else the shape of
/// the declared value, else the shape of the recorded units; none for an
/// atomic path, such as a list of maps without a declared field (A012).
fn container(
    path: &[String],
    identity: &EntryIdentity,
    declared: Option<&Value>,
    record: &Record,
) -> Option<Identity> {
    if let EntryIdentity::Keyed(field) = identity {
        return Some(Identity::Keyed(field.as_str().to_owned()));
    }
    match declared.and_then(|value| locate(value, path)) {
        Some(Value::Map(_)) => Some(Identity::Members),
        Some(Value::List(items))
            if items
                .iter()
                .all(|item| !matches!(item, Value::Map(_) | Value::List(_))) =>
        {
            Some(Identity::Set)
        }
        Some(_) => None,
        None => {
            let text = path_text(path);
            let keys = || record.entries.keys().map(meros::UnitKey::as_str);
            if keys().any(|key| key.starts_with(&format!("{text}[="))) {
                Some(Identity::Set)
            } else if keys().any(|key| key.starts_with(&format!("{text}."))) {
                Some(Identity::Members)
            } else {
                None
            }
        }
    }
}

/// henia-go's owned units: each value outside every entries path, each
/// member of a members path and the whole list of any other entries path.
fn owned(
    map: &BTreeMap<String, Value>,
    prefix: &[String],
    entries: &[Vec<String>],
    containers: &[(Vec<String>, Identity)],
    out: &mut Vec<(Vec<String>, Value, Policy)>,
) {
    for (key, value) in map {
        let path = [prefix, std::slice::from_ref(key)].concat();
        let members = containers
            .iter()
            .any(|(container, identity)| *container == path && *identity == Identity::Members);
        let above_entry = !entries.contains(&path)
            && entries
                .iter()
                .any(|entry| entry.len() > path.len() && entry.starts_with(&path));
        match value {
            Value::Map(inner) if members => out.extend(inner.iter().map(|(member, value)| {
                (
                    [path.as_slice(), std::slice::from_ref(member)].concat(),
                    value.clone(),
                    Policy::Enforce,
                )
            })),
            Value::Map(inner) if above_entry => owned(inner, &path, entries, containers, out),
            _ => out.push((path, value.clone(), Policy::Enforce)),
        }
    }
}

/// The paths of the non-table values and empty tables below `map`.
fn leaves(map: &BTreeMap<String, Value>, prefix: &[String], out: &mut Vec<(Vec<String>, Value)>) {
    for (key, value) in map {
        let path = [prefix, std::slice::from_ref(key)].concat();
        match value {
            Value::Map(inner) if !inner.is_empty() => leaves(inner, &path, out),
            _ => out.push((path, value.clone())),
        }
    }
}

/// Whether one path lies on, above or below the other.
fn overlaps(path: &[String], other: &[String]) -> bool {
    let shared = path.len().min(other.len());
    path[..shared] == other[..shared]
}

fn locate<'a>(value: &'a Value, path: &[String]) -> Option<&'a Value> {
    path.iter().try_fold(value, |value, key| match value {
        Value::Map(map) => map.get(key),
        _ => None,
    })
}

pub(super) fn segments(path: &DottedPath) -> Vec<String> {
    path.as_str().split('.').map(str::to_owned).collect()
}

/// `segments` as a meros path: bare keys, others quoted.
fn path_text(segments: &[String]) -> String {
    segments
        .iter()
        .map(|segment| {
            let bare = !segment.is_empty()
                && segment
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'));
            if bare {
                segment.clone()
            } else {
                serde_json::Value::String(segment.clone()).to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(".")
}

pub(super) fn meros_path(segments: &[String]) -> Result<meros::Path, InstallError> {
    meros::Path::parse(&path_text(segments)).map_err(|error| meros_error(&error))
}

fn format_of(path: &Path) -> StructuredFormat {
    match path.extension().and_then(|extension| extension.to_str()) {
        Some("toml") => StructuredFormat::Toml,
        Some("yml" | "yaml") => StructuredFormat::Yaml,
        _ => StructuredFormat::Json,
    }
}

/// A rendered config file's value.
fn parse(format: StructuredFormat, bytes: &[u8]) -> Result<Value, String> {
    match format {
        StructuredFormat::Json => serde_json::from_slice::<serde_json::Value>(bytes)
            .map(|value| from_json(&value))
            .map_err(|error| error.to_string()),
        StructuredFormat::Yaml => serde_norway::from_slice::<serde_json::Value>(bytes)
            .map(|value| from_json(&value))
            .map_err(|error| error.to_string()),
        StructuredFormat::Toml => std::str::from_utf8(bytes)
            .map_err(|error| error.to_string())
            .and_then(|text| toml::from_str::<toml::Table>(text).map_err(|error| error.to_string()))
            .map(|table| from_toml(&toml::Value::Table(table))),
    }
}

/// A document a plan writes, as its schema validates it; none when it does
/// not parse as plain JSON, TOML or YAML.
pub(super) fn document(format: StructuredFormat, bytes: &[u8]) -> Option<serde_json::Value> {
    match format {
        StructuredFormat::Json => serde_json::from_slice(bytes).ok(),
        StructuredFormat::Yaml => serde_norway::from_slice(bytes).ok(),
        StructuredFormat::Toml => toml::from_str(std::str::from_utf8(bytes).ok()?).ok(),
    }
}

fn from_json(value: &serde_json::Value) -> Value {
    match value {
        serde_json::Value::Null => Value::Null,
        serde_json::Value::Bool(flag) => Value::Boolean(*flag),
        serde_json::Value::Number(number) => match (number.as_i64(), number.as_f64()) {
            (Some(integer), _) => Value::Integer(integer),
            (None, Some(float)) if !number.is_u64() => Value::Float(float),
            _ => Value::BigInteger(number.to_string()),
        },
        serde_json::Value::String(text) => Value::String(text.clone()),
        serde_json::Value::Array(items) => Value::List(items.iter().map(from_json).collect()),
        serde_json::Value::Object(map) => Value::Map(
            map.iter()
                .map(|(key, value)| (key.clone(), from_json(value)))
                .collect(),
        ),
    }
}

fn from_toml(value: &toml::Value) -> Value {
    match value {
        toml::Value::String(text) => Value::String(text.clone()),
        toml::Value::Integer(integer) => Value::Integer(*integer),
        toml::Value::Float(float) => Value::Float(*float),
        toml::Value::Boolean(flag) => Value::Boolean(*flag),
        toml::Value::Datetime(datetime) => {
            let text = datetime.to_string();
            meros::Datetime::parse(&text).map_or(Value::String(text), Value::Datetime)
        }
        toml::Value::Array(items) => Value::List(items.iter().map(from_toml).collect()),
        toml::Value::Table(table) => Value::Map(
            table
                .iter()
                .map(|(key, value)| (key.clone(), from_toml(value)))
                .collect(),
        ),
    }
}
