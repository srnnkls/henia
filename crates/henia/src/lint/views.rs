//! Each harness's view of the project: its documents expanded with their
//! package's components, then rendered, with their lines mapped back to
//! the source and the diagnostics of expanding them.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::ptr;

use satz::markdown::{Document, Frontmatter, Item};
use satz::{Origin, Position};

use super::Raised;
use super::corpus::{RefNode, References, Staged, anchors, applications};
use crate::artifact::{Artifact, Source};
use crate::build::{self, BuildError, OutputContent, Plan, RenderContext};
use crate::component::{self, Declaration, DocId, Expansion, Includes as _, Unit};
use crate::config::{Config, Environment, Layer, merge};
use crate::library::{Library, Tier};
use crate::name::{HarnessName, VarName};
use crate::profile::{Extensions, HarnessConfig, ProfileLayers, wire::HarnessTable};
use crate::reference::{DocAddress, RefTarget, Reference, ResolutionRecord};

/// One harness's stage texts and expansion diagnostics.
pub(super) struct HarnessView {
    pub(super) name: HarnessName,
    pub(super) expanded: BTreeMap<PathBuf, Staged>,
    pub(super) rendered: BTreeMap<PathBuf, Staged>,
    pub(super) diagnostics: Vec<Raised>,
}

/// The harness tables lint renders for: the configured ones, else the
/// presets.
pub(super) struct Tables {
    pub(super) project: BTreeMap<HarnessName, HarnessTable>,
    pub(super) targets: BTreeMap<HarnessName, BTreeMap<VarName, String>>,
}

impl Tables {
    /// The tables of `names` from `config`, or of every preset when it
    /// configures none, and every harness's variables.
    pub(super) fn new(library: &Library, config: &Config, names: &[HarnessName]) -> Self {
        let project = if names.is_empty() {
            merge(
                &[Layer::defaults()],
                &Environment::default(),
                &Extensions::embedded(),
            )
            .map(|defaults| defaults.harnesses().tables().clone())
            .unwrap_or_default()
        } else {
            let configured = config.harnesses().tables();
            names
                .iter()
                .filter_map(|name| Some((name.clone(), configured.get(name)?.clone())))
                .collect()
        };
        Self {
            project,
            targets: build::targets(library, config),
        }
    }
}

/// The views of every harness in `tables`, and the harnesses whose plan
/// fails with why.
pub(super) fn views(
    library: &Library,
    config: &Config,
    declarations: &[Declaration],
    tables: &Tables,
    layers: &ProfileLayers,
) -> (Vec<HarnessView>, Vec<(HarnessName, String)>) {
    let mut views = Vec::new();
    let mut failed = Vec::new();
    for (name, table) in &tables.project {
        let Ok(harness) = build::harness_config(name, table, config, layers) else {
            continue;
        };
        let full = build::harness_config(name, &unheaded(table), config, layers)
            .unwrap_or_else(|_| harness.clone());
        match build::plan(
            library,
            config,
            layers,
            declarations,
            &harness,
            &RenderContext::Build,
        ) {
            Ok(plan) => {
                let view = View {
                    library,
                    harness: &harness,
                    full: &full,
                    plan: &plan,
                };
                views.push(view.run());
            }
            Err(error) => failed.push((name.clone(), message(error))),
        }
    }
    (views, failed)
}

/// What a failed plan reports.
fn message(error: BuildError) -> String {
    match error {
        BuildError::Harness { message, .. } => message,
        other => other.to_string(),
    }
}

/// `table` building every hybrid skill in full, as lint renders its body.
fn unheaded(table: &HarnessTable) -> HarnessTable {
    let mut table = table.clone();
    if let Some(skills) = &mut table.skills {
        skills.hybrid = None;
        if skills.default.as_deref() == Some("hybrid") {
            skills.default = Some("static".to_owned());
        }
    }
    table
}

/// A project document of the view and what renders it.
struct Pending<'p> {
    doc: &'p DocId,
    source: &'p Source,
    artifact: Option<&'p Artifact>,
    hybrid: bool,
}

struct View<'a> {
    library: &'a Library,
    harness: &'a HarnessConfig,
    /// The harness building hybrid skills in full.
    full: &'a HarnessConfig,
    plan: &'a Plan<'a>,
}

