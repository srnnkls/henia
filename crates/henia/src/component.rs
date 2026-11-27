//! Typed components: declarations, calls and their expansion.

pub mod wire;

use std::collections::BTreeMap;
use std::path::PathBuf;

use regex::Regex;
use satz::Origin;
use satz::markdown::Document;

use crate::library::Library;
use crate::name::{ComponentName, HarnessName, NonEmpty, NonEmptySet, VarName};
use crate::reference::DocAddress;
use crate::template::{Scope, Template};

/// Why a component declaration or call does not parse.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ComponentError {}

/// A component declaration.
#[derive(Debug, Clone)]
#[expect(dead_code, reason = "read in HRS-009")]
pub struct Declaration {
    name: ComponentName,
    forms: FormSet,
    attributes: BTreeMap<AttrName, Attribute>,
    body: BodySpec,
    render: Render,
    template: Template,
    origin: DeclOrigin,
    doc: Option<String>,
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

/// The forms a component may be called in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormSet(NonEmptySet<Form>);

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

/// An attribute declaration.
#[derive(Debug, Clone)]
pub enum Attribute {
    /// A call must set it.
    Required(AttrType),
    /// A call may set it.
    Optional {
        /// Its type.
        ty: AttrType,
        /// Its default; none means the type's zero value.
        default: Option<AttrValue>,
    },
}

/// An attribute's type.
#[derive(Debug, Clone)]
pub enum AttrType {
    /// Text, optionally matching a pattern.
    String {
        /// The pattern.
        matches: Option<Pattern>,
    },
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

/// A string attribute's pattern.
#[derive(Debug, Clone)]
#[expect(dead_code, reason = "read in HRS-009")]
pub struct Pattern(Regex);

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

/// A component call in a document.
#[derive(Clone)]
#[expect(dead_code, reason = "read in HRS-009")]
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

/// A problem found while expanding or rendering a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    origin: Origin,
    message: String,
}

/// What expansion yields.
#[derive(Clone)]
pub enum Expansion {
    /// The expanded document.
    Expanded(Document),
    /// Why it did not expand.
    Diagnostics(NonEmpty<Diagnostic>),
}

/// Expands the component calls of a document to a fixpoint.
#[must_use]
#[expect(clippy::todo, reason = "ported in HRS-009")]
pub fn expand(
    document: &Document,
    declarations: &[Declaration],
    scope: &Scope,
    library: &Library,
) -> Expansion {
    let _ = (document, declarations, scope, library);
    todo!()
}
