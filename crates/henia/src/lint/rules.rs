//! Compiling henia's lint layer, the satz std modules, custom modules and
//! inline rules into one satz plan, with henia-go's error texts.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use satz::lint::{
    CompileError, Config, InlineRule, Labels, Layer, ModuleFile, Plan, RuleConfig, RuleMeta,
    Settings, Spec,
};
use satz::query::{ParamKind, Query, Schema, Table, Value};
use serde_json::Value as Json;

use super::wire::InlineRuleToml;
use super::{LintError, LintSettings, Module, SemanticLint, StageDecl, StageKind};
use crate::component::DiagnosticId;
use crate::name::RuleId;

/// The frontmatter key a document turns rules off with.
pub(super) const DISABLE_KEY: &str = "henia.lint.disable";

/// The label inline rules and their errors carry.
const INLINE: &str = "henia.toml";

/// henia's own lint modules, the `henia` layer.
const HENIA: [(&str, &str); 5] = [
    ("duplicates.md", include_str!("../../std/duplicates.md")),
    ("metadata.md", include_str!("../../std/metadata.md")),
    ("references.md", include_str!("../../std/references.md")),
    ("slots.md", include_str!("../../std/slots.md")),
    ("structure.md", include_str!("../../std/structure.md")),
];

/// The stage of each satz std rule, whose modules declare none.
const STD_STAGES: [(&str, StageKind); 5] = [
    ("outdated-reference", StageKind::Rendered),
    ("duplicate-heading", StageKind::Rendered),
    ("duplicate-content", StageKind::Source),
    ("similar-content", StageKind::Source),
    ("semantic-content", StageKind::Source),
];

/// The ids of the checks lint runs outside the rule plan.
pub(super) const CONFIG_CHECKS: [&str; 5] = [
    "mcp-transport",
    "mcp-header",
    "config-invalid",
    "config-schema",
    "config-unused",
];

/// The component diagnostic ids `[lint] disable` accepts.
const COMPONENT_CHECKS: [DiagnosticId; 21] = [
    DiagnosticId::UnknownComponent,
    DiagnosticId::MissingAttribute,
    DiagnosticId::UnknownAttribute,
    DiagnosticId::InvalidAttribute,
    DiagnosticId::InvalidBody,
    DiagnosticId::DisallowedChild,
    DiagnosticId::WrongForm,
    DiagnosticId::InvalidTemplate,
    DiagnosticId::UnknownField,
    DiagnosticId::UnusedComponent,
    DiagnosticId::InvalidMarkup,
    DiagnosticId::MissingInclude,
    DiagnosticId::InvalidInclude,
    DiagnosticId::UnknownTarget,
    DiagnosticId::UnknownVariable,
    DiagnosticId::ComponentCycle,
    DiagnosticId::IncludeCycle,
    DiagnosticId::RemovedComposition,
    DiagnosticId::DuplicateAttribute,
    DiagnosticId::UnclosedDirective,
    DiagnosticId::InvalidComponent,
];

/// The node types and keys lint rules read: the corpus's, slot facts and
/// the link checks lint adds.
pub(super) fn schema() -> Schema {
    let mut spec = crate::library::spec();
    spec.types.push(satz::query::TypeSpec::new(
        "slot",
        [
            "role", "slot", "type", "provided", "found", "section", "error", "priority", "external",
        ],
    ));
    let keys = [
        (
            "link",
            &[
                "exists", "valid", "anchored", "problem", "ref", "name", "artifact",
            ][..],
        ),
        (
            "image",
            &["dest", "exists", "valid", "anchored", "problem"][..],
        ),
        ("reference", &["artifact"][..]),
    ];
    for (kind, added) in keys {
        spec.keys
            .entry(kind.to_owned())
            .or_default()
            .extend(added.iter().map(|key| (*key).to_owned()));
    }
    Schema::new(spec).unwrap_or_else(|_| unreachable!("the lint schema extends core types only"))
}

impl Module {
    /// The module at `path` below its lint directory, as `team/headings.md`
    /// names the module `team/headings`.
    ///
    /// # Errors
    ///
    /// When `path` names no Markdown file.
    pub fn parse(path: &std::path::Path, text: &str) -> Result<Self, LintError> {
        let segments: Option<Vec<&str>> = path.iter().map(std::ffi::OsStr::to_str).collect();
        let joined = segments
            .map(|segments| segments.join("/"))
            .filter(|joined| {
                joined
                    .strip_suffix(".md")
                    .is_some_and(|stem| !stem.is_empty() && !stem.ends_with('/'))
            });
        let Some(joined) = joined else {
            return Err(LintError::Rules(format!(
                "lint module {} is not a Markdown file",
                path.display()
            )));
        };
        Ok(Self {
            path: joined,
            text: text.to_owned(),
            file: None,
        })
    }

