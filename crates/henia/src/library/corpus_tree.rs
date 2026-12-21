//! The corpus: a library's or a document set's files grafted into one satz
//! tree under `skill` nodes.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use satz::Frontend as _;
use satz::markdown::Frontmatter;
use satz::plain::Plain;
use satz::query::{CORPUS, Environment, Schema, SchemaSpec, TypeSpec, Unit};
use satz::{Frontends, Node, NodeId, NodeRef, Origin, Position, Tree};
use serde_json::Value;

use super::{Address, Library, MAIN, Part, SkillId, frontmatter, reference};
use crate::artifact::{self, Source};
use crate::config::ArtifactKind;
use crate::reference::{MARKDOWN, TYPE_SPEC, markdown};

/// Files above this size stay out of the corpus.
pub(crate) const MAX_FILE: usize = 1 << 20;

/// The bodies the corpus reads skills with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rendering {
    /// Every skill as authored.
    Canonical,
    /// These skills' `SKILL.md` bodies as a harness renders them.
    Rendered(BTreeMap<SkillId, String>),
}

/// A file a corpus reads outside a library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    source: Source,
    kind: Option<ArtifactKind>,
    dependency: bool,
    id: Option<String>,
    name: Option<String>,
}

impl Document {
    /// `source`, an artifact of `kind`.
    #[must_use]
    pub fn new(source: Source, kind: ArtifactKind) -> Self {
        Self {
            source,
            kind: Some(kind),
            dependency: false,
            id: None,
            name: None,
        }
    }

    /// `source`, of no artifact kind: a resource of the skill whose
    /// directory holds it, else a document.
    #[must_use]
    pub fn plain(source: Source) -> Self {
        Self {
            kind: None,
            ..Self::new(source, ArtifactKind::Config)
        }
    }

    /// The document comes from a dependency: only its size and sections join.
    #[must_use]
    pub fn dependency(mut self) -> Self {
        self.dependency = true;
        self
    }

    /// The skill a `SKILL.md` opens takes `id` as its id and ref, keyed only
    /// by it.
    #[must_use]
    pub fn with_id(mut self, id: &str) -> Self {
        self.id = Some(id.to_owned());
        self
    }

    /// The skill a `SKILL.md` opens takes `name` as its id and ref, keeping
    /// its frontmatter-name key.
    #[must_use]
    pub fn with_name(mut self, name: &str) -> Self {
        self.name = Some(name.to_owned());
        self
    }
}

/// Files grafted under one `corpus` root, a `skill` node per skill.
#[derive(Debug, Clone)]
pub struct CorpusTree {
    tree: Tree,
    schema: Schema,
    skills: BTreeMap<String, NodeId>,
    keys: Keys,
}

/// How a skill reference reads against the corpus keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Keys {
    /// As the library resolves it: `package:name`, or a name that resolves.
    Library,
    /// By name, any package dropped.
    Bare,
}

impl CorpusTree {
    /// The tree.
    #[must_use]
    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    /// The node types and keys the corpus carries, with `skill` as the unit.
    #[must_use]
    pub fn schema(&self) -> &Schema {
        &self.schema
    }

    /// The environment queries over the corpus run in, counting from `now`:
    /// every skill id targets its skill node, and outside a library every
    /// other key the skill is known by too.
    #[must_use]
    pub fn environment(&self, now: SystemTime) -> Environment {
        let mut environment = Environment::new(now);
        for skill in self.tree.root().children() {
            if let Some(id) = skill.node().attrs.get("id") {
                environment
                    .targets
                    .entry(id.clone())
                    .or_insert_with(|| skill.id());
            }
        }
        if self.keys == Keys::Bare {
            for (key, node) in &self.skills {
                environment.targets.entry(key.clone()).or_insert(*node);
            }
        }
        environment
    }

