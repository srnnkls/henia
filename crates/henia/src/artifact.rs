//! Canonical artifacts: skills, commands, agents and harness support files.

pub mod wire;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use satz::Origin;
use satz::markdown::{Document, Frontmatter};
use serde_json::Value;

use crate::config::{ArtifactKind, Disclosure};
use crate::library::{LibrarySkill, PackageRoot, SkillId};
use crate::name::{
    ArtifactName, NameError, PackageName, ProfileName, RelPath, RuleId, SlotName, ToolName, VarName,
};
use crate::problem::Problem;
use crate::profile::HarnessConfig;
use crate::slots::{Offer, SlotType};

/// Why an artifact or its frontmatter does not parse.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ArtifactError {
    /// Frontmatter satz cannot read.
    #[error("{0}")]
    Frontmatter(String),
    /// A kind that has no documents of its own.
    #[error("{0} artifacts do not parse as documents")]
    NotADocument(ArtifactKind),
    /// A key or path that is not the name it should be.
    #[error("{key}")]
    Name {
        /// What the name is for.
        key: String,
        /// Why it does not parse.
        source: NameError,
    },
    /// A missing, empty or non-string `name`.
    #[error("canonical name is required and must be a string")]
    CanonicalName,
    /// A name a profile does not accept for the skill's directory.
    #[error(
        "skill name must match directory {0:?} and contain 1–64 lowercase letters, digits or single hyphens"
    )]
    SkillName(String),
    /// An empty or over-long description.
    #[error("skill description must be a nonempty string of at most 1024 characters")]
    SkillDescription,
    /// A canonical field that is not a string.
    #[error("canonical {0} must be a string")]
    CanonicalString(&'static str),
    /// A canonical field that is not a boolean.
    #[error("canonical {0} must be a boolean")]
    CanonicalBoolean(&'static str),
    /// `tools` that is not a list.
    #[error("canonical tools must be a list of strings")]
    ToolsList,
    /// `tools` holding a non-string.
    #[error("canonical tools must contain only strings")]
    ToolsStrings,
    /// `tools_policy` that is not a mapping.
    #[error("canonical tools_policy must be a mapping")]
    ToolsPolicy,
    /// `henia.resources.package` that is not a mapping.
    #[error("henia.resources.package maps paths in the skill to paths in the package")]
    PackageTable,
    /// A package path that is not a string.
    #[error("henia.resources.package.{0}: the package path is a string")]
    PackageString(String),
    /// A file mapped to a directory or the reverse.
    #[error(
        "henia.resources.package: {at} and {package} are not both directories; end both with / or neither"
    )]
    PackageMix {
        /// The path in the skill.
        at: String,
        /// The path in the package.
        package: String,
    },
    /// A path that leaves the package or is not normalized.
    #[error("henia.resources.package: {0:?} is not a relative path inside the package")]
    PackagePath(String),
    /// A hidden path or `SKILL.md`.
    #[error("henia.resources.package: {0} cannot hold a resource")]
    PackageHolder(String),
    /// A resource inside a directory resource.
    #[error("henia.resources.package: {inner} lies inside {outer}/")]
    PackageNested {
        /// The nested path.
        inner: String,
        /// The directory holding it.
        outer: String,
    },
}

/// A file's text as the host read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    path: PathBuf,
    text: String,
}

impl Source {
    /// The text read from `path`.
    #[must_use]
    pub fn new(path: PathBuf, text: String) -> Self {
        Self { path, text }
    }

    /// The file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Its text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// A canonical artifact.
#[derive(Clone)]
pub enum Artifact {
    /// A skill.
    Skill(Box<Skill>),
    /// A command.
    Command(Command),
    /// An agent.
    Agent(Agent),
    /// A harness support file.
    Support(SupportFile),
}

/// A skill as a profile compiles it.
#[derive(Clone)]
pub struct Skill {
    id: SkillId,
    #[expect(dead_code, reason = "read in HRS-013")]
    dir: PackageRoot,
    frontmatter: SkillFrontmatter,
    body: Document,
    #[expect(dead_code, reason = "read in HRS-013")]
    resources: Vec<RelPath>,
}

/// A command.
#[derive(Clone)]
pub struct Command {
    name: ArtifactName,
    frontmatter: Frontmatter,
    body: Document,
}

/// An agent.
#[derive(Clone)]
pub struct Agent {
    name: ArtifactName,
    frontmatter: Frontmatter,
    body: Document,
}

impl Skill {
    pub(crate) fn id(&self) -> &SkillId {
        &self.id
    }

