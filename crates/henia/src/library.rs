//! Packages, the skill library and skill addresses.

pub mod wire;

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use crate::artifact::{self, ArtifactError};
use crate::component::Declaration;
use crate::config::{Config, ConfigError, SlotSettings};
use crate::name::{
    Anchor, HarnessName, ModuleSegment, NonEmpty, PackageName, RelPath, Sha256, SkillName, SlotName,
};
use crate::problem::Problem;
use crate::profile;
use crate::reference::DocAddress;

/// Text that is not an address the library serves.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum AddressError {
    /// The text breaks the address grammar.
    #[error("{0} is not an address")]
    NotAnAddress(String),
    /// The text names a kind that has no document.
    #[error("{text} names a {kind}, which has no document")]
    NoDocument {
        /// The address text.
        text: String,
        /// The kind its sigil names.
        kind: &'static str,
    },
    /// The text addresses an agent or a command.
    #[error("{text}: the library serves skills, not {kind}s")]
    NotASkill {
        /// The address text.
        text: String,
        /// The kind it addresses.
        kind: &'static str,
    },
}

/// Where a package comes from, in precedence order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tier {
    /// The project's own `.henia` package.
    Project,
    /// A declared dependency.
    Dependency,
    /// A global package.
    Global,
}

impl Tier {
    /// henia-go's tier string.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Dependency => "dependency",
            Self::Global => "global",
        }
    }
}

/// A package directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageRoot(PathBuf);

/// A package in the library.
#[derive(Debug, Clone)]
#[expect(dead_code, reason = "read in HRS-007")]
pub struct Package {
    name: PackageName,
    tier: Tier,
    root: PackageRoot,
    settings: PackageSettings,
}

/// A package's own henia.toml.
#[derive(Debug, Clone)]
pub enum PackageSettings {
    /// The package has no henia.toml.
    Unconfigured,
    /// The package's config parsed.
    Configured(Box<PackageConfig>),
    /// The package's config did not parse.
    Broken {
        /// The henia.toml.
        path: PathBuf,
        /// Why it did not parse.
        problems: NonEmpty<Problem<ConfigError>>,
    },
}

/// A dependency's config as the workflows that read it need it.
#[derive(Debug, Clone)]
#[expect(dead_code, reason = "read in HRS-007")]
pub struct PackageConfig {
    path: PathBuf,
    build: Config,
    harnesses: BTreeMap<HarnessName, profile::wire::HarnessTable>,
    slots: BTreeMap<SlotName, SlotSettings>,
    components: Vec<Declaration>,
}

/// A skill's identity: its package and directory name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SkillId {
    package: PackageName,
    name: SkillName,
}

/// Every package and the skills they hold.
#[derive(Debug, Clone)]
#[expect(dead_code, reason = "read in HRS-007")]
pub struct Library {
    packages: Vec<Package>,
    skills: BTreeMap<SkillId, LibrarySkill>,
}

/// A skill as the lenient scan reads it.
#[derive(Debug, Clone)]
#[expect(dead_code, reason = "read in HRS-007")]
pub struct LibrarySkill {
    dir: PathBuf,
    frontmatter: artifact::wire::Frontmatter,
    description: Option<String>,
    problems: Vec<Problem<ArtifactError>>,
}

/// The digest of a skill's real directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Digest(Sha256);

/// A skill named with or without its package.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SkillRef {
    package: Option<PackageName>,
    name: SkillName,
}

impl SkillRef {
    /// The package, when named.
    #[must_use]
    pub fn package(&self) -> Option<&PackageName> {
        self.package.as_ref()
    }

    /// The skill.
    #[must_use]
    pub fn name(&self) -> &SkillName {
        &self.name
    }
}

impl FromStr for SkillRef {
    type Err = AddressError;

    fn from_str(text: &str) -> Result<Self, AddressError> {
        let invalid = || AddressError::NotAnAddress(text.to_owned());
        let (package, name) = match text.split_once(':') {
            Some((package, name)) => (Some(package.parse().map_err(|_| invalid())?), name),
            None => (None, text),
        };
        Ok(Self {
            package,
            name: name.parse().map_err(|_| invalid())?,
        })
    }
}

impl fmt::Display for SkillRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(package) = &self.package {
            write!(f, "{package}:")?;
        }
        write!(f, "{}", self.name)
    }
}

/// A skill, or a part of one: `[skill:][package:]skill[.module…|/path][#anchor]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    skill: SkillRef,
    part: Part,
}

