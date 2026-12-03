//! The validation of a call against its declaration, shared by the source
//! and expanded stages.

use std::collections::BTreeMap;

use satz::markdown::Item;

use super::{
    AttrName, AttrValue, BodySpec, Children, Declaration, DiagnosticId, Form, directive_name,
    dissolve,
};
use crate::name::{ComponentName, NonEmptySet};

/// The values of the call `item`, its attributes, form and body checked
/// against `declaration`.
pub(super) fn call(
    item: &Item,
    declaration: &Declaration,
    report: &mut impl FnMut(DiagnosticId, &Item, String),
) -> BTreeMap<AttrName, AttrValue> {
    let values = arguments(item, declaration, &item.attrs, report);
    let form = Form::of(item);
    if declaration.forms.allows(form) {
        body(item, declaration, form, report);
    } else {
        report(
            DiagnosticId::WrongForm,
            item,
            format!(
                "{} cannot be called in {form} form; want {}",
                declaration.name, declaration.forms
            ),
        );
    }
    values
}

/// The typed values of `attrs`, omitted attributes at their zero value.
pub(super) fn arguments(
    item: &Item,
    declaration: &Declaration,
    attrs: &BTreeMap<String, String>,
    report: &mut impl FnMut(DiagnosticId, &Item, String),
) -> BTreeMap<AttrName, AttrValue> {
    let mut values = BTreeMap::new();
    for (key, raw) in attrs {
        if key == "name" || key == "inline" && raw == "true" {
            continue;
        }
        match declaration.attribute(key) {
            None if !declaration.open() => report(
                DiagnosticId::UnknownAttribute,
                item,
                format!("{} does not declare attribute {key}", declaration.name),
            ),
            None => {}
            Some(attribute) => match attribute.coerce(raw) {
                Ok(value) => {
                    values.insert(AttrName(key.clone()), value);
                }
                Err(error) => report(
                    DiagnosticId::InvalidAttribute,
                    item,
                    format!("{} attribute {key}: {error}", declaration.name),
                ),
            },
        }
    }
    for (key, attribute) in &declaration.attributes {
        if attrs.contains_key(&key.0) {
            continue;
        }
        if attribute.required() {
            report(
                DiagnosticId::MissingAttribute,
                item,
                format!("{} requires attribute {key}", declaration.name),
            );
        }
        values.insert(key.clone(), attribute.zero());
    }
    values
}

/// The body of a leaf or text call is its label.
fn body(
    item: &Item,
    declaration: &Declaration,
    form: Form,
    report: &mut impl FnMut(DiagnosticId, &Item, String),
) {
    let empty = if form == Form::Container {
        item.children.is_empty()
    } else {
        item.text.trim().is_empty()
    };
    match &declaration.body {
        BodySpec::None if !empty => report(
            DiagnosticId::InvalidBody,
            item,
            format!("{} takes no body", declaration.name),
        ),
        body if body.required() && empty => report(
            DiagnosticId::InvalidBody,
            item,
            format!("{} requires a body", declaration.name),
        ),
        _ => {}
    }
    let BodySpec::Markdown {
        children: Children::Only(allowed),
        ..
    } = &declaration.body
    else {
        return;
    };
    for child in dissolve(&item.children) {
        let kind = match directive_name(child) {
            "" => child.kind.as_str(),
            name => name,
        };
        if !allowed.iter().any(|name| name.as_str() == kind) {
            report(
                DiagnosticId::DisallowedChild,
                child,
                disallowed(declaration, kind, allowed),
            );
        }
    }
}

/// The message of a child `kind` outside `allowed`.
fn disallowed(
    declaration: &Declaration,
    kind: &str,
    allowed: &NonEmptySet<ComponentName>,
) -> String {
    let allowed: Vec<&str> = allowed.iter().map(ComponentName::as_str).collect();
    format!(
        "{} does not allow {kind} children; want {}",
        declaration.name,
        allowed.join(", ")
    )
}
