//! Typed skill slots: declarations, offers, priorities and their resolution.

pub mod wire;

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;

use satz::Frontend as _;
use satz::markdown::Markdown;
use satz::{Node, NodeRef};
use serde_json::{Map, Value};

use crate::artifact;
use crate::config::{Config, SlotSettings};
use crate::library::{
    Address, AddressError, Library, LibrarySkill, PackageSettings, SkillId, SkillRef, Tier,
};
use crate::name::{Anchor, CommandLine, NameError, NonEmpty, RelPath};

pub use crate::name::SlotName;

/// Why a slot type, offer or provide entry does not parse.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum SlotsError {
    /// A type opens a parenthesis it does not close.
    #[error("unclosed type {0:?}")]
    UnclosedType(String),
    /// A type names an unknown value kind.
    #[error("unknown value {value:?} in type {ty:?} (use skill, command, text or path)")]
    UnknownValue {
        /// The value kind.
        value: String,
        /// The whole type.
        ty: String,
    },
    /// A type names an unknown composer.
    #[error(
        "unknown type {0:?} (use list, unique or keyed(...), each optionally of command, text or path)"
    )]
    UnknownType(String),
    /// A slot's type does not parse.
    #[error("slot {slot}")]
    Type {
        /// The slot.
        slot: SlotName,
        /// Why the type does not parse.
        source: Box<SlotsError>,
    },
    /// An offer writes a priority henia does not know.
    #[error("slot {slot}: unknown priority {priority:?} (use force, normal or fallback)")]
    UnknownPriority {
        /// The slot.
        slot: SlotName,
        /// The written priority.
        priority: String,
    },
    /// An offer carries several payloads.
    #[error("slot {slot}: an offer takes one of command, text and path")]
    SeveralPayloads {
        /// The slot.
        slot: SlotName,
    },
    /// An offer names a section beside a payload.
    #[error("slot {slot}: a section offers the skill, not a {kind}")]
    SectionBeside {
        /// The slot.
        slot: SlotName,
        /// The payload's kind.
        kind: ValueKind,
    },
    /// An offer's payload is not the value it should name.
    #[error("slot {slot}")]
    Payload {
        /// The slot.
        slot: SlotName,
        /// Why the payload does not parse.
        source: NameError,
    },
    /// A provide entry is not `[package:]skill[#section]`.
    #[error("provide entry {entry:?}")]
    Provide {
        /// The entry.
        entry: String,
        /// Why it does not parse.
        source: AddressError,
    },
    /// A disable entry is not `[package:]skill`.
    #[error("disable entry {entry:?}")]
    Disable {
        /// The entry.
        entry: String,
        /// Why it does not parse.
        source: AddressError,
    },
}

/// A slot's type: how its providers compose and what they offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotType {
    composer: Composer,
    value: ValueKind,
}

/// How a slot's providers compose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Composer {
    /// Every provider.
    List,
    /// One provider.
    Unique,
    /// Every provider, per dotted sub-slot.
    KeyedList,
    /// One provider per dotted sub-slot.
    KeyedUnique,
}

/// What a slot's providers offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueKind {
    /// A skill or a section of one.
    Skill,
    /// A command line.
    Command,
    /// Literal text.
    Text,
    /// A file inside the skill.
    Path,
}

impl SlotType {
    /// How the providers compose.
    #[must_use]
    pub fn composer(self) -> Composer {
        self.composer
    }

    /// What the providers offer.
    #[must_use]
    pub fn value(self) -> ValueKind {
        self.value
    }
}

impl Default for SlotType {
    /// The type of a slot declared `null`: `keyed(list)` of skills.
    fn default() -> Self {
        Self {
            composer: Composer::KeyedList,
            value: ValueKind::Skill,
        }
    }
}

impl FromStr for SlotType {
    type Err = SlotsError;

    fn from_str(source: &str) -> Result<Self, SlotsError> {
        let unclosed = || SlotsError::UnclosedType(source.to_owned());
        let (inner, keyed) = match source.strip_prefix("keyed(") {
            Some(inner) => (inner.strip_suffix(')').ok_or_else(unclosed)?, true),
            None => (source, false),
        };
        let (base, value) = match inner.split_once('(') {
            Some((base, value)) => {
                let value = value.strip_suffix(')').ok_or_else(unclosed)?;
                let kind = match value {
                    "skill" => ValueKind::Skill,
                    "command" => ValueKind::Command,
                    "text" => ValueKind::Text,
                    "path" => ValueKind::Path,
                    _ => {
                        return Err(SlotsError::UnknownValue {
                            value: value.to_owned(),
                            ty: source.to_owned(),
                        });
                    }
                };
                (base, kind)
            }
            None => (inner, ValueKind::Skill),
        };
        let composer = match (base, keyed) {
            ("list", false) => Composer::List,
            ("unique", false) => Composer::Unique,
            ("list", true) => Composer::KeyedList,
            ("unique", true) => Composer::KeyedUnique,
            _ => return Err(SlotsError::UnknownType(source.to_owned())),
        };
        Ok(Self { composer, value })
    }
}

impl fmt::Display for SlotType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (base, keyed) = match self.composer {
            Composer::List => ("list", false),
            Composer::Unique => ("unique", false),
            Composer::KeyedList => ("list", true),
            Composer::KeyedUnique => ("unique", true),
        };
        let typed = match self.value {
            ValueKind::Skill => base.to_owned(),
            value => format!("{base}({value})"),
        };
        if keyed {
            write!(f, "keyed({typed})")
        } else {
            f.write_str(&typed)
        }
    }
}

impl fmt::Display for ValueKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Skill => "skill",
            Self::Command => "command",
            Self::Text => "text",
            Self::Path => "path",
        })
    }
}

/// What a skill offers a slot, and at which priority.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    payload: Payload,
    priority: OfferPriority,
}

/// The one thing an offer carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Payload {
    /// The whole skill.
    Skill,
    /// A section of the skill.
    Section(Anchor),
    /// A command line.
    Command(CommandLine),
    /// Literal text.
    Text(String),
    /// A file inside the skill.
    Path(RelPath),
}

/// An offer's priority: written in the entry or implied by its tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfferPriority {
    /// The skill's tier decides.
    Implied,
    /// The entry writes it.
    Authored(AuthoredPriority),
}

/// The priorities an entry may write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthoredPriority {
    /// Wins over every other priority.
    Force,
    /// The project tier's priority.
    Normal,
    /// The global tier's priority.
    Fallback,
}

/// A provider's effective priority; earlier variants win.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    /// Authored `force`.
    Force,
    /// Authored `normal`, or the project tier.
    Normal,
    /// The dependency tier.
    Dependency,
    /// Authored `fallback`, or the global tier.
    Fallback,
}

impl Offer {
    /// What the offer carries.
    #[must_use]
    pub fn payload(&self) -> &Payload {
        &self.payload
    }

    /// The offer's priority as written.
    #[must_use]
    pub fn priority(&self) -> OfferPriority {
        self.priority
    }

    /// The effective priority of the offer from a skill of `tier`.
    #[must_use]
    pub fn priority_at(&self, tier: Tier) -> Priority {
        match self.priority {
            OfferPriority::Authored(AuthoredPriority::Force) => Priority::Force,
            OfferPriority::Authored(AuthoredPriority::Normal) => Priority::Normal,
            OfferPriority::Authored(AuthoredPriority::Fallback) => Priority::Fallback,
            OfferPriority::Implied => match tier {
                Tier::Project => Priority::Normal,
                Tier::Dependency => Priority::Dependency,
                Tier::Global => Priority::Fallback,
            },
        }
    }
}

