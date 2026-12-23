//! Each harness's view of the project: its documents expanded with their
//! package's components, then rendered, with their lines mapped back to
//! the source and the diagnostics of expanding them.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::PathBuf;
use std::ptr;
use std::sync::Arc;

use satz::Frontend as _;
use satz::markdown::{Document, Frontmatter, Item};
use satz::{Origin, Position};

use super::Raised;
use super::corpus::{Narrowed, RefNode, References, Staged, anchors, applications};
use crate::artifact::{Artifact, Source};
use crate::build::{self, BuildError, OutputContent, Plan, RenderContext};
use crate::component::{self, Declaration, DocId, Expansion};
use crate::config::{Config, Environment, Layer, merge};
use crate::library::{Library, Tier};
use crate::name::{HarnessName, VarName};
use crate::profile::{Extensions, HarnessConfig, ProfileLayers, wire::HarnessTable};
use crate::reference::{
    self, MARKDOWN, RefForm, RefTarget, Reference, Resolution, ResolutionRecord,
};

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
    pub(super) fn new(config: &Config, names: &[HarnessName]) -> Self {
        let project = if names.is_empty() {
            merge(
                &[Layer::defaults()],
                &Environment::default(),
                &Extensions::embedded(),
            )
            .map_or_default(|defaults| defaults.harnesses().tables().clone())
        } else {
            let configured = config.harnesses().tables();
            names
                .iter()
                .filter_map(|name| Some((name.clone(), configured.get(name)?.clone())))
                .collect()
        };
        Self {
            project,
            targets: build::targets(config),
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
    let library = &library.distinct();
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
        let pending = self.pending();
        let docs: BTreeSet<&DocId> = pending.iter().map(|document| document.doc).collect();
        let files: BTreeSet<String> = pending
            .iter()
            .map(|document| document.source.path().to_string_lossy().into_owned())
            .collect();
        let mut expansions = BTreeMap::new();
        let mut included = Vec::new();
        for (doc, expansion, failures) in
            component::expand_with_included(&plan.units, &plan.targets, self.library)
        {
            if docs.contains(&doc) {
                included.extend(
                    failures
                        .iter()
                        .filter(|diagnostic| !files.contains(diagnostic.origin().file()))
                        .map(Raised::from),
                );
            }
            expansions.insert(doc, expansion);
        }
        let mut view = HarnessView {
            name: self.harness.name().clone(),
            expanded: BTreeMap::new(),
            rendered: BTreeMap::new(),
            diagnostics: included,
        };
        for document in pending {
            let body = match expansions.remove(document.doc) {
                Some(Expansion::Expanded(body)) => body,
                Some(Expansion::Diagnostics(found)) => {
                    view.diagnostics.extend(found.iter().map(Raised::from));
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

    /// The expanded and, when it renders, the rendered stage of `document`
    /// from its expanded `body`.
    fn staged(&self, document: &Pending<'_>, body: &Document) -> (Staged, Option<Staged>) {
        let file = document.source.path().to_string_lossy().into_owned();
        let text = document.source.text();
        let (start, lines) =
            Frontmatter::parse(&Arc::new(satz::tree::Source::new(file.as_str(), text)))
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
            narrowed: Vec::new(),
            head: None,
            anchors: anchors(&written),
            applied: applied.clone(),
        };
        let rendered = document.artifact.and_then(|artifact| {
            let (rendered, references, narrowed) = self.render(artifact, body)?;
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
                narrowed: narrowed
                    .into_iter()
                    .map(|(end, width)| (end + shift, width))
                    .collect(),
                head,
                anchors: anchors(&rendered),
                applied,
            })
        });
        (expanded, rendered)
    }

    /// The rendered body of `artifact` from its expanded `body`, the
    /// references it renders by byte span of that body, and the spans it
    /// renders narrower than written.
    fn render(
        &self,
        artifact: &Artifact,
        body: &Document,
    ) -> Option<(String, References, Narrowed)> {
        let projection = self
            .full
            .render_authored(artifact, Some(body), &self.plan.served, self.library)
            .ok()?;
        let (_, main) = projection.files.first()?;
        let OutputContent::Bytes(bytes) = main.content() else {
            return None;
        };
        let text = String::from_utf8_lossy(bytes).into_owned();
        let start = Frontmatter::parse(&Arc::new(satz::tree::Source::new("-", text.as_str())))
            .value
            .map_or(0, |head| head.body);
        let body = &text[start..];
        let recorded = spans(&projection.record, start, text.len());
        let mut references: References = recorded
            .iter()
            .map(|(span, reference)| (span.clone(), ref_node(reference)))
            .collect();
        references.extend(verbatim(body, &references, self.full.skill_syntax()));
        references.sort_by_key(|(span, _)| span.start);
        let unresolved: Vec<_> = recorded
            .into_iter()
            .filter(|(_, reference)| {
                matches!(
                    reference::resolve(reference, self.library, self.full),
                    Resolution::Unresolved { .. }
                )
            })
            .collect();
        Some((body.to_owned(), references, narrowed(&unresolved)))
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
        let mut expanded = Document::parse(
            &Arc::new(satz::tree::Source::new(
                body.file.as_str(),
                body.to_string(),
            )),
            0,
        )
        .value;
        let head = expanded.unwrap_directive("head");
        let (rendered, ..) = self.render(artifact, &head)?;
        let rendered = rendered.trim_matches('\n');
        if rendered.trim().is_empty() {
            return None;
        }
        let authored = Document::parse(
            &Arc::new(satz::tree::Source::new(
                body.file.as_str(),
                &source[body_start..],
            )),
            0,
        )
        .value;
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

/// The referenced spans of a rendered file of `len` bytes, relative to its
/// body at `start`, each with the source reference it renders.
fn spans(record: &ResolutionRecord, start: usize, len: usize) -> Vec<(Range<usize>, &Reference)> {
    let mut found: Vec<(Range<usize>, &Reference)> = Vec::new();
    for offset in start..len {
        let Some(reference) = record.source_at(offset) else {
            continue;
        };
        match found.last_mut() {
            Some((span, previous))
                if span.end == offset - start && ptr::eq(*previous, reference) =>
            {
                span.end = offset + 1 - start;
            }
            _ => found.push((offset - start..offset + 1 - start, reference)),
        }
    }
    found
}

/// The node of a rendered `reference`, its sigil past the backtick of a
/// deprecated code span.
fn ref_node(reference: &Reference) -> RefNode {
    let (kind, name) = kind_and_name(reference.target());
    let sigil = match reference.form() {
        RefForm::Deprecated => 1,
        RefForm::Directive | RefForm::Sugar => 0,
    };
    RefNode {
        kind: kind.to_owned(),
        name,
        sigil,
        alternate: None,
    }
}

/// The byte offset past each `unresolved` reference, which renders as its
/// label, and the columns it loses against its written width, which
/// henia-go renders.
// shortcut: the written width stands in for the harness's skill format; upgrade when a harness format differs in length from the sigil.
fn narrowed(unresolved: &[(Range<usize>, &Reference)]) -> Narrowed {
    unresolved
        .iter()
        .filter_map(|(span, reference)| {
            let written = reference.origin().position()?.span().len();
            let lost = u32::try_from(written.saturating_sub(span.len())).ok()?;
            Some((span.end, lost))
        })
        .collect()
}

/// The references of the code spans a rendered `body` keeps outside the
/// `recorded` spans: a skill in the harness's skill `syntax`, else a
/// backticked sigil.
fn verbatim(body: &str, recorded: &References, syntax: Option<(&str, &str)>) -> References {
    let tree = MARKDOWN.parse(&Arc::new(satz::tree::Source::new("-", body)));
    let sigils: BTreeMap<usize, Reference> = reference::recognize(&tree)
        .into_iter()
        .filter(|found| found.form() == RefForm::Deprecated)
        .filter_map(|found| Some((found.origin().position()?.span().start, found)))
        .collect();
    tree.root()
        .descendants()
        .filter(|node| {
            node.node().kind == "code"
                && node
                    .node()
                    .attrs
                    .get("inline")
                    .is_some_and(|inline| inline == "true")
        })
        .filter_map(|code| {
            let span = code.node().origin.position()?.span();
            if recorded
                .iter()
                .any(|(taken, _)| taken.start < span.end && span.start < taken.end)
            {
                return None;
            }
            let text = code.node().text.as_str();
            let skill = syntax.and_then(|syntax| HarnessConfig::syntax_skill(text, syntax));
            let sigil = sigils
                .get(&span.start)
                .map(|found| kind_and_name(found.target()));
            let (kind, name, alternate) = match (skill, sigil) {
                (Some(name), Some((kind, other))) if kind != "skill" => {
                    ("skill", name.to_owned(), Some(format!("{kind}:{other}")))
                }
                (Some(name), _) => ("skill", name.to_owned(), None),
                (None, Some((kind, name))) => (kind, name, None),
                (None, None) => return None,
            };
            Some((
                span,
                RefNode {
                    kind: kind.to_owned(),
                    name,
                    sigil: 1,
                    alternate,
                },
            ))
        })
        .collect()
}

/// The kind and name of a reference's `target`.
fn kind_and_name(target: &RefTarget) -> (&'static str, String) {
    match target {
        RefTarget::Skill(address) => ("skill", address.skill().name().to_string()),
        RefTarget::Command(name) => ("command", name.to_string()),
        RefTarget::Agent(name) => ("agent", name.to_string()),
        RefTarget::Tool(name) => ("tool", name.to_string()),
        RefTarget::File { path, .. } => ("file", path.to_string()),
    }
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
        let reparsed = Document::parse(&Arc::new(satz::tree::Source::new(file, written)), 0).value;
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
                anchors.push((line, at, column));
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
