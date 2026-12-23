//! Packages, the skill library and skill addresses.

mod corpus_tree;
pub mod wire;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use satz::Frontend as _;
use satz::Origin;
use satz::markdown::{Frontmatter, YamlNode, YamlValue};
use serde_json::Value;

pub use self::corpus_tree::{CorpusTree, Document, Rendering, corpus, documents};
pub(crate) use self::corpus_tree::{MAX_FILE, clean, spec};
use crate::artifact::{self, ArtifactError, Confinement, Source};
use crate::component::Declaration;
use crate::config::{ArtifactKind, Config, ConfigError, Layer, SlotSettings};
use crate::deps::{self, ProjectKey, StoreKey};
use crate::name::{
    Anchor, HarnessName, ModuleSegment, NonEmpty, PackageName, ProfileName, RelPath, Sha256,
    SkillName, SlotName,
};
use crate::problem::Problem;
use crate::profile;
use crate::reference::{DocAddress, MARKDOWN};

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
    /// The text addresses a path that leaves the skill directory.
    #[error("{0}: resource paths stay inside the skill directory")]
    OutsideSkill(String),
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
pub struct Package {
    name: PackageName,
    tier: Tier,
    root: PackageRoot,
    settings: PackageSettings,
    components: Vec<Declaration>,
}

impl Package {
    /// The package `name` of `tier` at `root`, with its own henia.toml's
    /// `settings`.
    #[must_use]
    pub fn new(name: PackageName, tier: Tier, root: PathBuf, settings: PackageSettings) -> Self {
        Self {
            name,
            tier,
            root: PackageRoot(root),
            settings,
            components: Vec::new(),
        }
    }

    /// The package with its own `.henia/components`, which expand its
    /// documents only.
    #[must_use]
    pub fn with_components(self, components: Vec<Declaration>) -> Self {
        Self { components, ..self }
    }

    pub(crate) fn name(&self) -> &PackageName {
        &self.name
    }

    pub(crate) fn tier(&self) -> Tier {
        self.tier
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root.0
    }

    pub(crate) fn settings(&self) -> &PackageSettings {
        &self.settings
    }

    pub(crate) fn components(&self) -> &[Declaration] {
        &self.components
    }

    /// The confinement of `file` to the `files` entry of the package's
    /// manifest that offers it, relative to its root: `file` itself, or a
    /// directory above it.
    pub(crate) fn offer_of(&self, file: &str) -> Option<Confinement> {
        let PackageSettings::Manifest(manifest) = &self.settings else {
            return None;
        };
        file.parse::<RelPath>().ok()?;
        manifest
            .files
            .iter()
            .find(|offered| {
                *offered == file
                    || offered
                        .strip_suffix('/')
                        .and_then(|dir| file.strip_prefix(dir))
                        .is_some_and(|rest| rest.starts_with('/'))
            })
            .map(|offer| Confinement::new(self.root(), manifest.path(), offer))
    }
}

/// A package's own henia.toml.
#[derive(Debug, Clone)]
pub enum PackageSettings {
    /// The package has no henia.toml.
    Unconfigured,
    /// The project package's config: the consumer's.
    Configured(Box<PackageConfig>),
    /// What a package's `[package]` offers its consumers.
    Manifest(Box<PackageManifest>),
    /// The package's config did not parse.
    Broken {
        /// The henia.toml.
        path: PathBuf,
        /// Why it did not parse.
        problems: NonEmpty<Problem<ConfigError>>,
    },
}

impl PackageSettings {
    /// Whether the package's `.henia/lint` modules join its consumers'
    /// lint: a manifest's `lint`, else true.
    #[must_use]
    pub fn offers_lint(&self) -> bool {
        match self {
            Self::Manifest(manifest) => manifest.lint,
            _ => true,
        }
    }

    /// Whether consumers load the package's artifacts of `kind`: a
    /// manifest's `artifacts`, else skills, commands and agents.
    #[must_use]
    pub fn offers_artifacts(&self, kind: ArtifactKind) -> bool {
        match self {
            Self::Manifest(manifest) => manifest.artifacts.contains(&kind),
            _ => kind != ArtifactKind::Config,
        }
    }
}

/// The project's consumer config as the workflows that read it need it.
#[derive(Debug, Clone)]
pub struct PackageConfig {
    path: PathBuf,
    build: Config,
    harnesses: BTreeMap<HarnessName, profile::wire::HarnessTable>,
}