    /// The module, read from `file`, which `lint test` names it by.
    #[must_use]
    pub fn read_from(self, file: PathBuf) -> Self {
        Self {
            file: Some(file),
            ..self
        }
    }
}

/// The rules a lint run applies.
#[derive(Debug, Clone)]
pub struct RuleSet {
    plan: Plan,
    stages: BTreeMap<RuleId, StageDecl>,
    disabled: BTreeSet<String>,
    semantic: bool,
    files: BTreeMap<String, PathBuf>,
}

impl RuleSet {
    /// Compiles satz's std modules, henia's, `modules` and the inline rules
    /// of `settings`, with its rule config and disabled rules applied.
    ///
    /// # Errors
    ///
    /// When a module or inline rule does not compile, or the config names a
    /// rule, param or table that does not exist or gives a value of the
    /// wrong type.
    pub fn new(modules: Vec<Module>, settings: &LintSettings) -> Result<Self, LintError> {
        let schema = schema();
        let rules = settings
            .rules
            .iter()
            .map(|rule| inline(rule, &schema))
            .collect::<Result<Vec<_>, _>>()?;
        let config = settings
            .config
            .iter()
            .map(|(id, values)| rule_config(id, values))
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        let henia = Layer::from_files(
            Some("henia".to_owned()),
            HENIA
                .iter()
                .map(|(path, text)| ModuleFile::new(*path, *text))
                .collect(),
        )
        .map_err(|error| LintError::Rules(error.to_string()))?;
        let files = modules
            .iter()
            .filter_map(|module| {
                let id = module.path.strip_suffix(".md")?.to_owned();
                Some((id, module.file.clone()?))
            })
            .collect();
        let custom = Layer::from_files(
            None,
            modules
                .into_iter()
                .map(|module| ModuleFile::new(module.path, module.text))
                .collect(),
        )
        .map_err(|error| LintError::Rules(error.to_string()))?;
        let semantic = settings.semantic.lint() == SemanticLint::Enabled;
        let mut spec = Spec::default();
        spec.schema = schema;
        spec.meta_keys = BTreeSet::from(["stage".to_owned()]);
        spec.labels = labels();
        let mut satz_settings = Settings::default();
        satz_settings.rules = rules;
        satz_settings.config = config;
        DISABLE_KEY.clone_into(&mut satz_settings.disable_key);
        satz_settings.semantic = semantic;
        let compiled = Config::new(vec![henia, custom], spec, satz_settings)
            .map_err(|error| LintError::Rules(error.to_string()))?;
        let plan = Plan::compile(&compiled).map_err(|error| compile_error(&error, settings))?;
        let stages = plan
            .rules()
            .iter()
            .map(|rule| Ok((rule.id.clone(), stage(rule)?)))
            .collect::<Result<_, LintError>>()?;
        let mut known: Vec<&str> = plan.rules().iter().map(|rule| rule.id.as_str()).collect();
        known.extend(checks());
        for id in &settings.disable {
            if !known.contains(&id.as_str()) {
                return Err(LintError::Rules(format!(
                    "unknown lint rule {id:?}; {}",
                    suggest(id, &known)
                )));
            }
        }
        Ok(Self {
            plan,
            stages,
            disabled: settings.disable.iter().cloned().collect(),
            semantic,
            files,
        })
    }

    /// The compiled plan.
    pub(super) fn plan(&self) -> &Plan {
        &self.plan
    }

    /// The file of the module `id`, else the id.
    pub(super) fn file(&self, id: &str) -> String {
        self.files
            .get(id)
            .map_or_else(|| id.to_owned(), |file| file.display().to_string())
    }

    /// Whether the rule or check `id` is disabled.
    pub(super) fn disabled(&self, id: &str) -> bool {
        self.disabled.contains(id)
    }

    /// Whether semantic rules run.
    pub(super) fn semantic(&self) -> bool {
        self.semantic
    }

    /// The stage the rule `id` declares.
    pub(super) fn stage(&self, id: &RuleId) -> StageDecl {
        self.stages
            .get(id)
            .copied()
            .unwrap_or(StageDecl::Declared(StageKind::Source))
    }

