//! The one-time migration of henia-go's `.units` records to meros records
//! (design.md, Install migration).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use meros::{Declaration, Identity, Policy, Record, Schema, Target, UnitKey};
use serde::Deserialize;

use super::{
    AbsPath, ConfigTargetRead, GoUnitId, InstallError, InstallRecord, Migration, Units,
    meros_error, read_optional, read_target, records, units,
};
use crate::host::Host;
use crate::name::{DottedPath, Sha256};
use crate::profile::{EntryIdentity, HarnessConfig, StructuredFormat};

/// Migrates every units file of `record`'s sets in memory: adopts each
/// unit whose value henia-go would hash as it recorded into the set's meros
/// records, merging the report of a file several sets record. Returns the
/// report and the units files [`retire`] renames once the record is written.
///
/// # Errors
///
/// When a file or record cannot be read, or meros fails.
pub(super) fn migrate(
    host: &impl Host,
    config: &HarnessConfig,
    record: &mut InstallRecord,
) -> Result<(BTreeMap<AbsPath, Migration>, Vec<PathBuf>), InstallError> {
    let dir = record.location.dir();
    let harness = record.harness.as_str().to_owned();
    let sets = record
        .active
        .iter_mut()
        .map(|set| (harness.clone(), set))
        .chain(
            record
                .parked
                .iter_mut()
                .map(|(key, set)| (format!("{harness}@{key}"), set)),
        );
    let mut migrated: BTreeMap<AbsPath, Migration> = BTreeMap::new();
    let mut units_files = Vec::new();
    for (stem, set) in sets {
        let Units::Legacy(legacy) = &set.units else {
            continue;
        };
        let mut meros = records::read_meros(host, &dir, &stem)?.unwrap_or_default();
        for (file, units) in legacy {
            let existing = meros.remove(file).unwrap_or_default();
            let (adopted, migration) = adopt(host, config, file, units, existing)?;
            if !adopted.entries.is_empty() {
                meros.insert(file.clone(), adopted);
            }
            migrated.entry(file.clone()).or_default().merge(migration);
        }
        set.units = if meros.is_empty() {
            Units::None
        } else {
            Units::Meros(meros)
        };
        units_files.push(dir.join(format!("{stem}.units.json")));
    }
    Ok((migrated, units_files))
}

/// Renames each migrated units file `.units.json.migrated`.
///
/// # Errors
///
/// When a rename fails.
pub(super) fn retire(host: &impl Host, units_files: &[PathBuf]) -> Result<(), InstallError> {
    for file in units_files {
        let mut renamed = file.clone().into_os_string();
        renamed.push(".migrated");
        host.rename(file, Path::new(&renamed))?;
    }
    Ok(())
}

impl Migration {
    fn merge(&mut self, other: Self) {
        for key in other.adopted {
            if !self.adopted.contains(&key) {
                self.adopted.push(key);
            }
        }
        for id in other.user_owned {
            if !self.user_owned.contains(&id) {
                self.user_owned.push(id);
            }
        }
    }
}

/// A henia-go unit id: `{"path":[…],"elem":true}`, with `#<hex hash>` after
/// an element's.
#[derive(Deserialize)]
struct GoUnit {
    path: Vec<String>,
    #[serde(default)]
    elem: bool,
}

impl GoUnit {
    fn parse(id: &GoUnitId) -> Option<Self> {
        let head = match id.0.rsplit_once('#') {
            Some((head, hash)) if hash.bytes().all(|byte| byte.is_ascii_hexdigit()) => head,
            _ => id.0.as_str(),
        };
        serde_json::from_str(head).ok()
    }
}

/// One recorded unit with its meros key text.
struct Recorded<'a> {
    id: &'a GoUnitId,
    hash: &'a Sha256,
    unit: GoUnit,
    key: String,
}

