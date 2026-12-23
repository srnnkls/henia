//! minijinja templates and the sites that render them.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use minijinja::syntax::SyntaxConfig;
use minijinja::value::Serde;
use minijinja::{AutoEscape, Environment, ErrorKind, UndefinedBehavior};
use satz::Origin;
use serde_json::Value;

use crate::name::{ComponentName, FieldName, NonEmpty, VarName};
use crate::problem::Problem;
use crate::profile::FileId;
use crate::reference::RefKindTag;

/// Why a template does not parse.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum TemplateError {
    /// The source breaks minijinja's syntax.
    #[error("{0}")]
    Syntax(String),
}

/// A template's name in diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateName(String);

impl TemplateName {
    pub(crate) fn new(name: String) -> Self {
        Self(name)
    }
}

/// A parsed template and the names it reads that no scope declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    name: TemplateName,
    source: String,
    undeclared: BTreeSet<VarName>,
}

/// Where a template renders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Site {
    /// A frontmatter value.
    Frontmatter,
    /// A document body.
    Body,
    /// A component body.
    Component(ComponentName),
    /// A reference format.
    ReferenceFormat(RefKindTag),
    /// A computed field.
    Computed(FieldName),
    /// A config file value.
    ConfigValue(FileId),
    /// The skill catalog.
    Catalog,
}

/// The names a template may read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Scope {
    bindings: BTreeMap<VarName, Binding>,
}

/// Later bindings of a name replace earlier ones.
impl FromIterator<(VarName, Binding)> for Scope {
    fn from_iter<I: IntoIterator<Item = (VarName, Binding)>>(bindings: I) -> Self {
        Self {
            bindings: bindings.into_iter().collect(),
        }
    }
}

impl IntoIterator for Scope {
    type Item = (VarName, Binding);
    type IntoIter = std::collections::btree_map::IntoIter<VarName, Binding>;

    fn into_iter(self) -> Self::IntoIter {
        self.bindings.into_iter()
    }
}

/// A name in scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Binding {
    /// A value.
    Value(Value),
    /// A name the package knows without a value: renders blank.
    Absent,
}

/// What rendering yields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rendered {
    /// The text.
    Text(String),
    /// Names outside the scope.
    Undefined {
        /// Where.
        site: Site,
        /// The names.
        names: NonEmpty<VarName>,
    },
    /// A `require` or evaluation error.
    Failed {
        /// Where.
        site: Site,
        /// The error.
        message: String,
    },
}

/// Parses a template.
///
/// # Errors
///
/// When the source is not a template.
pub fn parse(name: TemplateName, source: String) -> Result<Template, Problem<TemplateError>> {
    let env = environment();
    let undeclared = env
        .template_from_named_str(&name.0, &source)
        .map(|compiled| compiled.undeclared_variables(false));
    finish(&env, name, source, undeclared)
}

/// Parses an expression: a computed field or config value of a profile layer.
///
/// # Errors
///
/// When the source is not an expression.
pub(crate) fn parse_expression(
    name: TemplateName,
    source: String,
) -> Result<Template, Problem<TemplateError>> {
    let env = environment();
    let undeclared = env
        .compile_expression(&source)
        .map(|compiled| compiled.undeclared_variables(false));
    finish(&env, name, source, undeclared)
}

/// The template of `source`, reading the `undeclared` names that are no
/// helper, or the problem that it does not compile.
fn finish(
    env: &Environment<'_>,
    name: TemplateName,
    source: String,
    undeclared: Result<std::collections::HashSet<String>, minijinja::Error>,
) -> Result<Template, Problem<TemplateError>> {
    let undeclared = match undeclared {
        Ok(undeclared) => {
            let helpers: BTreeSet<&str> = env.globals().map(|(global, _)| global).collect();
            undeclared
                .into_iter()
                .filter(|variable| !helpers.contains(variable.as_str()))
                .filter_map(|variable| variable.parse().ok())
                .collect()
        }
        Err(error) => {
            let file = if name.0.is_empty() {
                "-"
            } else {
                name.0.as_str()
            };
            let origin = Origin::new(Arc::new(satz::tree::Source::new(file, "")), None)
                .unwrap_or_else(|_| unreachable!("a whole-file origin fits any source"));
            return Err(Problem::new(
                origin,
                TemplateError::Syntax(error.to_string()),
            ));
        }
    };
    Ok(Template {
        name,
        source,
        undeclared,
    })
}

impl Template {
    /// The names it reads that are no helper.
    pub(crate) fn undeclared(&self) -> &BTreeSet<VarName> {
        &self.undeclared
    }

    /// The template text.
    pub(crate) fn source(&self) -> &str {
        &self.source
    }
}

/// Evaluates an expression template over the names of `context`, a JSON
/// object, to data: `None` for none or undefined.
///
/// # Errors
///
/// A `require` or evaluation error, or a result that is not data.
pub(crate) fn evaluate(template: &Template, context: &Value) -> Result<Option<Value>, String> {
    let env = environment();
    let value = env
        .compile_expression(&template.source)
        .and_then(|compiled| compiled.eval(Serde(context)))
        .map_err(|error| error.to_string())?;
    match data(&value)? {
        Value::Null => Ok(None),
        value => Ok(Some(value)),
    }
}