impl View<'_> {
    fn run(&self) -> HarnessView {
        let plan = self.plan;
        let headers = headers(plan);
        let pending = self.pending();
        let mut expansions: BTreeMap<DocId, Expansion> =
            component::expand(&plan.units, &plan.targets, self.library)
                .into_iter()
                .collect();
        let mut view = HarnessView {
            name: self.harness.name().clone(),
            expanded: BTreeMap::new(),
            rendered: BTreeMap::new(),
            diagnostics: self.included_diagnostics(&pending, &headers, &expansions),
        };
        for document in pending {
            let body = match expansions.remove(document.doc) {
                Some(Expansion::Expanded(body)) => body,
                Some(Expansion::Diagnostics(found)) => {
                    view.diagnostics
                        .extend(found.iter().map(|diagnostic| shifted(diagnostic, &headers)));
                    continue;
                }
                None => continue,
            };
            let path = document.source.path().to_owned();
            let (expanded, rendered) = self.staged(&document, &body);
            if let Some(rendered) = rendered {
                view.rendered.insert(path.clone(), rendered);
            }
            view.expanded.insert(path, expanded);
        }
        view
    }

    /// The project's skills, commands and agents, each with the artifact
    /// the harness renders of it.
    fn pending(&self) -> Vec<Pending<'_>> {
        let plan = self.plan;
        plan.units
            .iter()
            .zip(&plan.sources)
            .filter(|(unit, (tier, _))| {
                *tier == Tier::Project && !matches!(unit.doc, DocId::Resource(..))
            })
            .map(|(unit, (_, source))| Pending {
                doc: &unit.doc,
                source,
                artifact: plan
                    .pending
                    .iter()
                    .find(|pending| pending.doc == unit.doc)
                    .map(|pending| &pending.artifact),
                hybrid: matches!(&unit.doc, DocId::Skill(id) if self.harness.hybrid_skill(id.name())),
            })
            .collect()
    }

    /// The diagnostics of the documents of other packages the project's
    /// documents include, with the include sites that reach them.
    fn included_diagnostics(
        &self,
        pending: &[Pending<'_>],
        headers: &BTreeMap<String, u32>,
        expansions: &BTreeMap<DocId, Expansion>,
    ) -> Vec<Raised> {
        let units = &self.plan.units;
        let project: BTreeSet<&DocId> = pending.iter().map(|document| document.doc).collect();
        let mut included = Vec::new();
        for document in pending {
            for (target, notes) in self.included(units, headers, document.doc) {
                let unit = &units[target];
                if project.contains(&unit.doc) {
                    continue;
                }
                if let Some(Expansion::Diagnostics(found)) = expansions.get(&unit.doc) {
                    included.extend(found.iter().map(|diagnostic| {
                        let mut raised = shifted(diagnostic, headers);
                        raised.notes.extend(notes.iter().cloned());
                        raised
                    }));
                }
            }
        }
        included
    }

    /// The expanded and, when it renders, the rendered stage of `document`
    /// from its expanded `body`.
    fn staged(&self, document: &Pending<'_>, body: &Document) -> (Staged, Option<Staged>) {
        let file = document.source.path().to_string_lossy().into_owned();
        let text = document.source.text();
        let (start, lines) = Frontmatter::parse(&file, text)
            .value
            .map_or((0, 0), |head| (head.body, head.lines));
        let header = &text[..start];
        let written = body.to_string();
        let map = ItemMap::new(body, &written, &file, lines);
        let applied: BTreeSet<String> = applications(&written)
            .into_iter()
            .map(|(slot, _)| slot)
            .collect();
        let expanded = Staged {
            text: format!("{header}{written}"),
            header: lines,
            lines: (1..=line_count(&written))
                .map(|line| map.at(line))
                .collect(),
            references: None,
            head: None,
            anchors: anchors(&written),
            applied: applied.clone(),
        };
        let rendered = document.artifact.and_then(|artifact| {
            let (rendered, references) = self.render(artifact, body)?;
            let head = document
                .hybrid
                .then(|| self.head(artifact, body, text, start, lines))
                .flatten();
            let shift = header.len();
            Some(Staged {
                text: format!("{header}{rendered}"),
                header: lines,
                lines: composed(&rendered, &written, &map),
                references: Some(
                    references
                        .into_iter()
                        .map(|(span, reference)| (span.start + shift..span.end + shift, reference))
                        .collect(),
                ),
                head,
                anchors: anchors(&rendered),
                applied,
            })
        });
        (expanded, rendered)
    }

    /// The units `doc` includes, directly or through others, each with
    /// the include sites that lead to it.
    fn included(
        &self,
        units: &[Unit],
        headers: &BTreeMap<String, u32>,
        doc: &DocId,
    ) -> Vec<(usize, Vec<String>)> {
        let mut reached = Vec::new();
        let mut seen = BTreeSet::new();
        let mut pending = vec![(doc.clone(), Vec::new())];
        while let Some((from, notes)) = pending.pop() {
            let Some(unit) = units.iter().find(|unit| unit.doc == from) else {
                continue;
            };
            for item in flatten(&unit.document.children) {
                let reference = item
                    .attrs
                    .get("ref")
                    .filter(|_| item.attrs.get("name").is_some_and(|name| name == "include"));
                let Some(address) = reference.and_then(|text| text.parse::<DocAddress>().ok())
                else {
                    continue;
                };
                let Ok((target, _)) = self.library.resolve(&from, &address) else {
                    continue;
                };
                let Some(index) = units.iter().position(|unit| unit.doc == target) else {
                    continue;
                };
                if !seen.insert(index) {
                    continue;
                }
                let origin = &item.origin;
                let lines = headers.get(origin.file()).copied().unwrap_or(0);
                let site = origin.with_position(origin.position().map(|at| at.shifted(lines)));
                let mut trail = notes.clone();
                trail.push(format!("included from {site}"));
                reached.push((index, trail.clone()));
                pending.push((target, trail));
            }
        }
        reached
    }

    /// The rendered body of `artifact` from its expanded `body`, and the
    /// references it renders by byte span of that body.
    fn render(&self, artifact: &Artifact, body: &Document) -> Option<(String, References)> {
        let projection = self
            .full
            .render(artifact, Some(body), &self.plan.served, self.library)
            .ok()?;
        let (_, main) = projection.files.first()?;
        let OutputContent::Bytes(bytes) = main.content() else {
            return None;
        };
        let text = String::from_utf8_lossy(bytes).into_owned();
        let start = Frontmatter::parse("-", &text)
            .value
            .map_or(0, |head| head.body);
        let references = spans(&projection.record, start, text.len());
        Some((text[start..].to_owned(), references))
    }

    /// The rendered head of a hybrid skill, at its source `:::head`.
    fn head(
        &self,
        artifact: &Artifact,
        body: &Document,
        source: &str,
        body_start: usize,
        lines: u32,
    ) -> Option<(String, Position)> {
        let mut expanded = Document::parse(&body.file, &body.to_string()).value;
        let head = expanded.unwrap_directive("head");
        let (rendered, _) = self.render(artifact, &head)?;
        let rendered = rendered.trim_matches('\n');
        if rendered.trim().is_empty() {
            return None;
        }
        let authored = Document::parse(&body.file, &source[body_start..]).value;
        let at = flatten(&authored.children)
            .into_iter()
            .find(|item| {
                item.kind == "directive"
                    && item.attrs.get("name").is_some_and(|name| name == "head")
            })
            .and_then(|item| item.origin.position().cloned());
        let (line, column) = at.map_or((lines + 1, 1), |at| (lines + at.line(), at.column()));
        let end = line + u32::try_from(rendered.matches('\n').count()).ok()?;
        let position = Position::new(0..0, line..=end, column).ok()?;
        Some((rendered.to_owned(), position))
    }
}