impl TryFrom<(SlotName, Option<wire::Offer>)> for Offer {
    type Error = Vec<SlotsError>;

    fn try_from((slot, offer): (SlotName, Option<wire::Offer>)) -> Result<Self, Vec<SlotsError>> {
        let Some(offer) = offer else {
            return Ok(Self {
                payload: Payload::Skill,
                priority: OfferPriority::Implied,
            });
        };
        let mut problems = Vec::new();
        let priority = match offer.priority.as_deref() {
            None => OfferPriority::Implied,
            Some("force") => OfferPriority::Authored(AuthoredPriority::Force),
            Some("normal") => OfferPriority::Authored(AuthoredPriority::Normal),
            Some("fallback") => OfferPriority::Authored(AuthoredPriority::Fallback),
            Some(other) => {
                problems.push(SlotsError::UnknownPriority {
                    slot: slot.clone(),
                    priority: other.to_owned(),
                });
                OfferPriority::Implied
            }
        };
        let payloads: Vec<(ValueKind, String)> = [
            (ValueKind::Command, offer.command),
            (ValueKind::Text, offer.text),
            (ValueKind::Path, offer.path),
        ]
        .into_iter()
        .filter_map(|(kind, text)| text.map(|text| (kind, text)))
        .collect();
        if payloads.len() > 1 {
            problems.push(SlotsError::SeveralPayloads { slot: slot.clone() });
        }
        if let (Some(_), Some((kind, _))) = (&offer.section, payloads.first()) {
            problems.push(SlotsError::SectionBeside {
                slot: slot.clone(),
                kind: *kind,
            });
        }
        let payload = match (offer.section, payloads.into_iter().next()) {
            (Some(section), None) => section.parse().map(Payload::Section),
            (_, Some((ValueKind::Command, line))) => line.parse().map(Payload::Command),
            (_, Some((ValueKind::Path, path))) => path.parse().map(Payload::Path),
            (_, Some((_, text))) => Ok(Payload::Text(text)),
            (None, None) => Ok(Payload::Skill),
        }
        .map_err(|source| problems.push(SlotsError::Payload { slot, source }));
        match payload {
            Ok(payload) if problems.is_empty() => Ok(Self { payload, priority }),
            _ => Err(problems),
        }
    }
}

/// A `[slots.X] provide` entry: a skill or one of its sections.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provision {
    skill: SkillRef,
    section: Option<Anchor>,
}

impl Provision {
    /// The providing skill.
    #[must_use]
    pub fn skill(&self) -> &SkillRef {
        &self.skill
    }

    /// The provided section, when named.
    #[must_use]
    pub fn section(&self) -> Option<&Anchor> {
        self.section.as_ref()
    }
}

impl FromStr for Provision {
    type Err = SlotsError;

    fn from_str(entry: &str) -> Result<Self, SlotsError> {
        let problem = |source| SlotsError::Provide {
            entry: entry.to_owned(),
            source,
        };
        let invalid = || problem(AddressError::NotAnAddress(entry.to_owned()));
        let (skill, section) = match entry.split_once('#') {
            Some((skill, section)) => (skill, Some(section.parse().map_err(|_| invalid())?)),
            None => (entry, None),
        };
        Ok(Self {
            skill: skill.parse().map_err(problem)?,
            section,
        })
    }
}

/// A `:slot[a b]{.inline}` application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Application {
    slots: NonEmpty<SlotName>,
    presentation: Presentation,
}

/// How an application renders its providers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presentation {
    /// A Markdown list.
    Markdown,
    /// Inline, the providers' contents spliced in.
    Inline,
}

/// Whether any skill in the library declares a slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Typing {
    /// The declarations by slot.
    Typed(BTreeMap<SlotName, Owner>),
    /// No declaration anywhere in the library.
    Untyped,
}

/// The skill whose declaration types a slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    ty: SlotType,
    by: SkillId,
}

/// A provider's place in its slot's resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// The provider fills the slot.
    Selected,
    /// A better provider wins.
    Shadowed {
        /// The winning provider.
        by: ProviderId,
        /// Why it wins.
        cause: Shadowing,
    },
    /// The config disables the provider.
    Disabled,
    /// No declaration covers the provider's slot.
    Unknown(UnknownCause),
    /// The provider's offer is invalid.
    Invalid(InvalidCause),
}

/// Why one provider shadows another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shadowing {
    /// A better priority.
    Priority,
    /// A more specific slot.
    MoreSpecific,
}

/// Why a slot is unknown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnknownCause {
    /// The owning slot is not keyed, so it has no sub-slots.
    NotKeyed {
        /// The owning slot.
        owner: SlotName,
        /// Its type.
        ty: SlotType,
    },
    /// No declaration covers the slot.
    NoDeclaration,
}

/// Why an offer is invalid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvalidCause {
    /// The payload's kind is not the slot's.
    Payload {
        /// The slot's value kind.
        expected: ValueKind,
        /// The offer's value kind.
        found: ValueKind,
    },
    /// The offered file does not exist in the skill.
    MissingPath(RelPath),
    /// The offer's frontmatter does not parse.
    Frontmatter(String),
    /// A declared slot's type does not parse.
    Declaration(String),
    /// A provide entry names no skill.
    NoSkill(SkillRef),
    /// An application in the skill's body names no valid slot.
    Application(String),
    /// A package's henia.toml does not load.
    Config(String),
}

/// A provider's index in its resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProviderId(usize);

/// A skill offering a slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provider {
    id: ProviderId,
    slot: SlotName,
    skill: SkillId,
    tier: Tier,
    offer: Offer,
    status: Status,
}

/// A skill applying a slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Consumer {
    slot: SlotName,
    skill: SkillId,
    tier: Tier,
}

/// One row `henia slots` prints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    /// A provider of a slot.
    Provider {
        /// The slot.
        slot: SlotName,
        /// The provider's tier.
        tier: Tier,
        /// The provider.
        provider: ProviderId,
    },
    /// A slot without providers.
    NoProvider {
        /// The slot.
        slot: SlotName,
    },
    /// A problem.
    Problem(SlotProblem),
}

/// A problem of the slot resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlotProblem {
    /// A declaration or offer is invalid.
    Invalid {
        /// The slot.
        slot: SlotKey,
        /// Where the problem is.
        at: ProblemSite,
        /// What is wrong.
        cause: InvalidCause,
    },
    /// A provider's slot is unknown.
    Unknown {
        /// The slot.
        slot: SlotName,
        /// The provider.
        provider: ProviderId,
        /// Why the slot is unknown.
        cause: UnknownCause,
    },
    /// A requested or applied slot has no declaration.
    Undeclared {
        /// The slot.
        slot: SlotName,
        /// What names the slot.
        by: UndeclaredBy,
    },
    /// Declarations or selections conflict.
    Conflict(Conflict),
}

/// The slot an invalid entry names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlotKey {
    /// A valid slot name.
    Named(SlotName),
    /// A key that is no slot name.
    Malformed(String),
    /// The whole `henia.slots`, `henia.provides` or henia.toml.
    Table,
}

impl SlotKey {
    fn as_str(&self) -> &str {
        match self {
            Self::Named(slot) => slot.as_str(),
            Self::Malformed(text) => text,
            Self::Table => "",
        }
    }
}

