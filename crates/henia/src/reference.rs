//! References from prose to skills, commands, agents, tools and files.

use std::fmt;
use std::ops::Range;
use std::str::FromStr;

use satz::Origin;

use crate::library::{Address, AddressError, Library};
use crate::name::{Anchor, ArtifactName, PackageName, RelPath, ToolName};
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

#[derive(Clone, Copy)]
enum Kind {
    Skill,
    Agent,
    Command,
}

impl FromStr for DocAddress {
    type Err = AddressError;

    fn from_str(text: &str) -> Result<Self, AddressError> {
        let invalid = || AddressError::NotAnAddress(text.to_owned());
        let (rest, anchor) = match text.split_once('#') {
            Some((rest, anchor)) => (rest, Some(anchor.parse().map_err(|_| invalid())?)),
            None => (text, None),
        };
        let (kind, rest) = match rest.chars().next() {
            Some('$') => (Kind::Skill, &rest[1..]),
            Some('@') => (Kind::Agent, &rest[1..]),
            Some('/') => (Kind::Command, &rest[1..]),
            Some('!') => {
                return Err(AddressError::NoDocument {
                    text: text.to_owned(),
                    kind: "tool",
                });
            }
            _ => match rest.split_once(':') {
                Some(("skill", name)) => (Kind::Skill, name),
                Some(("agent", name)) => (Kind::Agent, name),
                Some(("command", name)) => (Kind::Command, name),
                _ => (Kind::Skill, rest),
            },
        };
        let (package, rest) = match rest.split_once(':') {
            Some((package, name)) => (Some(package.parse().map_err(|_| invalid())?), name),
            None => (None, rest),
        };
        if let Kind::Skill = kind {
            return Address::parse_skill(text, package, rest, anchor).map(Self::Skill);
        }
        let address = ArtifactAddress {
            package,
            name: rest.parse().map_err(|_| invalid())?,
            anchor,
        };
        Ok(match kind {
            Kind::Agent => Self::Agent(address),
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
    /// A file.
    File(RelPath),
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

/// Resolves a reference against the library for a harness.
#[must_use]
#[expect(clippy::todo, reason = "ported in HRS-010")]
pub fn resolve(reference: &Reference, library: &Library, harness: &HarnessConfig) -> Resolution {
    let _ = (reference, library, harness);
    todo!()
}