/// Adopts the units of `file` henia-go recorded in `units` over `record`.
fn adopt(
    host: &impl Host,
    config: &HarnessConfig,
    file: &AbsPath,
    units: &BTreeMap<GoUnitId, Sha256>,
    record: Record,
) -> Result<(Record, Migration), InstallError> {
    let (format, entries) = units::profiled(config, file);
    let recorded: Vec<Recorded<'_>> = units
        .iter()
        .filter_map(|(id, hash)| {
            let unit = GoUnit::parse(id)?;
            let key = units::meros_path(&unit.path).ok()?.to_string();
            Some(Recorded {
                id,
                hash,
                unit,
                key,
            })
        })
        .collect();
    let target = adopting(file, format, entries, &recorded, record.clone())?;
    let user_owned = |adopted: &BTreeSet<&GoUnitId>| -> Vec<GoUnitId> {
        units
            .keys()
            .filter(|id| !adopted.contains(id))
            .cloned()
            .collect()
    };
    let (ConfigTargetRead::Read(snapshot), Some(bytes)) =
        (read_target(target), read_optional(host, file.as_path())?)
    else {
        let migration = Migration {
            adopted: Vec::new(),
            user_owned: user_owned(&BTreeSet::new()),
        };
        return Ok((record, migration));
    };
    let document = decode(format, &bytes);
    let mut unprojectable = BTreeSet::new();
    loop {
        let mut adopted = Vec::new();
        let mut ids = BTreeSet::new();
        let result = meros::adopt(&snapshot, file.as_path(), |key, value| {
            if unprojectable.contains(key) {
                return None;
            }
            let id = held(format, &bytes, document.as_ref(), &recorded, key, value)?;
            ids.insert(id);
            adopted.push(key.clone());
            Some(Policy::Enforce)
        });
        match result {
            Ok(record) => {
                let user_owned = user_owned(&ids);
                return Ok((
                    record,
                    Migration {
                        adopted,
                        user_owned,
                    },
                ));
            }
            Err(meros::AdoptError::Unprojectable { unit, .. }) => {
                unprojectable.insert(unit);
            }
            Err(error) => return Err(meros_error(&error)),
        }
    }
}

/// The target adopting `recorded` over `record`: each entries path of the
/// profile file keyed by its declared field, else shaped as henia-go's units
/// below it, and each other unit declared.
fn adopting(
    file: &AbsPath,
    format: StructuredFormat,
    entries: Option<&BTreeMap<DottedPath, EntryIdentity>>,
    recorded: &[Recorded<'_>],
    record: Record,
) -> Result<Target, InstallError> {
    let mut schema = Vec::new();
    for (entry, identity) in entries.into_iter().flatten() {
        let path = units::segments(entry);
        let below = |unit: &GoUnit| unit.path.len() > path.len() && unit.path.starts_with(&path);
        let identity = match identity {
            EntryIdentity::Keyed(field) => Identity::Keyed(field.as_str().to_owned()),
            EntryIdentity::ByShape
                if recorded
                    .iter()
                    .any(|unit| unit.unit.elem && unit.unit.path == path) =>
            {
                Identity::Set
            }
            EntryIdentity::ByShape if recorded.iter().any(|unit| below(&unit.unit)) => {
                Identity::Members
            }
            EntryIdentity::ByShape => continue,
        };
        schema.push((path, identity));
    }
    // meros visits a unit outside every container only where it is declared;
    // adoption reads the current value, so any value declares it.
    let declaration: Declaration = recorded
        .iter()
        .filter(|unit| {
            !unit.unit.elem
                && !schema
                    .iter()
                    .any(|(container, _)| unit.unit.path.starts_with(container))
        })
        .filter_map(|unit| {
            let path = units::meros_path(&unit.unit.path).ok()?;
            Some((path, meros::Value::Boolean(true), Policy::Enforce))
        })
        .collect();
    let schema = schema
        .into_iter()
        .map(|(path, identity)| Ok((units::meros_path(&path)?, identity)))
        .collect::<Result<Schema, InstallError>>()?;
    Ok(Target {
        file: file.as_path().to_owned(),
        format: units::meros_format(format),
        schema,
        declaration,
        record,
    })
}

/// The recorded unit `key` is when its current value hashes as henia-go
/// recorded: a value by its path, an element by its value among the
/// elements at its path.
fn held<'a>(
    format: StructuredFormat,
    bytes: &[u8],
    document: Option<&Go>,
    recorded: &[Recorded<'a>],
    key: &UnitKey,
    value: &meros::Value,
) -> Option<&'a GoUnitId> {
    if let Some(unit) = recorded
        .iter()
        .find(|unit| !unit.unit.elem && unit.key == key.as_str())
    {
        let path: Vec<&str> = unit.unit.path.iter().map(String::as_str).collect();
        return (go_hash(format, bytes, &path).as_ref() == Some(unit.hash)).then_some(unit.id);
    }
    let hash = from_meros(value).hash();
    let unit = recorded.iter().find(|unit| {
        unit.unit.elem && *unit.hash == hash && key.as_str().starts_with(&format!("{}[", unit.key))
    })?;
    let Some(Go::List(items)) = document?.at(&unit.unit.path) else {
        return None;
    };
    items
        .iter()
        .any(|item| item.hash() == hash)
        .then_some(unit.id)
}