/// What names an undeclared slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UndeclaredBy {
    /// The request.
    Request,
    /// A skill applying the slot.
    Consumer(SkillId),
}

/// Where a slot problem is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProblemSite {
    /// In a skill.
    Skill(SkillId),
    /// In a henia.toml.
    Config(PathBuf),
}

/// Declarations or selections that cannot all hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Conflict {
    /// Skills declare the slot with different types.
    Types {
        /// The slot.
        slot: SlotName,
        /// The declaring skills.
        owners: NonEmpty<SkillId>,
    },
    /// A unique slot has several selected providers.
    Unique {
        /// The slot.
        slot: SlotName,
        /// The selected providers.
        selected: NonEmpty<ProviderId>,
    },
}

/// Every declaration, provider and consumer of the library's slots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    typing: Typing,
    providers: Vec<Provider>,
    consumers: Vec<Consumer>,
    problems: Vec<SlotProblem>,
}

impl SlotType {
    fn keyed(self) -> bool {
        matches!(self.composer, Composer::KeyedList | Composer::KeyedUnique)
    }

    fn unique(self) -> bool {
        matches!(self.composer, Composer::Unique | Composer::KeyedUnique)
    }
}

impl Payload {
    fn kind(&self) -> ValueKind {
        match self {
            Self::Skill | Self::Section(_) => ValueKind::Skill,
            Self::Command(_) => ValueKind::Command,
            Self::Text(_) => ValueKind::Text,
            Self::Path(_) => ValueKind::Path,
        }
    }
}

impl Priority {
    fn as_str(self) -> &'static str {
        match self {
            Self::Force => "force",
            Self::Normal => "normal",
            Self::Dependency => "dependency",
            Self::Fallback => "fallback",
        }
    }
}

impl Status {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Selected => "selected",
            Self::Shadowed { .. } => "shadowed",
            Self::Disabled => "disabled",
            Self::Unknown(_) => "unknown",
            Self::Invalid(_) => "invalid",
        }
    }
}

impl Provider {
    /// The effective priority: the authored one, else the tier's.
    #[must_use]
    pub fn priority(&self) -> Priority {
        self.offer.priority_at(self.tier)
    }

    /// The slot it fills.
    #[must_use]
    pub fn slot(&self) -> &SlotName {
        &self.slot
    }

    /// The providing skill.
    #[must_use]
    pub fn skill(&self) -> &SkillId {
        &self.skill
    }

    /// What it offers.
    #[must_use]
    pub fn offer(&self) -> &Offer {
        &self.offer
    }

    fn competes(&self) -> bool {
        matches!(self.status, Status::Selected | Status::Shadowed { .. })
    }
}

impl SlotProblem {
    fn slot(&self) -> &str {
        match self {
            Self::Invalid { slot, .. } => slot.as_str(),
            Self::Unknown { slot, .. }
            | Self::Undeclared { slot, .. }
            | Self::Conflict(Conflict::Types { slot, .. } | Conflict::Unique { slot, .. }) => {
                slot.as_str()
            }
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            Self::Invalid { .. } => "invalid",
            Self::Unknown { .. } => "unknown",
            Self::Undeclared { .. } => "undeclared",
            Self::Conflict(_) => "conflict",
        }
    }
}

/// The declaration typing a slot: its own, an enclosing one, or the untyped
/// default.
struct Declared<'a> {
    slot: &'a SlotName,
    ty: SlotType,
    by: Option<&'a SkillId>,
}

impl Typing {
    fn owner<'a>(&'a self, slot: &'a SlotName) -> Option<Declared<'a>> {
        match self {
            Self::Untyped => Some(Declared {
                slot,
                ty: SlotType::default(),
                by: None,
            }),
            Self::Typed(declared) => declared
                .iter()
                .filter(|(owner, _)| within(slot, owner))
                .max_by_key(|(owner, _)| owner.as_str().len())
                .map(|(owner, declaration)| Declared {
                    slot: owner,
                    ty: declaration.ty,
                    by: Some(&declaration.by),
                }),
        }
    }

    fn unknown(&self, slot: &SlotName) -> Option<UnknownCause> {
        match self.owner(slot) {
            None => Some(UnknownCause::NoDeclaration),
            Some(owner) if owner.slot == slot || owner.ty.keyed() => None,
            Some(owner) => Some(UnknownCause::NotKeyed {
                owner: owner.slot.clone(),
                ty: owner.ty,
            }),
        }
    }

    fn declares(&self, request: &str) -> bool {
        match self {
            Self::Untyped => true,
            Self::Typed(declared) => declared.keys().any(|slot| related(request, slot.as_str())),
        }
    }
}

/// Whether `name` is `of` or one of its sub-slots.
#[must_use]
pub fn within(name: &SlotName, of: &SlotName) -> bool {
    within_str(name.as_str(), of.as_str())
}

fn within_str(name: &str, of: &str) -> bool {
    name.strip_prefix(of)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

fn related(a: &str, b: &str) -> bool {
    within_str(a, b) || within_str(b, a)
}

fn relevant(slot: &str, requested: &[SlotName]) -> bool {
    requested
        .iter()
        .any(|request| related(slot, request.as_str()))
}

/// An entry's problems: the slot it names and why it is invalid.
type Problems = Vec<(SlotKey, InvalidCause)>;

/// What one skill declares, offers and applies.
struct Reading {
    declared: Vec<(SlotName, SlotType)>,
    offered: Vec<(SlotName, Offer)>,
    applied: Vec<SlotName>,
    problems: Problems,
}

fn read(skill: &LibrarySkill) -> Reading {
    let henia = henia(skill.frontmatter());
    let mut problems = Vec::new();
    let declared = declared(henia, &mut problems);
    let offered = offered(henia, &mut problems);
    let mut applied = Vec::new();
    for word in found(skill.main_text())
        .into_iter()
        .flat_map(|found| found.words)
    {
        match word.parse::<SlotName>() {
            Ok(slot) if !applied.contains(&slot) => applied.push(slot),
            Ok(_) => {}
            Err(_) => problems.push((
                SlotKey::Malformed(word.clone()),
                InvalidCause::Application(format!("invalid slot name {word:?}")),
            )),
        }
    }
    Reading {
        declared,
        offered,
        applied,
        problems,
    }
}

fn henia(frontmatter: &artifact::wire::Frontmatter) -> Option<&Map<String, Value>> {
    match frontmatter.get("henia") {
        Some(Value::Object(henia)) => Some(henia),
        _ => None,
    }
}

/// The entries of `henia.<key>` in key order.
fn table<'a>(
    henia: Option<&'a Map<String, Value>>,
    key: &str,
    problems: &mut Problems,
) -> Vec<(&'a str, &'a Value)> {
    match henia.and_then(|henia| henia.get(key)) {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Object(entries)) => {
            let mut entries: Vec<_> = entries.iter().map(|(k, v)| (k.as_str(), v)).collect();
            entries.sort_by_key(|(slot, _)| *slot);
            entries
        }
        Some(_) => {
            problems.push((
                SlotKey::Table,
                InvalidCause::Frontmatter(format!("henia.{key} must be a map of slot names")),
            ));
            Vec::new()
        }
    }
}

fn slot_name(key: &str, problems: &mut Problems) -> Option<SlotName> {
    let slot = key.parse().ok();
    if slot.is_none() {
        problems.push((
            SlotKey::Malformed(key.to_owned()),
            InvalidCause::Frontmatter(format!("invalid slot name {key:?}")),
        ));
    }
    slot
}

