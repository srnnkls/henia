//! Expands the component calls of documents to a fixpoint, following
//! includes across documents.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use satz::markdown::{Call, Document, Item};
use satz::{Frontend as _, Origin, Position};
use serde_json::Value;

use super::{
    AttrName, AttrValue, BodySpec, Builtin, DeclOrigin, Declaration, Diagnostic, DiagnosticId,
    Expansion, Form, by_name, directive_name, dissolve, is_reference, sort, validate,
};
use crate::build::ArtifactId;
use crate::library::SkillId;
use crate::name::{Anchor, HarnessName, NonEmpty, RelPath, VarName};
use crate::reference::{DocAddress, MARKDOWN};
use crate::template::{self, Binding, Rendered, Scope, Site};

/// A document an include can name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DocId {
    /// A skill's main document.
    Skill(SkillId),
    /// A resource file of a skill.
    Resource(SkillId, RelPath),
    /// An agent.
    Agent(ArtifactId),
    /// A command.
    Command(ArtifactId),
}

impl fmt::Display for DocId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Skill(id) => write!(f, "{id}"),
            Self::Resource(id, path) => write!(f, "{id}/{path}"),
            Self::Agent(id) | Self::Command(id) => match id {
                ArtifactId::Skill(skill) => write!(f, "{skill}"),
                ArtifactId::Agent(name) => write!(f, "agent:{name}"),
                ArtifactId::Command(name) => write!(f, "command:{name}"),
            },
        }
    }
}

/// A document to expand with the components and values of its package.
#[derive(Clone)]
pub struct Unit {
    /// The document.
    pub doc: DocId,
    /// The parsed body.
    pub document: Document,
    /// The components in effect for its package.
    pub declarations: Vec<Declaration>,
    /// The values its templates read.
    pub scope: Scope,
    /// Its package harness's variables; empty reads the target's.
    pub variables: BTreeMap<VarName, String>,
}

/// The harness expanded for and every harness's variables.
#[derive(Debug, Clone)]
pub struct Targets {
    /// The harness.
    pub target: HarnessName,
    /// Each harness's variables.
    pub harnesses: BTreeMap<HarnessName, BTreeMap<VarName, String>>,
}

/// Resolves the document an `include{ref}` names.
pub trait Includes {
    /// The document and section `target` names from the document `from`.
    ///
    /// # Errors
    ///
    /// Why `target` names no document.
    fn resolve(&self, from: &DocId, target: &DocAddress)
    -> Result<(DocId, Option<Anchor>), String>;
}

/// Expands every unit for `targets`: a unit an include names expands first,
/// with its own components and values.
#[must_use]
pub fn expand(
    units: &[Unit],
    targets: &Targets,
    includes: &impl Includes,
) -> Vec<(DocId, Expansion)> {
    let graph = Graph::run(units, targets, includes);
    graph
        .states
        .into_iter()
        .zip(units)
        .map(|(state, unit)| (unit.doc.clone(), expansion(state, unit, None)))
        .collect()
}

/// [`expand`] for a render: a unit also fails with what `failed` holds for
/// its file and for each component file it calls, and with the failures of
/// each unit it includes, noted with the include that reaches it.
#[must_use]
pub fn expand_for_render(
    units: &[Unit],
    targets: &Targets,
    includes: &impl Includes,
    failed: &BTreeMap<String, Vec<Diagnostic>>,
) -> Vec<(DocId, Expansion)> {
    let graph = Graph::run(units, targets, includes);
    let mut closure = Closure {
        graph: &graph,
        failed,
        done: vec![None; units.len()],
        visiting: Vec::new(),
    };
    for at in graph.order() {
        closure.failures(at);
    }
    let failures = closure
        .done
        .into_iter()
        .map(|done| Some(done.unwrap_or_default()));
    graph
        .states
        .into_iter()
        .zip(units)
        .zip(failures)
        .map(|((state, unit), failures)| (unit.doc.clone(), expansion(state, unit, failures)))
        .collect()
}

