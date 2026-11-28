//! The corpus a lint stage reads: the library's documents, each in its
//! stage's text, with the link checks, `henia show` references, reference
//! artifacts and slot facts lint rules query.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use satz::Frontend as _;
use satz::lint::Corpus;
use satz::markdown::Frontmatter;
use satz::query::{Environment, Table};
use satz::similarity::Embed;
use satz::{Node, NodeId, NodeRef, Origin, Position, Tree};

use crate::artifact::Source;
use crate::component::{self, Declaration};
use crate::config::{ArtifactKind, Config, position};
use crate::library::{self, Address, Library, LibrarySkill, Part, Tier};
use crate::reference::{self, MARKDOWN};
use crate::slots::{self, InvalidCause, ProblemSite, Row, SlotKey, SlotProblem};

/// A document of the corpus and what it is.
#[derive(Debug, Clone)]
pub(super) struct Doc {
    pub(super) source: Source,
    pub(super) kind: DocKind,
}

/// What a corpus document is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DocKind {
    /// A project skill's `SKILL.md`.
    Skill,
    /// A project skill's other file.
    Resource,
    /// A project command.
    Command,
    /// A project agent.
    Agent,
    /// A dependency skill's `SKILL.md`, read for its names and sections.
    Dependency,
    /// A document named to lint that no package owns, of the artifact kind
    /// its path names.
    Named(Option<ArtifactKind>),
}

/// A document's text at a later stage and how its body lines map back to
/// its source.
#[derive(Debug, Clone)]
pub(super) struct Staged {
    /// The source frontmatter, then the stage's body.
    pub(super) text: String,
    /// The lines of the source frontmatter.
    pub(super) header: u32,
    /// The source line, and the call-site column of generated text, of
    /// each body line, 1-based; a body line past the end maps as the last.
    pub(super) lines: Vec<(u32, Option<u32>)>,
    /// The references a rendered body renders, by byte span of `text`.
    pub(super) references: Option<References>,
    /// A hybrid skill's rendered head, at its source position.
    pub(super) head: Option<(String, Position)>,
    /// The slots the expanded body applies.
    pub(super) applied: BTreeSet<String>,
    /// The heading anchors of the body.
    pub(super) anchors: BTreeSet<String>,
}

/// The references of a rendered text, by byte span.
pub(super) type References = Vec<(Range<usize>, RefNode)>;

/// A rendered reference: its kind and name.
#[derive(Debug, Clone)]
pub(super) struct RefNode {
    pub(super) kind: String,
    pub(super) name: String,
}

/// What every stage's corpus shares.
pub(super) struct Base<'a> {
    pub(super) docs: Vec<Doc>,
    pub(super) known: BTreeSet<PathBuf>,
    pub(super) slots: SlotFacts,
    pub(super) builtin: Vec<String>,
    pub(super) declarations: &'a [Declaration],
    pub(super) today: SystemTime,
    pub(super) embed: Option<Arc<dyn Embed>>,
}

/// The slot resolution, by skill file.
#[derive(Debug, Default)]
pub(super) struct SlotFacts {
    declared: BTreeMap<String, Vec<(String, String)>>,
    offered: BTreeMap<String, Vec<(String, String, Option<String>)>>,
    problems: BTreeMap<String, Vec<(String, String)>>,
    selected: Vec<String>,
}

impl SlotFacts {
    /// The facts of resolving `library` under `config`.
    pub(super) fn new(library: &Library, config: &Config, project_config: &Path) -> Self {
        let resolution = slots::resolve(library, config, project_config);
        let json = slots::json(library, &resolution, &[]);
        let mut facts = Self::default();
        for declaration in json.declarations {
            facts
                .declared
                .entry(declaration.path)
                .or_default()
                .push((declaration.slot, declaration.ty));
        }
        for provider in json.providers {
            if provider.status == "selected" {
                facts.selected.push(provider.slot.clone());
            }
            facts.offered.entry(provider.path).or_default().push((
                provider.slot,
                provider.priority,
                provider.section,
            ));
        }
        for row in slots::select(&resolution, &[]) {
            let Row::Problem(SlotProblem::Invalid {
                slot,
                at: ProblemSite::Skill(id),
                cause,
            }) = row
            else {
                continue;
            };
            let Some(path) = library
                .skill(&id)
                .map(|skill| skill.main().to_string_lossy().into_owned())
            else {
                continue;
            };
            let slot = match slot {
                SlotKey::Named(slot) => slot.to_string(),
                SlotKey::Malformed(text) => text,
                SlotKey::Table => String::new(),
            };
            let message = match cause {
                InvalidCause::Frontmatter(message)
                | InvalidCause::Application(message)
                | InvalidCause::Config(message) => message,
                InvalidCause::NoSkill(skill) => format!("no skill {skill} to provide it"),
                InvalidCause::Payload { expected, found } => {
                    format!("slot {slot} takes a {expected}, not a {found}")
                }
                InvalidCause::MissingPath(path) => format!("{path} does not exist"),
            };
            facts
                .problems
                .entry(path)
                .or_default()
                .push((slot, message));
        }
        facts
    }

