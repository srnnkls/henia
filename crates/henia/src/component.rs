//! Typed components: declarations, calls and their expansion.

mod check;
mod expand;
mod validate;
pub mod wire;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use regex::Regex;
use satz::Origin;
use satz::Position;
use satz::lint::Severity;
use satz::markdown::{Document, Frontmatter, Item};
use serde_json::Value;

pub(crate) use check::markup_diagnostics;
pub use check::{check, typed};
pub use expand::{DocId, Includes, Targets, Unit, expand, expand_for_render, expand_with_included};

use crate::host::{Host, HostError};
use crate::library::{AddressError, Part};
use crate::name::{ComponentName, HarnessName, NonEmpty, NonEmptySet, VarName};
use crate::problem::Problem;
use crate::reference::{DocAddress, RefKindTag};
use crate::template::{self, Template, TemplateName};

/// Why a component declaration or call does not parse.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ComponentError {
    /// The file cannot be read.
    #[error("{0}")]
    Unreadable(String),
    /// The frontmatter is not YAML or breaks the declaration schema.
    #[error("schema: {0}")]
    Schema(String),
    /// A file name that is no directive name.
    #[error("{0:?} is not a component name")]
    Name(String),
    /// The name of a built-in component other than `head`.
    #[error("{0} is a built-in component")]
    Reserved(ComponentName),
    /// `form` names no form.
    #[error("form {0:?}: want one of container, leaf, text")]
    Form(String),
    /// An overridden `head` that is not a container.
    #[error("head must have form container")]
    HeadForm,
    /// `body.kind` names no body kind.
    #[error("body.kind {0:?}: want one of markdown, text, none")]
    BodyKind(String),
    /// `render` names no render mode.
    #[error("render {0:?}: want one of expand, keep")]
    Render(String),
    /// An attribute declaration that does not parse.
    #[error("attribute {name}: {reason}")]
    Attribute {
        /// The attribute.
        name: String,
        /// Why.
        reason: Box<ComponentError>,
    },
    /// An attribute name outside the directive attribute grammar.
    #[error("invalid attribute name {0:?}")]
    AttrName(String),
    /// `type` names no attribute type.
    #[error("type {0:?}: want one of string, boolean, number, list, enum, slot, skill, ref")]
    Type(String),
    /// `of` on a non-list, or naming no item type.
    #[error("of {0:?}: only a list takes one of slot, skill, ref, string")]
    Of(String),
    /// `values` on a non-enum, or an enum without values.
    #[error("values: an enum and only an enum takes values")]
    Values,
    /// `matches` is not a regular expression.
    #[error("matches: {0}")]
    Matches(String),
    /// A required attribute with a default.
    #[error("default: a required attribute takes no default")]
    RequiredDefault,
    /// A default that is neither a scalar nor a list of scalars.
    #[error("default {0}: not a scalar or list")]
    DefaultShape(String),
    /// A default its own attribute rejects.
    #[error("default: {0}")]
    Default(Box<ComponentError>),
    /// The template body does not parse.
    #[error("{0}")]
    Template(String),
    /// A boolean attribute value that is none.
    #[error("{0:?} is not a boolean")]
    NotBoolean(String),
    /// A number attribute value that is none.
    #[error("{0:?} is not a number")]
    NotNumber(String),
    /// An enum attribute value outside its values.
    #[error("{value:?} is not one of {values}")]
    NotInEnum {
        /// The value.
        value: String,
        /// The values, comma-separated.
        values: String,
    },
    /// A value its attribute's pattern rejects.
    #[error("{value:?} does not match {pattern}")]
    NoMatch {
        /// The value.
        value: String,
        /// The pattern.
        pattern: String,
    },
    /// A `ref` value that is no document address.
    #[error("{0}")]
    Address(AddressError),
    /// A `skill` value that names more than a skill.
    #[error("{0:?} is not a skill name")]
    NotSkill(String),
    /// A project `.henia/templates` directory, henia-go's
    /// `removed-composition`.
    #[error("shared templates are removed; declare components in .henia/components")]
    RemovedTemplates,
}

/// A component declaration.
#[derive(Debug, Clone)]
pub struct Declaration {
    name: ComponentName,
    forms: FormSet,
    attributes: BTreeMap<AttrName, Attribute>,
    body: BodySpec,
    render: Render,
    /// The template, or why it does not parse.
    template: Result<Template, String>,
    origin: DeclOrigin,
    doc: Option<String>,
    /// The lines before the template in its file.
    offset: u32,
}

/// Where a declaration comes from; only `head` is overridable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeclOrigin {
    /// Built into henia.
    Builtin(Builtin),
    /// `.henia/components`.
    Project(PathBuf),
    /// The user components directory.
    User(PathBuf),
    /// A project or user override of `head`.
    OverriddenHead(PathBuf),
}