impl PackageConfig {
    /// The config at `path`: its merged `build` and its `harnesses` as
    /// written.
    #[must_use]
    pub fn new(
        path: PathBuf,
        build: Config,
        harnesses: BTreeMap<HarnessName, profile::wire::HarnessTable>,
    ) -> Self {
        Self {
            path,
            build,
            harnesses,
        }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// The `[harness.X]` tables of the project's henia.toml, as written.
    pub(crate) fn harnesses(&self) -> &BTreeMap<HarnessName, profile::wire::HarnessTable> {
        &self.harnesses
    }

    /// The merged config.
    pub(crate) fn build(&self) -> &Config {
        &self.build
    }
}

/// A package's `[package]` manifest: all it offers its consumers.
#[derive(Debug, Clone, PartialEq)]
pub struct PackageManifest {
    path: PathBuf,
    artifacts: BTreeSet<ArtifactKind>,
    profiles: BTreeSet<ProfileName>,
    files: Vec<String>,
    lint: bool,
    requires: BTreeSet<PackageName>,
    fills: BTreeSet<SlotName>,
    slots: BTreeMap<SlotName, SlotSettings>,
}

impl PackageManifest {
    /// The manifest of the henia.toml `layer`, read from `path`; a layer
    /// without `[package]` offers the defaults.
    ///
    /// # Errors
    ///
    /// The manifest values that do not parse.
    pub fn parse(path: PathBuf, layer: &Layer) -> Result<Self, Vec<Problem<ConfigError>>> {
        let mut errors = Vec::new();
        let package = layer.table().package.clone().unwrap_or_default();
        let artifacts = match package.artifacts {
            Some(kinds) => kinds
                .iter()
                .filter_map(|kind| kind.parse().map_err(|error| errors.push(error)).ok())
                .collect(),
            None => BTreeSet::from([
                ArtifactKind::Skills,
                ArtifactKind::Commands,
                ArtifactKind::Agents,
            ]),
        };
        let mut parsed = |key: &str, error| {
            errors.push(ConfigError::Name {
                key: format!("package.{key}"),
                source: error,
            });
        };
        let profiles = package
            .profiles
            .unwrap_or_default()
            .iter()
            .filter_map(|name| name.parse().map_err(|error| parsed("profiles", error)).ok())
            .collect();
        let requires = package
            .requires
            .unwrap_or_default()
            .iter()
            .filter_map(|name| name.parse().map_err(|error| parsed("requires", error)).ok())
            .collect();
        let fills = package
            .fills
            .unwrap_or_default()
            .iter()
            .filter_map(|name| name.parse().map_err(|error| parsed("fills", error)).ok())
            .collect();
        let slots = crate::config::package_slots(package.slots.unwrap_or_default())
            .map_err(|slot_errors| errors.extend(slot_errors))
            .unwrap_or_default();
        if !errors.is_empty() {
            return Err(errors
                .into_iter()
                .map(|error| layer.problem(error))
                .collect());
        }
        Ok(Self {
            path,
            artifacts,
            profiles,
            files: package.files.unwrap_or_default(),
            lint: package.lint.unwrap_or(true),
            requires,
            fills,
            slots,
        })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// The profiles the package offers, by name.
    #[must_use]
    pub fn profiles(&self) -> &BTreeSet<ProfileName> {
        &self.profiles
    }

    /// The files and directories the package offers, relative to its root.
    #[must_use]
    pub fn files(&self) -> &[String] {
        &self.files
    }

    /// The dependencies consumers sync with the package.
    #[must_use]
    pub fn requires(&self) -> &BTreeSet<PackageName> {
        &self.requires
    }

    /// The slots the package's skills fill that its consumers declare.
    #[must_use]
    pub fn fills(&self) -> &BTreeSet<SlotName> {
        &self.fills
    }

    /// The `[package.slots]` provides.
    pub(crate) fn slots(&self) -> &BTreeMap<SlotName, SlotSettings> {
        &self.slots
    }
}

/// A skill's identity: its package and directory name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SkillId {
    package: PackageName,
    name: SkillName,
}

impl SkillId {
    /// The skill `name` of `package`.
    #[must_use]
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the Library Includes builds skill ids in HRS-010")
    )]
    pub(crate) fn new(package: PackageName, name: SkillName) -> Self {
        Self { package, name }
    }

    /// The skill's directory name.
    #[must_use]
    pub fn name(&self) -> &SkillName {
        &self.name
    }

    pub(crate) fn package(&self) -> &PackageName {
        &self.package
    }

    /// The reference naming the skill with its package.
    pub(crate) fn to_ref(&self) -> SkillRef {
        SkillRef {
            package: Some(self.package.clone()),
            name: self.name.clone(),
        }
    }
}

impl fmt::Display for SkillId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.package, self.name)
    }
}

/// Every package and the skills, commands and agents they hold, packages in
/// precedence order.
#[derive(Debug, Clone)]
pub struct Library {
    packages: Vec<Package>,
    skills: BTreeMap<SkillId, LibrarySkill>,
    commands: Vec<LibraryDocument>,
    agents: Vec<LibraryDocument>,
    broken: Vec<LibrarySkill>,
}

