//! minijinja templates and the sites that render them.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::name::{ComponentName, FieldName, NonEmpty, VarName};
use crate::problem::Problem;
use crate::profile::FileId;
use crate::reference::RefKindTag;

/// Why a template does not parse.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum TemplateError {}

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
#[must_use]
#[expect(clippy::todo, reason = "ported in HRS-031")]
pub fn parse(name: TemplateName, source: String) -> Result<Template, Problem<TemplateError>> {
    let _ = (name, source);
    todo!()
}

/// Renders a template in a scope at a site.
#[must_use]
#[expect(clippy::todo, reason = "ported in HRS-031")]
pub fn render(template: &Template, scope: &Scope, site: Site) -> Rendered {
    let _ = (template, scope, site);
    todo!()
}