impl DeclOrigin {
    /// The declaring file; none for a built-in.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::Builtin(_) => None,
            Self::Project(path) | Self::User(path) | Self::OverriddenHead(path) => Some(path),
        }
    }
}

/// henia's built-in components.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Builtin {
    /// `head`.
    Head,
    /// `include`.
    Include,
    /// `when`.
    When,
    /// `unless`.
    Unless,
    /// `slot`.
    Slot,
    /// `contents`.
    Contents,
    /// `related`.
    Related,
    /// `body`.
    Body,
}

const BUILTINS: [Builtin; 8] = [
    Builtin::Head,
    Builtin::Include,
    Builtin::When,
    Builtin::Unless,
    Builtin::Slot,
    Builtin::Contents,
    Builtin::Related,
    Builtin::Body,
];

impl Builtin {
    fn as_str(self) -> &'static str {
        match self {
            Self::Head => "head",
            Self::Include => "include",
            Self::When => "when",
            Self::Unless => "unless",
            Self::Slot => "slot",
            Self::Contents => "contents",
            Self::Related => "related",
            Self::Body => "body",
        }
    }

    fn declaration(self) -> Declaration {
        let optional = |ty| Attribute {
            ty,
            presence: Presence::Optional { default: None },
            matches: None,
        };
        let list = || optional(AttrType::List(ItemType::String));
        let markdown = BodySpec::Markdown {
            children: Children::Any,
            presence: BodyPresence::Optional,
        };
        let text = BodySpec::Text {
            presence: BodyPresence::Optional,
        };
        let (forms, body, attributes): (&[Form], BodySpec, Vec<(&str, Attribute)>) = match self {
            Self::Head => (&[Form::Container], markdown, Vec::new()),
            Self::Include => (
                &[Form::Leaf],
                BodySpec::None,
                vec![
                    ("ref", optional(AttrType::Ref)),
                    ("component", optional(AttrType::String)),
                ],
            ),
            Self::When | Self::Unless => (&[Form::Container], markdown, vec![("target", list())]),
            Self::Slot => (&[Form::Text], text, vec![("class", list())]),
            Self::Contents => (&[Form::Text], text, Vec::new()),
            Self::Related => (&[Form::Text, Form::Container], markdown, Vec::new()),
            Self::Body => (&[Form::Leaf], BodySpec::None, Vec::new()),
        };
        let name: ComponentName = self
            .as_str()
            .parse()
            .unwrap_or_else(|_| unreachable!("built-in names are component names"));
        let template = template::parse(TemplateName::new(name.to_string()), String::new())
            .unwrap_or_else(|_| unreachable!("an empty template parses"));
        Declaration {
            name,
            forms: FormSet(
                NonEmptySet::new(forms.iter().copied().collect())
                    .unwrap_or_else(|| unreachable!("a built-in has a form")),
            ),
            attributes: attributes
                .into_iter()
                .map(|(key, attribute)| (AttrName(key.to_owned()), attribute))
                .collect(),
            body,
            render: Render::Expand,
            template: Ok(template),
            origin: DeclOrigin::Builtin(self),
            doc: None,
            offset: 0,
        }
    }
}

/// The forms a component may be called in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormSet(NonEmptySet<Form>);

impl FormSet {
    fn allows(&self, form: Form) -> bool {
        self.0.contains(&form)
    }
}

impl fmt::Display for FormSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let forms: Vec<String> = self.0.iter().map(ToString::to_string).collect();
        f.write_str(&forms.join(", "))
    }
}

/// A directive form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Form {
    /// `:::name`.
    Container,
    /// `::name`.
    Leaf,
    /// `:name`.
    Text,
}

impl Form {
    /// The form `item`, a directive, is written in: a container spans its
    /// fences' lines, a leaf one line.
    fn of(item: &Item) -> Self {
        if item
            .attrs
            .get("inline")
            .is_some_and(|inline| inline == "true")
        {
            Self::Text
        } else if item
            .origin
            .position()
            .is_some_and(|at| at.end_line() > at.line())
        {
            Self::Container
        } else {
            Self::Leaf
        }
    }
}

impl fmt::Display for Form {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Container => "container",
            Self::Leaf => "leaf",
            Self::Text => "text",
        })
    }
}

/// An attribute declaration.
#[derive(Debug, Clone)]
pub struct Attribute {
    ty: AttrType,
    presence: Presence,
    matches: Option<Pattern>,
}

/// Whether a call must set an attribute.
#[derive(Debug, Clone)]
pub enum Presence {
    /// A call must set it.
    Required,
    /// A call may set it.
    Optional {
        /// Its default; none means the type's zero value.
        default: Option<AttrValue>,
    },
}