    /// The frontmatter as written.
    pub(crate) fn frontmatter(&self) -> wire::Frontmatter {
        self.frontmatter.clone().into()
    }

    pub(crate) fn body(&self) -> &Document {
        &self.body
    }
}

impl Command {
    pub(crate) fn name(&self) -> &ArtifactName {
        &self.name
    }

    pub(crate) fn frontmatter(&self) -> &Frontmatter {
        &self.frontmatter
    }

    pub(crate) fn body(&self) -> &Document {
        &self.body
    }
}

impl Agent {
    pub(crate) fn name(&self) -> &ArtifactName {
        &self.name
    }

    pub(crate) fn frontmatter(&self) -> &Frontmatter {
        &self.frontmatter
    }

    pub(crate) fn body(&self) -> &Document {
        &self.body
    }
}

/// A `[harness.X.files]` support file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupportFile {
    output: RelPath,
    source: PathBuf,
    replacements: Vec<(String, String)>,
    origin: SupportOrigin,
    confined: Option<Confinement>,
}

impl SupportFile {
    pub(crate) fn new(
        output: RelPath,
        source: PathBuf,
        replacements: Vec<(String, String)>,
        origin: SupportOrigin,
    ) -> Self {
        Self {
            output,
            source,
            replacements,
            origin,
            confined: None,
        }
    }

    pub(crate) fn output(&self) -> &RelPath {
        &self.output
    }

    pub(crate) fn source(&self) -> &Path {
        &self.source
    }

    pub(crate) fn replacements(&self) -> &[(String, String)] {
        &self.replacements
    }

    pub(crate) fn origin(&self) -> &SupportOrigin {
        &self.origin
    }

    /// Where the real path of its source must stay.
    pub(crate) fn confined(&self) -> Option<&Confinement> {
        self.confined.as_ref()
    }

    /// The file with its source at `source`, offered by a package: its real
    /// path stays within `confined`.
    pub(crate) fn offered(&self, source: PathBuf, confined: Confinement) -> Self {
        Self {
            source,
            confined: Some(confined),
            ..self.clone()
        }
    }
}

/// Where an offered file's real path stays: below the package's working
/// tree, the directory that really holds its manifest, and below the
/// offered entry there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Confinement {
    /// The package's manifest, below its root.
    pub(crate) manifest: PathBuf,
    /// The components of the manifest's path below the package root.
    pub(crate) depth: usize,
    /// The offered file or directory, relative to the package root.
    pub(crate) offer: PathBuf,
}

impl Confinement {
    /// The confinement to `offer` of the package at `root` with its
    /// manifest at `manifest`.
    pub(crate) fn new(root: &Path, manifest: &Path, offer: &str) -> Self {
        Self {
            manifest: manifest.to_owned(),
            depth: manifest
                .strip_prefix(root)
                .map_or(1, |below| below.components().count()),
            offer: PathBuf::from(offer),
        }
    }
}

/// Where a support file's source comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SupportOrigin {
    /// The user config.toml; renders only for a global install.
    User,
    /// The project henia.toml.
    Project,
    /// A file the package offers in its `[package] files`, relative to its
    /// root.
    Package(PackageName),
}

/// A skill's frontmatter: the canonical fields, the `henia` table and the rest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillFrontmatter {
    canonical: Canonical,
    henia: HeniaTable,
    rest: Frontmatter,
}

/// The canonical authoring fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Canonical {
    name: CanonicalName,
    description: Option<Description>,
    model_tier: Option<ModelTier>,
    tools: Option<Vec<ToolName>>,
    tools_policy: Option<ToolsPolicy>,
    enabled: Option<Enabled>,
}