    /// Whether a selected provider fills `slot`, a slot within it or one
    /// enclosing it.
    fn provided(&self, slot: &str) -> bool {
        self.selected
            .iter()
            .any(|provider| within(provider, slot) || within(slot, provider))
    }

    /// The declared slots and their types, for the slot attribute check.
    pub(super) fn declarations(&self) -> impl Iterator<Item = (&str, &str)> {
        self.declared
            .values()
            .flatten()
            .map(|(slot, ty)| (slot.as_str(), ty.as_str()))
    }
}

/// Whether `name` is `of` or lies below it.
pub(super) fn within(name: &str, of: &str) -> bool {
    name == of
        || name
            .strip_prefix(of)
            .is_some_and(|rest| rest.starts_with('.'))
}

impl Base<'_> {
    /// The documents of `library` a lint run reads: the project's skills,
    /// their files, commands and agents, its broken skills, and the
    /// dependencies' skills.
    pub(super) fn documents(library: &Library) -> Vec<Doc> {
        let mut docs = Vec::new();
        for (package, _, skill) in library.ordered() {
            let main = skill.main();
            match package.tier() {
                Tier::Project => docs.extend(skill.files().iter().map(|source| Doc {
                    source: source.clone(),
                    kind: if source.path() == main {
                        DocKind::Skill
                    } else {
                        DocKind::Resource
                    },
                })),
                Tier::Dependency | Tier::Global => {
                    docs.extend(
                        skill
                            .files()
                            .iter()
                            .filter(|source| source.path() == main)
                            .map(|source| Doc {
                                source: source.clone(),
                                kind: DocKind::Dependency,
                            }),
                    );
                }
            }
        }
        let project = |name: &crate::name::PackageName| {
            library
                .packages()
                .iter()
                .any(|package| package.name() == name && package.tier() == Tier::Project)
        };
        for skill in library.broken() {
            if project(skill.id().package()) {
                docs.extend(skill.files().iter().map(|source| Doc {
                    source: source.clone(),
                    kind: if source.path() == skill.main() {
                        DocKind::Skill
                    } else {
                        DocKind::Resource
                    },
                }));
            }
        }
        for (kind, entries) in [
            (DocKind::Command, library.commands()),
            (DocKind::Agent, library.agents()),
        ] {
            for entry in entries.iter().filter(|entry| project(&entry.package)) {
                docs.push(Doc {
                    source: entry.main.clone(),
                    kind,
                });
                docs.extend(entry.files.iter().map(|(_, source)| Doc {
                    source: source.clone(),
                    kind: DocKind::Resource,
                }));
            }
        }
        docs
    }

    /// The documents of `library` among `named`, and every other document
    /// of `named` as one no package owns, with the files and directories
    /// links may name; without any named, every document of `library`.
    pub(super) fn named(library: &Library, named: &[Source]) -> (Vec<Doc>, BTreeSet<PathBuf>) {
        let mut docs = Self::documents(library);
        let mut known = Self::known(library);
        if named.is_empty() {
            return (docs, known);
        }
        let paths: BTreeSet<&Path> = named.iter().map(Source::path).collect();
        docs.retain(|doc| doc.kind == DocKind::Dependency || paths.contains(doc.source.path()));
        let members: BTreeSet<PathBuf> = docs
            .iter()
            .map(|doc| doc.source.path().to_owned())
            .collect();
        for source in named
            .iter()
            .filter(|source| !members.contains(source.path()))
        {
            known.extend(source.path().ancestors().map(Path::to_owned));
            docs.push(Doc {
                source: source.clone(),
                kind: DocKind::Named(library::artifact_kind(source.path())),
            });
        }
        (docs, known)
    }

    /// Every file of the library and the directories holding them.
    pub(super) fn known(library: &Library) -> BTreeSet<PathBuf> {
        let mut known = BTreeSet::new();
        let files = library
            .ordered()
            .flat_map(|(_, _, skill)| skill.files())
            .chain(library.broken().iter().flat_map(LibrarySkill::files))
            .chain(
                library
                    .commands()
                    .iter()
                    .chain(library.agents())
                    .flat_map(|entry| {
                        std::iter::once(&entry.main).chain(entry.files.iter().map(|(_, file)| file))
                    }),
            );
        for file in files {
            known.extend(file.path().ancestors().map(Path::to_owned));
        }
        known
    }

    /// The corpus of one stage: each document in its `staged` text.
    pub(super) fn corpus(&self, staged: &BTreeMap<PathBuf, Staged>) -> Built {
        let mut names: BTreeMap<String, usize> = BTreeMap::new();
        for doc in &self.docs {
            if matches!(doc.kind, DocKind::Skill | DocKind::Dependency) {
                *names.entry(dir_name(doc.source.path())).or_default() += 1;
            }
        }
        let documents = self
            .docs
            .iter()
            .map(|doc| {
                let path = doc.source.path();
                let source = staged.get(path).map_or_else(
                    || doc.source.clone(),
                    |staged| Source::new(path.to_owned(), staged.text.clone()),
                );
                let document = match doc.kind {
                    DocKind::Skill => library::Document::new(source, ArtifactKind::Skills),
                    DocKind::Dependency => {
                        library::Document::new(source, ArtifactKind::Skills).dependency()
                    }
                    DocKind::Command => library::Document::new(source, ArtifactKind::Commands),
                    DocKind::Agent => library::Document::new(source, ArtifactKind::Agents),
                    DocKind::Named(Some(kind)) => library::Document::new(source, kind),
                    DocKind::Resource | DocKind::Named(None) => library::Document::plain(source),
                };
                let shared = matches!(doc.kind, DocKind::Skill | DocKind::Dependency)
                    && names.get(&dir_name(path)).is_some_and(|count| *count > 1);
                match path.parent().filter(|_| shared) {
                    Some(dir) => document.with_id(&dir.to_string_lossy()),
                    None => document,
                }
            })
            .collect();
        let corpus = library::documents(documents);
        let mut environment = corpus.environment(self.today);
        let mut tree = corpus.tree().clone();
        reference::annotate(&mut tree);
        let sources: BTreeMap<String, &Doc> = self
            .docs
            .iter()
            .map(|doc| (doc.source.path().to_string_lossy().into_owned(), doc))
            .collect();
        let files: Vec<(NodeId, String)> = tree
            .root()
            .descendants()
            .filter(|node| node.node().kind == "file")
            .filter_map(|node| Some((node.id(), node.node().attrs.get("file")?.clone())))
            .collect();
        let mut anchors = Anchors::new(staged, &self.docs);
        for (file, path) in files {
            let Some(doc) = sources.get(&path) else {
                continue;
            };
            let stage = staged.get(doc.source.path());
            let rendered = stage.and_then(|stage| stage.references.as_ref());
            mark_references(&mut tree, file, rendered.is_some());
            if doc.kind == DocKind::Dependency {
                self.slot_facts(&mut tree, file, doc, stage, &mut anchors);
                continue;
            }
            self.links(&mut tree, file, &path, &mut anchors);
            self.shown(&mut tree, &corpus, file, &mut anchors);
            if let (Some(stage), Some(references)) = (stage, rendered) {
                add_references(&mut tree, file, &path, &stage.text, references);
            }
            if let Some(stage) = stage {
                relocate(&mut tree, file, stage);
            }
            if doc.kind == DocKind::Skill {
                self.slot_facts(&mut tree, file, doc, stage, &mut anchors);
            }
            if let Some((text, at)) = stage.and_then(|stage| stage.head.as_ref()) {
                let mut head = Node::new("directive", origin(&path, Some(at.clone())));
                head.attrs.insert("name".to_owned(), "head".to_owned());
                head.text.clone_from(text);
                head.position = Some(at.clone());
                let _ = tree.append(file, head);
            }
        }
        environment.typed = component::typed(&tree, self.declarations);
        environment
            .data
            .insert("builtin".to_owned(), Table::List(self.builtin.clone()));
        environment.embed.clone_from(&self.embed);
        Built::new(tree, environment)
    }

    /// Marks each local link and image of `file` with whether its target
    /// and anchor exist.
    fn links(&self, tree: &mut Tree, file: NodeId, path: &str, anchors: &mut Anchors<'_>) {
        let links: Vec<(NodeId, String)> = subtree(tree, file)
            .filter(|node| matches!(node.node().kind.as_str(), "link" | "image"))
            .filter_map(|node| Some((node.id(), node.node().attrs.get("url")?.clone())))
            .filter(|(_, url)| !url.is_empty() && !url.contains("{{"))
            .collect();
        for (id, url) in links {
            let mut attrs = vec![("dest", url.clone())];
            let (destination, anchor) = url.split_once('#').unwrap_or((&url, ""));
            if !external(destination) {
                let local = if destination.is_empty() {
                    PathBuf::from(path)
                } else {
                    let dir = Path::new(path).parent().unwrap_or(Path::new(""));
                    PathBuf::from(format!(
                        "/{}",
                        library::clean(&format!("{}/{destination}", dir.to_string_lossy()))
                    ))
                };
                attrs.extend(self.inspect(&local, anchor, anchors));
            }
            if let Some(node) = tree.node_mut(id) {
                node.attrs.extend(
                    attrs
                        .into_iter()
                        .map(|(key, value)| (key.to_owned(), value)),
                );
            }
        }
    }

    /// Whether `local` exists, and its heading `anchor` when it names one.
    fn inspect(
        &self,
        local: &Path,
        anchor: &str,
        anchors: &mut Anchors<'_>,
    ) -> Vec<(&'static str, String)> {
        if !self.known.contains(local) {
            return vec![("exists", "false".to_owned())];
        }
        let mut attrs = vec![("exists", "true".to_owned())];
        let markdown = local
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("md"));
        if !anchor.is_empty()
            && markdown
            && let Some(found) = anchors.of(local)
        {
            attrs.push(("anchored", found.contains(anchor).to_string()));
        }
        attrs
    }

    /// Adds a `link` below each `henia show` code span of `file` naming a
    /// skill, marked with whether its file and anchor exist.
    fn shown(
        &self,
        tree: &mut Tree,
        corpus: &library::CorpusTree,
        file: NodeId,
        anchors: &mut Anchors<'_>,
    ) {
        let spans: Vec<(NodeId, Origin, String)> = subtree(tree, file)
            .filter(|node| {
                let attrs = &node.node().attrs;
                node.node().kind == "code"
                    && attrs.get("inline").is_some_and(|inline| inline == "true")
            })
            .filter_map(|node| {
                let rest = node.node().text.strip_prefix("henia show ")?;
                let address = rest
                    .split_whitespace()
                    .next()?
                    .trim_matches('\'')
                    .to_owned();
                Some((node.id(), node.node().origin.clone(), address))
            })
            .collect();
        for (id, at, written) in spans {
            let Ok(address) = written.parse::<Address>() else {
                continue;
            };
            let name = address.skill().name().to_string();
            let skill = corpus.skill(&name).map(|skill| {
                let attrs = &skill.node().attrs;
                (
                    attrs.get("id").cloned().unwrap_or_default(),
                    attrs.get("dir").cloned().unwrap_or_default(),
                )
            });
            let (path, anchor) = match address.part() {
                Part::Whole => (None, None),
                Part::Section(anchor) => (Some("SKILL.md".to_owned()), Some(anchor.to_string())),
                Part::Module { path, section } => {
                    let segments: Vec<String> = path.iter().map(ToString::to_string).collect();
                    (
                        Some(format!("{}.md", segments.join("/"))),
                        section.as_ref().map(ToString::to_string),
                    )
                }
                Part::File { path, section } => (
                    Some(path.to_string()),
                    section.as_ref().map(ToString::to_string),
                ),
            };
            let mut link = Node::new("link", at.clone());
            link.position = tree.get(id).and_then(|node| node.node().position.clone());
            let target = skill.as_ref().map_or(name, |(id, _)| id.clone());
            link.attrs.extend([
                ("ref".to_owned(), "show".to_owned()),
                ("target".to_owned(), target),
                ("dest".to_owned(), format!("henia show {written}")),
            ]);
            if let Some(path) = &path {
                link.attrs.insert("path".to_owned(), path.clone());
            }
            if let Some(anchor) = &anchor {
                link.attrs.insert("anchor".to_owned(), anchor.clone());
            }
            if let (Some((_, dir)), Some(path)) = (&skill, &path)
                && !dir.is_empty()
            {
                let local = Path::new(dir).join(path);
                for (key, value) in self.inspect(&local, anchor.as_deref().unwrap_or(""), anchors) {
                    link.attrs.insert(key.to_owned(), value);
                }
            }
            let _ = tree.append(id, link);
        }
    }

    /// Adds the slot facts of the skill `doc` below its frontmatter, or
    /// below a dependency's file.
    fn slot_facts(
        &self,
        tree: &mut Tree,
        file: NodeId,
        doc: &Doc,
        stage: Option<&Staged>,
        anchors: &mut Anchors<'_>,
    ) {
        let path = doc.source.path().to_string_lossy().into_owned();
        let source = doc.source.text();
        let head_end = Frontmatter::parse(&path, source)
            .value
            .map_or(0, |head| head.body);
        let frontmatter = &source[..head_end];
        let parent = if doc.kind == DocKind::Dependency {
            file
        } else {
            match tree
                .get(file)
                .and_then(|node| node.child(0))
                .filter(|head| head.node().kind == "frontmatter")
            {
                Some(head) => head.id(),
                None => return,
            }
        };
        let at = |slot: &str| frontmatter.find(slot).unwrap_or(0);
        let mut facts: Vec<Fact> = Vec::new();
        for (slot, ty) in self.slots.declared.get(&path).into_iter().flatten() {
            facts.push((
                vec![
                    ("role", "declare".to_owned()),
                    ("slot", slot.clone()),
                    ("type", ty.clone()),
                    ("provided", self.slots.provided(slot).to_string()),
                ],
                at(slot),
            ));
        }
        if doc.kind != DocKind::Dependency {
            for (slot, message) in self.slots.problems.get(&path).into_iter().flatten() {
                facts.push((
                    vec![
                        ("role", "problem".to_owned()),
                        ("slot", slot.clone()),
                        ("error", message.clone()),
                    ],
                    at(slot),
                ));
            }
            let found = stage.map_or_else(
                || anchors.of(doc.source.path()).cloned().unwrap_or_default(),
                |stage| stage.anchors.clone(),
            );
            facts.extend(self.offers(&path, frontmatter, &found));
            for (slot, offset) in applied(source, head_end, stage) {
                facts.push((vec![("role", "apply".to_owned()), ("slot", slot)], offset));
            }
        }
        for (attrs, offset) in facts {
            let position = position(source, offset..offset);
            let mut node = Node::new("slot", origin(&path, position.clone()));
            node.position = position;
            node.text = attrs
                .iter()
                .find(|(key, _)| *key == "slot")
                .map(|(_, slot)| slot.clone())
                .unwrap_or_default();
            node.attrs.extend(
                attrs
                    .into_iter()
                    .map(|(key, value)| (key.to_owned(), value)),
            );
            let _ = tree.append(parent, node);
        }
    }
}