/// An attribute's type.
#[derive(Debug, Clone)]
pub enum AttrType {
    /// Text.
    String,
    /// `true` or `false`.
    Boolean,
    /// A number.
    Number,
    /// One of the listed values.
    Enum(NonEmpty<String>),
    /// A slot name.
    Slot,
    /// A skill.
    Skill,
    /// A document address.
    Ref,
    /// A list of items.
    List(ItemType),
}

/// An attribute's pattern, anchored at both ends.
#[derive(Debug, Clone)]
pub struct Pattern(Regex);

impl Pattern {
    fn new(source: &str) -> Result<Self, regex::Error> {
        Regex::new(&format!("^(?:{source})$")).map(Self)
    }

    /// The pattern as declared.
    fn source(&self) -> &str {
        let anchored = self.0.as_str();
        anchored
            .strip_prefix("^(?:")
            .and_then(|rest| rest.strip_suffix(")$"))
            .unwrap_or(anchored)
    }
}

/// A list attribute's item type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemType {
    /// Text.
    String,
    /// A slot name.
    Slot,
    /// A skill.
    Skill,
    /// A document address.
    Ref,
}

impl Attribute {
    fn parse(wire: wire::Attribute) -> Result<Self, ComponentError> {
        let item = match wire.of.as_deref() {
            None => None,
            Some(of) => Some(match of {
                "string" => ItemType::String,
                "slot" => ItemType::Slot,
                "skill" => ItemType::Skill,
                "ref" => ItemType::Ref,
                _ => return Err(ComponentError::Of(of.to_owned())),
            }),
        };
        let values = wire.values.unwrap_or_default();
        let ty = match wire.ty.as_deref().unwrap_or_default() {
            "list" => AttrType::List(item.unwrap_or(ItemType::String)),
            _ if item.is_some() => {
                return Err(ComponentError::Of(wire.of.unwrap_or_default()));
            }
            "enum" => AttrType::Enum(NonEmpty::new(values).ok_or(ComponentError::Values)?),
            _ if !values.is_empty() => return Err(ComponentError::Values),
            "string" => AttrType::String,
            "boolean" => AttrType::Boolean,
            "number" => AttrType::Number,
            "slot" => AttrType::Slot,
            "skill" => AttrType::Skill,
            "ref" => AttrType::Ref,
            other => return Err(ComponentError::Type(other.to_owned())),
        };
        let matches = wire
            .matches
            .filter(|source| !source.is_empty())
            .map(|source| Pattern::new(&source))
            .transpose()
            .map_err(|error| ComponentError::Matches(error.to_string()))?;
        let mut attribute = Self {
            ty,
            presence: Presence::Optional { default: None },
            matches,
        };
        match (wire.required.unwrap_or_default(), wire.default) {
            (true, Some(_)) => return Err(ComponentError::RequiredDefault),
            (true, None) => attribute.presence = Presence::Required,
            (false, None) => {}
            (false, Some(default)) => {
                let raw = default_text(&default)
                    .ok_or_else(|| ComponentError::DefaultShape(default.to_string()))?;
                let value = attribute
                    .coerce(&raw)
                    .map_err(|error| ComponentError::Default(Box::new(error)))?;
                attribute.presence = Presence::Optional {
                    default: Some(value),
                };
            }
        }
        Ok(attribute)
    }

    /// The value of `raw`, the attribute's text in a call.
    ///
    /// # Errors
    ///
    /// When `raw`, or an item of a list, is not of the attribute's type or
    /// breaks its pattern.
    pub fn coerce(&self, raw: &str) -> Result<AttrValue, ComponentError> {
        let value = match &self.ty {
            AttrType::Boolean => {
                let raw = if raw.is_empty() { "true" } else { raw };
                let value =
                    parse_bool(raw).ok_or_else(|| ComponentError::NotBoolean(raw.to_owned()))?;
                self.check(raw)?;
                AttrValue::Boolean(value)
            }
            AttrType::Number => {
                let value: f64 = raw
                    .parse()
                    .map_err(|_| ComponentError::NotNumber(raw.to_owned()))?;
                self.check(raw)?;
                AttrValue::Number(value)
            }
            AttrType::Enum(values) => {
                if !values.iter().any(|value| value == raw) {
                    return Err(ComponentError::NotInEnum {
                        value: raw.to_owned(),
                        values: values.as_slice().join(", "),
                    });
                }
                self.check(raw)?;
                AttrValue::String(raw.to_owned())
            }
            AttrType::List(item) => {
                let items: Vec<String> = raw.split_whitespace().map(str::to_owned).collect();
                for text in &items {
                    address(*item, text)?;
                    self.check(text)?;
                }
                AttrValue::List(items)
            }
            AttrType::String | AttrType::Slot => {
                self.check(raw)?;
                AttrValue::String(raw.to_owned())
            }
            AttrType::Skill => {
                address(ItemType::Skill, raw)?;
                self.check(raw)?;
                AttrValue::String(raw.to_owned())
            }
            AttrType::Ref => {
                address(ItemType::Ref, raw)?;
                self.check(raw)?;
                AttrValue::String(raw.to_owned())
            }
        };
        Ok(value)
    }