    /// The skill node `reference` names.
    #[must_use]
    pub fn skill(&self, reference: &str) -> Option<NodeRef<'_>> {
        let id = find(&self.skills, self.keys, reference)?;
        self.tree.get(id)
    }

    /// The `link` an inline code span `henia show <address>` stands for, at
    /// the span, and the address.
    pub(crate) fn show_link(&self, code: &Node) -> Option<(Node, Address)> {
        if code.kind != "code"
            || code
                .attrs
                .get("inline")
                .is_none_or(|inline| inline != "true")
        {
            return None;
        }
        let raw = code
            .text
            .strip_prefix("henia show ")?
            .split_whitespace()
            .next()?;
        let written = raw.trim_matches('\'');
        let address = written.parse::<Address>().ok()?;
        let name = address.skill().name().to_string();
        let target = self.skill(&name).map_or(name, |skill| {
            skill.node().attrs.get("id").cloned().unwrap_or_default()
        });
        let (path, anchor) = match address.part() {
            Part::Whole => (None, None),
            Part::Section(anchor) => (Some(MAIN.to_owned()), Some(anchor.to_string())),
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
        let mut link = Node::new("link", code.origin.clone());
        link.position.clone_from(&code.position);
        link.text = format!("henia show {raw}");
        link.attrs.extend([
            ("ref".to_owned(), "show".to_owned()),
            ("target".to_owned(), target),
            ("dest".to_owned(), format!("henia show {written}")),
        ]);
        link.attrs
            .extend(path.map(|path| ("path".to_owned(), path)));
        link.attrs
            .extend(anchor.map(|anchor| ("anchor".to_owned(), anchor)));
        Some((link, address))
    }
}

fn find(skills: &BTreeMap<String, NodeId>, keys: Keys, reference: &str) -> Option<NodeId> {
    let key = match keys {
        Keys::Library => reference,
        Keys::Bare => reference
            .split_once(':')
            .map_or(reference, |(_, name)| name),
    };
    skills.get(key).copied()
}

/// The library's skills, each with its `SKILL.md` and its resource files.
#[must_use]
pub fn corpus(library: &Library, rendering: &Rendering) -> CorpusTree {
    let mut builder = Builder::new(Keys::Library);
    let skills: Vec<_> = library
        .ordered()
        .map(|(_, id, skill)| {
            let written = reference(library, id);
            let name = id.name.to_string();
            let node = builder.skill(
                &skill.dir,
                [
                    ("id", name.clone()),
                    ("name", name.clone()),
                    ("package", id.package.to_string()),
                    ("ref", written.to_string()),
                    ("dir", skill.dir.to_string_lossy().into_owned()),
                ],
            );
            builder.skills.insert(id.to_string(), node);
            if written.package().is_none() {
                builder.skills.insert(name, node);
            }
            (id, skill, node)
        })
        .collect();
    for (id, skill, node) in skills {
        let rendered = match rendering {
            Rendering::Canonical => None,
            Rendering::Rendered(bodies) => bodies.get(id).map(String::as_str),
        };
        let main = skill.main();
        for source in &skill.files {
            let Some(rel) = skill.relative(source) else {
                continue;
            };
            if source.path() == main {
                builder.file(
                    node,
                    source,
                    MAIN,
                    Kind::Artifact(ArtifactKind::Skills),
                    rendered,
                );
            } else if !rel.split('/').any(|segment| segment.starts_with('.')) {
                builder.file(node, source, &rel, Kind::Resource, None);
            }
        }
    }
    builder.finish()
}

/// Documents outside a library: each `SKILL.md` opens a skill keyed by its
/// id, name or directory name and its frontmatter name; a plain document
/// below a skill's directory joins it as a resource, and other documents
/// join the root under their path.
#[must_use]
pub fn documents(documents: Vec<Document>) -> CorpusTree {
    let mut builder = Builder::new(Keys::Bare);
    let mut dirs: BTreeMap<PathBuf, NodeId> = BTreeMap::new();
    for document in &documents {
        let path = document.source.path();
        let Some(dir) = path.parent().filter(|_| is_main(path)) else {
            continue;
        };
        let id = document
            .id
            .clone()
            .or_else(|| document.name.clone())
            .unwrap_or_else(|| base(dir));
        let node = builder.skill(
            dir,
            [
                ("id", id.clone()),
                ("name", id.clone()),
                ("ref", id.clone()),
                ("dir", dir.to_string_lossy().into_owned()),
            ],
        );
        if let Some(name) = frontmatter_name(&document.source) {
            if let Some(skill) = builder.tree.node_mut(node) {
                skill.attrs.insert("name".to_owned(), name.clone());
            }
            if document.id.is_none() {
                builder.skills.insert(name, node);
            }
        }
        builder.skills.insert(id, node);
        dirs.insert(dir.to_owned(), node);
    }
    let root = builder.tree.root().id();
    for document in documents {
        let path = document.source.path();
        let skill = path
            .parent()
            .filter(|_| is_main(path))
            .and_then(|dir| dirs.get(dir));
        let own = document.kind.map_or(Kind::Document, Kind::Artifact);
        let owner = path
            .ancestors()
            .skip(1)
            .filter(|_| skill.is_none() && document.kind.is_none())
            .find_map(|dir| {
                let rel: Vec<_> = path
                    .strip_prefix(dir)
                    .ok()?
                    .iter()
                    .map(|segment| segment.to_string_lossy())
                    .collect();
                Some((*dirs.get(dir)?, rel.join("/")))
            });
        let (parent, rel, kind) = match (skill, owner) {
            (Some(node), _) => (*node, MAIN.to_owned(), own),
            (None, Some((node, rel))) => (node, rel, Kind::Resource),
            (None, None) => (root, path.to_string_lossy().into_owned(), own),
        };
        if document.dependency {
            builder.stub(parent, &document.source, &rel, kind);
        } else {
            builder.file(parent, &document.source, &rel, kind, None);
        }
    }
    builder.finish()
}