/// A slot fact's attributes and its offset in its document.
type Fact = (Vec<(&'static str, String)>, usize);

impl Base<'_> {
    /// The provide facts of the skill at `path`, each at its entry in
    /// `frontmatter`, its section found among `found`.
    fn offers(&self, path: &str, frontmatter: &str, found: &BTreeSet<String>) -> Vec<Fact> {
        let offered = self.slots.offered.get(path).into_iter().flatten();
        offered
            .map(|(slot, priority, section)| {
                let mut attrs = vec![
                    ("role", "provide".to_owned()),
                    ("slot", slot.clone()),
                    ("priority", priority.clone()),
                ];
                let mut offset = frontmatter.find("provides:").and_then(|provides| {
                    let key = provides + frontmatter[provides..].find(slot.as_str())?;
                    Some((key, key + slot.len()))
                });
                if let Some(section) = section {
                    attrs.push(("section", section.clone()));
                    attrs.push(("found", found.contains(section).to_string()));
                    offset = offset.map(|(key, end)| {
                        let at = frontmatter[end..]
                            .find(section.as_str())
                            .map_or(key, |index| end + index);
                        (at, end)
                    });
                }
                (attrs, offset.map_or(0, |(key, _)| key))
            })
            .collect()
    }
}

/// The slots the skill `source` applies, each at its authored directive:
/// its stage's, or else its own.
fn applied(source: &str, head_end: usize, stage: Option<&Staged>) -> Vec<(String, usize)> {
    let authored = applications(source);
    let Some(stage) = stage else {
        return authored;
    };
    stage
        .applied
        .iter()
        .map(|slot| {
            let written = authored.iter().find(|(written, _)| written == slot);
            let at = written.map_or_else(
                || {
                    source[head_end..]
                        .find(slot.as_str())
                        .map_or(head_end, |index| head_end + index)
                },
                |(_, at)| *at,
            );
            (slot.clone(), at)
        })
        .collect()
}

/// The `:slot[…]` applications of the document `text`, each slot with the
/// offset of its directive.
pub(super) fn applications(text: &str) -> Vec<(String, usize)> {
    slots::found(text)
        .into_iter()
        .flat_map(|found| {
            let at = found.span.start;
            found.words.into_iter().map(move |slot| (slot, at))
        })
        .collect()
}

/// The heading anchors of the documents, read once each.
struct Anchors<'s> {
    staged: &'s BTreeMap<PathBuf, Staged>,
    texts: BTreeMap<&'s Path, &'s str>,
    read: BTreeMap<PathBuf, Option<BTreeSet<String>>>,
}