/// A skill name a profile accepts: 1–64 lowercase letters, digits or single
/// hyphens, equal to the directory name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanonicalName(String);

/// A non-empty description of at most 1024 characters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Description(String);

/// A model tier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelTier(String);

/// `tools_policy`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ToolsPolicy(BTreeMap<String, Value>);

/// Whether an artifact builds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Enabled {
    /// It builds.
    Yes,
    /// It does not.
    No,
}

/// The `henia` frontmatter table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeniaTable {
    model_invocation: ModelInvocation,
    user_invocation: UserInvocation,
    variables: BTreeMap<VarName, Value>,
    slots: BTreeMap<SlotName, SlotType>,
    provides: BTreeMap<SlotName, Offer>,
    resources: SkillResources,
    lint: LintOverrides,
    targets: BTreeMap<ProfileName, NativeTable>,
}

/// Whether the model may invoke the skill on its own: `auto_invoke`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelInvocation {
    /// It may.
    Auto,
    /// Only when asked.
    Manual,
}

/// Whether the user can invoke the skill: `user_invocable`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserInvocation {
    /// The user can.
    Invocable,
    /// Hidden from the user.
    Hidden,
}

/// `henia.resources`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillResources {
    disclosure: Option<Disclosure>,
    package: BTreeMap<RelPath, PackageResource>,
}

/// A package path mapped into a skill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageResource {
    /// A file.
    File(RelPath),
    /// A directory.
    Directory(RelPath),
}

/// `henia.lint`: rules disabled in this skill.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LintOverrides {
    disable: Vec<RuleId>,
}

/// `henia.targets.<profile>`: native frontmatter for one profile.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NativeTable(BTreeMap<String, Value>);

/// Compiles a library skill for a harness's profile.
///
/// # Errors
///
/// Every frontmatter problem the profile rejects.
pub fn compile(
    skill: &LibrarySkill,
    _harness: &HarnessConfig,
) -> Result<Skill, Vec<Problem<ArtifactError>>> {
    let main = skill.main();
    let file = main.to_string_lossy();
    let at = |errors: Vec<ArtifactError>| {
        errors
            .into_iter()
            .map(|error| Problem::new(origin(&file), error))
            .collect::<Vec<_>>()
    };
    let frontmatter = SkillFrontmatter::try_from(skill.frontmatter().clone()).map_err(at)?;
    let directory = skill.id().name().as_str();
    let mut errors = Vec::new();
    if !canonical_name(&frontmatter.canonical.name.0, directory) {
        errors.push(ArtifactError::SkillName(directory.to_owned()));
    }
    if frontmatter
        .canonical
        .description
        .as_ref()
        .is_some_and(|Description(text)| text.trim().is_empty() || text.chars().count() > 1024)
    {
        errors.push(ArtifactError::SkillDescription);
    }
    if !errors.is_empty() {
        return Err(at(errors));
    }
    let text = skill.main_text();
    let head = Frontmatter::parse(&Arc::new(satz::tree::Source::new(file.as_ref(), text)))
        .value
        .map_or(0, |head| head.body);
    // Malformed directives in the body are lint's to report.
    let body = Document::parse(&Arc::new(satz::tree::Source::new(file, &text[head..])), 0).value;
    let resources = skill
        .files()
        .iter()
        .filter(|source| source.path() != main)
        .filter_map(|source| skill.relative(source)?.parse().ok())
        .collect();
    Ok(Skill {
        id: skill.id().clone(),
        dir: skill.package_root(),
        frontmatter,
        body,
        resources,
    })
}