/// The hash henia-go's `hash()` gives the value at `path` in `document`
/// decoded as henia-go's `Decode` did; none when the document does not
/// decode or holds no value there.
pub(super) fn go_hash(format: StructuredFormat, document: &[u8], path: &[&str]) -> Option<Sha256> {
    decode(format, document)?.at(path).map(Go::hash)
}

/// A value as henia-go's decoders give it to `json.Marshal`.
#[derive(Debug, Clone, PartialEq)]
enum Go {
    Null,
    Bool(bool),
    /// The number's marshalled text.
    Number(String),
    String(String),
    List(Vec<Go>),
    Map(BTreeMap<String, Go>),
    /// A value `json.Marshal` fails on: NaN, an infinity, a map without
    /// string keys.
    Unencodable,
}

impl Go {
    fn at<S: AsRef<str>>(&self, path: &[S]) -> Option<&Self> {
        path.iter().try_fold(self, |value, key| match value {
            Self::Map(map) => map.get(key.as_ref()),
            _ => None,
        })
    }

    /// henia-go's `hash()`: the sha256 of `json.Marshal`'s bytes, empty when
    /// it fails.
    fn hash(&self) -> Sha256 {
        let mut text = String::new();
        let marshalled = self.marshal(&mut text).is_some();
        Sha256::of(if marshalled { text.as_bytes() } else { b"" })
    }

    /// `json.Marshal`: sorted map keys, HTML-escaped strings.
    fn marshal(&self, out: &mut String) -> Option<()> {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(flag) => out.push_str(if *flag { "true" } else { "false" }),
            Self::Number(text) => out.push_str(text),
            Self::String(text) => marshal_string(text, out),
            Self::List(items) => {
                out.push('[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    item.marshal(out)?;
                }
                out.push(']');
            }
            Self::Map(map) => {
                out.push('{');
                for (index, (key, value)) in map.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    marshal_string(key, out);
                    out.push(':');
                    value.marshal(out)?;
                }
                out.push('}');
            }
            Self::Unencodable => return None,
        }
        Some(())
    }
}

fn marshal_string(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0'..='\u{1f}' | '<' | '>' | '&' | '\u{2028}' | '\u{2029}' => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// `json.Marshal`'s float64 text: shortest digits, exponent form below
/// 1e-6 and from 1e21.
fn float(value: f64) -> Go {
    if !value.is_finite() {
        return Go::Unencodable;
    }
    let abs = value.abs();
    let text = if abs != 0.0 && !(1e-6..1e21).contains(&abs) {
        let text = format!("{value:e}");
        match text.split_once('e') {
            Some((mantissa, exponent)) if !exponent.starts_with('-') => {
                format!("{mantissa}e+{exponent}")
            }
            _ => text,
        }
    } else {
        format!("{value}")
    };
    Go::Number(text)
}

/// The document as henia-go's `Decode` gave it; none when it does not
/// decode to a map.
fn decode(format: StructuredFormat, bytes: &[u8]) -> Option<Go> {
    let document = match format {
        StructuredFormat::Json => JsonText {
            text: std::str::from_utf8(bytes).ok()?,
            at: 0,
        }
        .value()?,
        StructuredFormat::Toml => {
            let text = std::str::from_utf8(bytes).ok()?;
            toml_table(toml::de::DeTable::parse(text).ok()?.get_ref(), text)?
        }
        // shortcut: YAML scalars resolve as serde_norway does, not yaml.v3; port yaml.v3's resolver if a migrated YAML unit is wrongly user-owned.
        StructuredFormat::Yaml => from_yaml(&serde_norway::from_slice(bytes).ok()?),
    };
    matches!(document, Go::Map(_)).then_some(document)
}

/// JSON decoded with `UseNumber`: numbers keep their text.
struct JsonText<'a> {
    text: &'a str,
    at: usize,
}