/// [`expand`], each unit with the failures of the units it includes, noted
/// with the include that reaches them.
#[must_use]
pub fn expand_with_included(
    units: &[Unit],
    targets: &Targets,
    includes: &impl Includes,
) -> Vec<(DocId, Expansion, Vec<Diagnostic>)> {
    let graph = Graph::run(units, targets, includes);
    let failed = BTreeMap::new();
    let mut closure = Closure {
        graph: &graph,
        failed: &failed,
        done: vec![None; units.len()],
        visiting: Vec::new(),
    };
    let reached: Vec<Vec<Diagnostic>> = (0..units.len()).map(|at| closure.included(at)).collect();
    graph
        .states
        .into_iter()
        .zip(units)
        .zip(reached)
        .map(|((state, unit), reached)| (unit.doc.clone(), expansion(state, unit, None), reached))
        .collect()
}

/// The expansion `state` of `unit` yields; `failures`, when given, in place
/// of its own diagnostics.
fn expansion(state: State, unit: &Unit, failures: Option<Vec<Diagnostic>>) -> Expansion {
    match state {
        State::Done(document, own) => match NonEmpty::new(failures.unwrap_or(own)) {
            Some(diagnostics) => Expansion::Diagnostics(diagnostics),
            None => Expansion::Expanded(document),
        },
        State::Pending | State::Expanding => Expansion::Expanded(unit.document.clone()),
    }
}

/// The failures of each unit for [`expand_for_render`], once per unit.
struct Closure<'c, 'a, I> {
    graph: &'c Graph<'a, I>,
    failed: &'c BTreeMap<String, Vec<Diagnostic>>,
    done: Vec<Option<Vec<Diagnostic>>>,
    visiting: Vec<usize>,
}

impl<I> Closure<'_, '_, I> {
    fn failures(&mut self, at: usize) -> Vec<Diagnostic> {
        if let Some(done) = &self.done[at] {
            return done.clone();
        }
        if self.visiting.contains(&at) {
            return Vec::new();
        }
        self.visiting.push(at);
        let graph = self.graph;
        let mut failed: Vec<Diagnostic> = Vec::new();
        let own = match &graph.states[at] {
            State::Done(_, diagnostics) => diagnostics.as_slice(),
            State::Pending | State::Expanding => &[],
        };
        let file = graph.units[at].document.file.as_str();
        let checked = self.failed.get(file).into_iter().flatten();
        for diagnostic in checked.chain(own) {
            let seen = failed.iter().any(|known| {
                known.id == diagnostic.id
                    && known.origin == diagnostic.origin
                    && known.message == diagnostic.message
            });
            if !seen {
                failed.push(diagnostic.clone());
            }
        }
        for called in &graph.calls[at] {
            failed.extend(self.failed.get(called).into_iter().flatten().cloned());
        }
        failed.extend(self.included(at));
        sort(&mut failed);
        self.visiting.retain(|unit| *unit != at);
        self.done[at] = Some(failed.clone());
        failed
    }

    /// The failures of the units `at` includes, each noted with the
    /// include that reaches it.
    fn included(&mut self, at: usize) -> Vec<Diagnostic> {
        let mut included = Vec::new();
        for (target, site) in &self.graph.edges[at] {
            let note = format!("included from {site}");
            for mut diagnostic in self.failures(*target) {
                if !diagnostic.notes.contains(&note) {
                    diagnostic.notes.push(note.clone());
                }
                included.push(diagnostic);
            }
        }
        included
    }
}

enum State {
    Pending,
    Expanding,
    Done(Document, Vec<Diagnostic>),
}

struct Graph<'a, I> {
    units: &'a [Unit],
    targets: &'a Targets,
    includes: &'a I,
    states: Vec<State>,
    /// The units expanding through an include, with their include call.
    trail: Vec<(usize, Origin)>,
    /// The units each unit includes, with the include's call site.
    edges: Vec<Vec<(usize, Origin)>>,
    /// The component files each unit calls.
    calls: Vec<BTreeSet<String>>,
}

