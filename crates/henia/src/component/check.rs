//! The source-stage component checks, and the typed attributes queries see.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use satz::markdown::{Frontmatter, Item, YamlNode, YamlValue};
use satz::query::{Attribute as Typed, Typed as TypedAttributes};
use satz::{Origin, Position, Tree};

use super::{
    AttrValue, BodySpec, DeclOrigin, Declaration, Diagnostic, DiagnosticId, by_name,
    directive_name, is_reference, sort, validate, whole_file,
};
use crate::artifact::Source;
use crate::name::VarName;
use crate::reference::MARKDOWN;

/// Checks the component calls of `documents` against `declarations` as
/// authored, the fields each declared template reads against its attributes
/// and the `known` skill values, and reports components nothing calls.
#[must_use]
pub fn check(
    documents: &[Source],
    declarations: &[Declaration],
    known: &BTreeSet<VarName>,
) -> Vec<Diagnostic> {
    let table = by_name(declarations);
    let mut checker = Checker {
        table: &table,
        used: BTreeSet::new(),
        diagnostics: Vec::new(),
        shift: 0,
    };
    for source in documents {
        checker.document(source);
    }
    let Checker {
        mut used,
        mut diagnostics,
        ..
    } = checker;
    for declaration in table.values() {
        if declaration.origin.path().is_none() {
            continue;
        }
        diagnostics.extend(unknown_fields(declaration, known));
        let name = declaration.name.as_str();
        used.extend(
            template_uses(declaration)
                .into_iter()
                .filter(|use_| use_ != name),
        );
    }
    for declaration in table.values() {
        let unused = matches!(
            declaration.origin,
            DeclOrigin::Project(_) | DeclOrigin::User(_)
        ) && !used.contains(declaration.name.as_str());
        if let (true, Some(path)) = (unused, declaration.origin.path()) {
            diagnostics.push(Diagnostic {
                severity: satz::lint::Severity::Warning,
                ..Diagnostic::error(
                    DiagnosticId::UnusedComponent,
                    whole_file(&path.to_string_lossy()),
                    format!("component {} is never called", declaration.name),
                )
            });
        }
    }
    sort(&mut diagnostics);
    diagnostics
}

struct Checker<'a> {
    table: &'a BTreeMap<&'a str, &'a Declaration>,
    used: BTreeSet<String>,
    diagnostics: Vec<Diagnostic>,
    /// The frontmatter lines before the body being checked.
    shift: u32,
}

impl Checker<'_> {
    fn document(&mut self, source: &Source) {
        let file = source.path().to_string_lossy().into_owned();
        let text = source.text();
        let parsed = Frontmatter::parse(&Arc::new(satz::tree::Source::new(file.as_str(), text)));
        if let Some(problem) = parsed.problems.into_iter().next() {
            self.diagnostics.push(Diagnostic::error(
                DiagnosticId::InvalidMarkup,
                problem.origin,
                problem.message,
            ));
            return;
        }
        let (body, shift) = parsed.value.as_ref().map_or((0, 0), |head| {
            if let Some((line, column)) = head.root.as_ref().and_then(layout_key) {
                let at = Position::new(0..0, line..=line, column).ok();
                self.diagnostics.push(Diagnostic::error(
                    DiagnosticId::RemovedComposition,
                    Origin::new(Arc::new(satz::tree::Source::new(file.as_str(), "")), at)
                        .unwrap_or_else(|_| whole_file(&file)),
                    "henia.layout is removed; compose with components".to_owned(),
                ));
            }
            (head.body, head.lines)
        });
        self.shift = shift;
        let document = MARKDOWN.document(
            &Arc::new(satz::tree::Source::new(
                file.as_str(),
                text.get(body..).unwrap_or_default(),
            )),
            0,
        );
        self.diagnostics
            .extend(markup_diagnostics(document.problems, shift));
        self.visit(&document.value.children);
    }

    fn at(&self, origin: &Origin) -> Origin {
        shifted(origin, self.shift)
    }

    fn report(&mut self, id: DiagnosticId, item: &Item, message: String) {
        let origin = self.at(&item.origin);
        self.diagnostics
            .push(Diagnostic::error(id, origin, message));
    }

    fn visit(&mut self, items: &[Item]) {
        for item in items {
            let name = directive_name(item);
            if item.kind == "directive" {
                self.used.insert(name.to_owned());
                if let (Some(component), "include") = (item.attrs.get("component"), name) {
                    self.used.insert(component.clone());
                }
                match self.table.get(name) {
                    None if is_reference(item) => {}
                    None => self.report(
                        DiagnosticId::UnknownComponent,
                        item,
                        format!("unknown component {name}"),
                    ),
                    Some(declaration) => {
                        self.call(item, declaration);
                        if let BodySpec::Text { .. } = declaration.body {
                            continue;
                        }
                    }
                }
            }
            self.visit(&item.children);
        }
    }

    fn call(&mut self, item: &Item, declaration: &Declaration) {
        validate::call(item, declaration, &mut |id, item, message| {
            self.report(id, item, message);
        });
    }
}