/// The part of a skill an address names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    /// The whole skill.
    Whole,
    /// A section of the skill body.
    Section(Anchor),
    /// A module: dotted segments naming a Markdown file or directory.
    Module {
        /// The module segments.
        path: NonEmpty<ModuleSegment>,
        /// A section of the module.
        section: Option<Anchor>,
    },
    /// A file by its path inside the skill.
    File {
        /// The path inside the skill.
        path: RelPath,
        /// A section of the file.
        section: Option<Anchor>,
    },
}

impl Address {
    /// The skill.
    #[must_use]
    pub fn skill(&self) -> &SkillRef {
        &self.skill
    }

    /// The part of the skill.
    #[must_use]
    pub fn part(&self) -> &Part {
        &self.part
    }

    /// Reads the skill grammar after the kind prefix and anchor are cut.
    pub(crate) fn parse_skill(
        text: &str,
        package: Option<PackageName>,
        rest: &str,
        anchor: Option<Anchor>,
    ) -> Result<Self, AddressError> {
        let invalid = || AddressError::NotAnAddress(text.to_owned());
        let (name, resource) = rest
            .find(['/', '.'])
            .map_or((rest, ""), |at| rest.split_at(at));
        let part = if let Some(modules) = resource.strip_prefix('.') {
            let path = modules
                .split('.')
                .map(str::parse)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| invalid())?;
            Part::Module {
                path: NonEmpty::new(path).ok_or_else(invalid)?,
                section: anchor,
            }
        } else if let Some(path) = resource.strip_prefix('/') {
            Part::File {
                path: path.parse().map_err(|_| invalid())?,
                section: anchor,
            }
        } else {
            anchor.map_or(Part::Whole, Part::Section)
        };
        Ok(Self {
            skill: SkillRef {
                package,
                name: name.parse().map_err(|_| invalid())?,
            },
            part,
        })
    }
}

impl FromStr for Address {
    type Err = AddressError;

    fn from_str(text: &str) -> Result<Self, AddressError> {
        match text.parse()? {
            DocAddress::Skill(address) => Ok(address),
            DocAddress::Agent(_) => Err(AddressError::NotASkill {
                text: text.to_owned(),
                kind: "agent",
            }),
            DocAddress::Command(_) => Err(AddressError::NotASkill {
                text: text.to_owned(),
                kind: "command",
            }),
        }
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.skill)?;
        let section = match &self.part {
            Part::Whole => None,
            Part::Section(anchor) => Some(anchor),
            Part::Module { path, section } => {
                for segment in path {
                    write!(f, ".{segment}")?;
                }
                section.as_ref()
            }
            Part::File { path, section } => {
                write!(f, "/{path}")?;
                section.as_ref()
            }
        };
        match section {
            Some(anchor) => write!(f, "#{anchor}"),
            None => Ok(()),
        }
    }
}

/// A resource file inside a skill, after canonicalisation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceFile(PathBuf);

/// A resource directory inside a skill, after canonicalisation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceDir(PathBuf);

/// What an address resolved to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolved {
    /// A whole skill or one of its sections.
    Skill(SkillId),
    /// A module file.
    Module(SkillId, ResourceFile),
    /// A module directory.
    Directory(SkillId, ResourceDir),
    /// A file addressed by path.
    File(SkillId, ResourceFile),
}

/// The result of looking an address up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup {
    /// The address resolved.
    Found(Resolved),
    /// The address names nothing in the library.
    Missing(Miss),
}

/// Why an address names nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Miss {
    /// No skill has the name.
    NoSkill {
        /// The name looked up.
        name: SkillName,
    },
    /// Several skills of one precedence have the name.
    Ambiguous {
        /// The name looked up.
        name: SkillName,
        /// The skills it could mean.
        candidates: NonEmpty<SkillId>,
    },
    /// The skill has no such module.
    NoModule {
        /// The skill.
        skill: SkillId,
        /// The module looked up.
        path: NonEmpty<ModuleSegment>,
    },
    /// The module names both a file and a directory.
    FileAndDirectory {
        /// The skill.
        skill: SkillId,
        /// The module looked up.
        path: NonEmpty<ModuleSegment>,
    },
    /// The path leaves the skill.
    OutsideSkill {
        /// The skill.
        skill: SkillId,
        /// The path looked up.
        path: RelPath,
    },
}

/// Builds the library from scanned packages, skipping skills whose
/// frontmatter does not parse.
#[must_use]
#[expect(clippy::todo, reason = "ported in HRS-007")]
pub fn open(packages: Vec<(Package, Vec<artifact::Source>)>) -> Library {
    drop(packages);
    todo!()
}

/// Resolves an address with project, dependency, global precedence.
#[must_use]
#[expect(clippy::todo, reason = "ported in HRS-007")]
pub fn lookup(library: &Library, address: &Address) -> Lookup {
    let _ = (library, address);
    todo!()
}