impl<I> Graph<'_, I> {
    /// The units in expansion order: documents, then the resources no
    /// include reached first.
    fn order(&self) -> impl Iterator<Item = usize> + '_ {
        let resource = |at: &usize| matches!(self.units[*at].doc, DocId::Resource(..));
        (0..self.units.len())
            .filter(move |at| !resource(at))
            .chain((0..self.units.len()).filter(resource))
    }
}

impl<'a, I: Includes> Graph<'a, I> {
    fn run(units: &'a [Unit], targets: &'a Targets, includes: &'a I) -> Self {
        let mut graph = Graph {
            units,
            targets,
            includes,
            states: units.iter().map(|_| State::Pending).collect(),
            trail: Vec::new(),
            edges: vec![Vec::new(); units.len()],
            calls: vec![BTreeSet::new(); units.len()],
        };
        for at in graph.order().collect::<Vec<_>>() {
            graph.expand(at);
        }
        graph
    }

    fn expand(&mut self, at: usize) {
        if !matches!(self.states[at], State::Pending) {
            return;
        }
        self.states[at] = State::Expanding;
        let units = self.units;
        let unit = &units[at];
        let mut expander = Expander {
            graph: self,
            unit: at,
            table: by_name(&unit.declarations),
            diagnostics: Vec::new(),
        };
        let mut document = unit.document.clone();
        document.children = expander.items(std::mem::take(&mut document.children), None);
        let mut diagnostics = expander.diagnostics;
        sort(&mut diagnostics);
        self.states[at] = State::Done(document, diagnostics);
    }
}

struct Expander<'g, 'a, I> {
    graph: &'g mut Graph<'a, I>,
    unit: usize,
    table: BTreeMap<&'a str, &'a Declaration>,
    diagnostics: Vec<Diagnostic>,
}