    fn check(&self, value: &str) -> Result<(), ComponentError> {
        match &self.matches {
            Some(pattern) if !pattern.0.is_match(value) => Err(ComponentError::NoMatch {
                value: value.to_owned(),
                pattern: pattern.source().to_owned(),
            }),
            _ => Ok(()),
        }
    }

    fn required(&self) -> bool {
        matches!(self.presence, Presence::Required)
    }

    /// The value of an omitted attribute: its default, or its type's zero.
    fn zero(&self) -> AttrValue {
        if let Presence::Optional {
            default: Some(default),
        } = &self.presence
        {
            return default.clone();
        }
        match self.ty {
            AttrType::Boolean => AttrValue::Boolean(false),
            AttrType::Number => AttrValue::Number(0.0),
            AttrType::List(_) => AttrValue::List(Vec::new()),
            _ => AttrValue::String(String::new()),
        }
    }
}

/// Go's `strconv.ParseBool`.
fn parse_bool(raw: &str) -> Option<bool> {
    match raw {
        "1" | "t" | "T" | "TRUE" | "true" | "True" => Some(true),
        "0" | "f" | "F" | "FALSE" | "false" | "False" => Some(false),
        _ => None,
    }
}

/// Checks that `raw` is a document address for a `ref`, a whole skill for a
/// `skill`.
fn address(item: ItemType, raw: &str) -> Result<(), ComponentError> {
    if !matches!(item, ItemType::Ref | ItemType::Skill) {
        return Ok(());
    }
    let address: DocAddress = raw.parse().map_err(ComponentError::Address)?;
    let whole_skill =
        matches!(&address, DocAddress::Skill(address) if *address.part() == Part::Whole);
    if item == ItemType::Skill && !whole_skill {
        return Err(ComponentError::NotSkill(raw.to_owned()));
    }
    Ok(())
}

/// A YAML default as call text: a scalar as written, a list's scalars
/// space-separated.
fn default_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Bool(flag) => Some(flag.to_string()),
        Value::Number(number) => Some(number.to_string()),
        Value::Array(items) => items
            .iter()
            .map(default_text)
            .collect::<Option<Vec<_>>>()
            .map(|items| items.join(" ")),
        Value::Null | Value::Object(_) => None,
    }
}

/// A component's body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BodySpec {
    /// Markdown.
    Markdown {
        /// The components it may hold.
        children: Children,
        /// Whether a call needs it.
        presence: BodyPresence,
    },
    /// Plain text.
    Text {
        /// Whether a call needs it.
        presence: BodyPresence,
    },
    /// No body.
    None,
}

impl BodySpec {
    fn parse(wire: wire::Body) -> Result<Self, ComponentError> {
        let presence = if wire.required.unwrap_or_default() {
            BodyPresence::Required
        } else {
            BodyPresence::Optional
        };
        let children = match wire.children {
            None => Children::Any,
            Some(names) => {
                let names = names
                    .iter()
                    .map(|name| name.parse().map_err(|_| ComponentError::Name(name.clone())))
                    .collect::<Result<BTreeSet<ComponentName>, _>>()?;
                NonEmptySet::new(names).map_or(Children::Any, Children::Only)
            }
        };
        match wire.kind.as_deref().unwrap_or("markdown") {
            "markdown" => Ok(Self::Markdown { children, presence }),
            "text" => Ok(Self::Text { presence }),
            "none" => Ok(Self::None),
            other => Err(ComponentError::BodyKind(other.to_owned())),
        }
    }

    fn required(&self) -> bool {
        matches!(
            self,
            Self::Markdown {
                presence: BodyPresence::Required,
                ..
            } | Self::Text {
                presence: BodyPresence::Required
            }
        )
    }
}

/// Whether a call needs a body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyPresence {
    /// It does.
    Required,
    /// It may have one.
    Optional,
}

/// The components a Markdown body may hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Children {
    /// Any.
    Any,
    /// Only these.
    Only(NonEmptySet<ComponentName>),
}

/// What a call renders to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Render {
    /// Its template's output.
    Expand,
    /// The directive as written.
    Keep,
}

/// A directive attribute key.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AttrName(String);

impl AttrName {
    fn parse(text: &str) -> Result<Self, ComponentError> {
        let mut chars = text.chars();
        let valid = chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
        if valid {
            Ok(Self(text.to_owned()))
        } else {
            Err(ComponentError::AttrName(text.to_owned()))
        }
    }
}