/// henia-go's profile name rule: 1–64 lowercase letters, digits or single
/// hyphens, equal to the directory name.
fn canonical_name(name: &str, directory: &str) -> bool {
    name.len() <= 64
        && name == directory
        && name.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

/// Parses a command or agent document: the frontmatter it opens with, if
/// any, and its body.
///
/// # Errors
///
/// A kind without documents of its own, a path that names no artifact, or
/// frontmatter satz cannot read.
pub fn parse_document(
    source: Source,
    kind: ArtifactKind,
) -> Result<Artifact, Vec<Problem<ArtifactError>>> {
    let Source { path, text } = source;
    let file = path
        .into_os_string()
        .into_string()
        .unwrap_or_else(|path| path.to_string_lossy().into_owned());
    let problem = |kind| vec![Problem::new(origin(&file), kind)];
    let artifact: fn(ArtifactName, Frontmatter, Document) -> Artifact = match kind {
        ArtifactKind::Commands => |name, frontmatter, body| {
            Artifact::Command(Command {
                name,
                frontmatter,
                body,
            })
        },
        ArtifactKind::Agents => |name, frontmatter, body| {
            Artifact::Agent(Agent {
                name,
                frontmatter,
                body,
            })
        },
        ArtifactKind::Skills | ArtifactKind::Config => {
            return Err(problem(ArtifactError::NotADocument(kind)));
        }
    };
    let name = document_name(Path::new(&file), kind).map_err(|source| {
        problem(ArtifactError::Name {
            key: "name".to_owned(),
            source,
        })
    })?;
    let parsed = Frontmatter::parse(&Arc::new(satz::tree::Source::new(
        file.as_str(),
        text.as_str(),
    )));
    if !parsed.problems.is_empty() {
        return Err(parsed
            .problems
            .into_iter()
            .map(|problem| {
                Problem::new(problem.origin, ArtifactError::Frontmatter(problem.message))
            })
            .collect());
    }
    let frontmatter = parsed.value.unwrap_or_else(|| empty_frontmatter(&file));
    // Malformed directives in the body are lint's to report.
    let body = Document::parse(
        &Arc::new(satz::tree::Source::new(file, &text[frontmatter.body..])),
        0,
    )
    .value;
    Ok(artifact(name, frontmatter, body))
}

/// The whole of `file`.
fn origin(file: &str) -> Origin {
    let file = if file.is_empty() { "-" } else { file };
    Origin::new(Arc::new(satz::tree::Source::new(file, "")), None)
        .unwrap_or_else(|_| unreachable!("a whole-file origin fits any source"))
}

/// A document's name: its directory's for a main file, else its file stem.
pub(crate) fn document_name(path: &Path, kind: ArtifactKind) -> Result<ArtifactName, NameError> {
    let base = |path: Option<&Path>| {
        path.and_then(Path::file_name)
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
    };
    let file = base(Some(path));
    let name = if main_file_name(kind) == Some(file.as_str()) {
        base(path.parent())
    } else {
        file.strip_suffix(".md").unwrap_or(&file).to_owned()
    };
    name.parse()
}

/// The frontmatter of a document that opens without one.
fn empty_frontmatter(file: &str) -> Frontmatter {
    match Frontmatter::parse(&Arc::new(satz::tree::Source::new(file, "---\n---\n"))).value {
        Some(mut empty) => {
            empty.lines = 0;
            empty.body = 0;
            empty
        }
        None => unreachable!("an empty fenced block is frontmatter"),
    }
}

/// The kind of the artifact at `path`, relative to its package root, from
/// its first segment.
#[must_use]
pub fn kind_from_path(path: &Path) -> Option<ArtifactKind> {
    let first = path.iter().next()?.to_str()?;
    first
        .parse()
        .ok()
        .filter(|kind| main_file_name(*kind).is_some())
}

/// The main file of a directory artifact of `kind`.
#[must_use]
pub fn main_file_name(kind: ArtifactKind) -> Option<&'static str> {
    match kind {
        ArtifactKind::Skills => Some("SKILL.md"),
        ArtifactKind::Commands => Some("COMMAND.md"),
        ArtifactKind::Agents => Some("AGENT.md"),
        ArtifactKind::Config => None,
    }
}

/// `name` in `namespace`: `namespace.name`.
#[must_use]
pub fn full_name(namespace: Option<&ArtifactName>, name: &ArtifactName) -> ArtifactName {
    let Some(namespace) = namespace else {
        return name.clone();
    };
    format!("{namespace}.{name}")
        .parse()
        .unwrap_or_else(|_| unreachable!("dot-joined artifact names are an artifact name"))
}

/// An artifact found in a package's file listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Discovered {
    kind: ArtifactKind,
    main: PathBuf,
    resources: Vec<RelPath>,
}