    /// The enabled rules that run at `kind`; rules without a stage run at
    /// the source stage.
    pub(super) fn at(&self, kind: StageKind) -> BTreeSet<RuleId> {
        self.stages
            .iter()
            .filter(|(id, stage)| {
                let runs = match stage {
                    StageDecl::Declared(declared) => *declared,
                    StageDecl::Undeclared => StageKind::Source,
                };
                runs == kind && !self.disabled(id.as_str())
            })
            .map(|(id, _)| id.clone())
            .collect()
    }
}

fn labels() -> Labels {
    let mut labels = Labels::default();
    INLINE.clone_into(&mut labels.inline);
    labels
}

/// The ids `[lint] disable` accepts beyond the plan's rules.
fn checks<'a>() -> impl Iterator<Item = &'a str> {
    COMPONENT_CHECKS
        .iter()
        .map(|id| -> &'a str { id.as_str() })
        .chain(CONFIG_CHECKS.iter().map(|id| -> &'a str { id }))
        .chain([super::deprecated::RULE])
}

/// The stage `rule` declares, the std table's for a satz std rule, or the
/// source stage of an inline rule.
fn stage(rule: &RuleMeta) -> Result<StageDecl, LintError> {
    if rule.module == INLINE {
        return Ok(StageDecl::Declared(StageKind::Source));
    }
    let Some(declared) = rule.meta.get("stage") else {
        let std = STD_STAGES
            .iter()
            .find(|(id, _)| rule.module.starts_with("std/") && *id == rule.id.as_str());
        return Ok(std.map_or(StageDecl::Undeclared, |(_, kind)| {
            StageDecl::Declared(*kind)
        }));
    };
    let kind = match declared.as_str() {
        "source" => StageKind::Source,
        "expanded" => StageKind::Expanded,
        "rendered" => StageKind::Rendered,
        other => {
            return Err(LintError::Rules(format!(
                "{}: stage of rule {} must be source, expanded, rendered, not {other}",
                rule.module, rule.id
            )));
        }
    };
    Ok(StageDecl::Declared(kind))
}

/// A `[[lint.rules]]` entry as a satz inline rule, its params checked
/// against its query.
fn inline(rule: &InlineRuleToml, schema: &Schema) -> Result<InlineRule, LintError> {
    let invalid = |message: String| LintError::Rules(message);
    let id = rule.id.clone().unwrap_or_default();
    let origin = format!("lint.rules.{id}");
    let parsed: RuleId = id
        .parse()
        .map_err(|_| invalid(format!("{origin}: invalid rule id {id:?}")))?;
    let query = rule.query.clone().unwrap_or_default();
    let mut satz = InlineRule::new(
        parsed,
        query.clone(),
        rule.message.clone().unwrap_or_default(),
    );
    satz.severity = match rule.severity.as_deref() {
        None | Some("") => None,
        Some(text) => Some(text.parse().map_err(|_| {
            invalid(format!(
                "{origin}.severity must be warning or error, not {text}"
            ))
        })?),
    };
    satz.at.clone_from(&rule.at);
    satz.related.clone_from(&rule.related);
    for (key, raw) in rule.params.iter().flatten() {
        satz.params.insert(
            key.clone(),
            param(raw).ok_or_else(|| {
                invalid(format!(
                    "{origin}: param {key} must be a number, string or boolean"
                ))
            })?,
        );
    }
    for (key, raw) in rule.data.iter().flatten() {
        satz.data.insert(
            key.clone(),
            table(raw).ok_or_else(|| {
                invalid(format!("{origin}: data {key}: must be a table or a list"))
            })?,
        );
    }
    if let Ok(read) = Query::read(&query, schema, None) {
        for (name, kind) in read.params() {
            match satz.params.get(name) {
                None => {
                    return Err(invalid(format!(
                        "lint rule {id} uses ${name}, which {INLINE} does not define under params"
                    )));
                }
                Some(Value::Text(text))
                    if *kind == ParamKind::Number && text.parse::<f64>().is_err() =>
                {
                    return Err(invalid(format!(
                        "lint rule {id} compares ${name} as a number, but it is {text:?}"
                    )));
                }
                Some(_) => {}
            }
        }
    }
    Ok(satz)
}

/// A `[lint.config.<id>]` table as satz rule config.
fn rule_config(
    id: &str,
    values: &BTreeMap<String, Json>,
) -> Result<(RuleId, RuleConfig), LintError> {
    let origin = format!("lint.config.{id}");
    let rule: RuleId = id
        .parse()
        .map_err(|_| LintError::Rules(format!("{origin}: no lint rule {id:?}")))?;
    let mut config = RuleConfig::default();
    for (key, raw) in values {
        if key == "severity" {
            config.severity = Some(raw.as_str().and_then(|text| text.parse().ok()).ok_or_else(
                || {
                    LintError::Rules(format!(
                        "{origin}.severity must be warning or error, not {}",
                        shown(raw)
                    ))
                },
            )?);
        } else if let Some(value) = param(raw) {
            config.params.insert(key.clone(), value);
        } else if let Some(table) = table(raw) {
            config.data.insert(key.clone(), table);
        } else {
            return Err(LintError::Rules(format!(
                "{origin}.{key}: must be a table or a list"
            )));
        }
    }
    Ok((rule, config))
}

/// A scalar as a param value: a number, or text.
fn param(raw: &Json) -> Option<Value> {
    match raw {
        Json::Number(number) => number.as_f64().map(Value::Number),
        Json::String(text) => Some(Value::Text(text.clone())),
        Json::Bool(flag) => Some(Value::Text(flag.to_string())),
        Json::Null | Json::Array(_) | Json::Object(_) => None,
    }
}

/// A table or list as a data table of texts.
fn table(raw: &Json) -> Option<Table> {
    match raw {
        Json::Object(rows) => Some(Table::Map(
            rows.iter()
                .map(|(key, value)| (key.clone(), shown(value)))
                .collect(),
        )),
        Json::Array(rows) => Some(Table::List(rows.iter().map(shown).collect())),
        Json::Null | Json::Bool(_) | Json::Number(_) | Json::String(_) => None,
    }
}

/// A value as Go's `fmt.Sprint` prints it.
fn shown(raw: &Json) -> String {
    match raw {
        Json::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// The error of a plan that does not compile, in henia-go's words where the
/// config caused it.
fn compile_error(error: &CompileError, settings: &LintSettings) -> LintError {
    let raw = |rule: &RuleId, key: &str| {
        settings
            .config
            .get(rule.as_str())
            .and_then(|values| values.get(key))
    };
    let message = match error {
        CompileError::DuplicateRule {
            rule,
            first,
            second,
        } => format!(
            "lint rule {rule} is defined in {first} and {second}; rule ids are unique, so disable one or rename it"
        ),
        CompileError::UnknownRule { rule, hint } => {
            format!(
                "lint.config.{rule}: no lint rule {:?}; {hint}",
                rule.as_str()
            )
        }
        CompileError::UnknownSetting { rule, key, hint } => {
            format!("lint.config.{rule}: {rule} has no param or data {key:?}; {hint}")
        }
        CompileError::ParamType {
            rule,
            param,
            expected,
        } if raw(rule, param).is_some() => {
            let value = raw(rule, param).map_or_default(shown);
            match expected {
                ParamKind::Number => {
                    format!("lint.config.{rule}.{param}: {value:?} is not a number")
                }
                ParamKind::Text => format!("lint.config.{rule}.{param}: {value} is not text"),
            }
        }
        CompileError::TableShape {
            rule,
            table,
            expected,
        } if raw(rule, table).is_some() => match raw(rule, table) {
            Some(Json::Object(_) | Json::Array(_)) => {
                format!("lint.config.{rule}.{table} must be {expected}")
            }
            _ => format!("lint.config.{rule}.{table}: must be a table or a list"),
        },
        other => crate::problem::chained(other),
    };
    LintError::Rules(message)
}

/// henia-go's `pattern.Suggest`: the candidate `word` starts or that starts
/// `word`, else the nearest within two edits, else the valid ones.
fn suggest(word: &str, candidates: &[&str]) -> String {
    let mut best = None;
    let mut distance = 3;
    for &candidate in candidates {
        if word.starts_with(candidate) || candidate.starts_with(word) {
            return format!("did you mean {candidate}?");
        }
        let edits = levenshtein(word.as_bytes(), candidate.as_bytes());
        if edits < distance {
            (best, distance) = (Some(candidate), edits);
        }
    }
    best.map_or_else(
        || format!("valid: {}", candidates.join(" ")),
        |best| format!("did you mean {best}?"),
    )
}

fn levenshtein(a: &[u8], b: &[u8]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, &x) in a.iter().enumerate() {
        let mut previous = row[0];
        row[0] = i + 1;
        for (j, &y) in b.iter().enumerate() {
            let next = (row[j + 1] + 1)
                .min(row[j] + 1)
                .min(previous + usize::from(x != y));
            previous = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}
