//! References from prose to skills, commands, agents, tools and files.

use std::fmt;
use std::ops::Range;
use std::str::FromStr;

use std::sync::{Arc, LazyLock};

use satz::markdown::{Claim, InlineRule, Markdown};
use satz::tree::Source;
use satz::{Frontend as _, Node, NodeId, NodeRef, Origin, Tree};

use crate::build::ArtifactId;
use crate::component::{DocId, Includes};
use crate::library::{self, Address, AddressError, Library, Lookup, Part, SkillId, SkillRef};
use crate::name::{Anchor, ArtifactName, ModuleSegment, PackageName, RelPath, ToolName};
use crate::profile::HarnessConfig;

/// Why a reference cannot be read or resolved.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ReferenceError {}

/// A document an include or a `ref` attribute names: `skill:git`, `$git`,
/// `git`; `agent:reviewer`, `@reviewer`; `command:plan`, `/plan`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocAddress {
    /// A skill or a part of one.
    Skill(Address),
    /// An agent.
    Agent(ArtifactAddress),
    /// A command.
    Command(ArtifactAddress),
}

/// A whole agent or command, without module or path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactAddress {
    package: Option<PackageName>,
    name: ArtifactName,
    anchor: Option<Anchor>,
}

impl ArtifactAddress {
    /// The package, when named.
    #[must_use]
    pub fn package(&self) -> Option<&PackageName> {
        self.package.as_ref()
    }

    /// The agent or command.
    #[must_use]
    pub fn name(&self) -> &ArtifactName {
        &self.name
    }

    /// The section, when named.
    #[must_use]
    pub fn anchor(&self) -> Option<&Anchor> {
        self.anchor.as_ref()
    }
}

impl fmt::Display for ArtifactAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(package) = &self.package {
            write!(f, "{package}:")?;
        }
        write!(f, "{}", self.name)?;
        match &self.anchor {
            Some(anchor) => write!(f, "#{anchor}"),
            None => Ok(()),
        }
    }
}

impl FromStr for DocAddress {
    type Err = AddressError;

    fn from_str(text: &str) -> Result<Self, AddressError> {
        let invalid = || AddressError::NotAnAddress(text.to_owned());
        let (rest, anchor) = match text.split_once('#') {
            Some((rest, anchor)) => (rest, Some(anchor.parse().map_err(|_| invalid())?)),
            None => (text, None),
        };
        let sigil = rest
            .chars()
            .next()
            .and_then(|sigil| Some((RefKindTag::of_sigil(sigil)?, &rest[sigil.len_utf8()..])));
        let prefix = || {
            let (kind, name) = rest.split_once(':')?;
            Some((RefKindTag::of_name(kind)?, name))
        };
        let (kind, rest) = sigil.or_else(prefix).unwrap_or((RefKindTag::Skill, rest));
        let (package, rest) = match rest.split_once(':') {
            Some((package, name)) => (Some(package.parse().map_err(|_| invalid())?), name),
            None => (None, rest),
        };
        let address = match kind {
            RefKindTag::Skill => {
                return Address::parse_skill(text, package, rest, anchor).map(Self::Skill);
            }
            RefKindTag::Tool | RefKindTag::File => {
                return Err(AddressError::NoDocument {
                    text: text.to_owned(),
                    kind: kind.as_str(),
                });
            }
            RefKindTag::Agent | RefKindTag::Command => ArtifactAddress {
                package,
                name: rest.parse().map_err(|_| invalid())?,
                anchor,
            },
        };
        Ok(match kind {
            RefKindTag::Agent => Self::Agent(address),
            _ => Self::Command(address),
        })
    }
}

impl fmt::Display for DocAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Skill(address) => write!(f, "skill:{address}"),
            Self::Agent(address) => write!(f, "agent:{address}"),
            Self::Command(address) => write!(f, "command:{address}"),
        }
    }
}

/// A reference in a document.
#[derive(Debug, Clone, PartialEq)]
pub struct Reference {
    target: RefTarget,
    form: RefForm,
    label: Label,
    origin: Origin,
}

/// What a reference names, with its kind's payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefTarget {
    /// A skill or a part of one.
    Skill(Address),
    /// A command.
    Command(ArtifactName),
    /// An agent.
    Agent(ArtifactName),
    /// A tool.
    Tool(ToolName),
    /// A file, or a section of one.
    File {
        /// The file.
        path: RelPath,
        /// The section, when named.
        anchor: Option<Anchor>,
    },
}

/// The reference kinds `[harness.X.references]` formats key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RefKindTag {
    /// Skill references.
    Skill,
    /// Command references.
    Command,
    /// Agent references.
    Agent,
    /// Tool references.
    Tool,
    /// File references.
    File,
}

