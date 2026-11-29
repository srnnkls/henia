//! Component findings: the source-stage checks of the project's documents,
//! their slot-typed attributes, and each harness's expansion diagnostics.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use satz::Frontend as _;
use satz::markdown::Frontmatter;
use satz::{NodeRef, Origin, Position};
use serde_json::Value;

use super::corpus::{Base, DocKind};
use super::views::{HarnessView, Tables};
use super::{Finding, PerHarness, Raised, Reach, RuleSet, Severity, Stage};
use crate::artifact::Source;
use crate::component::{self, DeclOrigin, Declaration, Diagnostic, DiagnosticId};
use crate::library::{Library, LibrarySkill, Tier};
use crate::name::VarName;
use crate::reference::MARKDOWN;
use crate::template::{self, TemplateName};

/// The component findings, and the files the checks cover.
pub(super) fn findings(
    library: &Library,
    declarations: &[Declaration],
    loaded: &[Diagnostic],
    base: &Base<'_>,
    tables: &Tables,
    views: &[HarnessView],
    rules: &RuleSet,
) -> (Vec<Finding>, BTreeSet<PathBuf>) {
    let broken: BTreeSet<PathBuf> = library.broken().iter().map(LibrarySkill::main).collect();
    let markdown = |source: &Source| {
        source
            .path()
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
    };
    let units: Vec<&Source> = base
        .docs
        .iter()
        .filter(|doc| match doc.kind {
            DocKind::Skill | DocKind::Command | DocKind::Agent => true,
            DocKind::Resource => markdown(&doc.source),
            DocKind::Dependency | DocKind::Named(_) => false,
        })
        .map(|doc| &doc.source)
        .filter(|source| !broken.contains(source.path()))
        .collect();
    let checked: BTreeSet<PathBuf> = units
        .iter()
        .map(|source| source.path().to_owned())
        .collect();
    let user: BTreeSet<PathBuf> = declarations
        .iter()
        .filter_map(|declaration| match declaration.origin() {
            DeclOrigin::User(path) => Some(path.clone()),
            _ => None,
        })
        .collect();
    let documents: Vec<Source> = units.iter().map(|source| (*source).clone()).collect();
    let known = known(library, tables);
    let mut source: Vec<Raised> = component::check(&documents, declarations, &known)
        .iter()
        .filter(|diagnostic| {
            diagnostic.id() != DiagnosticId::UnusedComponent
                || !user.contains(&PathBuf::from(diagnostic.origin().file()))
        })
        .chain(loaded)
        .map(Raised::from)
        .collect();
    let table = by_name(declarations);
    for unit in &units {
        source.extend(slot_attributes(unit, &table, base));
    }
    let artifacts = base
        .docs
        .iter()
        .filter(|doc| matches!(doc.kind, DocKind::Skill | DocKind::Command | DocKind::Agent))
        .map(|doc| &doc.source)
        .filter(|source| !broken.contains(source.path()));
    source.extend(artifacts.filter_map(|unit| body_template(unit, &known)));
    let seen: BTreeSet<_> = source.iter().map(key).collect();
    let mut expanded = PerHarness::default();
    for view in views {
        let found = view
            .diagnostics
            .iter()
            .filter(|raised| !seen.contains(&key(raised)))
            .filter_map(|raised| {
                raised
                    .clone()
                    .finding(Stage::Expanded(Reach::Harness(view.name.clone())))
            })
            .collect();
        expanded.add(&view.name, found);
    }
    let mut out: Vec<Finding> = source
        .into_iter()
        .filter_map(|raised| raised.finding(Stage::Source))
        .collect();
    out.extend(expanded.findings(views.len()));
    let disabled = skill_disables(&units);
    out.retain(|finding| {
        let rule = finding.rule.as_str();
        let path = match &finding.at {
            super::Location::Point { path, .. } | super::Location::File(path) => Some(path),
            super::Location::Nowhere => None,
        };
        !rules.disabled(rule)
            && !path
                .and_then(|path| disabled.get(path))
                .is_some_and(|rules| rules.contains(rule))
    });
    (out, checked)
}

type Key = (String, String, Option<(u32, u32)>, String);

fn key(raised: &Raised) -> Key {
    (
        raised.rule.clone(),
        raised.origin.file().to_owned(),
        raised.origin.position().map(|at| (at.line(), at.column())),
        raised.message.clone(),
    )
}

/// The values skill templates may read: every project skill's frontmatter
/// keys and `henia.variables`, and every harness's variables.
fn known(library: &Library, tables: &Tables) -> BTreeSet<VarName> {
    let mut known = BTreeSet::new();
    for (package, _, skill) in library.ordered() {
        if package.tier() != Tier::Project {
            continue;
        }
        let frontmatter = skill.frontmatter();
        let variables = frontmatter
            .get("henia")
            .and_then(|henia| henia.get("variables"))
            .and_then(Value::as_object)
            .into_iter()
            .flat_map(serde_json::Map::keys);
        known.extend(
            frontmatter
                .keys()
                .chain(variables)
                .filter_map(|key| key.parse().ok()),
        );
    }
    known.extend(tables.targets.values().flat_map(BTreeMap::keys).cloned());
    known
}