fn is_main(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name == MAIN)
}

fn base(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

fn frontmatter_name(source: &Source) -> Option<String> {
    match frontmatter(source.path(), source.text())?.remove("name") {
        Some(Value::String(name)) if !name.is_empty() => Some(name),
        _ => None,
    }
}

/// What a corpus file is.
#[derive(Debug, Clone, Copy)]
enum Kind {
    /// An artifact's document.
    Artifact(ArtifactKind),
    /// A skill's resource.
    Resource,
    /// A document of no artifact kind.
    Document,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Artifact(ArtifactKind::Skills) => "skill",
            Self::Artifact(ArtifactKind::Commands) => "command",
            Self::Artifact(ArtifactKind::Agents) => "agent",
            Self::Artifact(ArtifactKind::Config) => "config",
            Self::Resource => "resource",
            Self::Document => "document",
        }
    }

    /// The `name` and `artifact` attributes of a typed artifact's document.
    fn naming(self, source: &Source) -> Option<[(&'static str, String); 2]> {
        let Self::Artifact(
            kind @ (ArtifactKind::Skills | ArtifactKind::Commands | ArtifactKind::Agents),
        ) = self
        else {
            return None;
        };
        let frontmatter = frontmatter(source.path(), source.text())?;
        let name = match frontmatter.get("name") {
            Some(Value::String(name)) if !name.is_empty() => name.clone(),
            _ => {
                let path = source.path();
                let file = base(path);
                if artifact::main_file_name(kind) == Some(file.as_str()) {
                    path.parent().map_or_default(base)
                } else {
                    file.strip_suffix(".md").unwrap_or(&file).to_owned()
                }
            }
        };
        let artifact = format!("{}:{name}", self.as_str());
        Some([("name", name), ("artifact", artifact)])
    }
}

/// `body`, a rendered body's tree, with the frontmatter nodes of
/// `authored`, its authored file's tree, first: the body's lines start at
/// its own first line.
fn with_head(authored: &Tree, body: &Tree) -> Tree {
    fn copy(into: &mut Tree, parent: NodeId, node: NodeRef<'_>) {
        let Ok(id) = into.append(parent, node.node().clone()) else {
            return;
        };
        for child in node.children() {
            copy(into, id, child);
        }
    }
    let mut file = Tree::new(body.root().node().clone());
    let root = file.root().id();
    for head in authored
        .root()
        .children()
        .filter(|node| node.node().kind == "frontmatter")
    {
        copy(&mut file, root, head);
    }
    for child in body.root().children() {
        copy(&mut file, root, child);
    }
    file
}

/// A corpus under construction.
struct Builder {
    tree: Tree,
    skills: BTreeMap<String, NodeId>,
    keys: Keys,
    frontends: Frontends,
}

impl Builder {
    fn new(keys: Keys) -> Self {
        let frontends = Frontends::new(
            vec![Arc::new(markdown()), Arc::new(Plain::new())],
            Some("plain"),
        )
        .unwrap_or_else(|_| unreachable!("markdown and plain claim distinct extensions"));
        Self {
            tree: Tree::new(Node::new(CORPUS, origin("-"))),
            skills: BTreeMap::new(),
            keys,
            frontends,
        }
    }