impl<'s> Anchors<'s> {
    fn new(staged: &'s BTreeMap<PathBuf, Staged>, docs: &'s [Doc]) -> Self {
        Self {
            staged,
            texts: docs
                .iter()
                .map(|doc| (doc.source.path(), doc.source.text()))
                .collect(),
            read: BTreeMap::new(),
        }
    }

    /// The anchors of `path`: its stage's, else its source's; none for a
    /// file whose anchors only exist once rendered.
    fn of(&mut self, path: &Path) -> Option<&BTreeSet<String>> {
        if let Some(stage) = self.staged.get(path) {
            return Some(&stage.anchors);
        }
        let texts = &self.texts;
        self.read
            .entry(path.to_owned())
            .or_insert_with(|| {
                let text = texts.get(path)?;
                let body = &text[Frontmatter::parse(&path.to_string_lossy(), text)
                    .value
                    .map_or(0, |head| head.body)..];
                let dynamic = body.contains("{{") || body.contains("id=") || body.contains("name=");
                (!dynamic).then(|| anchors(body))
            })
            .as_ref()
    }
}

/// The heading anchors of the Markdown `body`.
pub(super) fn anchors(body: &str) -> BTreeSet<String> {
    MARKDOWN
        .parse("-", body)
        .root()
        .descendants()
        .filter(|node| node.node().kind == "section")
        .filter_map(|node| node.node().attrs.get("id").cloned())
        .collect()
}