impl Discovered {
    pub(crate) fn kind(&self) -> ArtifactKind {
        self.kind
    }

    pub(crate) fn main(&self) -> &Path {
        &self.main
    }
}

/// A directory artifact's main file, once listed, and the entries beside it.
type DirectoryListing<'a> = (Option<&'a PathBuf>, BTreeSet<&'a str>);

/// The artifacts of `kinds` among `files`, the listing of the package at
/// `root`: `<kind>/<name>.md` files and `<kind>/<name>/` directories that
/// hold their main file, with the entries beside it.
#[must_use]
pub fn discover(root: &Path, files: &[PathBuf], kinds: &[ArtifactKind]) -> Vec<Discovered> {
    let mut found = Vec::new();
    let mut directories: BTreeMap<(ArtifactKind, &str), DirectoryListing<'_>> = BTreeMap::new();
    for file in files {
        let Ok(path) = file.strip_prefix(root) else {
            continue;
        };
        let Some(kind) = kind_from_path(path).filter(|kind| kinds.contains(kind)) else {
            continue;
        };
        let Some(segments) = path.iter().map(OsStr::to_str).collect::<Option<Vec<_>>>() else {
            continue;
        };
        match segments[..] {
            [_, name] if Path::new(name).extension() == Some(OsStr::new("md")) => {
                found.push(Discovered {
                    kind,
                    main: file.clone(),
                    resources: Vec::new(),
                });
            }
            [_, name, entry, ref deeper @ ..] => {
                let (main, entries) = directories.entry((kind, name)).or_default();
                if deeper.is_empty() && main_file_name(kind) == Some(entry) {
                    *main = Some(file);
                } else {
                    entries.insert(entry);
                }
            }
            _ => {}
        }
    }
    found.extend(
        directories
            .into_iter()
            .filter_map(|((kind, _), (main, entries))| {
                Some(Discovered {
                    kind,
                    main: main?.clone(),
                    resources: entries
                        .into_iter()
                        .filter_map(|entry| entry.parse().ok())
                        .collect(),
                })
            }),
    );
    found
}

impl SkillResources {
    /// The package paths mapped into the skill, keyed by the path in the
    /// skill.
    pub(crate) fn package(&self) -> &BTreeMap<RelPath, PackageResource> {
        &self.package
    }

    /// The package path that `path`, inside the skill, maps to.
    pub(crate) fn package_source(&self, path: &RelPath) -> Option<RelPath> {
        self.mapping(path).map(|(_, source)| source)
    }

    /// The mapping that places `path`, inside the skill: its path in the
    /// skill and the package path `path` maps to.
    pub(crate) fn mapping(&self, path: &RelPath) -> Option<(&RelPath, RelPath)> {
        self.package
            .iter()
            .find_map(|(at, resource)| match resource {
                PackageResource::File(source) | PackageResource::Directory(source)
                    if at == path =>
                {
                    Some((at, source.clone()))
                }
                PackageResource::Directory(source) => {
                    let below = path.as_str().strip_prefix(at.as_str())?.strip_prefix('/')?;
                    Some((at, format!("{source}/{below}").parse().ok()?))
                }
                PackageResource::File(_) => None,
            })
    }

    /// The paths inside the skill that the package file `path` takes, one
    /// per mapping that names it: the inverse of [`Self::package_source`].
    pub(crate) fn placed<'a>(&'a self, path: &'a str) -> impl Iterator<Item = RelPath> + 'a {
        self.package
            .iter()
            .filter_map(move |(at, resource)| match resource {
                PackageResource::File(source) => (path == source.as_str()).then(|| at.clone()),
                PackageResource::Directory(source) => {
                    let below = path.strip_prefix(source.as_str())?.strip_prefix('/')?;
                    format!("{at}/{below}").parse().ok()
                }
            })
    }
}

impl TryFrom<wire::Frontmatter> for SkillFrontmatter {
    type Error = Vec<ArtifactError>;

