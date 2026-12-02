//! Queries over the library or over files.

pub mod wire;

use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::error::Error as _;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use satz::query::{Schema, Unit};
use satz::similarity::{LoadError, Model2Vec};

use crate::artifact::Source;
use crate::component::{self, Declaration};
use crate::config::ArtifactKind;
use crate::host::Host;
use crate::library::{self, CorpusTree, Document, Library, Rendering, SkillId};
use crate::lint::ModelDir;
use crate::name::{CommandLine, NonEmpty};
use crate::preload::{self, Command, OwnCommand};
use crate::profile::HarnessConfig;
use crate::profile::ProfileLayers;
use crate::reference;
use crate::runtime::{Caller, Reading};
use crate::slots;

/// Why query input does not parse.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum QueryError {}

/// What a query reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Corpus {
    /// The library, as a harness sees it.
    Library {
        /// Rendered or canonical sources.
        view: View,
        /// The harness rendering for.
        harness: Caller,
        /// The project's profile layers.
        layers: ProfileLayers,
    },
    /// Files given with `--path`.
    Paths(NonEmpty<PathBuf>),
}

/// Which text of the library a query reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// The rendered sources.
    Rendered,
    /// The canonical sources.
    Canonical,
}

/// How rows print.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    /// Text rows.
    Rows {
        /// How much of each node prints.
        text: NodeText,
    },
    /// JSON rows.
    Json,
    /// The row count.
    Count,
}

/// How much of a node a text row prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeText {
    /// Its first line.
    FirstLine,
    /// All of it.
    Whole,
}

/// How many rows print.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    /// Every row.
    Unlimited,
    /// At most this many.
    At(NonZeroUsize),
}

/// A parsed query and how to run and print it.
#[derive(Debug, Clone)]
pub struct QueryInput {
    query: satz::query::Query,
    model: Option<ModelDir>,
    output: Output,
    limit: Limit,
}

impl QueryInput {
    /// `query`, embedding with `model`, printed as `output` up to `limit`.
    #[must_use]
    pub fn new(
        query: satz::query::Query,
        model: Option<ModelDir>,
        output: Output,
        limit: Limit,
    ) -> Self {
        Self {
            query,
            model,
            output,
            limit,
        }
    }

    /// The query.
    #[must_use]
    pub fn query(&self) -> &satz::query::Query {
        &self.query
    }

    /// How rows print.
    #[must_use]
    pub fn output(&self) -> Output {
        self.output
    }

    /// How many rows print.
    #[must_use]
    pub fn limit(&self) -> Limit {
        self.limit
    }
}

/// A query's result and the corpus problems met on the way.
#[derive(Debug)]
pub struct Answer {
    outcome: QueryOutcome,
    problems: Vec<CorpusProblem>,
    tree: satz::Tree,
}

impl Answer {
    /// What the run yields.
    #[must_use]
    pub fn outcome(&self) -> &QueryOutcome {
        &self.outcome
    }

    /// The files the corpus could not take.
    #[must_use]
    pub fn problems(&self) -> &[CorpusProblem] {
        &self.problems
    }

    /// The tree the rows' nodes belong to.
    #[must_use]
    pub fn tree(&self) -> &satz::Tree {
        &self.tree
    }
}

/// A file the corpus could not take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CorpusProblem {
    /// The file is left out.
    Omitted {
        /// The file.
        path: PathBuf,
        /// Why.
        cause: OmitCause,
    },
    /// The file cannot be read.
    Unreadable {
        /// The file.
        path: PathBuf,
        /// Why.
        cause: String,
    },
}

/// Why a file is left out of the corpus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OmitCause {
    /// Over 1 MiB.
    TooLarge,
    /// Contains NUL.
    Binary,
    /// Invalid UTF-8.
    NotUtf8,
}

/// What a query run yields.
#[derive(Debug)]
pub enum QueryOutcome {
    /// Matching rows.
    Rows(NonEmpty<satz::query::Row>),
    /// No row matches.
    NoMatches,
    /// The row count.
    Count(usize),
    /// The query failed while running.
    RunFailed(satz::query::RunError),
    /// The semantic model does not load.
    ModelFailed(LoadError),
}