/// The declarations by name, a later one shadowing an earlier.
fn by_name(declarations: &[Declaration]) -> BTreeMap<&str, &Declaration> {
    declarations
        .iter()
        .map(|declaration| (declaration.name().as_str(), declaration))
        .collect()
}

/// The slot-typed attributes of `unit`'s calls that name a slot no package
/// skill declares.
fn slot_attributes(
    unit: &Source,
    table: &BTreeMap<&str, &Declaration>,
    base: &Base<'_>,
) -> Vec<Raised> {
    let tree = MARKDOWN.parse(&unit.path().to_string_lossy(), unit.text());
    let mut out = Vec::new();
    visit(tree.root(), table, &mut |node, callee, name, value| {
        for slot in value.split_whitespace() {
            if declares(base, slot) {
                continue;
            }
            out.push(Raised {
                rule: DiagnosticId::InvalidAttribute.as_str().to_owned(),
                severity: Severity::Error,
                origin: node.node().origin.clone(),
                message: format!(
                    "{callee} attribute {name}: slot {slot} is not declared by any package skill"
                ),
                notes: Vec::new(),
            });
        }
    });
    out
}

/// Calls `found` with each slot-typed attribute of the directives below
/// `node`, outside text bodies.
fn visit(
    node: NodeRef<'_>,
    table: &BTreeMap<&str, &Declaration>,
    found: &mut dyn FnMut(NodeRef<'_>, &str, &str, &str),
) {
    for child in node.children() {
        let data = child.node();
        let declaration = (data.kind == "directive")
            .then(|| table.get(data.attrs.get("name")?.as_str()).copied())
            .flatten();
        let Some(declaration) = declaration else {
            visit(child, table, found);
            continue;
        };
        let callee = if declaration.name().as_str() == "include" {
            data.attrs
                .get("component")
                .and_then(|name| table.get(name.as_str()).copied())
        } else {
            Some(declaration)
        };
        if let Some(callee) = callee {
            for (name, value) in &data.attrs {
                if name != "name" && callee.takes_slots(name) {
                    found(child, callee.name().as_str(), name, value);
                }
            }
        }
        if !declaration.holds_text() {
            visit(child, table, found);
        }
    }
}

/// Whether a package skill declares `slot`, or a keyed slot enclosing it.
fn declares(base: &Base<'_>, slot: &str) -> bool {
    base.slots
        .declarations()
        .filter(|(declared, _)| super::corpus::within(slot, declared))
        .max_by_key(|(declared, _)| declared.len())
        .is_some_and(|(declared, ty)| declared == slot || ty.starts_with("keyed("))
}

/// The template problem of `unit`'s body: a syntax error, or names no
/// skill, harness or frontmatter of the package declares.
fn body_template(unit: &Source, known: &BTreeSet<VarName>) -> Option<Raised> {
    let file = unit.path().to_string_lossy().into_owned();
    let (start, lines) = Frontmatter::parse(&file, unit.text())
        .value
        .map_or((0, 0), |head| (head.body, head.lines));
    let body = &unit.text()[start..];
    if !["{{", "{%", "{#"].iter().any(|open| body.contains(open)) {
        return None;
    }
    let message = match template::parse(TemplateName::new(file.clone()), body.to_owned()) {
        Err(problem) => format!("body template: {}", problem.kind()),
        Ok(parsed) => {
            let undefined: Vec<&str> = parsed
                .undeclared()
                .iter()
                .filter(|name| !known.contains(*name))
                .map(VarName::as_str)
                .collect();
            if undefined.is_empty() {
                return None;
            }
            format!("body template: {} is undefined", undefined.join(", "))
        }
    };
    let at = Position::new(start..start, lines + 1..=lines + 1, 1).ok();
    Some(Raised {
        rule: DiagnosticId::InvalidTemplate.as_str().to_owned(),
        severity: Severity::Error,
        origin: Origin::new(file.as_str(), at).ok()?,
        message,
        notes: Vec::new(),
    })
}

/// The rules each unit's `henia.lint.disable` turns off.
fn skill_disables(units: &[&Source]) -> BTreeMap<PathBuf, BTreeSet<String>> {
    units
        .iter()
        .filter_map(|unit| {
            let path = unit.path().to_owned();
            let file = path.to_string_lossy().into_owned();
            let root = Frontmatter::parse(&file, unit.text()).value?.root?;
            let Value::Object(frontmatter) = crate::library::json(&root) else {
                return None;
            };
            let disable = frontmatter.get("henia")?.get("lint")?.get("disable")?;
            let rules: BTreeSet<String> = match disable {
                Value::String(rule) => BTreeSet::from([rule.clone()]),
                Value::Array(rules) => rules
                    .iter()
                    .filter_map(|rule| rule.as_str().map(str::to_owned))
                    .collect(),
                _ => BTreeSet::new(),
            };
            Some((path, rules))
        })
        .collect()
}