/// The frontmatter lines of every unit's file.
fn headers(plan: &Plan<'_>) -> BTreeMap<String, u32> {
    plan.sources
        .iter()
        .map(|(_, source)| {
            let file = source.path().to_string_lossy().into_owned();
            let lines = Frontmatter::parse(&file, source.text())
                .value
                .map_or(0, |head| head.lines);
            (file, lines)
        })
        .collect()
}

/// `diagnostic` with its position moved past its file's frontmatter.
fn shifted(diagnostic: &component::Diagnostic, headers: &BTreeMap<String, u32>) -> Raised {
    let mut raised = Raised::from(diagnostic);
    if let Some(lines) = headers.get(raised.origin.file()) {
        raised.origin = raised
            .origin
            .with_position(raised.origin.position().map(|at| at.shifted(*lines)));
    }
    raised
}

/// The referenced spans of a rendered file of `len` bytes, relative to its
/// body at `start`.
fn spans(record: &ResolutionRecord, start: usize, len: usize) -> References {
    let mut found: References = Vec::new();
    let mut previous: Option<&Reference> = None;
    for offset in start..len {
        let Some(reference) = record.source_at(offset) else {
            previous = None;
            continue;
        };
        if previous.is_some_and(|previous| ptr::eq(previous, reference))
            && let Some((span, _)) = found.last_mut()
        {
            span.end = offset + 1 - start;
            continue;
        }
        previous = Some(reference);
        let (kind, name) = match reference.target() {
            RefTarget::Skill(address) => ("skill", address.skill().name().to_string()),
            RefTarget::Command(name) => ("command", name.to_string()),
            RefTarget::Agent(name) => ("agent", name.to_string()),
            RefTarget::Tool(name) => ("tool", name.to_string()),
            RefTarget::File { path, .. } => ("file", path.to_string()),
        };
        found.push((
            offset - start..offset + 1 - start,
            RefNode {
                kind: kind.to_owned(),
                name,
            },
        ));
    }
    found
}