/// The node types and keys queries name: the corpus's, with skills
/// qualified by `package` and the `reference` nodes [`reference::annotate`]
/// adds.
#[must_use]
pub fn schema() -> Schema {
    let mut spec = library::spec();
    spec.unit = Some(Unit::new("skill", "id").with_qualifier_key("package"));
    Schema::new(spec).unwrap_or_else(|_| unreachable!("the query schema extends core types only"))
}

/// Runs a query over a corpus.
#[must_use]
pub fn query(
    host: &impl Host,
    input: &QueryInput,
    corpus: &Corpus,
    library: &Library,
    declarations: &[Declaration],
) -> Answer {
    let mut rendered = None;
    let (corpus, problems) = match corpus {
        Corpus::Library {
            view: View::Canonical,
            ..
        } => (library::corpus(library, &Rendering::Canonical), Vec::new()),
        Corpus::Library {
            view: View::Rendered,
            harness,
            layers,
        } => {
            let reading = Reading {
                library,
                caller: harness,
                layers,
                declarations,
                consumer: crate::runtime::consumer(library),
            };
            let bodies = crate::runtime::rendered_bodies(reading);
            rendered = Some(crate::runtime::skill_syntax(reading));
            (
                library::corpus(library, &Rendering::Rendered(bodies)),
                Vec::new(),
            )
        }
        Corpus::Paths(paths) => path_corpus(host, paths),
    };
    let mut tree = corpus.tree().clone();
    reference::annotate(&mut tree);
    link_skill_references(&mut tree);
    link_shown(&mut tree, &corpus);
    if let Some(syntax) = rendered {
        link_rendered(&mut tree, &corpus, library, &syntax);
    }
    Answer {
        outcome: run(host, input, &corpus, &tree, declarations),
        problems,
        tree,
    }
}

fn run(
    host: &impl Host,
    input: &QueryInput,
    corpus: &CorpusTree,
    tree: &satz::Tree,
    declarations: &[Declaration],
) -> QueryOutcome {
    let mut environment = corpus.environment(host.now());
    environment.typed = component::typed(tree, declarations);
    if input.query.is_semantic()
        && let Some(dir) = &input.model
    {
        match Model2Vec::load(dir.as_path()) {
            Ok(model) => environment.embed = Some(Arc::new(model)),
            Err(error) => return QueryOutcome::ModelFailed(error),
        }
    }
    match input.query.run(tree, &environment) {
        Err(error) => QueryOutcome::RunFailed(error),
        Ok(rows) if input.output == Output::Count => QueryOutcome::Count(rows.len()),
        Ok(rows) => NonEmpty::new(rows).map_or(QueryOutcome::NoMatches, QueryOutcome::Rows),
    }
}

/// Adds a `link` below each skill reference, targeting the skill it names,
/// so `reaches`, `to` and `from` follow references as they follow links.
fn link_skill_references(tree: &mut satz::Tree) {
    let references: Vec<_> = tree
        .root()
        .descendants()
        .filter(|node| {
            node.node().kind == "reference"
                && node.node().attrs.get("kind").map(String::as_str) == Some("skill")
        })
        .filter_map(|node| {
            let attrs = &node.node().attrs;
            Some((
                node.id(),
                node.node().clone(),
                attrs.get("name")?.clone(),
                attrs.get("anchor").cloned(),
            ))
        })
        .collect();
    for (id, reference, name, anchor) in references {
        let mut link = satz::Node::new("link", reference.origin.clone());
        link.position = reference.position;
        link.attrs.extend([
            ("ref".to_owned(), "skill".to_owned()),
            ("target".to_owned(), name),
        ]);
        if let Some(anchor) = anchor {
            link.attrs.insert("path".to_owned(), "SKILL.md".to_owned());
            link.attrs.insert("anchor".to_owned(), anchor);
        }
        let _ = tree.append(id, link);
    }
}