impl JsonText<'_> {
    fn value(&mut self) -> Option<Go> {
        self.space();
        match *self.text.as_bytes().get(self.at)? {
            b'{' => {
                self.at += 1;
                let mut map = BTreeMap::new();
                if !self.close(b'}') {
                    loop {
                        self.space();
                        let key = self.string()?;
                        self.space();
                        self.expect(b':')?;
                        map.insert(key, self.value()?);
                        if self.close(b'}') {
                            break;
                        }
                        self.expect(b',')?;
                    }
                }
                Some(Go::Map(map))
            }
            b'[' => {
                self.at += 1;
                let mut items = Vec::new();
                if !self.close(b']') {
                    loop {
                        items.push(self.value()?);
                        if self.close(b']') {
                            break;
                        }
                        self.expect(b',')?;
                    }
                }
                Some(Go::List(items))
            }
            b'"' => self.string().map(Go::String),
            _ => {
                let rest = &self.text[self.at..];
                let end = rest
                    .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')))
                    .unwrap_or(rest.len());
                let token = &rest[..end];
                self.at += end;
                match token {
                    "true" => Some(Go::Bool(true)),
                    "false" => Some(Go::Bool(false)),
                    "null" => Some(Go::Null),
                    _ => serde_json::from_str::<serde_json::Number>(token)
                        .ok()
                        .map(|_| Go::Number(token.to_owned())),
                }
            }
        }
    }

    fn string(&mut self) -> Option<String> {
        let bytes = self.text.as_bytes();
        if bytes.get(self.at) != Some(&b'"') {
            return None;
        }
        let mut end = self.at + 1;
        loop {
            match bytes.get(end)? {
                b'\\' => end += 2,
                b'"' => break,
                _ => end += 1,
            }
        }
        let text = serde_json::from_str(self.text.get(self.at..=end)?).ok();
        self.at = end + 1;
        text
    }

    fn space(&mut self) {
        let rest = &self.text[self.at..];
        self.at += rest.len() - rest.trim_start_matches([' ', '\t', '\n', '\r']).len();
    }

    /// Consumes `byte` after whitespace when it is next.
    fn close(&mut self, byte: u8) -> bool {
        self.space();
        let next = self.text.as_bytes().get(self.at) == Some(&byte);
        if next {
            self.at += 1;
        }
        next
    }

    fn expect(&mut self, byte: u8) -> Option<()> {
        self.close(byte).then_some(())
    }
}

fn toml_table(table: &toml::de::DeTable<'_>, text: &str) -> Option<Go> {
    table
        .iter()
        .map(|(key, value)| Some((key.get_ref().to_string(), toml_value(value, text)?)))
        .collect::<Option<_>>()
        .map(Go::Map)
}

/// A value as go-toml decodes it: int64, float64, `time.Time` for an
/// offset datetime and `LocalDate`, `LocalTime` or `LocalDateTime` else.
fn toml_value(value: &toml::Spanned<toml::de::DeValue<'_>>, text: &str) -> Option<Go> {
    use toml::de::DeValue;
    Some(match value.get_ref() {
        DeValue::String(text) => Go::String(text.to_string()),
        DeValue::Integer(integer) => Go::Number(
            i64::from_str_radix(integer.as_str(), integer.radix())
                .ok()?
                .to_string(),
        ),
        DeValue::Float(number) => float(number.as_str().parse().ok()?),
        DeValue::Boolean(flag) => Go::Bool(*flag),
        DeValue::Datetime(datetime) => datetime_text(datetime, text.get(value.span())?)?,
        DeValue::Array(items) => Go::List(
            items
                .iter()
                .map(|item| toml_value(item, text))
                .collect::<Option<_>>()?,
        ),
        DeValue::Table(table) => toml_table(table, text)?,
    })
}