impl fmt::Display for AttrName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A call's attribute value.
#[derive(Debug, Clone, PartialEq)]
pub enum AttrValue {
    /// Text.
    String(String),
    /// A boolean.
    Boolean(bool),
    /// A number.
    Number(f64),
    /// A list.
    List(Vec<String>),
}

impl AttrValue {
    /// The value as template data; a whole number prints without a fraction.
    fn data(&self) -> Value {
        match self {
            Self::String(text) => Value::String(text.clone()),
            Self::Boolean(flag) => Value::Bool(*flag),
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a whole number within i64 range converts exactly"
            )]
            Self::Number(number)
                if number.fract() == 0.0 && number.abs() < 9_007_199_254_740_992.0 =>
            {
                Value::from(*number as i64)
            }
            Self::Number(number) => Value::from(*number),
            Self::List(items) => Value::from(items.clone()),
        }
    }
}

/// A component call in a document.
#[derive(Clone)]
#[expect(dead_code, reason = "calls are read from satz items in place")]
pub struct Call {
    component: ComponentName,
    form: Form,
    args: BTreeMap<AttrName, AttrValue>,
    body: Option<Document>,
    origin: Origin,
}

/// What an `include` names.
#[derive(Debug, Clone, PartialEq)]
pub enum Include {
    /// A document.
    Ref {
        /// Its address.
        target: DocAddress,
    },
    /// A component, called with arguments.
    Component {
        /// The component.
        name: ComponentName,
        /// The arguments.
        args: BTreeMap<AttrName, AttrValue>,
    },
}

/// A `when` or `unless` condition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Condition {
    targets: Vec<HarnessName>,
    variables: BTreeMap<VarName, String>,
}

/// henia-go's component diagnostic ids.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DiagnosticId {
    /// `unknown-component`.
    UnknownComponent,
    /// `missing-attribute`.
    MissingAttribute,
    /// `unknown-attribute`.
    UnknownAttribute,
    /// `invalid-attribute`.
    InvalidAttribute,
    /// `duplicate-attribute`.
    DuplicateAttribute,
    /// `unclosed-directive`.
    UnclosedDirective,
    /// `invalid-body`.
    InvalidBody,
    /// `disallowed-child`.
    DisallowedChild,
    /// `wrong-form`.
    WrongForm,
    /// `invalid-template`.
    InvalidTemplate,
    /// `invalid-component`.
    InvalidComponent,
    /// `unknown-field`.
    UnknownField,
    /// `unused-component`.
    UnusedComponent,
    /// `invalid-markup`.
    InvalidMarkup,
    /// `missing-include`.
    MissingInclude,
    /// `invalid-include`.
    InvalidInclude,
    /// `unknown-target`.
    UnknownTarget,
    /// `unknown-variable`.
    UnknownVariable,
    /// `component-cycle`.
    ComponentCycle,
    /// `include-cycle`.
    IncludeCycle,
    /// `removed-composition`.
    RemovedComposition,
    /// A document whose frontmatter does not transform, which henia-go
    /// reports without an id.
    Untransformed,
}

impl DiagnosticId {
    /// The id as henia-go prints it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UnknownComponent => "unknown-component",
            Self::MissingAttribute => "missing-attribute",
            Self::UnknownAttribute => "unknown-attribute",
            Self::InvalidAttribute => "invalid-attribute",
            Self::DuplicateAttribute => "duplicate-attribute",
            Self::UnclosedDirective => "unclosed-directive",
            Self::InvalidBody => "invalid-body",
            Self::DisallowedChild => "disallowed-child",
            Self::WrongForm => "wrong-form",
            Self::InvalidTemplate => "invalid-template",
            Self::InvalidComponent => "invalid-component",
            Self::UnknownField => "unknown-field",
            Self::UnusedComponent => "unused-component",
            Self::InvalidMarkup => "invalid-markup",
            Self::MissingInclude => "missing-include",
            Self::InvalidInclude => "invalid-include",
            Self::UnknownTarget => "unknown-target",
            Self::UnknownVariable => "unknown-variable",
            Self::ComponentCycle => "component-cycle",
            Self::IncludeCycle => "include-cycle",
            Self::RemovedComposition => "removed-composition",
            Self::Untransformed => "",
        }
    }
}

/// A problem found while checking, expanding or rendering a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    id: DiagnosticId,
    severity: Severity,
    origin: Origin,
    message: String,
    notes: Vec<String>,
}

impl Diagnostic {
    pub(crate) fn error(id: DiagnosticId, origin: Origin, message: String) -> Self {
        Self {
            id,
            severity: Severity::Error,
            origin,
            message,
            notes: Vec::new(),
        }
    }

    /// What it reports.
    #[must_use]
    pub fn id(&self) -> DiagnosticId {
        self.id
    }