/// How a reference is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefForm {
    /// `:skill[git]`.
    Directive,
    /// `:$git`.
    Sugar,
    /// `` `$git` ``, linted as `deprecated-reference`.
    Deprecated,
}

/// A reference's label as raw bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label(Vec<u8>);

/// A resolved or unresolved reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution {
    /// The target exists and renders.
    Resolved {
        /// The target.
        target: RefTarget,
        /// Its rendered text.
        rendered: String,
    },
    /// The target does not exist; the label renders.
    Unresolved {
        /// The label.
        label: Label,
    },
}

/// Which rendered span came from which source reference.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolutionRecord {
    spans: Vec<(Range<usize>, Reference)>,
}

impl RefKindTag {
    const ALL: [Self; 5] = [
        Self::Skill,
        Self::Command,
        Self::Agent,
        Self::Tool,
        Self::File,
    ];

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Skill => "skill",
            Self::Command => "command",
            Self::Agent => "agent",
            Self::Tool => "tool",
            Self::File => "file",
        }
    }

    fn sigil(self) -> char {
        match self {
            Self::Skill => '$',
            Self::Command => '/',
            Self::Agent => '@',
            Self::Tool => '!',
            Self::File => '#',
        }
    }

    pub(crate) fn of_sigil(sigil: char) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.sigil() == sigil)
    }

    pub(crate) fn of_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == name)
    }
}

impl fmt::Display for RefKindTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl RefTarget {
    fn parse(kind: RefKindTag, label: &str, anchor: Option<&str>) -> Option<Self> {
        Some(match kind {
            RefKindTag::Skill => Self::Skill(match anchor {
                Some(anchor) => format!("{label}#{anchor}").parse().ok()?,
                None => label.parse().ok()?,
            }),
            RefKindTag::Command => Self::Command(label.parse().ok()?),
            RefKindTag::Agent => Self::Agent(label.parse().ok()?),
            RefKindTag::Tool => Self::Tool(label.parse().ok()?),
            RefKindTag::File => Self::File {
                path: label.parse().ok()?,
                anchor: anchor.map(str::parse).transpose().ok()?,
            },
        })
    }

    fn kind(&self) -> RefKindTag {
        match self {
            Self::Skill(_) => RefKindTag::Skill,
            Self::Command(_) => RefKindTag::Command,
            Self::Agent(_) => RefKindTag::Agent,
            Self::Tool(_) => RefKindTag::Tool,
            Self::File { .. } => RefKindTag::File,
        }
    }

    fn name_and_anchor(&self) -> (String, Option<String>) {
        match self {
            Self::Skill(address) => {
                let written = address.to_string();
                match written.split_once('#') {
                    Some((name, anchor)) => (name.to_owned(), Some(anchor.to_owned())),
                    None => (written, None),
                }
            }
            Self::Command(name) | Self::Agent(name) => (name.to_string(), None),
            Self::Tool(name) => (name.to_string(), None),
            Self::File { path, anchor } => {
                (path.to_string(), anchor.as_ref().map(ToString::to_string))
            }
        }
    }

    fn sigil_form(&self) -> String {
        let (name, anchor) = self.name_and_anchor();
        let sigil = self.kind().sigil();
        match anchor {
            Some(anchor) => format!("{sigil}{name}#{anchor}"),
            None => format!("{sigil}{name}"),
        }
    }
}

/// Resolves a reference against the library for a harness.
#[must_use]
pub fn resolve(reference: &Reference, library: &Library, _harness: &HarnessConfig) -> Resolution {
    let found = match &reference.target {
        RefTarget::Skill(address) => matches!(library::lookup(library, address), Lookup::Found(_)),
        _ => true,
    };
    if found {
        Resolution::Resolved {
            target: reference.target.clone(),
            rendered: format!("`{}`", reference.target.sigil_form()),
        }
    } else {
        Resolution::Unresolved {
            label: reference.label.clone(),
        }
    }
}

#[derive(Debug)]
struct Sugar;

impl InlineRule for Sugar {
    fn trigger(&self) -> char {
        ':'
    }

    fn claim(&self, before: Option<char>, src: &str) -> Option<Claim> {
        sugar(before, src)
    }
}

