//! minijinja templates and the sites that render them.

use std::collections::{BTreeMap, BTreeSet};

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
    let undeclared = match env.template_from_named_str(&name.0, &source) {
        Ok(compiled) => {
            let helpers: BTreeSet<&str> = env.globals().map(|(global, _)| global).collect();
            compiled
                .undeclared_variables(false)
                .into_iter()
                .filter(|variable| !helpers.contains(variable.as_str()))
                .filter_map(|variable| variable.parse().ok())
                .collect()
        }
        Err(error) => {
            let origin = Origin::new(name.0.as_str(), None)
                .or_else(|_| Origin::new("-", None))
                .unwrap_or_else(|_| unreachable!("the origin names a file"));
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
    let names: Vec<String> = if let Some(name) = value.as_str() {
        vec![name.to_owned()]
    } else if value.kind() == minijinja::value::ValueKind::Seq {
        value
            .try_iter()?
            .map(|item| {
                item.as_str().map(str::to_owned).ok_or_else(|| {
                    minijinja::Error::new(ErrorKind::InvalidOperation, "must contain only strings")
                })
            })
            .collect::<Result<_, _>>()?
    } else {
        return Err(minijinja::Error::new(
            ErrorKind::InvalidOperation,
            "must be a string or list of strings",
        ));
    };
    let translated: Vec<String> = names
        .into_iter()
        .map(|name| {
            mapping
                .and_then(|mapping| {
                    mapping
                        .get_item(&minijinja::Value::from(name.as_str()))
                        .ok()
                })
                .and_then(|mapped| mapped.as_str().map(str::to_owned))
                .unwrap_or(name)
        })
        .collect();
    Ok(translated.join(" "))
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