    /// How it counts.
    #[must_use]
    pub fn severity(&self) -> Severity {
        self.severity
    }

    /// Where: the call site in the document for a generated node.
    #[must_use]
    pub fn origin(&self) -> &Origin {
        &self.origin
    }

    /// What is wrong.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }

    /// The expansion steps and components behind it.
    #[must_use]
    pub fn notes(&self) -> &[String] {
        &self.notes
    }
}

/// As henia-go prints it: `path[:line:column]: severity [id] message`, each
/// note indented below; a diagnostic without an id leaves out `[id]`.
impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.origin.file())?;
        if let Some(at) = self.origin.position() {
            write!(f, ":{}:{}", at.line(), at.column())?;
        }
        write!(f, ": {} ", self.severity)?;
        match self.id.as_str() {
            "" => {}
            id => write!(f, "[{id}] ")?,
        }
        f.write_str(&self.message)?;
        for note in &self.notes {
            write!(f, "\n  note: {note}")?;
        }
        Ok(())
    }
}

/// Orders diagnostics by file, line and column.
fn sort(diagnostics: &mut [Diagnostic]) {
    diagnostics.sort_by(|a, b| {
        let at = |d: &Diagnostic| {
            let position = d.origin.position();
            (
                d.origin.file().to_owned(),
                position.map_or(0, Position::line),
                position.map_or(0, Position::column),
            )
        };
        at(a).cmp(&at(b))
    });
}

/// What expansion yields.
#[derive(Clone)]
pub enum Expansion {
    /// The expanded document.
    Expanded(Document),
    /// Why it did not expand.
    Diagnostics(NonEmpty<Diagnostic>),
}

impl Declaration {
    /// Parses the declaration file `source` of the component `name`.
    ///
    /// # Errors
    ///
    /// Frontmatter that breaks the declaration schema, or a body that is not
    /// a template.
    pub fn parse(
        name: ComponentName,
        origin: DeclOrigin,
        source: &str,
    ) -> Result<Self, Vec<Problem<ComponentError>>> {
        match Self::parse_with_problems(name, origin, source) {
            (Some(declaration), problems) if problems.is_empty() => Ok(declaration),
            (_, problems) => Err(problems),
        }
    }

    /// [`Declaration::parse`]'s problems, and the declaration also when
    /// only its template fails to parse: calls of it then fail to expand.
    fn parse_with_problems(
        name: ComponentName,
        origin: DeclOrigin,
        source: &str,
    ) -> (Option<Self>, Vec<Problem<ComponentError>>) {
        let file = origin.path().map_or_else(
            || name.to_string(),
            |path| path.to_string_lossy().into_owned(),
        );
        let whole = || whole_file(&file);
        let parsed = Frontmatter::parse(&Arc::new(satz::tree::Source::new(file.as_str(), source)));
        if let Some(problem) = parsed.problems.into_iter().next() {
            let message = problem.message.strip_prefix("parse frontmatter: ");
            let kind = ComponentError::Schema(message.unwrap_or(&problem.message).to_owned());
            return (None, vec![Problem::new(whole(), kind)]);
        }
        let (header, body, offset) = parsed.value.map_or((String::new(), 0, 0), |head| {
            (head.text, head.body, head.lines)
        });
        let schema: wire::Declaration = if header.trim().is_empty() {
            wire::Declaration::default()
        } else {
            match serde_norway::from_str(&header) {
                Ok(schema) => schema,
                Err(error) => {
                    let kind = ComponentError::Schema(error.to_string());
                    return (None, vec![Problem::new(whole(), kind)]);
                }
            }
        };
        let mut errors = Vec::new();
        let forms = collect(&mut errors, forms(schema.form.as_ref()));
        let body_spec = collect(
            &mut errors,
            BodySpec::parse(schema.body.unwrap_or_default()),
        );
        let render = collect(
            &mut errors,
            match schema.render.as_deref().unwrap_or("expand") {
                "expand" => Ok(Render::Expand),
                "keep" => Ok(Render::Keep),
                other => Err(ComponentError::Render(other.to_owned())),
            },
        );
        let mut attributes = BTreeMap::new();
        for (key, wire) in schema.attributes.unwrap_or_default() {
            let parsed = AttrName::parse(&key)
                .and_then(|attr| Ok((attr, Attribute::parse(wire)?)))
                .map_err(|reason| ComponentError::Attribute {
                    name: key,
                    reason: Box::new(reason),
                });
            if let Some((attr, attribute)) = collect(&mut errors, parsed) {
                attributes.insert(attr, attribute);
            }
        }
        if let (DeclOrigin::OverriddenHead(_), Some(forms)) = (&origin, &forms)
            && forms.0 != NonEmptySet::from_one(Form::Container)
        {
            errors.push(ComponentError::HeadForm);
        }
        let mut problems: Vec<Problem<ComponentError>> = errors
            .into_iter()
            .map(|kind| Problem::new(whole(), kind))
            .collect();
        let schema_valid = problems.is_empty();
        let text = source.get(body..).unwrap_or_default();
        let template = template::parse(TemplateName::new(name.to_string()), text.to_owned())
            .map_err(|problem| {
                let message = problem.kind().to_string();
                let line = offset + syntax_line(text);
                let at = Position::new(0..0, line..=line, 1).ok();
                problems.push(Problem::new(
                    Origin::new(Arc::new(satz::tree::Source::new(file.as_str(), "")), at)
                        .unwrap_or_else(|_| whole()),
                    ComponentError::Template(message.clone()),
                ));
                message
            });
        let declaration = match (forms, body_spec, render) {
            (Some(forms), Some(body), Some(render)) if schema_valid => Some(Self {
                name,
                forms,
                attributes,
                body,
                render,
                template,
                origin,
                doc: schema.doc,
                offset,
            }),
            _ => None,
        };
        (declaration, problems)
    }