impl<I: Includes> Expander<'_, '_, I> {
    /// Expands `items`; `body` is what `::body` places in a template's output.
    fn items(&mut self, items: Vec<Item>, body: Option<&[Item]>) -> Vec<Item> {
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            out.extend(self.item(item, body));
        }
        out
    }

    fn item(&mut self, mut item: Item, body: Option<&[Item]>) -> Vec<Item> {
        if item.kind != "directive" {
            item.children = self.items(std::mem::take(&mut item.children), body);
            return vec![item];
        }
        let name = directive_name(&item).to_owned();
        if let (Some(body), "body", Form::Leaf) = (body, name.as_str(), Form::of(&item)) {
            return item.replace(body.iter().cloned());
        }
        let Some(&declaration) = self.table.get(name.as_str()) else {
            if is_reference(&item) {
                return vec![item];
            }
            self.report(
                DiagnosticId::UnknownComponent,
                &item,
                format!("unknown component {name}"),
            );
            return self.keep(item, body);
        };
        self.called(declaration);
        match declaration.origin {
            DeclOrigin::Builtin(Builtin::When | Builtin::Unless) => {
                return self.condition(item, declaration, body);
            }
            DeclOrigin::Builtin(Builtin::Include) => return self.include(item, declaration, body),
            _ => {}
        }
        if !declaration.expands() {
            let kept = self.keep(item, body);
            for item in &kept {
                self.validate(item, declaration);
            }
            return kept;
        }
        self.call(item, declaration, body)
    }

    /// `item` as written, its children expanded unless they are text; with
    /// children that expanded, re-fenced to its new nesting.
    fn keep(&mut self, item: Item, body: Option<&[Item]>) -> Vec<Item> {
        let text = self
            .table
            .get(directive_name(&item))
            .is_some_and(|declaration| matches!(declaration.body, BodySpec::Text { .. }));
        if text {
            return vec![item];
        }
        let children = self.items(item.children.clone(), body);
        if children == item.children {
            return vec![item];
        }
        let mut refenced = Item::new(item.kind.clone(), item.origin.clone());
        refenced.attrs.clone_from(&item.attrs);
        refenced.text.clone_from(&item.text);
        refenced.expansion.clone_from(&item.expansion);
        refenced.children = children;
        item.replace([refenced])
    }

    /// Renders a call of a component with a template, its body expanded
    /// first.
    fn call(
        &mut self,
        mut item: Item,
        declaration: &Declaration,
        body: Option<&[Item]>,
    ) -> Vec<Item> {
        let form = Form::of(&item);
        let grafted = match declaration.body {
            BodySpec::Text { .. } => Vec::new(),
            BodySpec::Markdown { .. } if form != Form::Container => {
                if item.text.trim().is_empty() {
                    Vec::new()
                } else {
                    let label = label_items(&item, form);
                    self.items(label, body)
                }
            }
            BodySpec::Markdown { .. } => {
                item.children = self.items(std::mem::take(&mut item.children), body);
                item.children.clone()
            }
            BodySpec::None => {
                item.children = self.items(std::mem::take(&mut item.children), body);
                Vec::new()
            }
        };
        let Some(values) = self.validate(&item, declaration) else {
            return vec![item];
        };
        let text = matches!(declaration.body, BodySpec::Text { .. }).then(|| content(&item, form));
        let Some(output) = self.output(&item, declaration, &values, text, &grafted) else {
            return vec![item];
        };
        if let DeclOrigin::OverriddenHead(_) = declaration.origin {
            item.children = output;
            return vec![item];
        }
        let inline = match output.as_slice() {
            [] => true,
            [only] => only.kind == "paragraph",
            _ => false,
        };
        if form == Form::Text && !inline {
            self.report(
                DiagnosticId::WrongForm,
                &item,
                format!(
                    "text component {} must produce inline Markdown",
                    declaration.name
                ),
            );
            if let Some(last) = output.last() {
                self.note(&last.origin);
            }
            return vec![item];
        }
        item.replace(output)
    }

    /// The template output of `call` with its `::body` replaced by
    /// `grafted`, stamped with the call and expanded.
    fn output(
        &mut self,
        call: &Item,
        declaration: &Declaration,
        values: &BTreeMap<AttrName, AttrValue>,
        text: Option<String>,
        grafted: &[Item],
    ) -> Option<Vec<Item>> {
        let file = declaration.origin.path()?.to_string_lossy().into_owned();
        let name = &declaration.name;
        if call
            .expansion
            .iter()
            .any(|step| step.definition.file() == file)
        {
            self.report(
                DiagnosticId::ComponentCycle,
                call,
                format!("component {name} reaches its own call again"),
            );
            return None;
        }
        let template = match &declaration.template {
            Ok(template) => template,
            Err(message) => {
                self.report(
                    DiagnosticId::InvalidTemplate,
                    call,
                    format!("component {name}: {message}"),
                );
                return None;
            }
        };
        let scope = self.scope(values, text);
        let rendered = match template::render(template, &scope, Site::Component(name.clone())) {
            Rendered::Text(text) => text,
            Rendered::Undefined { names, .. } => {
                let names: Vec<&str> = names.iter().map(VarName::as_str).collect();
                self.report(
                    DiagnosticId::InvalidTemplate,
                    call,
                    format!("component {name}: {} is undefined", names.join(", ")),
                );
                return None;
            }
            Rendered::Failed { message, .. } => {
                self.report(
                    DiagnosticId::InvalidTemplate,
                    call,
                    format!("component {name}: {message}"),
                );
                return None;
            }
        };
        let parsed = MARKDOWN.document(
            &Arc::new(satz::tree::Source::new(file.as_str(), rendered.as_str())),
            0,
        );
        if !parsed.problems.is_empty() {
            let problems: Vec<String> = parsed
                .problems
                .iter()
                .map(|problem| match problem.origin.position() {
                    Some(at) => format!("{}:{}: {}", at.line(), at.column(), problem.message),
                    None => problem.message.clone(),
                })
                .collect();
            self.report(
                DiagnosticId::InvalidMarkup,
                call,
                format!("component {name} output: {}", problems.join("; ")),
            );
            return None;
        }
        let mut items = parsed.value.children;
        stamp(&mut items, declaration.offset, call);
        let first_line = || {
            let line = declaration.offset + 1;
            Origin::new(
                Arc::new(satz::tree::Source::new(file.as_str(), "")),
                Position::new(0..0, line..=line, 1).ok(),
            )
        };
        let grafts = body_calls(&items);
        let head = matches!(declaration.origin, DeclOrigin::OverriddenHead(_));
        let placed = grafts > 0
            || head
            || grafted.is_empty()
            || !matches!(declaration.body, BodySpec::Markdown { .. });
        if grafts > 1 || !placed {
            let message = if grafts > 1 {
                format!("component {name} places ::body {grafts} times")
            } else {
                format!("component {name} does not place its body with ::body")
            };
            self.report(DiagnosticId::InvalidBody, call, message);
            if let Ok(origin) = first_line() {
                self.note(&origin);
            }
            return None;
        }
        Some(self.items(items, Some(grafted)))
    }

    /// What a template reads: harness variables, the unit's values, the
    /// call's attributes and a text body.
    fn scope(&self, values: &BTreeMap<AttrName, AttrValue>, text: Option<String>) -> Scope {
        let targets = self.graph.targets;
        let absent = targets
            .harnesses
            .values()
            .flat_map(BTreeMap::keys)
            .map(|name| (name.clone(), Binding::Absent));
        let current = self
            .variables()
            .into_iter()
            .flatten()
            .map(|(name, value)| (name.clone(), Binding::Value(Value::String(value.clone()))));
        let attributes = values
            .iter()
            .filter_map(|(name, value)| Some((name.0.parse().ok()?, Binding::Value(value.data()))));
        let body =
            text.and_then(|text| Some(("body".parse().ok()?, Binding::Value(Value::String(text)))));
        absent
            .chain(current)
            .chain(self.graph.units[self.unit].scope.clone())
            .chain(attributes)
            .chain(body)
            .collect()
    }

    /// The call's values when it is valid against `declaration`.
    fn validate(
        &mut self,
        item: &Item,
        declaration: &Declaration,
    ) -> Option<BTreeMap<AttrName, AttrValue>> {
        let before = self.diagnostics.len();
        let values = validate::call(item, declaration, &mut |id, item, message| {
            self.report(id, item, message);
        });
        (self.diagnostics.len() == before).then_some(values)
    }

    /// `when` keeps its body where its condition holds, `unless` where it
    /// does not.
    fn condition(
        &mut self,
        mut item: Item,
        declaration: &Declaration,
        body: Option<&[Item]>,
    ) -> Vec<Item> {
        let valid = self.validate(&item, declaration).is_some();
        let holds = self.holds(&item);
        let (true, Some(holds)) = (valid, holds) else {
            return self.keep(item, body);
        };
        if holds != matches!(declaration.origin, DeclOrigin::Builtin(Builtin::When)) {
            return Vec::new();
        }
        let children = self.items(std::mem::take(&mut item.children), body);
        item.replace(children)
    }

    /// The variables conditions and templates read: the unit's, else the
    /// target's.
    fn variables(&self) -> Option<&BTreeMap<VarName, String>> {
        let unit = &self.graph.units[self.unit];
        if !unit.variables.is_empty() {
            return Some(&unit.variables);
        }
        let targets = self.graph.targets;
        targets.harnesses.get(&targets.target)
    }

    /// Whether the condition of `item` holds for the target; none when it
    /// names an unknown target or variable.
    fn holds(&mut self, item: &Item) -> Option<bool> {
        let targets = self.graph.targets;
        let (mut holds, mut known) = (true, true);
        for (key, raw) in &item.attrs {
            match key.as_str() {
                "name" => {}
                "target" => {
                    let mut listed = false;
                    for target in raw.split_whitespace() {
                        let harness = target
                            .parse::<HarnessName>()
                            .ok()
                            .filter(|harness| targets.harnesses.contains_key(harness));
                        if let Some(harness) = harness {
                            listed = listed || harness == targets.target;
                            continue;
                        }
                        let names: Vec<&str> =
                            targets.harnesses.keys().map(HarnessName::as_str).collect();
                        self.report(
                            DiagnosticId::UnknownTarget,
                            item,
                            format!("unknown target {target}; want one of {}", names.join(", ")),
                        );
                        known = false;
                    }
                    holds = holds && listed;
                }
                _ => {
                    let variable = key.parse::<VarName>().ok().filter(|variable| {
                        targets
                            .harnesses
                            .values()
                            .any(|variables| variables.contains_key(variable))
                    });
                    let Some(variable) = variable else {
                        self.report(
                            DiagnosticId::UnknownVariable,
                            item,
                            format!("no harness declares variable {key}"),
                        );
                        known = false;
                        continue;
                    };
                    holds = holds
                        && self
                            .variables()
                            .and_then(|variables| variables.get(&variable))
                            == Some(raw);
                }
            }
        }
        known.then_some(holds)
    }

    fn include(
        &mut self,
        item: Item,
        declaration: &Declaration,
        body: Option<&[Item]>,
    ) -> Vec<Item> {
        if self.validate(&item, declaration).is_none() {
            return self.keep(item, body);
        }
        match (item.attrs.get("ref"), item.attrs.get("component")) {
            (Some(reference), None) => {
                let reference = reference.clone();
                self.include_ref(item, &reference, body)
            }
            (None, Some(component)) => {
                let component = component.clone();
                self.include_component(item, &component, body)
            }
            _ => {
                self.report(
                    DiagnosticId::InvalidInclude,
                    &item,
                    "include takes exactly one of ref and component".to_owned(),
                );
                self.keep(item, body)
            }
        }
    }

    fn include_component(&mut self, item: Item, name: &str, body: Option<&[Item]>) -> Vec<Item> {
        let Some(&target) = self.table.get(name) else {
            self.report(
                DiagnosticId::MissingInclude,
                &item,
                format!("include names unknown component {name}"),
            );
            return self.keep(item, body);
        };
        self.called(target);
        if target.origin.path().is_none() || target.body != BodySpec::None {
            self.report(
                DiagnosticId::InvalidInclude,
                &item,
                format!(
                    "include component {name} must be a declared component whose body kind is none"
                ),
            );
            return self.keep(item, body);
        }
        let mut args = item.attrs.clone();
        args.remove("component");
        let before = self.diagnostics.len();
        let values = validate::arguments(&item, target, &args, &mut |id, item, message| {
            self.report(id, item, message);
        });
        if self.diagnostics.len() > before {
            return self.keep(item, body);
        }
        match self.output(&item, target, &values, None, &[]) {
            Some(output) => item.replace(output),
            None => self.keep(item, body),
        }
    }

    /// Grafts the section of the document `reference` names, after that
    /// document has expanded.
    fn include_ref(&mut self, item: Item, reference: &str, body: Option<&[Item]>) -> Vec<Item> {
        let Ok(address) = reference.parse::<DocAddress>() else {
            return self.keep(item, body);
        };
        let units = self.graph.units;
        let resolved = self.graph.includes.resolve(&units[self.unit].doc, &address);
        let (doc, anchor) = match resolved {
            Ok(found) => found,
            Err(message) => {
                self.report(
                    DiagnosticId::MissingInclude,
                    &item,
                    format!("include {reference}: {message}"),
                );
                return self.keep(item, body);
            }
        };
        let Some(target) = units.iter().position(|unit| unit.doc == doc) else {
            let message = match &doc {
                DocId::Agent(ArtifactId::Agent(name)) => {
                    format!("include {reference}: unknown agent {name}")
                }
                DocId::Command(ArtifactId::Command(name)) => {
                    format!("include {reference}: unknown command {name}")
                }
                _ => format!("include names unknown {doc}"),
            };
            self.report(DiagnosticId::MissingInclude, &item, message);
            return self.keep(item, body);
        };
        if target != self.unit {
            self.graph.edges[self.unit].push((target, call_site(&item)));
        }
        if let State::Expanding = self.graph.states[target] {
            self.cycle(&item, target);
            return self.keep(item, body);
        }
        self.graph.trail.push((self.unit, call_site(&item)));
        self.graph.expand(target);
        self.graph.trail.pop();
        let selected = match &self.graph.states[target] {
            State::Done(document, _) => match &anchor {
                None => Some(document.children.clone()),
                Some(anchor) => section(document, anchor),
            },
            State::Pending | State::Expanding => None,
        };
        let Some(selected) = selected else {
            if let Some(anchor) = &anchor {
                self.report(
                    DiagnosticId::MissingInclude,
                    &item,
                    format!("{doc} has no section {anchor}"),
                );
            }
            return self.keep(item, body);
        };
        let grafted = transplant(&item, &selected);
        item.replace(grafted)
    }

    /// Records that the unit calls the component file of `declaration`.
    fn called(&mut self, declaration: &Declaration) {
        if let Some(path) = declaration.origin.path() {
            self.graph.calls[self.unit].insert(path.to_string_lossy().into_owned());
        }
    }

    fn cycle(&mut self, item: &Item, target: usize) {
        let doc = &self.graph.units[target].doc;
        self.report(
            DiagnosticId::IncludeCycle,
            item,
            format!("include of {doc} closes an include cycle"),
        );
        let trail = &self.graph.trail;
        let Some(from) = trail.iter().position(|(unit, _)| *unit == target) else {
            return;
        };
        let notes: Vec<String> = trail[from..]
            .iter()
            .map(|(_, site)| format!("included from {site}"))
            .collect();
        if let Some(last) = self.diagnostics.last_mut() {
            last.notes.extend(notes);
        }
    }

    /// Reports `id` at the call site of `item`, noting each component that
    /// produced it.
    fn report(&mut self, id: DiagnosticId, item: &Item, message: String) {
        let mut diagnostic = Diagnostic::error(id, call_site(item), message);
        diagnostic.notes = item
            .expansion
            .iter()
            .map(|step| {
                let line = step.definition.line().unwrap_or_default();
                format!("expanded from component {}:{line}", step.definition.file())
            })
            .collect();
        self.diagnostics.push(diagnostic);
    }

    /// Notes the component line behind the last diagnostic.
    fn note(&mut self, component: &Origin) {
        if let Some(last) = self.diagnostics.last_mut() {
            let line = component.line().unwrap_or_default();
            last.notes
                .push(format!("produced by component {}:{line}", component.file()));
        }
    }
}

