//! Typed skill slots: declarations, offers, priorities and their resolution.

pub mod wire;

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use crate::config::Config;
use crate::library::{AddressError, Library, SkillId, SkillRef, Tier};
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
    /// A provide entry names no skill.
    NoSkill(SkillRef),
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
        slot: SlotName,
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
    /// A requested slot has no declaration.
    Undeclared {
        /// The slot.
        slot: SlotName,
    },
    /// Declarations or selections conflict.
    Conflict(Conflict),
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

/// Resolves every slot of the library under the config.
#[must_use]
#[expect(clippy::todo, reason = "ported in HRS-008")]
pub fn resolve(library: &Library, config: &Config) -> Resolution {
    let _ = (library, config);
    todo!()
}

/// The rows of the named slots, or of every slot when none is named.
#[must_use]
#[expect(clippy::todo, reason = "ported in HRS-008")]
pub fn select(resolution: &Resolution, slots: &[SlotName]) -> Vec<Row> {
    let _ = (resolution, slots);
    todo!()
}