/// Adds a `link` below each `henia show` code span.
fn link_shown(tree: &mut satz::Tree, corpus: &CorpusTree) {
    let links: Vec<_> = tree
        .root()
        .descendants()
        .filter_map(|node| Some((node.id(), corpus.show_link(node.node())?.0)))
        .collect();
    for (id, link) in links {
        let _ = tree.append(id, link);
    }
}

/// Adds a `link` below each code span of a rendered `SKILL.md` that is a
/// skill reference in its harness's `syntax`, and one per skill provider
/// below each `henia slots` preload.
fn link_rendered(
    tree: &mut satz::Tree,
    corpus: &CorpusTree,
    library: &Library,
    syntax: &BTreeMap<SkillId, (String, String)>,
) {
    let syntax: BTreeMap<(String, String), &(String, String)> = syntax
        .iter()
        .map(|(id, syntax)| ((id.package().to_string(), id.name().to_string()), syntax))
        .collect();
    let (config, path) = crate::runtime::project_config(crate::runtime::consumer(library));
    let resolution = OnceCell::new();
    let skill_link = |reference: &str, dest: String| {
        let target = corpus
            .skill(reference)
            .and_then(|skill| skill.node().attrs.get("id").cloned())
            .unwrap_or_else(|| reference.to_owned());
        vec![("target", target), ("dest", dest)]
    };
    let mut links = Vec::new();
    for skill in tree.root().children() {
        let attrs = &skill.node().attrs;
        let key = (
            attrs.get("package").cloned().unwrap_or_default(),
            attrs.get("id").cloned().unwrap_or_default(),
        );
        let syntax = syntax.get(&key);
        let mains = skill.children().filter(|file| {
            file.node().kind == "file"
                && file
                    .node()
                    .attrs
                    .get("main")
                    .is_some_and(|main| main == "true")
        });
        for code in mains.flat_map(satz::NodeRef::descendants).filter(|node| {
            node.node().kind == "code"
                && node
                    .node()
                    .attrs
                    .get("inline")
                    .is_some_and(|inline| inline == "true")
        }) {
            let text = code.node().text.as_str();
            let link = |attrs: Vec<(&str, String)>| {
                let mut link = satz::Node::new("link", code.node().origin.clone());
                link.position.clone_from(&code.node().position);
                text.clone_into(&mut link.text);
                link.attrs.extend(
                    attrs
                        .into_iter()
                        .map(|(key, value)| (key.to_owned(), value)),
                );
                (code.id(), link)
            };
            if let Some((prefix, suffix)) = syntax
                && let Some(name) = HarnessConfig::syntax_skill(text, (prefix, suffix))
            {
                let mut attrs = skill_link(name, text.to_owned());
                attrs.extend([
                    ("ref", "skill".to_owned()),
                    ("name", name.to_owned()),
                    ("artifact", format!("skill:{name}")),
                ]);
                links.push(link(attrs));
            }
            let Some(Command::Own(OwnCommand::Slots {
                slots: requested, ..
            })) = text
                .parse::<CommandLine>()
                .ok()
                .as_ref()
                .map(preload::classify)
            else {
                continue;
            };
            let resolution = resolution.get_or_init(|| slots::resolve(library, &config, &path));
            for (slot, skill, section) in slots::skill_providers(resolution, requested.as_slice()) {
                let address =
                    section.map_or_else(|| skill.to_string(), |anchor| format!("{skill}#{anchor}"));
                let mut attrs = skill_link(&skill.to_string(), slots::show(&address));
                if let Some(anchor) = section {
                    attrs.extend([
                        ("path", "SKILL.md".to_owned()),
                        ("anchor", anchor.to_string()),
                    ]);
                }
                attrs.extend([("ref", "slot".to_owned()), ("slot", slot.to_string())]);
                links.push(link(attrs));
            }
        }
    }
    for (id, link) in links {
        let _ = tree.append(id, link);
    }
}