/// The diagnostics of the satz markup `problems` of a body `shift` lines
/// below the top of its file.
pub(crate) fn markup_diagnostics(
    problems: Vec<satz::markdown::Problem>,
    shift: u32,
) -> Vec<Diagnostic> {
    problems
        .into_iter()
        .map(|problem| {
            let (id, message) = markup_problem(&problem.message);
            Diagnostic::error(id, shifted(&problem.origin, shift), message)
        })
        .collect()
}

fn shifted(origin: &Origin, lines: u32) -> Origin {
    origin
        .with_position(origin.position().map(|at| at.shifted(lines)))
        .unwrap_or_else(|_| origin.clone())
}

/// The id and message of a satz markup problem, which prefixes known ids.
fn markup_problem(message: &str) -> (DiagnosticId, String) {
    match message.split_once(": ") {
        Some(("duplicate-attribute", rest)) => (DiagnosticId::DuplicateAttribute, rest.to_owned()),
        Some(("unclosed-directive", rest)) => (DiagnosticId::UnclosedDirective, rest.to_owned()),
        _ => (DiagnosticId::InvalidMarkup, message.to_owned()),
    }
}

/// The line and column of the `henia.layout` key in its file.
fn layout_key(root: &YamlNode) -> Option<(u32, u32)> {
    let entry = |node: &'_ YamlNode, key: &str| -> Option<(YamlNode, YamlNode)> {
        match &node.value {
            YamlValue::Mapping(pairs) => pairs
                .iter()
                .find(|(name, _)| matches!(&name.value, YamlValue::Scalar(text) if text == key))
                .cloned(),
            _ => None,
        }
    };
    let (_, henia) = entry(root, "henia")?;
    let (key, _) = entry(&henia, "layout")?;
    Some((key.line, key.column))
}

/// `unknown-field` for each name the template of `declaration` reads that is
/// neither an attribute nor `known`, at its first use.
fn unknown_fields(declaration: &Declaration, known: &BTreeSet<VarName>) -> Vec<Diagnostic> {
    let Some(path) = declaration.origin.path() else {
        return Vec::new();
    };
    let Ok(template) = &declaration.template else {
        return Vec::new();
    };
    let file = path.to_string_lossy();
    let text = template.source();
    let source = Arc::new(satz::tree::Source::new(file.as_ref(), text));
    let text_body = matches!(declaration.body, BodySpec::Text { .. });
    template
        .undeclared()
        .iter()
        .filter(|name| {
            declaration.attribute(name.as_str()).is_none()
                && !known.contains(*name)
                && !(text_body && name.as_str() == "body")
        })
        .map(|name| {
            let at = first_use(text, name.as_str()).map(|offset| {
                let before = &text[..offset];
                let line = u32::try_from(before.matches('\n').count()).unwrap_or(u32::MAX) + 1;
                let column = offset - before.rfind('\n').map_or(0, |newline| newline + 1) + 1;
                let line = declaration.offset + line;
                Position::new(
                    offset..offset,
                    line..=line,
                    u32::try_from(column).unwrap_or(u32::MAX),
                )
                .ok()
            });
            Diagnostic::error(
                DiagnosticId::UnknownField,
                Origin::new(Arc::clone(&source), at.flatten())
                    .unwrap_or_else(|_| whole_file(&file)),
                format!(
                    "field {name} is neither an attribute of {} nor a known skill value",
                    declaration.name
                ),
            )
        })
        .collect()
}