/// Where a node is reported: the outermost call that produced it.
fn call_site(item: &Item) -> Origin {
    item.expansion
        .first()
        .map_or_else(|| item.origin.clone(), |step| step.directive.clone())
}

/// Places template output, parsed as its declaration file, at its lines and
/// records `call` as the step that produced it.
// shortcut: output line n maps to template line n, exact for templates whose
// tags consume no lines; upgrade when minijinja exposes output spans.
fn stamp(items: &mut [Item], offset: u32, call: &Item) {
    for item in items {
        let position = item.origin.position().map(|at| at.shifted(offset));
        let origin = item
            .origin
            .with_position(position)
            .unwrap_or_else(|_| item.origin.clone());
        item.expansion = call
            .expansion
            .iter()
            .cloned()
            .chain([Call::new(call.origin.clone(), origin.clone())])
            .collect();
        item.origin = origin;
        stamp(&mut item.children, offset, call);
    }
}

/// The `::body` calls of template output.
fn body_calls(items: &[Item]) -> usize {
    items
        .iter()
        .map(|item| {
            if directive_name(item) == "body" && Form::of(item) == Form::Leaf {
                1
            } else {
                body_calls(&item.children)
            }
        })
        .sum()
}

/// The label of a leaf or text call as Markdown items at its place.
fn label_items(call: &Item, form: Form) -> Vec<Item> {
    let mut items = MARKDOWN
        .document(
            &Arc::new(satz::tree::Source::new(
                call.origin.file(),
                call.text.as_str(),
            )),
            0,
        )
        .value
        .children;
    if let Some(at) = call.origin.position() {
        let colons = if form == Form::Text { 1 } else { 2 };
        let name = u32::try_from(directive_name(call).len()).unwrap_or_default();
        relocate(&mut items, at.line() - 1, at.column() + colons + name);
    }
    items
}