/// The Markdown files at or below `paths`, each once under the cleaned
/// path it is first collected by; a named file is kept whatever its
/// extension, and only named files report their problems.
fn path_corpus(host: &impl Host, paths: &NonEmpty<PathBuf>) -> (CorpusTree, Vec<CorpusProblem>) {
    let mut problems = Vec::new();
    let mut collected: Vec<(PathBuf, bool)> = Vec::new();
    let mut seen: BTreeMap<PathBuf, usize> = BTreeMap::new();
    for root in paths {
        let found = match host.walk(root) {
            Ok(found) => found,
            Err(error) => {
                problems.push(unreadable(root, &error));
                continue;
            }
        };
        for path in found {
            let named = path == *root;
            if !(named || is_markdown(root, &path)) {
                continue;
            }
            let absolute = std::path::absolute(&path).unwrap_or_else(|_| path.clone());
            if let Some(&at) = seen.get(&absolute) {
                collected[at].1 |= named;
            } else {
                seen.insert(absolute, collected.len());
                collected.push((cleaned(&path), named));
            }
        }
    }
    let mut files = Vec::new();
    for (path, named) in collected {
        match read(host, &path) {
            Ok(text) => files.push((path, text)),
            Err(problem) if named => problems.push(problem),
            Err(_) => {}
        }
    }
    (library::documents(skill_documents(files)), problems)
}

/// `path` without `.` segments and with `..` folded, as Go's
/// `filepath.Clean` writes it.
fn cleaned(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    let clean = library::clean(&text);
    match (path.is_absolute(), clean.is_empty()) {
        (true, _) => PathBuf::from(format!("/{clean}")),
        (false, true) => PathBuf::from("."),
        (false, false) => PathBuf::from(clean),
    }
}

/// Whether `path`, below `root`, is a visible Markdown file.
fn is_markdown(root: &Path, path: &Path) -> bool {
    let hidden = path
        .strip_prefix(root)
        .unwrap_or(path)
        .iter()
        .any(|name| name.to_string_lossy().starts_with('.'));
    !hidden
        && path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
}

fn read(host: &impl Host, path: &Path) -> Result<String, CorpusProblem> {
    let omitted = |cause| CorpusProblem::Omitted {
        path: path.to_owned(),
        cause,
    };
    let bytes = host.read(path).map_err(|error| unreadable(path, &error))?;
    if bytes.len() > library::MAX_FILE {
        return Err(omitted(OmitCause::TooLarge));
    }
    if bytes.contains(&0) {
        return Err(omitted(OmitCause::Binary));
    }
    String::from_utf8(bytes).map_err(|_| omitted(OmitCause::NotUtf8))
}

fn unreadable(path: &Path, error: &crate::host::HostError) -> CorpusProblem {
    CorpusProblem::Unreadable {
        path: path.to_owned(),
        cause: error
            .source()
            .map_or_else(|| error.to_string(), ToString::to_string),
    }
}

/// The documents of `files`: each skill named after its absolute directory,
/// a name several skills share replaced by the directory as collected.
fn skill_documents(files: Vec<(PathBuf, String)>) -> Vec<Document> {
    let skill_dir = |path: &Path| {
        (path.file_name().is_some_and(|name| name == "SKILL.md"))
            .then(|| path.parent().unwrap_or(Path::new("")).to_owned())
    };
    let name = |path: &Path| {
        std::path::absolute(path)
            .ok()
            .and_then(|absolute| {
                absolute
                    .parent()
                    .and_then(Path::file_name)
                    .map(|name| name.to_string_lossy().into_owned())
            })
            .unwrap_or_default()
    };
    let mut names: BTreeMap<String, usize> = BTreeMap::new();
    for (path, _) in &files {
        if skill_dir(path).is_some() {
            *names.entry(name(path)).or_default() += 1;
        }
    }
    files
        .into_iter()
        .map(|(path, text)| {
            let skill = skill_dir(&path).map(|dir| (dir, name(&path)));
            let source = Source::new(path, text);
            let document = if skill.is_some() {
                Document::new(source, ArtifactKind::Skills)
            } else {
                Document::plain(source)
            };
            match skill {
                Some((dir, name)) if names.get(&name).is_some_and(|count| *count > 1) => {
                    document.with_id(&dir.to_string_lossy())
                }
                Some((dir, name)) if dir.file_name().is_none_or(|base| *base != *name) => {
                    document.with_name(&name)
                }
                _ => document,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