fn declared(
    henia: Option<&Map<String, Value>>,
    problems: &mut Problems,
) -> Vec<(SlotName, SlotType)> {
    let mut declared = Vec::new();
    for (key, value) in table(henia, "slots", problems) {
        let Some(slot) = slot_name(key, problems) else {
            continue;
        };
        let ty = match value {
            Value::Null => Ok(SlotType::default()),
            Value::String(text) => text
                .parse()
                .map_err(|error: SlotsError| format!("slot {slot}: {error}")),
            other => Err(format!(
                "slot {slot}: the type {other} is not a string such as keyed(list)"
            )),
        };
        match ty {
            Ok(ty) => declared.push((slot, ty)),
            Err(message) => {
                problems.push((SlotKey::Named(slot), InvalidCause::Declaration(message)));
            }
        }
    }
    declared
}

fn offered(henia: Option<&Map<String, Value>>, problems: &mut Problems) -> Vec<(SlotName, Offer)> {
    let mut offered = Vec::new();
    for (key, value) in table(henia, "provides", problems) {
        let Some(slot) = slot_name(key, problems) else {
            continue;
        };
        let offer = serde_json::from_value::<Option<wire::Offer>>(value.clone())
            .map_err(|error| format!("slot {slot}: {error}"))
            .and_then(|offer| {
                Offer::try_from((slot.clone(), offer)).map_err(|errors| {
                    errors
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join("; ")
                })
            });
        match offer {
            Ok(offer) => offered.push((slot, offer)),
            Err(message) => {
                problems.push((SlotKey::Named(slot), InvalidCause::Frontmatter(message)));
            }
        }
    }
    offered
}

/// Every declaration of the library, in skill order.
fn declarations(library: &Library) -> Vec<(SlotName, SlotType, SkillId)> {
    library
        .ordered()
        .flat_map(|(_, id, skill)| {
            declared(henia(skill.frontmatter()), &mut Vec::new())
                .into_iter()
                .map(move |(slot, ty)| (slot, ty, id.clone()))
        })
        .collect()
}

/// A `:slot[…]` application found in a text.
pub(crate) struct Found {
    pub(crate) span: Range<usize>,
    pub(crate) words: Vec<String>,
    presentation: Presentation,
}

/// The applications of `text` outside code, outermost first, in source order.
pub(crate) fn found(text: &str) -> Vec<Found> {
    let tree = Markdown::new().parse(&Arc::new(satz::tree::Source::new("", text)));
    let root = tree.root();
    let body = root.node().body.as_str();
    let shift = text.len() - body.len();
    let mut found = Vec::new();
    visit(root, body, shift, &mut found);
    found
}

fn visit(node: NodeRef<'_>, body: &str, shift: usize, found: &mut Vec<Found>) {
    for child in node.children() {
        match application(child.node(), body) {
            Some(mut application) => {
                application.span = application.span.start + shift..application.span.end + shift;
                found.push(application);
            }
            None => visit(child, body, shift, found),
        }
    }
}

fn application(node: &Node, body: &str) -> Option<Found> {
    let attr = |key: &str| node.attrs.get(key).map(String::as_str);
    if node.kind != "directive" || attr("name") != Some("slot") || attr("inline") != Some("true") {
        return None;
    }
    let span = node.position.as_ref()?.span();
    let (label, _) = body
        .get(span.clone())?
        .strip_prefix(":slot[")?
        .split_once(']')?;
    if label.contains("{{") {
        return None;
    }
    let inline = attr("class").is_some_and(|class| class.split_whitespace().any(|c| c == "inline"));
    Some(Found {
        span,
        words: label.split_whitespace().map(str::to_owned).collect(),
        presentation: if inline {
            Presentation::Inline
        } else {
            Presentation::Markdown
        },
    })
}

/// The `:slot[…]` applications of a Markdown body.
#[must_use]
pub fn applications(body: &str) -> Vec<Application> {
    found(body)
        .into_iter()
        .filter_map(|found| {
            let slots = found
                .words
                .iter()
                .filter_map(|word| word.parse().ok())
                .collect();
            Some(Application {
                slots: NonEmpty::new(slots)?,
                presentation: found.presentation,
            })
        })
        .collect()
}

/// `body` with each application replaced by its `henia slots` preload.
#[must_use]
pub fn expand(body: &str) -> String {
    if !body.contains(":slot[") {
        return body.to_owned();
    }
    let mut expanded = String::with_capacity(body.len());
    let mut at = 0;
    for found in found(body) {
        let mode = match found.presentation {
            Presentation::Markdown => "--markdown",
            Presentation::Inline => "--inline",
        };
        expanded.push_str(&body[at..found.span.start]);
        let _ = write!(expanded, "!`henia slots {mode} {}`", found.words.join(" "));
        at = found.span.end;
    }
    expanded.push_str(&body[at..]);
    expanded
}

/// An offer of a skill of `tier` for a slot.
type Offered = (SkillId, Tier, SlotName, Offer);

/// Resolves every slot of the library under the config; `project_config` is
/// where the config's own provide entries are reported.
#[must_use]
pub fn resolve(library: &Library, config: &Config, project_config: &Path) -> Resolution {
    let mut problems = Vec::new();
    let mut owners = Vec::new();
    let mut offers: Vec<Offered> = Vec::new();
    let mut applied = Vec::new();
    for (package, id, skill) in library.ordered() {
        let reading = read(skill);
        problems.extend(
            reading
                .problems
                .into_iter()
                .map(|(slot, cause)| SlotProblem::Invalid {
                    slot,
                    at: ProblemSite::Skill(id.clone()),
                    cause,
                }),
        );
        owners.extend(
            reading
                .declared
                .into_iter()
                .map(|(slot, ty)| (slot, ty, id.clone())),
        );
        offers.extend(
            reading
                .offered
                .into_iter()
                .map(|(slot, offer)| (id.clone(), package.tier(), slot, offer)),
        );
        applied.extend(
            reading
                .applied
                .into_iter()
                .map(|slot| (id.clone(), package.tier(), slot)),
        );
    }
    provide(
        library,
        config.slots(),
        project_config,
        &mut offers,
        &mut problems,
    );
    for package in library.packages() {
        if package.tier() == Tier::Project {
            continue;
        }
        match package.settings() {
            PackageSettings::Unconfigured | PackageSettings::Configured(_) => {}
            PackageSettings::Manifest(manifest) => {
                provide(
                    library,
                    manifest.slots(),
                    manifest.path(),
                    &mut offers,
                    &mut problems,
                );
            }
            PackageSettings::Broken {
                path,
                problems: errors,
            } => problems.push(SlotProblem::Invalid {
                slot: SlotKey::Table,
                at: ProblemSite::Config(path.clone()),
                cause: InvalidCause::Config(errors.first().to_string()),
            }),
        }
    }

    let typing = typing(&owners, &mut problems);
    let mut providers = providers(library, config, &typing, offers, &mut problems);

    let consumers = applied
        .into_iter()
        .map(|(skill, tier, slot)| {
            if !typing.declares(slot.as_str()) {
                problems.push(SlotProblem::Undeclared {
                    slot: slot.clone(),
                    by: UndeclaredBy::Consumer(skill.clone()),
                });
            }
            Consumer { slot, skill, tier }
        })
        .collect();

    shadow(&mut providers);
    problems.extend(unique_conflicts(&typing, &providers));
    Resolution {
        typing,
        providers,
        consumers,
        problems,
    }
}