/// `value` as JSON, or why it holds something that is not data.
fn data(value: &minijinja::Value) -> Result<Value, String> {
    use minijinja::value::ValueKind;
    let not_data = || format!("must contain serializable data, got {}", value.kind());
    match value.kind() {
        ValueKind::Undefined | ValueKind::None => Ok(Value::Null),
        ValueKind::Bool => Ok(Value::Bool(value.is_true())),
        ValueKind::Number => serde_json::to_value(value).map_err(|_| not_data()),
        ValueKind::String => Ok(Value::String(value.to_string())),
        ValueKind::Seq | ValueKind::Iterable => value
            .try_iter()
            .map_err(|error| error.to_string())?
            .map(|item| data(&item))
            .collect::<Result<_, _>>()
            .map(Value::Array),
        ValueKind::Map => value
            .try_iter()
            .map_err(|error| error.to_string())?
            .map(|key| {
                let item = value.get_item(&key).map_err(|error| error.to_string())?;
                let key = key.as_str().ok_or_else(not_data)?.to_owned();
                Ok((key, data(&item)?))
            })
            .collect::<Result<_, String>>()
            .map(Value::Object),
        _ => Err(not_data()),
    }
}

/// Renders a template in a scope at a site.
#[must_use]
pub fn render(template: &Template, scope: &Scope, site: Site) -> Rendered {
    let env = environment();
    let context: BTreeMap<&str, minijinja::Value> = scope
        .bindings
        .iter()
        .map(|(name, binding)| {
            let value = match binding {
                Binding::Value(value) => minijinja::Value::from(Serde(value)),
                Binding::Absent => minijinja::Value::from(()),
            };
            (name.as_str(), value)
        })
        .collect();
    let rendered = env
        .template_from_named_str(&template.name.0, &template.source)
        .and_then(|compiled| compiled.render(context));
    match rendered {
        Ok(text) => Rendered::Text(text),
        Err(error) if error.kind() == ErrorKind::UndefinedError => {
            match failing_name(template, scope, &error).and_then(|name| NonEmpty::new(vec![name])) {
                Some(names) => Rendered::Undefined { site, names },
                None => Rendered::Failed {
                    site,
                    message: error.to_string(),
                },
            }
        }
        Err(error) => Rendered::Failed {
            site,
            message: error.to_string(),
        },
    }
}

/// The unbound undeclared name whose lookup raised `error`, as minijinja's
/// detail names it: "`name` is undefined".
fn failing_name(template: &Template, scope: &Scope, error: &minijinja::Error) -> Option<VarName> {
    let (name, _) = error.detail()?.strip_prefix('`')?.split_once('`')?;
    let name: VarName = name.parse().ok()?;
    (template.undeclared.contains(&name) && !scope.bindings.contains_key(&name)).then_some(name)
}

/// The environment every template site renders in: strict undefined, no
/// escaping, the source's trailing newline kept, `none` printed blank, and
/// the helpers.
fn environment<'source>() -> Environment<'source> {
    let mut env = Environment::new();
    env.set_undefined_behavior(UndefinedBehavior::Strict);
    env.set_auto_escape_callback(|_| AutoEscape::None);
    if let Ok(syntax) = SyntaxConfig::builder().keep_trailing_newline(true).build() {
        env.set_syntax(syntax);
    }
    env.set_formatter(|out, state, value| {
        if value.is_none() {
            Ok(())
        } else {
            minijinja::escape_formatter(out, state, value)
        }
    });
    env.add_function("toolNames", tool_names);
    env.add_function("require", require);
    env.add_function("required", required);
    env
}

/// The tool names of `value`, a name or a list of names, translated through
/// `mapping` and joined by spaces.
fn tool_names(
    value: &minijinja::Value,
    mapping: Option<&minijinja::Value>,
) -> Result<String, minijinja::Error> {
    let invalid = |message: String| minijinja::Error::new(ErrorKind::InvalidOperation, message);
    let mapping = mapping.map(data).transpose().map_err(invalid)?;
    crate::profile::tool_list(&data(value).map_err(invalid)?, mapping.as_ref()).map_err(invalid)
}

/// `value`, unless it is none or empty: then `message` fails the render.
fn require(value: minijinja::Value, message: String) -> Result<minijinja::Value, minijinja::Error> {
    if value.is_none() || value.is_undefined() || value.as_str() == Some("") {
        Err(minijinja::Error::new(ErrorKind::InvalidOperation, message))
    } else {
        Ok(value)
    }
}

/// Fails the render: the block `name` is required.
fn required(name: &str) -> Result<String, minijinja::Error> {
    Err(minijinja::Error::new(
        ErrorKind::InvalidOperation,
        format!("block {name:?} is required"),
    ))
}

#[cfg(test)]
mod tests;