/// The byte offset of the first `name` a tag of the template `text` reads as
/// a variable: outside strings, not after a `.`.
fn first_use(text: &str, name: &str) -> Option<usize> {
    let mut at = 0;
    while let Some(found) = text.get(at..)?.find('{') {
        let open = at + found;
        let close = match text.get(open + 1..open + 2) {
            Some("{") => "}}",
            Some("%") => "%}",
            Some("#") => "#}",
            _ => {
                at = open + 1;
                continue;
            }
        };
        let inner_start = open + 2;
        let end = text[inner_start..]
            .find(close)
            .map_or(text.len(), |found| inner_start + found);
        if close != "#}"
            && let Some(offset) = identifier(&text[inner_start..end], name)
        {
            return Some(inner_start + offset);
        }
        at = end;
    }
    None
}

/// The offset of `name` as a whole identifier in the tag text `inner`.
fn identifier(inner: &str, name: &str) -> Option<usize> {
    let bytes = inner.as_bytes();
    let mut quote = None;
    let mut i = 0;
    while i < bytes.len() {
        let byte = bytes[i];
        match quote {
            Some(open) => {
                if byte == b'\\' {
                    i += 1;
                } else if byte == open {
                    quote = None;
                }
                i += 1;
            }
            None if byte == b'"' || byte == b'\'' => {
                quote = Some(byte);
                i += 1;
            }
            None if byte.is_ascii_alphabetic() || byte == b'_' => {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let after_dot = inner[..start].trim_end().ends_with('.');
                if &inner[start..i] == name && !after_dot {
                    return Some(start);
                }
            }
            None => i += 1,
        }
    }
    None
}

/// The components the template of `declaration` calls.
fn template_uses(declaration: &Declaration) -> BTreeSet<String> {
    let document = MARKDOWN
        .document(
            &Arc::new(satz::tree::Source::new(
                "template",
                declaration
                    .template
                    .as_ref()
                    .map_or("", crate::template::Template::source),
            )),
            0,
        )
        .value;
    let mut uses = BTreeSet::new();
    let mut pending: Vec<&Item> = document.children.iter().collect();
    while let Some(item) = pending.pop() {
        let name = directive_name(item);
        if !name.is_empty() {
            uses.insert(name.to_owned());
            if let (Some(component), "include") = (item.attrs.get("component"), name) {
                uses.insert(component.clone());
            }
        }
        pending.extend(&item.children);
    }
    uses
}

/// The attribute values of the declared directives of `tree`, typed by
/// their declarations, for queries to compare by type.
#[must_use]
pub fn typed(tree: &Tree, declarations: &[Declaration]) -> TypedAttributes {
    let table = by_name(declarations);
    tree.root()
        .descendants()
        .filter_map(|node| {
            let data = node.node();
            if data.kind != "directive" {
                return None;
            }
            let declaration = table.get(data.attrs.get("name")?.as_str())?;
            let attributes: BTreeMap<String, Typed> = data
                .attrs
                .iter()
                .filter_map(|(key, raw)| {
                    let typed = match declaration.attribute(key)?.coerce(raw).ok()? {
                        AttrValue::Boolean(flag) => Typed::Flag(flag),
                        AttrValue::Number(amount) => Typed::Amount(amount),
                        AttrValue::List(members) => Typed::Members(members),
                        AttrValue::String(_) => return None,
                    };
                    Some((key.clone(), typed))
                })
                .collect();
            (!attributes.is_empty()).then(|| (node.id(), attributes))
        })
        .collect()
}