    fn try_from(mut rest: wire::Frontmatter) -> Result<Self, Vec<ArtifactError>> {
        let mut errors = Vec::new();
        let name = match rest.remove("name") {
            Some(Value::String(name)) if !name.is_empty() => Some(CanonicalName(name)),
            _ => {
                errors.push(ArtifactError::CanonicalName);
                None
            }
        };
        let description = take(&mut rest, &mut errors, "description", |value| {
            string(value, "description").map(Description)
        });
        let model_tier = take(&mut rest, &mut errors, "model_tier", |value| {
            string(value, "model_tier").map(ModelTier)
        });
        let tools = take(&mut rest, &mut errors, "tools", tools);
        let tools_policy = take(
            &mut rest,
            &mut errors,
            "tools_policy",
            |value| match value {
                Value::Object(policy) => Ok(ToolsPolicy(policy.into_iter().collect())),
                _ => Err(ArtifactError::ToolsPolicy),
            },
        );
        let enabled = take(&mut rest, &mut errors, "enabled", |value| match value {
            Value::Bool(true) => Ok(Enabled::Yes),
            Value::Bool(false) => Ok(Enabled::No),
            _ => Err(ArtifactError::CanonicalBoolean("enabled")),
        });
        let package = package_resources(&rest).unwrap_or_else(|problems| {
            errors.extend(problems);
            BTreeMap::new()
        });
        let rest = rest_frontmatter(rest)
            .map_err(|problems| errors.extend(problems))
            .ok();
        let (Some(name), Some(rest), true) = (name, rest, errors.is_empty()) else {
            return Err(errors);
        };
        Ok(Self {
            canonical: Canonical {
                name,
                description,
                model_tier,
                tools,
                tools_policy,
                enabled,
            },
            // shortcut: only henia.resources.package parses here; profile compile (HRS-011) parses the other henia keys.
            henia: HeniaTable {
                model_invocation: ModelInvocation::Auto,
                user_invocation: UserInvocation::Invocable,
                variables: BTreeMap::new(),
                slots: BTreeMap::new(),
                provides: BTreeMap::new(),
                resources: SkillResources {
                    disclosure: None,
                    package,
                },
                lint: LintOverrides::default(),
                targets: BTreeMap::new(),
            },
            rest,
        })
    }
}

impl From<SkillFrontmatter> for wire::Frontmatter {
    fn from(frontmatter: SkillFrontmatter) -> Self {
        let SkillFrontmatter {
            canonical, rest, ..
        } = frontmatter;
        let mut map: Self = serde_json::from_str(&rest.text)
            .unwrap_or_else(|_| unreachable!("rest holds the JSON it was built from"));
        map.insert("name".to_owned(), Value::String(canonical.name.0));
        if let Some(description) = canonical.description {
            map.insert("description".to_owned(), Value::String(description.0));
        }
        if let Some(tier) = canonical.model_tier {
            map.insert("model_tier".to_owned(), Value::String(tier.0));
        }
        if let Some(tools) = canonical.tools {
            let tools = tools
                .iter()
                .map(|tool| Value::String(tool.to_string()))
                .collect();
            map.insert("tools".to_owned(), Value::Array(tools));
        }
        if let Some(policy) = canonical.tools_policy {
            map.insert(
                "tools_policy".to_owned(),
                Value::Object(policy.0.into_iter().collect()),
            );
        }
        if let Some(enabled) = canonical.enabled {
            map.insert("enabled".to_owned(), Value::Bool(enabled == Enabled::Yes));
        }
        map
    }
}

/// Removes `key` from `rest` and parses its value, recording why it does not
/// parse in `errors`.
fn take<T>(
    rest: &mut wire::Frontmatter,
    errors: &mut Vec<ArtifactError>,
    key: &str,
    parse: impl FnOnce(Value) -> Result<T, ArtifactError>,
) -> Option<T> {
    parse(rest.remove(key)?)
        .map_err(|error| errors.push(error))
        .ok()
}

fn string(value: Value, key: &'static str) -> Result<String, ArtifactError> {
    match value {
        Value::String(text) => Ok(text),
        _ => Err(ArtifactError::CanonicalString(key)),
    }
}