/// The providers of `offers`, each unknown, disabled, invalid or selected.
fn providers(
    library: &Library,
    config: &Config,
    typing: &Typing,
    offers: Vec<Offered>,
    problems: &mut Vec<SlotProblem>,
) -> Vec<Provider> {
    let mut providers = Vec::new();
    for (index, (skill, tier, slot, offer)) in offers.into_iter().enumerate() {
        let id = ProviderId(index);
        let status = if let Some(cause) = typing.unknown(&slot) {
            problems.push(SlotProblem::Unknown {
                slot: slot.clone(),
                provider: id,
                cause: cause.clone(),
            });
            Status::Unknown(cause)
        } else if off(config.slots(), &slot, &skill) {
            Status::Disabled
        } else if let Err(cause) = assign(library, typing, &slot, &skill, &offer) {
            problems.push(SlotProblem::Invalid {
                slot: SlotKey::Named(slot.clone()),
                at: ProblemSite::Skill(skill.clone()),
                cause: cause.clone(),
            });
            Status::Invalid(cause)
        } else {
            Status::Selected
        };
        providers.push(Provider {
            id,
            slot,
            skill,
            tier,
            offer,
            status,
        });
    }
    providers
}

/// Attaches the offers of a config's provide entries; an entry naming no
/// skill is a problem of `source`. An offer already made is not repeated.
fn provide(
    library: &Library,
    slots: &BTreeMap<SlotName, SlotSettings>,
    source: &Path,
    offers: &mut Vec<Offered>,
    problems: &mut Vec<SlotProblem>,
) {
    for (slot, settings) in slots {
        for provision in settings.provide() {
            let name = provision.skill().to_string();
            let Some((package, id, _)) =
                library.ordered().find(|(_, id, _)| id.to_string() == name)
            else {
                problems.push(SlotProblem::Invalid {
                    slot: SlotKey::Named(slot.clone()),
                    at: ProblemSite::Config(source.to_owned()),
                    cause: InvalidCause::NoSkill(provision.skill().clone()),
                });
                continue;
            };
            let offer = Offer {
                payload: provision
                    .section()
                    .cloned()
                    .map_or(Payload::Skill, Payload::Section),
                priority: OfferPriority::Implied,
            };
            let offered = (id.clone(), package.tier(), slot.clone(), offer);
            if !offers.contains(&offered) {
                offers.push(offered);
            }
        }
    }
}

/// The first declaration of each slot; slots declared with several types
/// conflict.
fn typing(owners: &[(SlotName, SlotType, SkillId)], problems: &mut Vec<SlotProblem>) -> Typing {
    let mut declared: BTreeMap<SlotName, Owner> = BTreeMap::new();
    let mut conflicting: Vec<&SlotName> = Vec::new();
    for (slot, ty, by) in owners {
        declared.entry(slot.clone()).or_insert_with(|| Owner {
            ty: *ty,
            by: by.clone(),
        });
        if conflicting.contains(&slot)
            || !owners
                .iter()
                .any(|(other, other_ty, _)| other == slot && other_ty != ty)
        {
            continue;
        }
        conflicting.push(slot);
        let of = owners
            .iter()
            .filter(|(other, ..)| other == slot)
            .map(|(.., by)| by.clone())
            .collect();
        if let Some(owners) = NonEmpty::new(of) {
            problems.push(SlotProblem::Conflict(Conflict::Types {
                slot: slot.clone(),
                owners,
            }));
        }
    }
    if declared.is_empty() {
        Typing::Untyped
    } else {
        Typing::Typed(declared)
    }
}

/// Whether the config disables `skill` for `slot` or an enclosing slot.
fn off(slots: &BTreeMap<SlotName, SlotSettings>, slot: &SlotName, skill: &SkillId) -> bool {
    let skill = skill.to_string();
    slots.iter().any(|(key, settings)| {
        within(slot, key)
            && settings
                .disable()
                .iter()
                .any(|disabled| disabled.to_string() == skill)
    })
}

/// Checks the offer's payload against its slot's value kind, and that a
/// path offer names a file of the skill.
fn assign(
    library: &Library,
    typing: &Typing,
    slot: &SlotName,
    skill: &SkillId,
    offer: &Offer,
) -> Result<(), InvalidCause> {
    let expected = typing
        .owner(slot)
        .map_or(ValueKind::Skill, |owner| owner.ty.value);
    let found = offer.payload.kind();
    if found != expected {
        return Err(InvalidCause::Payload { expected, found });
    }
    if let Payload::Path(path) = &offer.payload {
        let exists = library.skill(skill).is_some_and(|skill| {
            let file = skill.dir().join(path.as_path());
            skill
                .files()
                .iter()
                .any(|source| source.path().starts_with(&file))
        });
        if !exists {
            return Err(InvalidCause::MissingPath(path.clone()));
        }
    }
    Ok(())
}

/// Shadows each competing provider by the first of the best priority that
/// beats it in its slot or an enclosing one.
fn shadow(providers: &mut [Provider]) {
    let shadows: Vec<Option<ProviderId>> = providers
        .iter()
        .map(|provider| {
            if !provider.competes() {
                return None;
            }
            providers
                .iter()
                .filter(|better| {
                    better.competes()
                        && better.priority() < provider.priority()
                        && within(&provider.slot, &better.slot)
                })
                .min_by_key(|better| better.priority())
                .map(|better| better.id)
        })
        .collect();
    for (provider, by) in providers.iter_mut().zip(shadows) {
        if let Some(by) = by {
            provider.status = Status::Shadowed {
                by,
                cause: Shadowing::Priority,
            };
        }
    }
}

/// The unique slots that several skills fill, by slot.
fn unique_conflicts(typing: &Typing, providers: &[Provider]) -> Vec<SlotProblem> {
    let mut unique: BTreeMap<&SlotName, Vec<&Provider>> = BTreeMap::new();
    for provider in providers {
        if provider.status == Status::Selected
            && typing
                .owner(&provider.slot)
                .is_some_and(|owner| owner.ty.unique())
        {
            unique.entry(&provider.slot).or_default().push(provider);
        }
    }
    unique
        .into_iter()
        .filter_map(|(slot, selected)| {
            let mut skills: Vec<&SkillId> =
                selected.iter().map(|provider| &provider.skill).collect();
            skills.sort();
            skills.dedup();
            if skills.len() < 2 {
                return None;
            }
            let selected = NonEmpty::new(selected.iter().map(|provider| provider.id).collect())?;
            Some(SlotProblem::Conflict(Conflict::Unique {
                slot: slot.clone(),
                selected,
            }))
        })
        .collect()
}