/// A package's command or agent: its main file and the files beside it.
#[derive(Debug, Clone)]
pub(crate) struct LibraryDocument {
    /// The package.
    pub(crate) package: PackageName,
    /// The main file.
    pub(crate) main: Source,
    /// The other files of its directory, by their path inside it.
    pub(crate) files: Vec<(RelPath, Source)>,
}

impl Library {
    /// The packages in precedence order.
    pub(crate) fn packages(&self) -> &[Package] {
        &self.packages
    }

    /// Each package's commands.
    pub(crate) fn commands(&self) -> &[LibraryDocument] {
        &self.commands
    }

    /// Each package's agents.
    pub(crate) fn agents(&self) -> &[LibraryDocument] {
        &self.agents
    }

    pub(crate) fn skill(&self, id: &SkillId) -> Option<&LibrarySkill> {
        self.skills.get(id)
    }

    /// The skills whose frontmatter does not parse, with their problems;
    /// only lint reads them.
    pub(crate) fn broken(&self) -> &[LibrarySkill] {
        &self.broken
    }

    /// The skills in package precedence order, each with its package.
    pub(crate) fn ordered(&self) -> impl Iterator<Item = (&Package, &SkillId, &LibrarySkill)> {
        self.packages.iter().flat_map(move |package| {
            self.skills
                .iter()
                .filter(move |(id, _)| id.package == package.name)
                .map(move |(id, skill)| (package, id, skill))
        })
    }

    /// The library without each project skill whose name a project skill
    /// before it in package precedence order holds.
    #[must_use]
    pub fn distinct(&self) -> Self {
        let mut names = BTreeSet::new();
        let kept: BTreeSet<SkillId> = self
            .ordered()
            .filter(|(package, id, _)| package.tier != Tier::Project || names.insert(id.name()))
            .map(|(_, id, _)| id.clone())
            .collect();
        let mut library = self.clone();
        library.skills.retain(|id, _| kept.contains(id));
        library
    }
}

/// A skill as the lenient scan reads it.
#[derive(Debug, Clone)]
pub struct LibrarySkill {
    id: SkillId,
    dir: PathBuf,
    frontmatter: artifact::wire::Frontmatter,
    description: Option<String>,
    problems: Vec<Problem<ArtifactError>>,
    files: Vec<Source>,
    package_files: Vec<(RelPath, Source)>,
}

impl LibrarySkill {
    pub(crate) fn id(&self) -> &SkillId {
        &self.id
    }

    pub(crate) fn frontmatter(&self) -> &artifact::wire::Frontmatter {
        &self.frontmatter
    }

    pub(crate) fn files(&self) -> &[Source] {
        &self.files
    }

    /// The package files `henia.resources.package` maps into the skill, by
    /// their path inside it.
    pub(crate) fn package_files(&self) -> &[(RelPath, Source)] {
        &self.package_files
    }

    /// Whether a file of the skill, its mapped package files included, is at
    /// or below `path`.
    pub(crate) fn holds(&self, path: &RelPath) -> bool {
        self.owns(path)
            || self
                .package_files
                .iter()
                .any(|(at, _)| at.as_path().starts_with(path.as_path()))
    }

    /// Where `path`, inside the skill, is on disk: in the package when only
    /// `henia.resources.package` places it in the skill.
    pub(crate) fn located(&self, path: &RelPath) -> PathBuf {
        let mapped = if self.owns(path) {
            None
        } else {
            artifact::skill_resources(&self.frontmatter)
                .ok()
                .and_then(|resources| resources.package_source(path))
        };
        match mapped {
            Some(source) => self.package_root().0.join(source.as_path()),
            None => self.dir.join(path.as_path()),
        }
    }

    fn owns(&self, path: &RelPath) -> bool {
        let own = self.dir.join(path.as_path());
        self.files
            .iter()
            .any(|source| source.path().starts_with(&own))
    }

    pub(crate) fn dir(&self) -> &Path {
        &self.dir
    }

    /// The package holding the skill: the directory above `skills/`.
    pub(crate) fn package_root(&self) -> PackageRoot {
        PackageRoot(
            self.dir
                .parent()
                .and_then(Path::parent)
                .map_or_else(PathBuf::new, Path::to_owned),
        )
    }

    pub(crate) fn main(&self) -> PathBuf {
        self.dir.join(MAIN)
    }

    /// The text of `SKILL.md`.
    pub(crate) fn main_text(&self) -> &str {
        let main = self.main();
        self.files
            .iter()
            .find(|file| file.path() == main)
            .map_or("", Source::text)
    }

    /// The path of `file` inside the skill, `/`-separated.
    pub(crate) fn relative(&self, file: &Source) -> Option<String> {
        let rel = file.path().strip_prefix(&self.dir).ok()?;
        let segments: Option<Vec<&str>> = rel.iter().map(OsStr::to_str).collect();
        Some(segments?.join("/"))
    }