/// Moves items down `lines` lines, those on their first line `columns` right.
fn relocate(items: &mut [Item], lines: u32, columns: u32) {
    for item in items {
        if let Some(at) = item.origin.position() {
            let column = at.column() + if at.line() == 1 { columns } else { 0 };
            let position =
                Position::new(at.span(), at.line() + lines..=at.end_line() + lines, column).ok();
            if let Ok(origin) = item.origin.with_position(position) {
                item.origin = origin;
            }
        }
        relocate(&mut item.children, lines, columns);
    }
}

/// The text body of a call: its label, or a container's Markdown.
fn content(item: &Item, form: Form) -> String {
    if form != Form::Container {
        return item.text.clone();
    }
    let mut document = MARKDOWN.empty_document(item.origin.file());
    document.children.clone_from(&item.children);
    document.to_string()
}

/// The items of the section `anchor` of `document`: its heading and what
/// follows up to the next heading of its level or above.
fn section(document: &Document, anchor: &Anchor) -> Option<Vec<Item>> {
    let tree = MARKDOWN.parse(&Arc::new(satz::tree::Source::new(
        document.file.as_str(),
        document.to_string(),
    )));
    let mut sections: Vec<(String, String)> = tree
        .root()
        .descendants()
        .map(satz::NodeRef::node)
        .filter(|node| node.kind == "section")
        .map(|node| {
            let attr = |key: &str| node.attrs.get(key).cloned().unwrap_or_default();
            (attr("id"), attr("title"))
        })
        .collect();
    sections.reverse();
    find_section(&document.children, &mut sections, anchor.as_str())
}