fn sugar(before: Option<char>, src: &str) -> Option<Claim> {
    let glued = |c: char| c.is_alphanumeric() || matches!(c, '_' | ':' | '/' | '.' | '-' | '\\');
    if before.is_some_and(glued) {
        return None;
    }
    let rest = src.strip_prefix(':')?;
    let sigil = rest.chars().next()?;
    let kind = RefKindTag::of_sigil(sigil)?;
    let text = &rest[sigil.len_utf8()..];
    let in_name = |c: char| {
        c.is_ascii_alphanumeric()
            || matches!(c, '-' | '_' | '.' | '/')
            || (c == ':' && kind == RefKindTag::Skill)
    };
    let name = text[..text.find(|c| !in_name(c)).unwrap_or(text.len())]
        .trim_end_matches(['.', ',', ';', ':']);
    let anchor = match kind {
        RefKindTag::Skill | RefKindTag::File => text[name.len()..].strip_prefix('#'),
        _ => None,
    }
    .map(|after| {
        let end = after
            .find(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_')))
            .unwrap_or(after.len());
        &after[..end]
    })
    .filter(|anchor| !anchor.is_empty());
    RefTarget::parse(kind, name, anchor)?;
    Some(Claim {
        len: 1 + sigil.len_utf8() + name.len() + anchor.map_or(0, |anchor| 1 + anchor.len()),
        name: kind.to_string(),
        label: name.to_owned(),
        attrs: anchor
            .map(|anchor| ("anchor".to_owned(), anchor.to_owned()))
            .into_iter()
            .collect(),
    })
}

/// The markdown frontend references are recognized in.
#[must_use]
pub fn markdown() -> Markdown {
    Markdown::new().with_inline_rule(Arc::new(Sugar))
}

/// The [`markdown`] frontend, built once.
pub(crate) static MARKDOWN: LazyLock<Markdown> = LazyLock::new(markdown);

/// The node type [`annotate`] adds below each reference, and its keys.
pub const TYPE_SPEC: (&str, [&str; 4]) = ("reference", ["kind", "name", "anchor", "label"]);

/// The references in a parsed document.
#[must_use]
pub fn recognize(tree: &Tree) -> Vec<Reference> {
    found(tree)
        .into_iter()
        .map(|(_, reference)| reference)
        .collect()
}

/// Adds a `reference` node below each reference in a parsed document.
pub fn annotate(tree: &mut Tree) {
    let (node_type, [kind, name_key, anchor_key, label]) = TYPE_SPEC;
    for (at, reference) in found(tree) {
        let (name, anchor) = reference.target.name_and_anchor();
        let mut node = Node::new(node_type, reference.origin.clone());
        node.position = tree
            .get(at)
            .and_then(|written| written.node().position.clone());
        node.attrs.extend([
            (kind.to_owned(), reference.target.kind().to_string()),
            (name_key.to_owned(), name),
            (
                label.to_owned(),
                String::from_utf8_lossy(&reference.label.0).into_owned(),
            ),
        ]);
        node.attrs
            .extend(anchor.map(|anchor| (anchor_key.to_owned(), anchor)));
        if tree.append(at, node).is_err() {
            break;
        }
    }
}

fn found(tree: &Tree) -> Vec<(NodeId, Reference)> {
    let mut found: Vec<_> = tree
        .root()
        .descendants()
        .filter_map(|at| Some((at.id(), written(at)?)))
        .collect();
    found.sort_by_key(|(_, reference)| {
        reference
            .origin
            .position()
            .map(|position| position.span().start)
    });
    found
}

fn written(at: NodeRef<'_>) -> Option<Reference> {
    let node = at.node();
    if node.attrs.get("inline").map(String::as_str) != Some("true") {
        return None;
    }
    match node.kind.as_str() {
        "directive" => {
            let kind = RefKindTag::of_name(node.attrs.get("name")?)?;
            let label = node.attrs.get("label")?;
            let anchor = node.attrs.get("anchor").map(String::as_str);
            let target = RefTarget::parse(kind, label, anchor)?;
            let start = node.position.as_ref()?.span().start;
            let file = at
                .ancestors()
                .find(|ancestor| ancestor.node().position.is_none())?;
            let form = match file.node().body.as_bytes().get(start + 1) {
                Some(&byte) if RefKindTag::of_sigil(char::from(byte)).is_some() => RefForm::Sugar,
                _ => RefForm::Directive,
            };
            Some(Reference {
                target,
                form,
                label: Label(label.clone().into_bytes()),
                origin: node.origin.clone(),
            })
        }
        "code" if node.attrs.get("ticks").map(String::as_str) == Some("1") => {
            let (target, name) = deprecated(&node.text)?;
            Some(Reference {
                target,
                form: RefForm::Deprecated,
                label: Label(name.as_bytes().to_vec()),
                origin: node.origin.clone(),
            })
        }
        _ => None,
    }
}

fn deprecated(code: &str) -> Option<(RefTarget, &str)> {
    let sigil = code.chars().next()?;
    let kind = RefKindTag::of_sigil(sigil)?;
    let name = &code[sigil.len_utf8()..];
    let valid = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | '-'))
        && match kind {
            RefKindTag::Skill | RefKindTag::Command | RefKindTag::Agent => {
                name.parse::<ArtifactName>().is_ok()
            }
            RefKindTag::File => name.contains(['.', '/']),
            RefKindTag::Tool => true,
        };
    if !valid {
        return None;
    }
    Some((RefTarget::parse(kind, name, None)?, name))
}