    /// The digest of the skill's files: sorted `relpath\0data\0`.
    fn digest(&self) -> Digest {
        let mut files: Vec<(String, &str)> = self
            .files
            .iter()
            .filter_map(|file| Some((self.relative(file)?, file.text())))
            .collect();
        files.sort_unstable();
        let mut bytes = Vec::new();
        for (path, text) in files {
            bytes.extend_from_slice(path.as_bytes());
            bytes.push(0);
            bytes.extend_from_slice(text.as_bytes());
            bytes.push(0);
        }
        Digest(Sha256::of(&bytes))
    }
}

/// A skill's main file.
const MAIN: &str = "SKILL.md";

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
            if clean(path).starts_with("..") {
                return Err(AddressError::OutsideSkill(text.to_owned()));
            }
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

impl Address {
    /// The address of `path` inside `skill`, as henia-go's `Address` writes
    /// it: dotted modules for Markdown files and directories (a trailing `/`)
    /// whose segments are module names, else the path; `""` is the skill. A
    /// path that is no [`RelPath`] names the skill.
    #[must_use]
    pub fn for_path(skill: &SkillRef, path: &str) -> Self {
        let rel = path.strip_suffix('/').unwrap_or(path);
        let modules = |text: &str| {
            text.split('/')
                .map(str::parse)
                .collect::<Result<Vec<ModuleSegment>, _>>()
                .ok()
                .and_then(NonEmpty::new)
        };
        let part = if let Some(path) = rel.strip_suffix(".md").and_then(modules) {
            Part::Module {
                path,
                section: None,
            }
        } else if let Some(path) = modules(rel) {
            Part::Module {
                path,
                section: None,
            }
        } else if let Ok(path) = rel.parse() {
            Part::File {
                path,
                section: None,
            }
        } else {
            Part::Whole
        };
        Self {
            skill: skill.clone(),
            part,
        }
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
pub struct ResourceFile(pub(crate) PathBuf);

impl ResourceFile {
    /// The file, below the skill directory.
    #[must_use]
    pub fn as_path(&self) -> &Path {
        &self.0
    }
}

/// A resource directory inside a skill, after canonicalisation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceDir(PathBuf);

impl ResourceDir {
    /// The directory, below the skill directory.
    #[must_use]
    pub fn as_path(&self) -> &Path {
        &self.0
    }
}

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

/// The project root of the package at `root`, as henia-go's
/// `Package.ProjectRoot` names it: the directory above a `.henia` root, else
/// the root.
#[must_use]
pub fn project_root(root: &Path) -> &Path {
    if root.file_name().is_some_and(|name| name == ".henia") {
        root.parent().unwrap_or(root)
    } else {
        root
    }
}

/// Builds the library from scanned packages, setting aside skills whose
/// frontmatter does not parse. Packages take precedence by tier, a package
/// whose name an earlier one holds is shadowed, and a package without
/// documents is left out unless it carries the consumer config.
#[must_use]
pub fn open(mut packages: Vec<(Package, Vec<Source>)>) -> Library {
    packages.sort_by_key(|(package, _)| package.tier);
    let mut library = Library {
        packages: Vec::new(),
        skills: BTreeMap::new(),
        commands: Vec::new(),
        agents: Vec::new(),
        broken: Vec::new(),
    };
    for (package, sources) in packages {
        if library
            .packages
            .iter()
            .any(|known| known.name == package.name)
        {
            continue;
        }
        let (commands, agents) = commands_and_agents(&package.name, &package.root.0, &sources);
        let (skills, broken): (Vec<_>, Vec<_>) = scan(&package.name, &package.root.0, sources)
            .into_iter()
            .partition(|skill| skill.problems.is_empty());
        let configured = matches!(
            package.settings,
            PackageSettings::Configured(_) | PackageSettings::Manifest(_)
        );
        if skills.is_empty()
            && broken.is_empty()
            && commands.is_empty()
            && agents.is_empty()
            && !configured
        {
            continue;
        }
        library
            .skills
            .extend(skills.into_iter().map(|skill| (skill.id.clone(), skill)));
        library.broken.extend(broken);
        library.commands.extend(commands);
        library.agents.extend(agents);
        library.packages.push(package);
    }
    library
}

/// Commands or agents.
type Documents = Vec<LibraryDocument>;

/// A package's commands and its agents.
fn commands_and_agents(
    package: &PackageName,
    root: &Path,
    sources: &[Source],
) -> (Documents, Documents) {
    let paths: Vec<PathBuf> = sources
        .iter()
        .map(|source| source.path().to_owned())
        .collect();
    let (mut commands, mut agents) = (Vec::new(), Vec::new());
    for found in artifact::discover(
        root,
        &paths,
        &[ArtifactKind::Commands, ArtifactKind::Agents],
    ) {
        let Some(source) = sources.iter().find(|source| source.path() == found.main()) else {
            continue;
        };
        let documents = match found.kind() {
            ArtifactKind::Agents => &mut agents,
            _ => &mut commands,
        };
        let nested = found.main().file_name().and_then(OsStr::to_str)
            == artifact::main_file_name(found.kind());
        let files = found
            .main()
            .parent()
            .filter(|_| nested)
            .map_or_default(|dir| {
                sources
                    .iter()
                    .filter(|file| file.path() != found.main())
                    .filter_map(|file| {
                        let rel = file.path().strip_prefix(dir).ok()?.to_str()?.parse().ok()?;
                        Some((rel, file.clone()))
                    })
                    .collect()
            });
        documents.push(LibraryDocument {
            package: package.clone(),
            main: source.clone(),
            files,
        });
    }
    (commands, agents)
}

/// The skills below `<root>/skills`, each with the files of its directory;
/// a skill whose frontmatter does not parse holds its problems.
fn scan(package: &PackageName, root: &Path, sources: Vec<Source>) -> Vec<LibrarySkill> {
    let skills = root.join("skills");
    let mut dirs: BTreeMap<SkillName, Vec<Source>> = BTreeMap::new();
    let mut outside = Vec::new();
    for source in sources {
        let name = source
            .path()
            .strip_prefix(&skills)
            .ok()
            .and_then(|rel| rel.iter().next())
            .and_then(OsStr::to_str)
            .and_then(|name| name.parse().ok());
        match name {
            Some(name) => dirs.entry(name).or_default().push(source),
            None => outside.push(source),
        }
    }
    dirs.into_iter()
        .filter_map(|(name, mut files)| {
            let dir = skills.join(name.as_str());
            let main = dir.join(MAIN);
            let (frontmatter, problems) = match parse_frontmatter(
                &main,
                files.iter().find(|file| file.path() == main)?.text(),
            ) {
                Ok(frontmatter) => (frontmatter, Vec::new()),
                Err(errors) => {
                    let origin = Origin::new(main.to_string_lossy(), None).ok()?;
                    let problems = errors
                        .into_iter()
                        .map(|error| Problem::new(origin.clone(), error))
                        .collect();
                    (BTreeMap::new(), problems)
                }
            };
            let description = match frontmatter.get("description") {
                Some(Value::String(text)) => Some(text.trim().to_owned()),
                _ => None,
            };
            files.sort_by(|a, b| a.path().cmp(b.path()));
            let package_files = package_files(&frontmatter, root, &outside);
            let skill = LibrarySkill {
                id: SkillId {
                    package: package.clone(),
                    name,
                },
                dir,
                frontmatter,
                description,
                problems,
                files,
                package_files,
            };
            Some(skill)
        })
        .collect()
}

/// The files of `outside`, below the package `root`, that the skill's
/// `henia.resources.package` maps into it, by their path inside it.
fn package_files(
    frontmatter: &artifact::wire::Frontmatter,
    root: &Path,
    outside: &[Source],
) -> Vec<(RelPath, Source)> {
    let Ok(resources) = artifact::skill_resources(frontmatter) else {
        return Vec::new();
    };
    outside
        .iter()
        .filter_map(|source| Some((source.path().strip_prefix(root).ok()?.to_str()?, source)))
        .flat_map(|(rel, source)| {
            resources
                .placed(rel)
                .map(|inside| (inside, source.clone()))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The frontmatter of `text`, empty when there is none; `None` when it does
/// not parse.
pub(crate) fn frontmatter(file: &Path, text: &str) -> Option<artifact::wire::Frontmatter> {
    parse_frontmatter(file, text).ok()
}

/// The package resources the `SKILL.md` at `file` declares.
///
/// # Errors
///
/// When its frontmatter or `henia.resources.package` does not parse.
pub(crate) fn skill_resources(
    file: &Path,
    text: &str,
) -> Result<artifact::SkillResources, Vec<ArtifactError>> {
    artifact::skill_resources(&parse_frontmatter(file, text)?)
}

fn parse_frontmatter(
    file: &Path,
    text: &str,
) -> Result<artifact::wire::Frontmatter, Vec<ArtifactError>> {
    let parsed = Frontmatter::parse(&file.to_string_lossy(), text);
    if !parsed.problems.is_empty() {
        return Err(parsed
            .problems
            .into_iter()
            .map(|problem| ArtifactError::Frontmatter(problem.message))
            .collect());
    }
    Ok(
        match parsed
            .value
            .and_then(|head| head.root)
            .map(|root| json(&root))
        {
            Some(Value::Object(map)) => map.into_iter().collect(),
            _ => BTreeMap::new(),
        },
    )
}

/// A YAML node as the JSON value its tags decode to.
pub(crate) fn json(node: &YamlNode) -> Value {
    match &node.value {
        YamlValue::Scalar(text) => match node.tag.as_str() {
            "!!null" => Value::Null,
            "!!bool" => Value::Bool(text.eq_ignore_ascii_case("true")),
            "!!int" => text
                .parse::<i64>()
                .map_or_else(|_| Value::String(text.clone()), Value::from),
            "!!float" => text
                .parse::<f64>()
                .ok()
                .and_then(serde_json::Number::from_f64)
                .map_or_else(|| Value::String(text.clone()), Value::Number),
            _ => Value::String(text.clone()),
        },
        YamlValue::Sequence(items) => Value::Array(items.iter().map(json).collect()),
        YamlValue::Mapping(pairs) => Value::Object(
            pairs
                .iter()
                .map(|(key, value)| {
                    let key = match json(key) {
                        Value::String(key) => key,
                        other => other.to_string(),
                    };
                    (key, json(value))
                })
                .collect(),
        ),
        YamlValue::Alias {
            scalar: Some(text), ..
        } => Value::String(text.clone()),
        _ => Value::Null,
    }
}

/// Resolves a skill reference with henia-go's `Resolve`: a single match, else
/// the single project match, else the single dependency match.
fn resolve(library: &Library, skill: &SkillRef) -> Result<SkillId, Miss> {
    let matches: Vec<(Tier, &SkillId)> = library
        .ordered()
        .filter(|(_, id, _)| {
            id.name == skill.name && skill.package.as_ref().is_none_or(|p| *p == id.package)
        })
        .map(|(package, id, _)| (package.tier, id))
        .collect();
    if let [(_, id)] = matches[..] {
        return Ok(id.clone());
    }
    for tier in [Tier::Project, Tier::Dependency] {
        let mut found = matches.iter().filter(|(of, _)| *of == tier);
        if let (Some((_, id)), None) = (found.next(), found.next()) {
            return Ok((*id).clone());
        }
    }
    let name = skill.name.clone();
    match NonEmpty::new(matches.into_iter().map(|(_, id)| id.clone()).collect()) {
        Some(candidates) => Err(Miss::Ambiguous { name, candidates }),
        None => Err(Miss::NoSkill { name }),
    }
}

/// Resolves an address with project, dependency, global precedence. A path
/// resolves without touching the filesystem; `System::resource_file`
/// confines it to the skill.
#[must_use]
pub fn lookup(library: &Library, address: &Address) -> Lookup {
    let id = match resolve(library, address.skill()) {
        Ok(id) => id,
        Err(miss) => return Lookup::Missing(miss),
    };
    let Some(skill) = library.skills.get(&id) else {
        unreachable!("resolve returns an id of the library");
    };
    let resolved = match address.part() {
        Part::Whole | Part::Section(_) => Resolved::Skill(id),
        Part::File { path, .. } => Resolved::File(id, ResourceFile(skill.dir.join(path.as_path()))),
        Part::Module { path, .. } => {
            let rel: PathBuf = path.iter().map(ModuleSegment::as_str).collect();
            let dir = skill.dir.join(&rel);
            let file = skill.dir.join(format!("{}.md", rel.display()));
            let is_file = skill.files.iter().any(|source| source.path() == file);
            let is_dir = skill
                .files
                .iter()
                .any(|source| source.path() != dir && source.path().starts_with(&dir));
            let path = path.clone();
            match (is_file, is_dir) {
                (true, true) => {
                    return Lookup::Missing(Miss::FileAndDirectory { skill: id, path });
                }
                (true, false) => Resolved::Module(id, ResourceFile(file)),
                (false, true) => Resolved::Directory(id, ResourceDir(dir)),
                (false, false) => return Lookup::Missing(Miss::NoModule { skill: id, path }),
            }
        }
    };
    Lookup::Found(resolved)
}

/// How `id` is written: its bare name when that resolves back to it, else
/// `package:name`.
#[must_use]
pub fn reference(library: &Library, id: &SkillId) -> SkillRef {
    let bare = SkillRef {
        package: None,
        name: id.name.clone(),
    };
    if resolve(library, &bare).is_ok_and(|found| found == *id) {
        bare
    } else {
        SkillRef {
            package: Some(id.package.clone()),
            name: id.name.clone(),
        }
    }
}

/// The `ls --json` rows, in precedence order, with digests and sections.
#[must_use]
pub fn entries(library: &Library) -> Vec<wire::Entry> {
    library
        .ordered()
        .map(|(package, id, skill)| {
            let main = skill.main();
            wire::Entry {
                id: id.to_string(),
                name: id.name.to_string(),
                package: id.package.to_string(),
                tier: package.tier.as_str().to_owned(),
                path: main.to_string_lossy().into_owned(),
                description: skill.description.clone().unwrap_or_default(),
                digest: skill.digest().0.to_string(),
                sections: sections(&main, skill.main_text()),
            }
        })
        .collect()
}

/// The heading sections of a Markdown file's body, as byte offsets into the
/// body: each runs from its heading's line to the next heading of its level
/// or above.
pub(crate) fn sections(file: &Path, text: &str) -> Vec<wire::Section> {
    let tree = MARKDOWN.parse(&file.to_string_lossy(), text);
    let end = u32::try_from(tree.root().node().body.len()).unwrap_or(u32::MAX);
    let mut sections: Vec<wire::Section> = tree
        .root()
        .descendants()
        .map(satz::NodeRef::node)
        .filter(|node| node.kind == "section")
        .map(|node| {
            let attr = |key: &str| node.attrs.get(key).cloned().unwrap_or_default();
            wire::Section {
                anchor: attr("id"),
                title: attr("title"),
                level: attr("level").parse().unwrap_or_default(),
                start: node.position.as_ref().map_or(0, |position| {
                    u32::try_from(position.span().start).unwrap_or(u32::MAX)
                }),
                end,
            }
        })
        .collect();
    let ends: Vec<u32> = sections
        .iter()
        .enumerate()
        .map(|(at, section)| {
            sections[at + 1..]
                .iter()
                .find(|next| next.level <= section.level)
                .map_or(end, |next| next.start)
        })
        .collect();
    for (section, end) in sections.iter_mut().zip(ends) {
        section.end = end;
    }
    sections
}

/// More resource files than this list by directory.
const FLAT_RESOURCES: usize = 30;

/// A resource a skill lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resource {
    /// A file.
    File {
        /// The path inside the skill.
        path: RelPath,
        /// Its frontmatter description or first `# ` heading.
        description: Option<String>,
    },
    /// A directory of more files than list flat.
    Directory {
        /// The path inside the skill.
        path: RelPath,
        /// The description of its `README.md` or `index.md`.
        description: Option<String>,
        /// The files below it.
        files: usize,
    },
}

/// The resources of skill `id` below `sub`, hidden files and the main file
/// left out: every file when there are at most 30, else the files directly
/// below and a row per directory, descending into a lone directory.
#[must_use]
pub fn resources(library: &Library, id: &SkillId, sub: Option<&RelPath>) -> Vec<Resource> {
    let Some(skill) = library.skills.get(id) else {
        return Vec::new();
    };
    let base = sub.map_or("", RelPath::as_str);
    let files: Vec<(String, &Source)> = skill
        .files
        .iter()
        .filter_map(|file| {
            let rel = skill.relative(file)?;
            let below = if base.is_empty() {
                rel.as_str()
            } else {
                rel.strip_prefix(base)?.strip_prefix('/')?
            };
            let hidden = below.split('/').any(|segment| segment.starts_with('.'));
            let listed = !hidden && below != MAIN;
            listed.then_some((rel, file))
        })
        .collect();
    let row = |rel: &str, file: &Source| {
        rel.parse().ok().map(|path| Resource::File {
            path,
            description: describe(file),
        })
    };
    if files.len() <= FLAT_RESOURCES {
        return files
            .iter()
            .filter_map(|(rel, file)| row(rel, file))
            .collect();
    }
    let mut rows = Vec::new();
    let mut dirs: BTreeMap<String, usize> = BTreeMap::new();
    for (rel, file) in &files {
        let below = rel[base.len()..].trim_start_matches('/');
        match below.split_once('/') {
            Some((top, _)) => *dirs.entry(top.to_owned()).or_default() += 1,
            None => rows.extend(row(rel, file)),
        }
    }
    if rows.is_empty()
        && dirs.len() == 1
        && let Some(dir) = dirs.keys().next()
        && let Ok(sub) = join(base, dir).parse::<RelPath>()
    {
        return resources(library, id, Some(&sub));
    }
    for (dir, count) in dirs {
        let rel = join(base, &dir);
        let description = ["README.md", "index.md"].iter().find_map(|index| {
            let path = skill.dir.join(&rel).join(index);
            skill
                .files
                .iter()
                .find(|file| file.path() == path)
                .and_then(describe)
        });
        if let Ok(path) = rel.parse() {
            rows.push(Resource::Directory {
                path,
                description,
                files: count,
            });
        }
    }
    rows.sort_by_cached_key(|resource| match resource {
        Resource::File { path, .. } => path.to_string(),
        Resource::Directory { path, .. } => format!("{path}/"),
    });
    rows
}

fn join(base: &str, name: &str) -> String {
    if base.is_empty() {
        name.to_owned()
    } else {
        format!("{base}/{name}")
    }
}

/// A Markdown file's description: its frontmatter `description` with
/// whitespace collapsed, else its first `# ` heading.
fn describe(file: &Source) -> Option<String> {
    if !is_markdown(file.path()) {
        return None;
    }
    let frontmatter = frontmatter(file.path(), file.text())?;
    if let Some(Value::String(description)) = frontmatter.get("description")
        && !description.trim().is_empty()
    {
        return Some(description.split_whitespace().collect::<Vec<_>>().join(" "));
    }
    resource_body(file)
        .lines()
        .find_map(|line| line.strip_prefix("# "))
        .map(|title| title.trim().to_owned())
}

fn is_markdown(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
}

/// A resource's text as `show` prints it: a Markdown file without its
/// frontmatter, any other file whole.
#[must_use]
pub fn resource_body(source: &Source) -> &str {
    let text = source.text();
    if !is_markdown(source.path()) {
        return text;
    }
    let parsed = Frontmatter::parse(&source.path().to_string_lossy(), text);
    match parsed.value {
        Some(head) if parsed.problems.is_empty() => &text[head.body..],
        _ => text,
    }
}

/// The package file a resource that skill `id` declares deploys at `path`.
#[must_use]
pub fn package_file(library: &Library, id: &SkillId, path: &RelPath) -> Option<PathBuf> {
    let skill = library.skills.get(id)?;
    let source = artifact::skill_resources(&skill.frontmatter)
        .ok()?
        .package_source(path)?;
    let root = skill.dir.parent()?.parent()?;
    Some(root.join(source.as_path()))
}

/// The artifact kind a document's file name or directory names: a main
/// file such as `SKILL.md`, or a file of a `commands` or `agents` directory.
#[must_use]
pub fn artifact_kind(path: &Path) -> Option<ArtifactKind> {
    let name = path.file_name()?.to_str()?;
    let dir = path.parent()?.file_name()?.to_str()?;
    [
        ArtifactKind::Skills,
        ArtifactKind::Commands,
        ArtifactKind::Agents,
    ]
    .into_iter()
    .find(|kind| artifact::main_file_name(*kind) == Some(name) || dir == kind.to_string())
}

/// The store key of the project at `real`, its symlink-free absolute path:
/// its directory name and the first 12 hex characters of the path's SHA-256.
#[must_use]
pub fn project_key(real: &Path) -> ProjectKey {
    let name = real
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let hash = Sha256::of(real.to_string_lossy().as_bytes()).revision();
    format!("{name}-{hash}")
        .parse()
        .unwrap_or_else(|_| unreachable!("a joined project key is not empty"))
}

/// The store of a project's packages, as henia-go's `StoreKey` names it:
/// checkouts whose declared dependencies and locks agree share
/// `lock-<digest>`; a project without dependencies, with a path dependency
/// or with a manifest that does not parse keeps the checkout's store.
#[must_use]
pub fn store_key(project: ProjectKey, files: &wire::StoreFiles) -> StoreKey {
    let mut digest = String::new();
    let mut declares = false;
    for text in [Some(&files.manifest), files.local_manifest.as_ref()]
        .into_iter()
        .flatten()
    {
        let parsed = toml::from_str::<deps::wire::Manifest>(text);
        let (Ok(manifest), Ok(_)) = (parsed, deps::read(text, Path::new(""), Path::new(""))) else {
            return StoreKey::Project(project);
        };
        declares |= !manifest.dependencies.is_empty();
        for (name, declared) in manifest.dependencies {
            if declared
                .path
                .as_deref()
                .is_some_and(|path| !path.is_empty())
            {
                return StoreKey::Project(project);
            }
            digest.push_str(&name);
            digest.push(' ');
            digest.push_str(&go_struct(&declared));
            digest.push('\n');
        }
    }
    if !declares {
        return StoreKey::Project(project);
    }
    let mut bytes = digest.into_bytes();
    for lock in [&files.lock, &files.local_lock] {
        let lock = lock.as_deref().unwrap_or_default();
        bytes.extend_from_slice(format!("{}\n", lock.len()).as_bytes());
        bytes.extend_from_slice(lock.as_bytes());
    }
    let hash = Sha256::of(&bytes);
    format!("lock-{}", &hash.as_str()[..16])
        .parse()
        .map_or_else(
            |_| unreachable!("lock- keys are lock keys"),
            StoreKey::Locked,
        )
}

/// A dependency as Go's `%+v` prints henia-go's `Dependency` struct.
fn go_struct(declared: &deps::wire::Dependency) -> String {
    let text = |value: &Option<String>| value.clone().unwrap_or_default();
    format!(
        "{{Repo:{} Host:{} Git:{} Path:{} Branch:{} Tag:{} Rev:{} Root:{} Skills:[{}] Link:{} Transitive:{}}}",
        text(&declared.repo),
        text(&declared.host),
        text(&declared.git),
        text(&declared.path),
        text(&declared.branch),
        text(&declared.tag),
        text(&declared.rev),
        text(&declared.root),
        declared.skills.as_deref().unwrap_or_default().join(" "),
        declared.link.unwrap_or_default(),
        declared.transitive.unwrap_or_default(),
    )
}

#[cfg(test)]
mod tests;