    fn skill<const N: usize>(&mut self, dir: &Path, attrs: [(&str, String); N]) -> NodeId {
        let mut node = Node::new("skill", origin(&dir.to_string_lossy()));
        node.attrs
            .extend(attrs.map(|(key, value)| (key.to_owned(), value)));
        let root = self.tree.root().id();
        self.tree
            .append(root, node)
            .unwrap_or_else(|_| unreachable!("the corpus holds fewer than u32::MAX nodes"))
    }

    /// Grafts `source` under `parent` as `rel`, its body replaced by
    /// `rendered`; a file over 1 MiB or holding NUL stays out.
    fn file(
        &mut self,
        parent: NodeId,
        source: &Source,
        rel: &str,
        kind: Kind,
        rendered: Option<&str>,
    ) {
        let text = source.text();
        if text.len() > MAX_FILE || text.contains('\0') {
            return;
        }
        let path = source.path().to_string_lossy();
        let Some(frontend) = self.frontends.for_named(source.path()) else {
            return;
        };
        let named = Arc::new(satz::tree::Source::new(path.as_ref(), text));
        let mut file = match rendered {
            Some(body) => with_head(
                &frontend.parse(&named),
                &frontend.parse(&Arc::new(satz::tree::Source::new(path.as_ref(), body))),
            ),
            None => frontend.parse(&named),
        };
        if rendered.is_none() {
            let position = whole(&file, &named);
            let root = file.root().id();
            if let Some(node) = file.node_mut(root)
                && let Ok(origin) = node.origin.with_position(position)
            {
                node.origin = origin;
            }
        }
        let skill = self
            .tree
            .get(parent)
            .filter(|node| node.node().kind == "skill")
            .and_then(|node| node.node().attrs.get("id").cloned());
        let updates: Vec<(NodeId, Vec<(&str, String)>)> = file
            .root()
            .descendants()
            .map(|node| {
                let mut attrs = Vec::new();
                if node.node().text.contains("{{") {
                    attrs.push(("dynamic", "true".to_owned()));
                }
                if node.node().kind == "link"
                    && let Some(url) = node.node().attrs.get("url")
                    && !url.is_empty()
                    && !url.contains("{{")
                {
                    attrs.push(("dest", url.clone()));
                    if let Some(skill) = &skill
                        && let Some((target, path, anchor)) = self.target(url, skill, rel)
                    {
                        attrs.push(("target", target));
                        attrs.push(("path", path));
                        attrs.extend(anchor.map(|anchor| ("anchor", anchor)));
                    }
                }
                (node.id(), attrs)
            })
            .filter(|(_, attrs)| !attrs.is_empty())
            .collect();
        for (id, attrs) in updates {
            if let Some(node) = file.node_mut(id) {
                node.attrs.extend(
                    attrs
                        .into_iter()
                        .map(|(key, value)| (key.to_owned(), value)),
                );
            }
        }
        let root = file.root().id();
        if let Some(node) = file.node_mut(root) {
            node.attrs.extend(file_attrs(source, rel, kind));
            node.attrs.extend(
                kind.naming(source)
                    .into_iter()
                    .flatten()
                    .map(|(key, value)| (key.to_owned(), value)),
            );
        }
        let _ = self.tree.graft(parent, file);
    }

    /// Adds a dependency's `source` under `parent` as `rel`: its body for the
    /// size keys and its sections, nothing else.
    fn stub(&mut self, parent: NodeId, source: &Source, rel: &str, kind: Kind) {
        if frontmatter(source.path(), source.text()).is_none() {
            return;
        }
        let parsed = MARKDOWN.parse(&Arc::new(satz::tree::Source::new(
            source.path().to_string_lossy(),
            source.text(),
        )));
        let mut file = Node::new("file", parsed.root().node().origin.clone());
        file.body.clone_from(&parsed.root().node().body);
        file.attrs.extend(file_attrs(source, rel, kind));
        file.attrs
            .insert("dependency".to_owned(), "true".to_owned());
        file.attrs.extend(
            kind.naming(source)
                .into_iter()
                .flatten()
                .map(|(key, value)| (key.to_owned(), value)),
        );
        let Ok(id) = self.tree.append(parent, file) else {
            return;
        };
        for section in parsed
            .root()
            .descendants()
            .filter(|node| node.node().kind == "section")
        {
            let mut node = Node::new("section", section.node().origin.clone());
            node.attrs.clone_from(&section.node().attrs);
            let _ = self.tree.append(id, node);
        }
    }