/// Where a row points, for deduplication.
#[derive(PartialEq, Eq)]
enum Site<'a> {
    Provider(ProviderId),
    Skill(&'a SkillId),
    Config(&'a Path),
    None,
}

impl Resolution {
    fn provider(&self, id: ProviderId) -> &Provider {
        &self.providers[id.0]
    }

    fn site<'a>(&'a self, problem: &'a SlotProblem) -> Site<'a> {
        match problem {
            SlotProblem::Invalid {
                at: ProblemSite::Skill(skill),
                ..
            }
            | SlotProblem::Undeclared {
                by: UndeclaredBy::Consumer(skill),
                ..
            } => Site::Skill(skill),
            SlotProblem::Invalid {
                at: ProblemSite::Config(path),
                ..
            } => Site::Config(path),
            SlotProblem::Unknown { provider, .. } => Site::Skill(&self.provider(*provider).skill),
            SlotProblem::Conflict(Conflict::Types { owners, .. }) => Site::Skill(owners.first()),
            SlotProblem::Undeclared {
                by: UndeclaredBy::Request,
                ..
            }
            | SlotProblem::Conflict(Conflict::Unique { .. }) => Site::None,
        }
    }

    /// The provider of the most specific key of `provider`'s unique slot
    /// that answers `request`, which supersedes `provider` for it.
    fn specific(&self, provider: &Provider, request: &str) -> Option<&Provider> {
        if provider.status != Status::Selected
            || !self
                .typing
                .owner(&provider.slot)
                .is_some_and(|owner| owner.ty.unique())
        {
            return None;
        }
        self.providers
            .iter()
            .filter(|key| {
                key.status == Status::Selected
                    && key.slot != provider.slot
                    && within(&key.slot, &provider.slot)
                    && within_str(request, key.slot.as_str())
            })
            .fold(None, |found: Option<&Provider>, key| match found {
                Some(found) if found.slot.as_str().len() >= key.slot.as_str().len() => Some(found),
                _ => Some(key),
            })
    }

    fn answers(&self, provider: &Provider, requested: &[SlotName]) -> bool {
        requested.iter().any(|request| {
            related(provider.slot.as_str(), request.as_str())
                && self.specific(provider, request.as_str()).is_none()
        })
    }

    /// Every problem as rows, a type conflict one row per declaration.
    fn problem_rows(&self) -> Vec<Row> {
        self.problems
            .iter()
            .flat_map(|problem| match problem {
                SlotProblem::Conflict(Conflict::Types { slot, owners }) => owners
                    .iter()
                    .filter_map(|owner| {
                        Some(Row::Problem(SlotProblem::Conflict(Conflict::Types {
                            slot: slot.clone(),
                            owners: NonEmpty::new(vec![owner.clone()])?,
                        })))
                    })
                    .collect(),
                other => vec![Row::Problem(other.clone())],
            })
            .collect()
    }

    fn rows(&self, requested: &[SlotName], check: bool) -> Vec<Row> {
        let mut rows = Vec::new();
        let mut problems = self.problem_rows();
        if !check {
            for tier in [Tier::Project, Tier::Dependency, Tier::Global] {
                rows.extend(
                    self.providers
                        .iter()
                        .filter(|provider| {
                            provider.tier == tier
                                && provider.status == Status::Selected
                                && self.answers(provider, requested)
                        })
                        .map(|provider| Row::Provider {
                            slot: provider.slot.clone(),
                            tier,
                            provider: provider.id,
                        }),
                );
            }
            problems.retain(|row| relevant(row_slot(row), requested));
            for request in requested {
                if !self.typing.declares(request.as_str()) {
                    problems.push(Row::Problem(SlotProblem::Undeclared {
                        slot: request.clone(),
                        by: UndeclaredBy::Request,
                    }));
                } else if !rows
                    .iter()
                    .any(|row| related(row_slot(row), request.as_str()))
                {
                    rows.push(Row::NoProvider {
                        slot: request.clone(),
                    });
                }
            }
        }
        rows.extend(problems);
        let key = |row| (row_slot(row), row_kind(row), self.row_site(row));
        let fresh: Vec<bool> = rows
            .iter()
            .enumerate()
            .map(|(at, row)| !rows[..at].iter().any(|earlier| key(earlier) == key(row)))
            .collect();
        rows.into_iter()
            .zip(fresh)
            .filter_map(|(row, fresh)| fresh.then_some(row))
            .collect()
    }

    fn row_site<'a>(&'a self, row: &'a Row) -> Site<'a> {
        match row {
            Row::Provider { provider, .. } => Site::Provider(*provider),
            Row::NoProvider { .. } => Site::None,
            Row::Problem(problem) => self.site(problem),
        }
    }

    /// The rows of `requested`, ordered by the request they answer.
    fn ordered(&self, requested: &[SlotName]) -> Vec<Row> {
        let mut rows = self.rows(requested, false);
        rows.sort_by_key(|row| {
            requested
                .iter()
                .position(|request| related(row_slot(row), request.as_str()))
                .unwrap_or(requested.len())
        });
        rows
    }
}

fn row_slot(row: &Row) -> &str {
    match row {
        Row::Provider { slot, .. } | Row::NoProvider { slot } => slot.as_str(),
        Row::Problem(problem) => problem.slot(),
    }
}

fn row_kind(row: &Row) -> &'static str {
    match row {
        Row::Provider { tier, .. } => tier.as_str(),
        Row::NoProvider { .. } => "none",
        Row::Problem(problem) => problem.kind(),
    }
}

/// The rows of the named slots, or every problem when none is named.
#[must_use]
pub fn select(resolution: &Resolution, slots: &[SlotName]) -> Vec<Row> {
    resolution.rows(slots, slots.is_empty())
}

fn skill_path(library: &Library, skill: &SkillId) -> String {
    library
        .skill(skill)
        .map_or_default(|skill| skill.main().display().to_string())
}

fn site_path(library: &Library, site: &Site<'_>) -> String {
    match site {
        Site::Skill(skill) => skill_path(library, skill),
        Site::Config(path) => path.display().to_string(),
        Site::Provider(_) | Site::None => "-".to_owned(),
    }
}

/// The provider's address: its skill, or the offered section of it.
fn address(provider: &Provider) -> String {
    match &provider.offer.payload {
        Payload::Section(anchor) => format!("{}#{anchor}", provider.skill),
        _ => provider.skill.to_string(),
    }
}

/// `henia show <address>`, quoted for the shell when it needs to be.
pub(crate) fn show(address: &str) -> String {
    let safe = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '/' | '-');
    if !address.is_empty() && address.chars().all(safe) {
        format!("henia show {address}")
    } else {
        format!("henia show '{}'", address.replace('\'', r"'\''"))
    }
}

/// The value a provider fills its slot with: a command, text or file.
fn value(library: &Library, provider: &Provider) -> Option<String> {
    if !provider.competes() {
        return None;
    }
    match &provider.offer.payload {
        Payload::Command(line) => Some(line.as_str().to_owned()),
        Payload::Text(text) if !text.is_empty() => Some(text.clone()),
        Payload::Path(path) => library
            .skill(&provider.skill)
            .map(|skill| skill.dir().join(path.as_path()).display().to_string()),
        _ => None,
    }
}

fn reason(
    library: &Library,
    resolution: &Resolution,
    provider: &Provider,
    cause: &InvalidCause,
) -> String {
    let owner = resolution
        .typing
        .owner(&provider.slot)
        .map_or(&provider.slot, |owner| owner.slot);
    match cause {
        InvalidCause::Payload {
            expected: ValueKind::Skill,
            found,
        } => format!("{owner} takes a skill, not a {found}"),
        InvalidCause::Payload { expected, .. } => format!("{owner} needs a {expected}"),
        InvalidCause::MissingPath(path) => {
            let file = library.skill(&provider.skill).map_or_else(
                || path.as_path().to_owned(),
                |skill| skill.dir().join(path.as_path()),
            );
            format!("stat {}: no such file or directory", file.display())
        }
        InvalidCause::NoSkill(skill) => format!("no skill {skill} to provide it"),
        InvalidCause::Frontmatter(message)
        | InvalidCause::Declaration(message)
        | InvalidCause::Application(message)
        | InvalidCause::Config(message) => message.clone(),
    }
}