/// Whether a link destination leaves the document set: a URL, a
/// protocol-relative or absolute path, or a home path.
fn external(destination: &str) -> bool {
    let scheme = destination.split_once(':').is_some_and(|(scheme, _)| {
        let mut chars = scheme.chars();
        chars.next().is_some_and(|c| c.is_ascii_alphabetic())
            && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    });
    scheme || destination.starts_with('/') || destination.starts_with('~')
}

fn dir_name(path: &Path) -> String {
    path.parent()
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The nodes below `file`, itself included.
fn subtree(tree: &Tree, file: NodeId) -> impl Iterator<Item = NodeRef<'_>> {
    tree.get(file)
        .into_iter()
        .flat_map(|file| std::iter::once(file).chain(file.descendants()))
}

/// Gives each reference node of `file` the artifact it names, and retires
/// those a rendered body renders, whose references its record holds.
fn mark_references(tree: &mut Tree, file: NodeId, rendered: bool) {
    let references: Vec<NodeId> = subtree(tree, file)
        .filter(|node| node.node().kind == "reference")
        .map(NodeRef::id)
        .collect();
    for id in references {
        let Some(node) = tree.node_mut(id) else {
            continue;
        };
        if rendered {
            "rendered-reference".clone_into(&mut node.kind);
            continue;
        }
        let artifact = artifact(
            node.attrs.get("kind").map_or("", String::as_str),
            node.attrs.get("name").map_or("", String::as_str),
        );
        node.attrs.insert("artifact".to_owned(), artifact);
    }
}