    /// The skill, path inside it and anchor a link of a file at `rel` in
    /// skill `skill` points to; none for a URL or an absolute path.
    fn target(
        &self,
        url: &str,
        skill: &str,
        rel: &str,
    ) -> Option<(String, String, Option<String>)> {
        if has_scheme(url) || url.starts_with("//") || url.starts_with('~') || url.starts_with('/')
        {
            return None;
        }
        let (destination, anchor) = url
            .split_once('#')
            .map_or((url, None), |(destination, anchor)| {
                (destination, Some(anchor.to_owned()))
            });
        let anchor = anchor.filter(|anchor| !anchor.is_empty());
        let inside = if destination.is_empty() {
            rel.to_owned()
        } else {
            let dir = rel.rsplit_once('/').map_or("", |(dir, _)| dir);
            clean(&format!("{dir}/{destination}"))
        };
        let Some(outside) = inside.strip_prefix("../") else {
            return Some((skill.to_owned(), inside, anchor));
        };
        let (name, resource) = outside.split_once('/').unwrap_or((outside, ""));
        let id = find(&self.skills, self.keys, name)?;
        let target = self.tree.get(id)?.node().attrs.get("id")?.clone();
        let resource = if resource.is_empty() { MAIN } else { resource };
        Some((target, resource.to_owned(), anchor))
    }

    fn finish(self) -> CorpusTree {
        let schema = Schema::new(spec())
            .unwrap_or_else(|_| unreachable!("the corpus schema extends core types only"));
        CorpusTree {
            tree: self.tree,
            schema,
            skills: self.skills,
            keys: self.keys,
        }
    }
}

/// The node types and keys a corpus carries, with `skill` as the unit.
pub(crate) fn spec() -> SchemaSpec {
    let mut spec = SchemaSpec::default();
    let (reference, keys) = TYPE_SPEC;
    spec.types = vec![
        TypeSpec::new("skill", ["id", "name", "package", "ref", "dir"]),
        TypeSpec::new(reference, keys),
    ];
    spec.keys = BTreeMap::from([
        (
            "file".to_owned(),
            ["main", "kind", "file", "name", "artifact", "dependency"]
                .map(str::to_owned)
                .into_iter()
                .collect::<BTreeSet<_>>(),
        ),
        (
            "link".to_owned(),
            [
                "dest", "target", "path", "anchor", "ref", "name", "artifact", "slot",
            ]
            .map(str::to_owned)
            .into_iter()
            .collect(),
        ),
    ]);
    spec.unit = Some(Unit::new("skill", "id"));
    spec
}

fn file_attrs(source: &Source, rel: &str, kind: Kind) -> [(String, String); 4] {
    [
        ("path", rel.to_owned()),
        ("main", (rel == MAIN).to_string()),
        ("kind", kind.as_str().to_owned()),
        ("file", source.path().to_string_lossy().into_owned()),
    ]
    .map(|(key, value)| (key.to_owned(), value))
}

/// The whole of `source`, parsed as `file`, from its first body line past
/// the frontmatter, where henia-go places a file.
fn whole(file: &Tree, source: &Arc<satz::tree::Source>) -> Option<Position> {
    let text = source.text();
    let head = file
        .root()
        .children()
        .any(|node| node.node().kind == "frontmatter")
        .then(|| Frontmatter::parse(source).value)
        .flatten()
        .map_or(0, |head| head.lines);
    let first = head + 1;
    let last = u32::try_from(text.lines().count())
        .unwrap_or(u32::MAX)
        .max(first);
    Position::new(0..text.len(), first..=last, 1).ok()
}

/// Whether `url` starts with a URL scheme.
fn has_scheme(url: &str) -> bool {
    url.split_once(':').is_some_and(|(scheme, _)| {
        let mut chars = scheme.chars();
        chars.next().is_some_and(|c| c.is_ascii_alphabetic())
            && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

/// `path` with `.` and empty segments dropped and `..` applied, keeping the
/// `..` that leave its root.
pub(crate) fn clean(path: &str) -> String {
    let mut segments: Vec<&str> = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." if segments.last().is_some_and(|last| *last != "..") => {
                segments.pop();
            }
            segment => segments.push(segment),
        }
    }
    segments.join("/")
}

fn origin(file: &str) -> Origin {
    let file = if file.is_empty() { "-" } else { file };
    Origin::new(Arc::new(satz::tree::Source::new(file, "")), None)
        .unwrap_or_else(|_| unreachable!("a whole-file origin fits any source"))
}