fn unknown_reason(cause: &UnknownCause) -> String {
    match cause {
        UnknownCause::NotKeyed { owner, ty } => format!("{owner} is {ty}, not keyed"),
        UnknownCause::NoDeclaration => "no declaration covers this slot".to_owned(),
    }
}

/// One tab-separated `henia slots` line: slot, tier or kind, location and
/// any value.
#[must_use]
pub fn line(library: &Library, resolution: &Resolution, row: &Row) -> String {
    let mut line = match row {
        Row::Provider { provider, .. } => format!(
            "{}\t{}\t{}",
            row_slot(row),
            row_kind(row),
            show(&address(resolution.provider(*provider)))
        ),
        _ => format!(
            "{}\t{}\t{}",
            row_slot(row),
            row_kind(row),
            site_path(library, &resolution.row_site(row))
        ),
    };
    if let Row::Provider { provider, .. } = row
        && let Some(value) = value(library, resolution.provider(*provider))
    {
        line.push('\t');
        line.push_str(&value);
    }
    line
}

fn origin(provider: &Provider) -> String {
    let source = match provider.offer.priority {
        OfferPriority::Implied => "tier",
        OfferPriority::Authored(_) => "entry",
    };
    format!(
        "{}, {} from {source}",
        provider.tier.as_str(),
        provider.priority().as_str()
    )
}

fn typing_text(library: &Library, resolution: &Resolution, slot: &SlotName) -> String {
    match resolution.typing.owner(slot) {
        None => "(undeclared)".to_owned(),
        Some(Declared { ty, by: None, .. }) => {
            format!("({ty}, untyped: no declarations installed)")
        }
        Some(Declared {
            slot: owner,
            ty,
            by: Some(by),
        }) if owner == slot => format!("({ty}, declared by {})", skill_path(library, by)),
        Some(Declared {
            slot: owner,
            ty,
            by: Some(by),
        }) => format!("({ty} of {owner}, declared by {})", skill_path(library, by)),
    }
}

/// Why each provider of the requested slots, or of every root slot, is
/// selected, shadowed, disabled, unknown or invalid, then the problems no
/// provider explains.
#[must_use]
pub fn explain(library: &Library, resolution: &Resolution, requested: &[SlotName]) -> String {
    let owners = declarations(library);
    let mut out = String::new();
    let requested: Vec<String> = if requested.is_empty() {
        roots(&owners, resolution)
    } else {
        requested.iter().map(ToString::to_string).collect()
    };
    let mut seen = Vec::new();
    for request in &requested {
        if seen.contains(&request) {
            continue;
        }
        seen.push(request);
        let _ = writeln!(out, "{request}");
        if !resolution.typing.declares(request) {
            let _ = writeln!(
                out,
                "  undeclared: no skill declares this slot or an enclosing one"
            );
        }
        let mut slots: Vec<&SlotName> = owners
            .iter()
            .map(|(slot, ..)| slot)
            .chain(resolution.providers.iter().map(|provider| &provider.slot))
            .chain(resolution.consumers.iter().map(|consumer| &consumer.slot))
            .filter(|slot| related(slot.as_str(), request))
            .collect();
        slots.sort();
        slots.dedup();
        for slot in slots {
            explain_slot(library, resolution, slot, request, &mut out);
        }
    }
    for row in resolution.problem_rows() {
        let (slot, kind, path) = (
            row_slot(&row),
            row_kind(&row),
            site_path(library, &resolution.row_site(&row)),
        );
        let explained = resolution.providers.iter().any(|provider| {
            provider.status.as_str() == kind
                && provider.slot.as_str() == slot
                && skill_path(library, &provider.skill) == path
        });
        if !explained && (kind == "invalid" || kind == "conflict" && path != "-") {
            let _ = writeln!(out, "{kind} {slot} {path}");
        }
    }
    out
}

fn explain_slot(
    library: &Library,
    resolution: &Resolution,
    slot: &SlotName,
    request: &str,
    out: &mut String,
) {
    let _ = writeln!(out, "  {slot} {}", typing_text(library, resolution, slot));
    let mut consumers: Vec<&str> = Vec::new();
    for consumer in resolution
        .consumers
        .iter()
        .filter(|consumer| consumer.slot == *slot)
    {
        let name = consumer.skill.name().as_str();
        if !consumers.contains(&name) {
            consumers.push(name);
        }
    }
    if !consumers.is_empty() {
        let _ = writeln!(out, "    applied by {}", consumers.join(", "));
    }
    let (mut selected, mut listed) = (0, 0);
    for provider in resolution
        .providers
        .iter()
        .filter(|provider| provider.slot == *slot)
    {
        listed += 1;
        let specific = resolution.specific(provider, request);
        let status = if specific.is_some() {
            "shadowed"
        } else {
            provider.status.as_str()
        };
        let _ = writeln!(
            out,
            "    {status:<8} {} [{}] {}",
            provider.skill.name(),
            origin(provider),
            skill_path(library, &provider.skill)
        );
        if let Some(value) = value(library, provider) {
            let _ = writeln!(out, "      = {value}");
        }
        let by = |by: &Provider, specific: &str| {
            format!(
                "      by {} [{}] for {}, {specific}{}",
                by.skill.name(),
                origin(by),
                by.slot,
                skill_path(library, &by.skill)
            )
        };
        match (specific, &provider.status) {
            (Some(key), _) => {
                let _ = writeln!(out, "{}", by(key, "more specific, "));
            }
            (None, Status::Shadowed { by: better, .. }) => {
                let _ = writeln!(out, "{}", by(resolution.provider(*better), ""));
            }
            (None, Status::Unknown(cause)) => {
                let _ = writeln!(out, "      {}", unknown_reason(cause));
            }
            (None, Status::Invalid(cause)) => {
                let _ = writeln!(
                    out,
                    "      {}",
                    reason(library, resolution, provider, cause)
                );
            }
            (None, Status::Selected) => selected += 1,
            (None, Status::Disabled) => {}
        }
    }
    if listed == 0 {
        let _ = writeln!(out, "    no providers");
    }
    if let Some(owner) = resolution.typing.owner(slot)
        && owner.ty.unique()
        && selected > 1
    {
        let _ = writeln!(
            out,
            "    conflict: {} admits one provider, {selected} are selected",
            owner.ty
        );
    }
}

/// The root segment of every declared, provided and applied slot, sorted.
fn roots(owners: &[(SlotName, SlotType, SkillId)], resolution: &Resolution) -> Vec<String> {
    let mut roots: Vec<String> = owners
        .iter()
        .map(|(slot, ..)| slot)
        .chain(resolution.providers.iter().map(|provider| &provider.slot))
        .chain(resolution.consumers.iter().map(|consumer| &consumer.slot))
        .map(|slot| {
            slot.as_str()
                .split('.')
                .next()
                .unwrap_or_default()
                .to_owned()
        })
        .collect();
    roots.sort();
    roots.dedup();
    roots
}