/// The text `json.Marshal` gives a go-toml datetime written as `raw`: a
/// `time.Time` in RFC 3339 with nanoseconds and its zeros trimmed, a local
/// time with the fraction digits it was written with, up to nine.
fn datetime_text(datetime: &toml::value::Datetime, raw: &str) -> Option<Go> {
    use toml::value::Offset;
    let fraction = raw.split_once('.').map_or("", |(_, rest)| {
        let end = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        &rest[..end.min(9)]
    });
    let dotted = |fraction: &str| {
        if fraction.is_empty() {
            String::new()
        } else {
            format!(".{fraction}")
        }
    };
    let date = datetime
        .date
        .map(|date| format!("{:04}-{:02}-{:02}", date.year, date.month, date.day));
    let clock = match datetime.time {
        Some(time) => Some(format!(
            "{:02}:{:02}:{:02}",
            time.hour, time.minute, time.second?
        )),
        None => None,
    };
    let text = match (date, clock, datetime.offset) {
        (Some(date), Some(clock), Some(offset)) => {
            let zone = match offset {
                Offset::Z | Offset::Custom { minutes: 0 } => "Z".to_owned(),
                Offset::Custom { minutes } => format!(
                    "{}{:02}:{:02}",
                    if minutes < 0 { '-' } else { '+' },
                    minutes.unsigned_abs() / 60,
                    minutes.unsigned_abs() % 60
                ),
            };
            format!(
                "{date}T{clock}{}{zone}",
                dotted(fraction.trim_end_matches('0'))
            )
        }
        (Some(date), Some(clock), None) => format!("{date}T{clock}{}", dotted(fraction)),
        (Some(date), None, None) => date,
        (None, Some(clock), None) => format!("{clock}{}", dotted(fraction)),
        _ => return None,
    };
    Some(Go::String(text))
}

fn from_yaml(value: &serde_norway::Value) -> Go {
    use serde_norway::Value;
    match value {
        Value::Null => Go::Null,
        Value::Bool(flag) => Go::Bool(*flag),
        Value::Number(number) => match (number.as_i64(), number.as_u64(), number.as_f64()) {
            (Some(integer), _, _) => Go::Number(integer.to_string()),
            (None, Some(integer), _) => Go::Number(integer.to_string()),
            (None, None, Some(number)) => float(number),
            (None, None, None) => Go::Unencodable,
        },
        Value::String(text) => Go::String(text.clone()),
        Value::Sequence(items) => Go::List(items.iter().map(from_yaml).collect()),
        Value::Mapping(map) => map
            .iter()
            .map(|(key, value)| match key {
                Value::String(key) => Some((key.clone(), from_yaml(value))),
                _ => None,
            })
            .collect::<Option<_>>()
            .map_or(Go::Unencodable, Go::Map),
        Value::Tagged(tagged) => from_yaml(&tagged.value),
    }
}

/// A meros value as henia-go would have decoded it; a float or datetime
/// keeps meros's text, so an element is also checked against the
/// document's elements.
fn from_meros(value: &meros::Value) -> Go {
    use meros::Value;
    match value {
        Value::Map(map) => Go::Map(
            map.iter()
                .map(|(key, value)| (key.clone(), from_meros(value)))
                .collect(),
        ),
        Value::List(items) => Go::List(items.iter().map(from_meros).collect()),
        Value::String(text) => Go::String(text.clone()),
        Value::Integer(integer) => Go::Number(integer.to_string()),
        Value::BigInteger(text) => Go::Number(text.clone()),
        Value::Float(number) => float(*number),
        Value::Boolean(flag) => Go::Bool(*flag),
        Value::Datetime(datetime) => datetime
            .as_str()
            .parse()
            .ok()
            .and_then(|parsed| datetime_text(&parsed, datetime.as_str()))
            .unwrap_or(Go::Unencodable),
        Value::Null => Go::Null,
    }
}