fn tools(value: Value) -> Result<Vec<ToolName>, ArtifactError> {
    let Value::Array(tools) = value else {
        return Err(ArtifactError::ToolsList);
    };
    tools
        .into_iter()
        .map(|tool| match tool {
            Value::String(tool) => tool.parse().map_err(|source| ArtifactError::Name {
                key: "tools".to_owned(),
                source,
            }),
            _ => Err(ArtifactError::ToolsStrings),
        })
        .collect()
}

/// `rest` as frontmatter whose text is its JSON, which YAML reads and which
/// converts back without loss.
fn rest_frontmatter(rest: wire::Frontmatter) -> Result<Frontmatter, Vec<ArtifactError>> {
    let json = Value::Object(rest.into_iter().collect());
    let parsed = Frontmatter::parse(&Arc::new(satz::tree::Source::new(
        "frontmatter",
        format!("---\n{json}\n---\n"),
    )));
    match parsed.value {
        Some(frontmatter) if parsed.problems.is_empty() => Ok(frontmatter),
        _ => Err(parsed
            .problems
            .into_iter()
            .map(|problem| ArtifactError::Frontmatter(problem.message))
            .collect()),
    }
}

/// The validated `henia.resources.package` of a skill's frontmatter.
pub(crate) fn skill_resources(
    frontmatter: &wire::Frontmatter,
) -> Result<SkillResources, Vec<ArtifactError>> {
    Ok(SkillResources {
        disclosure: None,
        package: package_resources(frontmatter)?,
    })
}

/// `henia.resources.package`, keyed by the path in the skill.
fn package_resources(
    frontmatter: &wire::Frontmatter,
) -> Result<BTreeMap<RelPath, PackageResource>, Vec<ArtifactError>> {
    let Some(declared) = frontmatter
        .get("henia")
        .and_then(|henia| henia.get("resources"))
        .and_then(|resources| resources.get("package"))
    else {
        return Ok(BTreeMap::new());
    };
    let Value::Object(table) = declared else {
        return Err(vec![ArtifactError::PackageTable]);
    };
    let mut errors = Vec::new();
    let mut package = BTreeMap::new();
    for (at, source) in table {
        match package_resource(at, source) {
            Ok((path, resource)) => {
                package.entry(path).or_insert(resource);
            }
            Err(error) => errors.push(error),
        }
    }
    for (at, resource) in &package {
        let text = at.as_str();
        let outer = text
            .match_indices('/')
            .map(|(end, _)| &text[..end])
            .find(|outer| {
                outer.parse().is_ok_and(|outer: RelPath| {
                    matches!(package.get(&outer), Some(PackageResource::Directory(_)))
                })
            });
        if let Some(outer) = outer {
            let inner = match resource {
                PackageResource::Directory(_) => format!("{at}/"),
                PackageResource::File(_) => at.to_string(),
            };
            errors.push(ArtifactError::PackageNested {
                inner,
                outer: outer.to_owned(),
            });
        }
    }
    if errors.is_empty() {
        Ok(package)
    } else {
        Err(errors)
    }
}

/// One `henia.resources.package` entry: a trailing slash on both sides maps
/// a directory, on neither a file.
fn package_resource(at: &str, source: &Value) -> Result<(RelPath, PackageResource), ArtifactError> {
    let Value::String(source) = source else {
        return Err(ArtifactError::PackageString(at.to_owned()));
    };
    let directory = at.ends_with('/');
    if directory != source.ends_with('/') {
        return Err(ArtifactError::PackageMix {
            at: at.to_owned(),
            package: source.clone(),
        });
    }
    let relative = |text: &str| {
        text.strip_suffix('/')
            .unwrap_or(text)
            .parse::<RelPath>()
            .map_err(|_| ArtifactError::PackagePath(text.to_owned()))
    };
    let path = relative(at)?;
    let source = relative(source)?;
    if path.as_str().starts_with('.') || at == "SKILL.md" {
        return Err(ArtifactError::PackageHolder(at.to_owned()));
    }
    let resource = if directory {
        PackageResource::Directory(source)
    } else {
        PackageResource::File(source)
    };
    Ok((path, resource))
}

#[cfg(test)]
mod tests;