fn provider_json(
    library: &Library,
    resolution: &Resolution,
    provider: &Provider,
) -> wire::ProviderJson {
    wire::ProviderJson {
        slot: provider.slot.to_string(),
        skill: provider.skill.name().to_string(),
        path: skill_path(library, &provider.skill),
        tier: provider.tier.as_str().to_owned(),
        priority: provider.priority().as_str().to_owned(),
        explicit: matches!(provider.offer.priority, OfferPriority::Authored(_)),
        status: provider.status.as_str().to_owned(),
        value: value(library, provider),
        section: match &provider.offer.payload {
            Payload::Section(anchor) => Some(anchor.to_string()),
            _ => None,
        },
        reference: provider.skill.to_string(),
        reason: match &provider.status {
            Status::Invalid(cause) => Some(reason(library, resolution, provider, cause)),
            _ => None,
        },
        shadowed_by: match &provider.status {
            Status::Shadowed { by, .. } => Some(Box::new(provider_json(
                library,
                resolution,
                resolution.provider(*by),
            ))),
            _ => None,
        },
    }
}

/// `henia slots --json`: the declarations, providers and consumers of the
/// requested slots, or of all, and every problem.
#[must_use]
pub fn json(
    library: &Library,
    resolution: &Resolution,
    requested: &[SlotName],
) -> wire::ResolutionJson {
    let wanted = |slot: &SlotName| requested.is_empty() || relevant(slot.as_str(), requested);
    let mut problems: Vec<wire::ProblemJson> = resolution
        .rows(&[], true)
        .iter()
        .map(|row| wire::ProblemJson {
            slot: row_slot(row).to_owned(),
            kind: row_kind(row).to_owned(),
            path: site_path(library, &resolution.row_site(row)),
            value: None,
        })
        .collect();
    problems.extend(
        requested
            .iter()
            .filter(|request| !resolution.typing.declares(request.as_str()))
            .map(|request| wire::ProblemJson {
                slot: request.to_string(),
                kind: "undeclared".to_owned(),
                path: "-".to_owned(),
                value: None,
            }),
    );
    let declarations = declarations(library)
        .into_iter()
        .filter(|(slot, ..)| wanted(slot))
        .map(|(slot, ty, by)| wire::DeclarationJson {
            slot: slot.to_string(),
            ty: ty.to_string(),
            path: skill_path(library, &by),
        })
        .collect();
    let providers = resolution
        .providers
        .iter()
        .filter_map(|provider| {
            if requested.is_empty() || resolution.answers(provider, requested) {
                return Some(provider_json(library, resolution, provider));
            }
            let request = requested
                .iter()
                .find(|request| related(provider.slot.as_str(), request.as_str()))?;
            let mut superseded = provider_json(library, resolution, provider);
            "shadowed".clone_into(&mut superseded.status);
            superseded.shadowed_by = resolution
                .specific(provider, request.as_str())
                .map(|key| Box::new(provider_json(library, resolution, key)));
            Some(superseded)
        })
        .collect();
    let consumers = resolution
        .consumers
        .iter()
        .filter(|consumer| wanted(&consumer.slot))
        .map(|consumer| wire::ConsumerJson {
            slot: consumer.slot.to_string(),
            skill: consumer.skill.name().to_string(),
            path: skill_path(library, &consumer.skill),
            tier: consumer.tier.as_str().to_owned(),
        })
        .collect();
    wire::ResolutionJson {
        declarations,
        providers,
        consumers,
        problems,
    }
}

/// How a row reads in Markdown: a provider's command, text or `henia show`
/// pointer, `no provider`, or the problem.
fn pointer(library: &Library, resolution: &Resolution, row: &Row) -> String {
    let provider = match row {
        Row::NoProvider { .. } => return "no provider".to_owned(),
        Row::Problem(problem) => {
            let path = site_path(library, &resolution.site(problem));
            return if path == "-" {
                problem.kind().to_owned()
            } else {
                format!("{} in `{path}`", problem.kind())
            };
        }
        Row::Provider { provider, .. } => resolution.provider(*provider),
    };
    let value = value(library, provider).unwrap_or_default();
    match (
        resolution
            .typing
            .owner(&provider.slot)
            .map(|owner| owner.ty.value),
        &provider.offer.payload,
    ) {
        (Some(ValueKind::Command), _) => format!("`{value}`"),
        (Some(ValueKind::Text), _) => value,
        (Some(ValueKind::Path), Payload::Path(path)) => format!(
            "`{}`",
            show(&Address::for_path(&provider.skill.to_ref(), path.as_str()).to_string())
        ),
        _ => format!("`{}`", show(&address(provider))),
    }
}

/// The skills `henia slots` points to for `requested`, in its order: each
/// provider's slot, skill and section.
#[must_use]
pub fn skill_providers<'r>(
    resolution: &'r Resolution,
    requested: &[SlotName],
) -> Vec<(&'r SlotName, &'r SkillId, Option<&'r Anchor>)> {
    resolution
        .ordered(requested)
        .iter()
        .filter_map(|row| {
            let Row::Provider { provider, .. } = row else {
                return None;
            };
            let provider = resolution.provider(*provider);
            let kind = resolution
                .typing
                .owner(&provider.slot)
                .map_or(ValueKind::Skill, |owner| owner.ty.value);
            let section = match &provider.offer.payload {
                Payload::Section(anchor) => Some(anchor),
                _ => None,
            };
            (kind == ValueKind::Skill).then_some((&provider.slot, &provider.skill, section))
        })
        .collect()
}

/// `henia slots --markdown`: one list item per row of the requested slots.
#[must_use]
pub fn markdown(library: &Library, resolution: &Resolution, requested: &[SlotName]) -> String {
    resolution
        .ordered(requested)
        .iter()
        .fold(String::new(), |mut out, row| {
            let _ = writeln!(
                out,
                "- `{}`: {}",
                row_slot(row),
                pointer(library, resolution, row)
            );
            out
        })
}

/// `henia slots --inline`: each distinct provider content once, headed by
/// the slots it fills when several; problems as notes.
#[must_use]
pub fn inline(
    library: &Library,
    resolution: &Resolution,
    requested: &[SlotName],
    mut content: impl FnMut(&Provider, ValueKind) -> String,
) -> String {
    let mut blocks: Vec<(Vec<String>, String)> = Vec::new();
    for row in resolution.ordered(requested) {
        match &row {
            Row::NoProvider { .. } => {}
            Row::Problem(_) => blocks.push((
                Vec::new(),
                format!(
                    "henia: slot `{}`: {}",
                    row_slot(&row),
                    pointer(library, resolution, &row)
                ),
            )),
            Row::Provider { slot, provider, .. } => {
                let provider = resolution.provider(*provider);
                let kind = resolution
                    .typing
                    .owner(&provider.slot)
                    .map_or(ValueKind::Skill, |owner| owner.ty.value);
                let text = content(provider, kind).trim().to_owned();
                if text.is_empty() {
                    continue;
                }
                let slot = format!("`{slot}`");
                match blocks
                    .iter_mut()
                    .find(|(slots, known)| !slots.is_empty() && *known == text)
                {
                    Some((slots, _)) => slots.push(slot),
                    None => blocks.push((vec![slot], text)),
                }
            }
        }
    }
    if blocks.is_empty() {
        return String::new();
    }
    let parts: Vec<String> = blocks
        .into_iter()
        .map(|(slots, text)| {
            if slots.len() > 1 {
                format!("{}:\n\n{text}", slots.join(", "))
            } else {
                text
            }
        })
        .collect();
    parts.join("\n\n") + "\n"
}

#[cfg(test)]
mod tests;