/// The source line, and the call-site column of generated text, of the
/// lines of an expanded document's text.
struct ItemMap {
    /// Text line, source line, call-site column: one per item that came
    /// from the file, by text line.
    anchors: Vec<(u32, u32, Option<u32>)>,
    header: u32,
}

impl ItemMap {
    fn new(document: &Document, written: &str, file: &str, header: u32) -> Self {
        let reparsed = Document::parse(file, written).value;
        let expanded = flatten(&document.children);
        let mut anchors = Vec::new();
        let mut next = 0;
        for item in flatten(&reparsed.children) {
            let Some(found) = expanded[next.min(expanded.len())..]
                .iter()
                .position(|source| source.kind == item.kind && source.text == item.text)
            else {
                continue;
            };
            let source = expanded[next + found];
            next += found + 1;
            let Some(line) = item.origin.line() else {
                continue;
            };
            let at = match source.expansion.first() {
                Some(call) => located(&call.directive, file).map(|(at, column)| (at, Some(column))),
                None => located(&source.origin, file).map(|(at, _)| (at, None)),
            };
            if let Some((at, column)) = at {
                anchors.push((line, header + at, column));
            }
        }
        anchors.sort_by_key(|(line, _, _)| *line);
        Self { anchors, header }
    }

    /// The source position of text line `line`.
    fn at(&self, line: u32) -> (u32, Option<u32>) {
        let index = self
            .anchors
            .partition_point(|(written, _, _)| *written <= line);
        match index.checked_sub(1).map(|index| self.anchors[index]) {
            None => (self.header + line, None),
            Some((_, at, Some(column))) => (at, Some(column)),
            Some((written, at, None)) => (at + line - written, None),
        }
    }
}

/// The line and column of `origin` when it lies in `file`.
fn located(origin: &Origin, file: &str) -> Option<(u32, u32)> {
    let at = origin.position()?;
    (origin.file() == file).then(|| (at.line(), at.column()))
}

/// The source positions of the lines of `rendered`, aligned with the
/// expanded text `written` by their longest common subsequence of lines.
fn composed(rendered: &str, written: &str, map: &ItemMap) -> Vec<(u32, Option<u32>)> {
    let ours: Vec<&str> = rendered.lines().collect();
    let theirs: Vec<&str> = written.lines().collect();
    let pairs = common_lines(&ours, &theirs);
    let mut lines = Vec::with_capacity(ours.len());
    let mut last: Option<(usize, usize)> = None;
    for index in 0..ours.len() {
        if let Some(&(_, at)) = pairs.iter().find(|(line, _)| *line == index) {
            last = Some((index, at));
        }
        let at = last.map_or(index, |(from, to)| to + index - from);
        lines.push(map.at(u32::try_from(at + 1).unwrap_or(u32::MAX)));
    }
    lines
}

/// The index pairs of a longest common subsequence of `a` and `b`.
fn common_lines(a: &[&str], b: &[&str]) -> Vec<(usize, usize)> {
    let width = b.len() + 1;
    let mut table = vec![0_u32; (a.len() + 1) * width];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            table[i * width + j] = if a[i] == b[j] {
                table[(i + 1) * width + j + 1] + 1
            } else {
                table[(i + 1) * width + j].max(table[i * width + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut pairs = Vec::new();
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            pairs.push((i, j));
            i += 1;
            j += 1;
        } else if table[(i + 1) * width + j] >= table[i * width + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    pairs
}

fn line_count(text: &str) -> u32 {
    u32::try_from(text.lines().count().max(1)).unwrap_or(u32::MAX)
}

/// `items` and their descendants, in document order.
fn flatten(items: &[Item]) -> Vec<&Item> {
    let mut out = Vec::new();
    for item in items {
        out.push(item);
        out.extend(flatten(&item.children));
    }
    out
}