    /// The component.
    #[must_use]
    pub fn name(&self) -> &ComponentName {
        &self.name
    }

    /// Where it is declared.
    #[must_use]
    pub fn origin(&self) -> &DeclOrigin {
        &self.origin
    }

    /// Its documentation.
    #[must_use]
    pub fn doc(&self) -> Option<&str> {
        self.doc.as_deref()
    }

    fn attribute(&self, key: &str) -> Option<&Attribute> {
        self.attributes.get(&AttrName(key.to_owned()))
    }

    /// Whether the attribute `key` takes slot names.
    pub(crate) fn takes_slots(&self, key: &str) -> bool {
        self.attribute(key).is_some_and(|attribute| {
            matches!(
                attribute.ty,
                AttrType::Slot | AttrType::List(ItemType::Slot)
            )
        })
    }

    /// Whether a call's body is plain text, its directives literal.
    pub(crate) fn holds_text(&self) -> bool {
        matches!(self.body, BodySpec::Text { .. })
    }

    /// Whether calls may set attributes it does not declare.
    fn open(&self) -> bool {
        matches!(
            self.origin,
            DeclOrigin::Builtin(Builtin::Include | Builtin::When | Builtin::Unless)
        )
    }

    /// Whether calls render its template rather than keep the directive.
    fn expands(&self) -> bool {
        self.render == Render::Expand && self.origin.path().is_some()
    }
}

/// The value of `result`, or none with its error kept in `errors`.
fn collect<T>(errors: &mut Vec<ComponentError>, result: Result<T, ComponentError>) -> Option<T> {
    result.map_err(|error| errors.push(error)).ok()
}

/// The forms `form` lists: one name or a list of names.
fn forms(form: Option<&Value>) -> Result<FormSet, ComponentError> {
    let one = |value: &Value| match value.as_str().unwrap_or_default() {
        "container" => Ok(Form::Container),
        "leaf" => Ok(Form::Leaf),
        "text" => Ok(Form::Text),
        other => Err(ComponentError::Form(
            value
                .as_str()
                .map_or_else(|| value.to_string(), |_| other.to_owned()),
        )),
    };
    let forms = match form {
        None => return Err(ComponentError::Form(String::new())),
        Some(Value::Array(values)) => values.iter().map(one).collect::<Result<_, _>>()?,
        Some(value) => BTreeSet::from([one(value)?]),
    };
    NonEmptySet::new(forms)
        .map(FormSet)
        .ok_or_else(|| ComponentError::Form(String::new()))
}

/// The 1-based line a template syntax error of `text` is on.
fn syntax_line(text: &str) -> u32 {
    minijinja::Environment::new()
        .template_from_str(text)
        .err()
        .and_then(|error| error.line())
        .and_then(|line| u32::try_from(line).ok())
        .unwrap_or(1)
}

/// The whole of `file`.
fn whole_file(file: &str) -> Origin {
    let file = if file.is_empty() { "-" } else { file };
    Origin::new(Arc::new(satz::tree::Source::new(file, "")), None)
        .unwrap_or_else(|_| unreachable!("a whole-file origin fits any source"))
}

/// The diagnostics `component::load`'s `problems` raise: a
/// `.henia/templates` directory is henia-go's `removed-composition`, a
/// template that does not parse `invalid-template`, any other problem
/// `invalid-component`.
#[must_use]
pub fn load_diagnostics(problems: &[Problem<ComponentError>]) -> Vec<Diagnostic> {
    problems
        .iter()
        .map(|problem| {
            let id = match problem.kind() {
                ComponentError::RemovedTemplates => DiagnosticId::RemovedComposition,
                ComponentError::Template(_) => DiagnosticId::InvalidTemplate,
                _ => DiagnosticId::InvalidComponent,
            };
            Diagnostic::error(id, problem.origin().clone(), problem.kind().to_string())
        })
        .collect()
}