/// Walks `items` in document order, pairing each heading with the next
/// unclaimed section of its title; `sections` is in reverse order.
fn find_section(
    items: &[Item],
    sections: &mut Vec<(String, String)>,
    anchor: &str,
) -> Option<Vec<Item>> {
    let items = dissolve(items);
    for (at, item) in items.iter().enumerate() {
        if item.kind != "heading" {
            if let Some(found) = find_section(&item.children, sections, anchor) {
                return Some(found);
            }
            continue;
        }
        let Some(index) = sections.iter().rposition(|(_, title)| *title == item.text) else {
            continue;
        };
        let (id, _) = sections[index].clone();
        sections.truncate(index);
        if id == anchor {
            let level = heading_level(item);
            let end = items[at + 1..]
                .iter()
                .position(|next| next.kind == "heading" && heading_level(next) <= level)
                .map_or(items.len(), |offset| at + 1 + offset);
            return Some(items[at..end].iter().map(|item| (*item).clone()).collect());
        }
    }
    None
}

fn heading_level(item: &Item) -> u32 {
    item.attrs
        .get("level")
        .and_then(|level| level.parse().ok())
        .unwrap_or_default()
}

/// Copies of included `items`, each recording the include `call` and the
/// place it came from.
fn transplant(call: &Item, items: &[Item]) -> Vec<Item> {
    items
        .iter()
        .map(|item| {
            let trace: Vec<Call> = call
                .expansion
                .iter()
                .cloned()
                .chain([Call::new(call.origin.clone(), call_site(item))])
                .collect();
            replica(item, &trace)
        })
        .collect()
}

fn replica(item: &Item, trace: &[Call]) -> Item {
    let mut copy = item.clone();
    copy.expansion = trace.iter().chain(&item.expansion).cloned().collect();
    copy.children = item
        .children
        .iter()
        .map(|child| replica(child, trace))
        .collect();
    copy
}