impl Reference {
    /// What the reference names.
    #[must_use]
    pub fn target(&self) -> &RefTarget {
        &self.target
    }

    /// How it is written.
    #[must_use]
    pub fn form(&self) -> RefForm {
        self.form
    }

    /// Its label.
    #[must_use]
    pub fn label(&self) -> &Label {
        &self.label
    }

    /// Where it is written.
    #[must_use]
    pub fn origin(&self) -> &Origin {
        &self.origin
    }

    /// The sigil form of its target, as a backticked reference writes it.
    pub(crate) fn sigil_form(&self) -> String {
        self.target.sigil_form()
    }

    /// The directive that writes the same reference: its sugar when that
    /// reads back as the same target, else the long form.
    pub(crate) fn directive(&self) -> String {
        let sugar = format!(":{}", self.target.sigil_form());
        let reads_back = recognize(&MARKDOWN.parse(&Arc::new(Source::new("-", sugar.as_str()))))
            .first()
            .is_some_and(|read| read.form == RefForm::Sugar && read.target == self.target);
        if reads_back {
            return sugar;
        }
        let (name, anchor) = self.target.name_and_anchor();
        let kind = self.target.kind();
        match anchor {
            Some(anchor) => format!(":{kind}[{name}]{{anchor=\"{anchor}\"}}"),
            None => format!(":{kind}[{name}]"),
        }
    }
}

impl Label {
    /// The label's bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl ResolutionRecord {
    /// A record of rendered spans and their source references.
    #[must_use]
    pub fn new(spans: Vec<(Range<usize>, Reference)>) -> Self {
        Self { spans }
    }

    /// The source reference of the rendered byte at `offset`.
    #[must_use]
    pub fn source_at(&self, offset: usize) -> Option<&Reference> {
        self.spans
            .iter()
            .find(|(span, _)| span.contains(&offset))
            .map(|(_, reference)| reference)
    }
}

impl Includes for Library {
    fn resolve(
        &self,
        from: &DocId,
        target: &DocAddress,
    ) -> Result<(DocId, Option<Anchor>), String> {
        let address = match target {
            DocAddress::Skill(address) => address,
            DocAddress::Agent(agent) => {
                let id = ArtifactId::Agent(agent.name().clone());
                return Ok((DocId::Agent(id), agent.anchor().cloned()));
            }
            DocAddress::Command(command) => {
                let id = ArtifactId::Command(command.name().clone());
                return Ok((DocId::Command(id), command.anchor().cloned()));
            }
        };
        let skill = address.skill();
        let named: Vec<&SkillId> = self
            .ordered()
            .map(|(_, id, _)| id)
            .filter(|id| id.name() == skill.name())
            .collect();
        let in_package = |package: &PackageName| {
            named
                .iter()
                .find(|id| id.to_ref().package() == Some(package))
                .map(|id| (*id).clone())
        };
        let including = match from {
            DocId::Skill(id) | DocId::Resource(id, _) => Some(id.to_ref()),
            DocId::Agent(_) | DocId::Command(_) => None,
        };
        let id = if let Some(package) = skill.package() {
            in_package(package).ok_or_else(|| format!("unknown skill {skill}"))?
        } else if let Some(id) = including
            .as_ref()
            .and_then(SkillRef::package)
            .and_then(in_package)
        {
            id
        } else {
            match named[..] {
                [] => return Err(format!("unknown skill {skill}")),
                [id] => id.clone(),
                _ => {
                    let mut packages: Vec<String> = named
                        .iter()
                        .filter_map(|id| id.to_ref().package().map(ToString::to_string))
                        .collect();
                    packages.sort();
                    return Err(format!(
                        "skill {skill} is ambiguous across packages {}",
                        packages.join(", ")
                    ));
                }
            }
        };
        Ok(match address.part() {
            Part::Whole => (DocId::Skill(id), None),
            Part::Section(anchor) => (DocId::Skill(id), Some(anchor.clone())),
            Part::Module { path, section } => {
                let segments: Vec<&str> = path.iter().map(ModuleSegment::as_str).collect();
                let file = format!("{}.md", segments.join("/"))
                    .parse()
                    .map_err(|_| format!("{address} names no file"))?;
                (DocId::Resource(id, file), section.clone())
            }
            Part::File { path, section } => (DocId::Resource(id, path.clone()), section.clone()),
        })
    }
}

#[cfg(test)]
mod tests;