/// The artifact a reference of `kind` names: `kind:name`, any package
/// dropped.
fn artifact(kind: &str, name: &str) -> String {
    let name = name.rsplit_once(':').map_or(name, |(_, name)| name);
    format!("{kind}:{name}")
}

/// Adds a reference node per rendered reference of `file`.
fn add_references(
    tree: &mut Tree,
    file: NodeId,
    path: &str,
    text: &str,
    references: &[(Range<usize>, RefNode)],
) {
    for (span, reference) in references {
        let position = position(text, span.clone());
        let mut node = Node::new("reference", origin(path, position.clone()));
        node.position = position;
        text.get(span.clone())
            .unwrap_or_default()
            .clone_into(&mut node.text);
        node.attrs.extend([
            ("kind".to_owned(), reference.kind.clone()),
            ("name".to_owned(), reference.name.clone()),
            (
                "artifact".to_owned(),
                artifact(&reference.kind, &reference.name),
            ),
        ]);
        let _ = tree.append(file, node);
    }
}

/// Moves every body node of `file` to the source line its stage text
/// came from.
fn relocate(tree: &mut Tree, file: NodeId, stage: &Staged) {
    let ids: Vec<NodeId> = subtree(tree, file)
        .filter(|node| {
            !std::iter::once(*node)
                .chain(node.ancestors())
                .any(|ancestor| ancestor.node().kind == "frontmatter")
        })
        .map(NodeRef::id)
        .collect();
    let map = |line: u32| -> Option<(u32, Option<u32>)> {
        let body = line.checked_sub(stage.header)?.checked_sub(1)?;
        let index = usize::try_from(body).ok()?;
        stage
            .lines
            .get(index)
            .or_else(|| stage.lines.last())
            .copied()
    };
    for id in ids {
        let Some(node) = tree.node_mut(id) else {
            continue;
        };
        let Some(at) = node.origin.position().cloned() else {
            continue;
        };
        let (Some((line, column)), Some((end, _))) = (map(at.line()), map(at.end_line())) else {
            continue;
        };
        let (end, column) = match column {
            Some(column) => (line, column),
            None => (end.max(line), at.column()),
        };
        if let Ok(moved) = Position::new(at.span(), line..=end, column) {
            node.origin = node.origin.with_position(Some(moved));
        }
    }
}