/// The declarations in effect: the built-ins, then
/// `<user>/components/<name>.md`, then `<project>/.henia/components/<name>.md`,
/// each shadowing the earlier; only `head` overrides a built-in. A project
/// `.henia/templates` directory is a problem.
#[must_use]
pub fn load(
    host: &impl Host,
    project: Option<&Path>,
    user: Option<&Path>,
) -> (Vec<Declaration>, Vec<Problem<ComponentError>>) {
    let mut declarations: BTreeMap<String, Declaration> = BUILTINS
        .iter()
        .map(|builtin| (builtin.as_str().to_owned(), builtin.declaration()))
        .collect();
    let mut problems = Vec::new();
    if let Some(project) = project {
        let templates = project.join(".henia").join("templates");
        // `tree` of a file lists the file itself.
        if host
            .tree(&templates)
            .is_ok_and(|files| !files.contains(&templates))
        {
            problems.push(Problem::new(
                whole_file(&templates.to_string_lossy()),
                ComponentError::RemovedTemplates,
            ));
        }
    }
    let roots = [
        user.map(|user| {
            (
                user.join("components"),
                DeclOrigin::User as fn(PathBuf) -> DeclOrigin,
            )
        }),
        project.map(|project| {
            (
                project.join(".henia").join("components"),
                DeclOrigin::Project as fn(PathBuf) -> DeclOrigin,
            )
        }),
    ];
    for (dir, origin) in roots.into_iter().flatten() {
        let files = match host.tree(&dir) {
            Ok(files) => files,
            Err(HostError::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                continue;
            }
            Err(error) => {
                problems.push(Problem::new(
                    whole_file(&dir.to_string_lossy()),
                    ComponentError::Unreadable(error.to_string()),
                ));
                continue;
            }
        };
        let mut files: Vec<PathBuf> = files
            .into_iter()
            .filter(|path| path.parent() == Some(dir.as_path()))
            .filter(|path| path.extension().is_some_and(|extension| extension == "md"))
            .collect();
        files.sort();
        for path in files {
            let (declaration, found) = read(host, &path, origin);
            problems.extend(found);
            if let Some(declaration) = declaration {
                declarations.insert(declaration.name.to_string(), declaration);
            }
        }
    }
    (declarations.into_values().collect(), problems)
}

/// The declaration in the file `path`, as [`Declaration::parse_with_problems`]
/// reads it.
fn read(
    host: &impl Host,
    path: &Path,
    origin: fn(PathBuf) -> DeclOrigin,
) -> (Option<Declaration>, Vec<Problem<ComponentError>>) {
    let at = |kind| {
        (
            None,
            vec![Problem::new(whole_file(&path.to_string_lossy()), kind)],
        )
    };
    let stem = path
        .file_stem()
        .map_or_default(|stem| stem.to_string_lossy().into_owned());
    let Ok(name) = stem.parse::<ComponentName>() else {
        return at(ComponentError::Name(stem.clone()));
    };
    let builtin = BUILTINS
        .iter()
        .find(|builtin| builtin.as_str() == name.as_str());
    let origin = match builtin {
        Some(Builtin::Head) => DeclOrigin::OverriddenHead(path.to_owned()),
        Some(_) => return at(ComponentError::Reserved(name)),
        None => origin(path.to_owned()),
    };
    match host.read(path) {
        Ok(bytes) => {
            Declaration::parse_with_problems(name, origin, &String::from_utf8_lossy(&bytes))
        }
        Err(error) => at(ComponentError::Unreadable(error.to_string())),
    }
}

/// The declarations by name, a later one shadowing an earlier.
fn by_name(declarations: &[Declaration]) -> BTreeMap<&str, &Declaration> {
    declarations
        .iter()
        .map(|declaration| (declaration.name.as_str(), declaration))
        .collect()
}

/// `items` with the sections the parser wrapped around headings dissolved.
fn dissolve(items: &[Item]) -> Vec<&Item> {
    let mut out = Vec::new();
    for item in items {
        if item.kind == "section" {
            out.extend(dissolve(&item.children));
        } else {
            out.push(item);
        }
    }
    out
}

/// Whether `item` is a reference directive, which stays as written.
fn is_reference(item: &Item) -> bool {
    Form::of(item) == Form::Text && RefKindTag::of_name(directive_name(item)).is_some()
}

/// The directive name of `item`; empty for another node.
fn directive_name(item: &Item) -> &str {
    if item.kind == "directive" {
        item.attrs.get("name").map_or("", String::as_str)
    } else {
        ""
    }
}

#[cfg(test)]
mod tests;