pub(super) fn origin(file: &str, position: Option<Position>) -> Origin {
    Origin::new(file, position)
        .or_else(|_| Origin::new("-", None))
        .unwrap_or_else(|_| unreachable!("the origin names a file"))
}

/// A stage's corpus, with what turns its diagnostics into findings.
pub(super) struct Built {
    pub(super) corpus: Corpus,
    /// The dependency files, whose findings are dropped.
    dependencies: BTreeSet<String>,
    /// Each skill directory's first file.
    mains: BTreeMap<String, String>,
}

impl Built {
    fn new(tree: Tree, environment: Environment) -> Self {
        let mut dependencies = BTreeSet::new();
        let mut mains = BTreeMap::new();
        for node in tree.root().descendants() {
            let data = node.node();
            if data.kind == "file"
                && data
                    .attrs
                    .get("dependency")
                    .is_some_and(|flag| flag == "true")
                && let Some(file) = data.attrs.get("file")
            {
                dependencies.insert(file.clone());
            }
            if data.kind == "skill"
                && let Some(file) = node
                    .children()
                    .find(|child| child.node().kind == "file")
                    .and_then(|child| child.node().attrs.get("file").cloned())
            {
                mains.insert(data.origin.file().to_owned(), file);
            }
        }
        let mut corpus =
            Corpus::new([], environment).unwrap_or_else(|_| unreachable!("an empty corpus fits"));
        corpus.tree = tree;
        Self {
            corpus,
            dependencies,
            mains,
        }
    }

    /// The file an origin reports: a skill's for its directory.
    pub(super) fn file<'o>(&'o self, origin: &'o Origin) -> &'o str {
        self.mains
            .get(origin.file())
            .map_or(origin.file(), String::as_str)
    }

    /// Whether `file` is a dependency's.
    pub(super) fn dependency(&self, file: &str) -> bool {
        self.dependencies.contains(file)
    }
}
