//! Dependencies: where a package comes from and what it ships.

pub mod wire;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use satz::markdown::Frontmatter;
use serde_json::Value;

use crate::artifact::{self, ArtifactError, PackageResource};
use crate::host::wire::PhoraOutput;
use crate::host::{Host, HostError, phora, resolved};
use crate::name::{NameError, NonEmpty, PackageName, RelPath, SkillName, text_name};

/// Why a dependency or a forge shorthand does not parse.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum DepsError {
    /// Not exactly one of repo, git and path.
    #[error("dependency {0} needs exactly one of repo, git and path")]
    Source(PackageName),
    /// A host without a repo.
    #[error("dependency {0}: host names the forge of a repo; it needs repo")]
    HostNeedsRepo(PackageName),
    /// A repo that is not `<owner>/<repo>`.
    #[error("dependency {name}: repo {repo:?} is not <owner>/<repo> on a forge; give a URL as git")]
    Repo {
        /// The dependency.
        name: PackageName,
        /// The repo text.
        repo: String,
    },
    /// Several of branch, tag and rev.
    #[error("dependency {0} takes at most one of branch, tag and rev")]
    Pins(PackageName),
    /// A pin on a path dependency.
    #[error("dependency {0}: a path dependency has no branch, tag or rev")]
    PathPin(PackageName),
    /// A link without a path.
    #[error("dependency {0}: link deploys a path dependency live; it needs path")]
    LinkNeedsPath(PackageName),
    /// A dependency named after the project package.
    #[error("dependency {0}: the name is taken by the project package")]
    ProjectName(PackageName),
    /// A transitive dependency with a root or skills.
    #[error(
        "dependency {0}: a transitive package ships what its phora.toml publishes; it takes no root or skills"
    )]
    TransitiveSubtree(PackageName),
    /// A field that is not the value it should name.
    #[error("dependency {name}")]
    Field {
        /// The dependency.
        name: PackageName,
        /// Why the field does not parse.
        source: NameError,
    },
    /// A URL given as a forge shorthand.
    #[error("{0} is a URL, not a forge shorthand; pass it as git")]
    Url(String),
    /// A shorthand with an empty host before its colon.
    #[error("{0} names no forge before the colon")]
    NoForge(String),
    /// A shorthand without owner and repo.
    #[error("{0} is not <owner>/<repo>, <host>:<owner>/<repo> or <domain>/<owner>/<repo>")]
    Shorthand(String),
    /// A manifest that is not TOML.
    #[error("{0}")]
    Syntax(String),
    /// A dependency key that is not a package name.
    #[error("dependency {key:?}")]
    Name {
        /// The key.
        key: String,
        /// Why it is not a package name.
        source: NameError,
    },
    /// A removed dependency the manifest does not declare.
    #[error("no dependency {name} in {}", manifest.display())]
    Undeclared {
        /// The dependency.
        name: PackageName,
        /// The manifest.
        manifest: PathBuf,
    },
    /// A removed dependency declared in an inline table.
    #[error("dependency {name} is declared inline in {}; remove it there", manifest.display())]
    Inline {
        /// The dependency.
        name: PackageName,
        /// The manifest.
        manifest: PathBuf,
    },
    /// An added dependency the manifest already declares.
    #[error("dependency {name} is already declared in {}", manifest.display())]
    Declared {
        /// The dependency.
        name: PackageName,
        /// The manifest.
        manifest: PathBuf,
    },
}

/// Why a sync failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SyncError {
    /// An effect failed.
    #[error(transparent)]
    Host(#[from] HostError),
    /// A manifest's dependencies do not parse.
    #[error("{}: {}", path.display(), joined(problems))]
    Manifest {
        /// The manifest.
        path: PathBuf,
        /// Why its dependencies do not parse.
        problems: Vec<DepsError>,
    },
    /// A lock that is not TOML.
    #[error("{}: {message}", path.display())]
    Lock {
        /// The lock.
        path: PathBuf,
        /// Why it does not parse.
        message: String,
    },
    /// Two manifests declaring one dependency differently.
    #[error("dependency {name} is declared differently by {} and {}", first.display(), second.display())]
    Conflict {
        /// The dependency.
        name: PackageName,
        /// The manifest that declared it first.
        first: PathBuf,
        /// The manifest that declares it differently.
        second: PathBuf,
    },
    /// A skill whose package resources do not parse.
    #[error("dependency {name}: skill {skill}: {}", joined(problems))]
    Resources {
        /// The dependency.
        name: PackageName,
        /// The skill.
        skill: String,
        /// Why its resources do not parse.
        problems: Vec<ArtifactError>,
    },
    /// A phora run that reported failures.
    #[error("phora {command} failed: {detail}")]
    Phora {
        /// The phora command.
        command: &'static str,
        /// What phora reported.
        detail: String,
    },
    /// Store content phora did not deploy, in the way of a package's files.
    #[error(
        "store content henia did not deploy is in the way: {}; remove it and sync again",
        listed(paths)
    )]
    Foreign {
        /// The paths phora left untouched.
        paths: Vec<PathBuf>,
    },
}

/// The paths, `, `-joined.
fn listed(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Each problem with its source chain, `: `-joined, the problems `; `-joined.
fn joined(problems: &[impl std::error::Error]) -> String {
    problems
        .iter()
        .map(|problem| crate::problem::chained(problem))
        .collect::<Vec<_>>()
        .join("; ")
}

text_name!(
    /// A forge repository, `<owner>/<repo>[/…]`.
    RepoSlug,
    "repo",
    |text| {
        let part = |segment: &str| {
            !segment.is_empty()
                && !segment.contains([':', '@'])
                && !segment.contains(char::is_whitespace)
        };
        text.split('/').count() >= 2 && text.split('/').all(part)
    }
);
text_name!(
    /// A git URL.
    GitUrl,
    "git URL",
    |text| !text.trim().is_empty()
);
text_name!(
    /// A forge host outside henia's list.
    ForgeHost,
    "forge host",
    |text| !text.is_empty() && !text.contains(char::is_whitespace)
);
text_name!(
    /// A branch.
    BranchName,
    "branch",
    |text| !text.trim().is_empty()
);
text_name!(
    /// A tag.
    TagName,
    "tag",
    |text| !text.trim().is_empty()
);
text_name!(
    /// A git revision.
    Rev,
    "rev",
    |text| !text.trim().is_empty()
);
text_name!(
    /// A project's store key: its directory name and path hash.
    ProjectKey,
    "project key",
    |text| !text.is_empty()
);
text_name!(
    /// A lock's store key: `lock-` and the hash of the declarations and locks.
    LockKey,
    "lock key",
    |text| text.starts_with("lock-")
);

/// A declared dependency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependency {
    name: PackageName,
    source: Source,
    contents: Contents,
}

/// Where a dependency's files come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A repository on a forge.
    Forge {
        /// The forge.
        forge: Forge,
        /// The repository.
        repo: RepoSlug,
        /// The pinned ref.
        pin: Pin,
    },
    /// A git URL.
    Git {
        /// The URL.
        url: GitUrl,
        /// The pinned ref.
        pin: Pin,
    },
    /// A local directory, never pinned.
    Path {
        /// The directory.
        dir: PathBuf,
        /// How it deploys.
        delivery: Delivery,
    },
}

/// A forge phora knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Forge {
    /// github.com.
    GitHub,
    /// gitlab.com.
    GitLab,
    /// codeberg.org.
    Codeberg,
    /// git.sr.ht.
    SourceHut,
    /// bitbucket.org.
    Bitbucket,
    /// Another host.
    Other(ForgeHost),
}

/// The ref a git source is pinned to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pin {
    /// The default branch.
    Default,
    /// A branch.
    Branch(BranchName),
    /// A tag.
    Tag(TagName),
    /// A revision.
    Rev(Rev),
}

/// How a path dependency deploys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    /// Copied into the store.
    Copy,
    /// Linked live into the store.
    Link,
}

/// What a dependency ships.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Contents {
    /// A directory of the source, optionally filtered by skill.
    Subtree {
        /// The package directory inside the source.
        root: Option<RelPath>,
        /// The skills to take.
        skills: SkillFilter,
    },
    /// What the source's phora.toml publishes.
    Transitive,
}

/// Which skills a subtree ships.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkillFilter {
    /// Every skill.
    All,
    /// Only the named skills.
    Only(NonEmpty<SkillName>),
}

/// Where dependencies are declared and stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DepsScope {
    /// A project's henia.toml.
    Project {
        /// The project directory.
        root: PathBuf,
    },
    /// The user config.toml.
    Global,
}

/// A dependency command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Operation {
    /// Declare and fetch a dependency.
    Add(Dependency),
    /// Remove a dependency.
    Remove(PackageName),
    /// Fetch the locked dependencies.
    Sync,
    /// Move the dependencies to their latest refs.
    Update,
}

/// The store a scope's packages live in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreKey {
    /// Keyed by the project directory.
    Project(ProjectKey),
    /// Keyed by the declarations and locks.
    Locked(LockKey),
}

/// The phora run a dependency operation needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhoraRun {
    manifest: String,
    args: Vec<String>,
}

/// Where a scope's dependencies are declared, locked, staged and stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreLayout {
    /// The henia.toml declaring the dependencies.
    pub manifest: PathBuf,
    /// The henia.lock tracking their commits.
    pub lock: PathBuf,
    /// The phora state directory.
    pub state: PathBuf,
    /// The store directory, its store key included.
    pub store: PathBuf,
    /// The home directory `~/` expands to.
    pub home: PathBuf,
}

/// The package resources each dependency's skills declare, and the files
/// a dependency taken by skills offers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CarriedResources {
    resources: BTreeMap<PackageName, Vec<Carried>>,
    offered: BTreeMap<PackageName, Vec<String>>,
}

/// A package resource placed inside a skill.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Carried {
    /// Where it lands, rooted at the package, a directory ending in `/`.
    path: String,
    /// The package path it comes from.
    source: String,
}

/// What a sync deployed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncReport {
    /// The synced packages.
    pub packages: Vec<PackageName>,
    /// The files phora deployed.
    pub deployed: u64,
    /// The files phora removed.
    pub removed: u64,
}

impl Dependency {
    /// The package the dependency provides.
    #[must_use]
    pub fn name(&self) -> &PackageName {
        &self.name
    }

    /// Where its files come from.
    #[must_use]
    pub fn source(&self) -> &Source {
        &self.source
    }

    /// What it ships.
    #[must_use]
    pub fn contents(&self) -> &Contents {
        &self.contents
    }
}

impl Forge {
    /// The forge a `host` value names.
    ///
    /// # Errors
    ///
    /// When the host is empty or holds whitespace.
    pub fn from_host(host: &str) -> Result<Self, NameError> {
        Ok(match host {
            "github" => Self::GitHub,
            "gitlab" => Self::GitLab,
            "codeberg" => Self::Codeberg,
            "sr.ht" => Self::SourceHut,
            "bitbucket" => Self::Bitbucket,
            other => Self::Other(other.parse()?),
        })
    }

    /// Reads a `--repo` shorthand: `<owner>/<repo>`, `<host>:<owner>/<repo>`
    /// or `<domain>/<owner>/<repo>`, each optionally followed by a root.
    ///
    /// # Errors
    ///
    /// When the text is a URL or names no forge, owner and repo.
    pub fn shorthand(text: &str) -> Result<(Self, RepoSlug, Option<RelPath>), DepsError> {
        if text.contains("://") || text.contains('@') {
            return Err(DepsError::Url(text.to_owned()));
        }
        let (host, rest) = match text.split_once(':') {
            Some(("", _)) => return Err(DepsError::NoForge(text.to_owned())),
            Some((host, rest)) => (Some(host), rest),
            None => (None, text),
        };
        let mut segments: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
        let domain = match (host, segments.first()) {
            (None, Some(&"github.com")) => Some("github"),
            (None, Some(&"gitlab.com")) => Some("gitlab"),
            (None, Some(&"codeberg.org")) => Some("codeberg"),
            (None, Some(&"git.sr.ht")) => Some("sr.ht"),
            (None, Some(&"bitbucket.org")) => Some("bitbucket"),
            _ => None,
        };
        if domain.is_some() {
            segments.remove(0);
        }
        let shorthand = || DepsError::Shorthand(text.to_owned());
        let [owner, repo, root @ ..] = segments.as_slice() else {
            return Err(shorthand());
        };
        let forge =
            Self::from_host(host.or(domain).unwrap_or("github")).map_err(|_| shorthand())?;
        let repo = format!("{owner}/{repo}").parse().map_err(|_| shorthand())?;
        let root = match root {
            [] => None,
            root => Some(root.join("/").parse().map_err(|_| shorthand())?),
        };
        Ok((forge, repo, root))
    }
}

impl TryFrom<(PackageName, wire::Dependency)> for Dependency {
    type Error = Vec<DepsError>;

    fn try_from((name, wire): (PackageName, wire::Dependency)) -> Result<Self, Vec<DepsError>> {
        let set = |value: Option<String>| value.filter(|text| !text.is_empty());
        let (repo, git, path) = (set(wire.repo), set(wire.git), set(wire.path));
        let host = set(wire.host);
        let (branch, tag, rev) = (set(wire.branch), set(wire.tag), set(wire.rev));
        let root = set(wire.root);
        let skills = wire.skills.unwrap_or_default();
        let link = wire.link.unwrap_or(false);
        let transitive = wire.transitive.unwrap_or(false);

        let mut problems = Vec::new();
        if name.as_str() == "project" {
            problems.push(DepsError::ProjectName(name.clone()));
        }
        let sources = [&repo, &git, &path].iter().filter(|s| s.is_some()).count();
        if sources != 1 {
            problems.push(DepsError::Source(name.clone()));
        }
        if host.is_some() && repo.is_none() {
            problems.push(DepsError::HostNeedsRepo(name.clone()));
        }
        let pins = [&branch, &tag, &rev].iter().filter(|p| p.is_some()).count();
        if pins > 1 {
            problems.push(DepsError::Pins(name.clone()));
        }
        if path.is_some() && pins > 0 {
            problems.push(DepsError::PathPin(name.clone()));
        }
        if link && path.is_none() {
            problems.push(DepsError::LinkNeedsPath(name.clone()));
        }
        if transitive && (root.is_some() || !skills.is_empty()) {
            problems.push(DepsError::TransitiveSubtree(name.clone()));
        }

        let mut field = Fields {
            name: &name,
            problems: &mut problems,
        };
        let pin = match (branch, tag, rev) {
            (Some(branch), _, _) => field.parse(&branch).map(Pin::Branch),
            (_, Some(tag), _) => field.parse(&tag).map(Pin::Tag),
            (_, _, Some(rev)) => field.parse(&rev).map(Pin::Rev),
            _ => Some(Pin::Default),
        };
        let source = match (repo, git, path) {
            (Some(repo), _, _) => {
                let forge = match host {
                    Some(host) => field.check(Forge::from_host(&host)),
                    None => Some(Forge::GitHub),
                };
                let slug = repo.parse::<RepoSlug>().ok();
                if slug.is_none() {
                    field.problems.push(DepsError::Repo {
                        name: name.clone(),
                        repo,
                    });
                }
                forge
                    .zip(slug)
                    .zip(pin)
                    .map(|((forge, repo), pin)| Source::Forge { forge, repo, pin })
            }
            (_, Some(url), _) => field
                .parse(&url)
                .zip(pin)
                .map(|(url, pin)| Source::Git { url, pin }),
            (_, _, Some(dir)) => Some(Source::Path {
                dir: PathBuf::from(dir),
                delivery: if link { Delivery::Link } else { Delivery::Copy },
            }),
            _ => None,
        };
        let contents = if transitive {
            Some(Contents::Transitive)
        } else {
            let root = match root {
                Some(root) => field.parse(&root).map(Some),
                None => Some(None),
            };
            let skills = skills
                .iter()
                .map(|skill| field.parse::<SkillName>(skill))
                .collect::<Vec<_>>()
                .into_iter()
                .collect::<Option<Vec<_>>>()
                .map(|skills| NonEmpty::new(skills).map_or(SkillFilter::All, SkillFilter::Only));
            root.zip(skills)
                .map(|(root, skills)| Contents::Subtree { root, skills })
        };
        match (source, contents) {
            (Some(source), Some(contents)) if problems.is_empty() => Ok(Self {
                name,
                source,
                contents,
            }),
            _ => Err(problems),
        }
    }
}

/// Records the field problems of one dependency.
struct Fields<'a> {
    name: &'a PackageName,
    problems: &'a mut Vec<DepsError>,
}

impl Fields<'_> {
    fn check<T>(&mut self, result: Result<T, NameError>) -> Option<T> {
        result
            .map_err(|source| {
                self.problems.push(DepsError::Field {
                    name: self.name.clone(),
                    source,
                });
            })
            .ok()
    }

    fn parse<T: std::str::FromStr<Err = NameError>>(&mut self, text: &str) -> Option<T> {
        self.check(text.parse())
    }
}

impl Forge {
    /// The `host` value henia writes.
    fn host(&self) -> &str {
        match self {
            Self::GitHub => "github",
            Self::GitLab => "gitlab",
            Self::Codeberg => "codeberg",
            Self::SourceHut => "sr.ht",
            Self::Bitbucket => "bitbucket",
            Self::Other(host) => host.as_str(),
        }
    }
}

impl Pin {
    /// The key and value it is written as; none for the default branch.
    fn field(&self) -> Option<(&'static str, &str)> {
        match self {
            Self::Default => None,
            Self::Branch(branch) => Some(("branch", branch.as_str())),
            Self::Tag(tag) => Some(("tag", tag.as_str())),
            Self::Rev(rev) => Some(("rev", rev.as_str())),
        }
    }
}

impl Dependency {
    /// The host, source, pin and root keys it is written with, in order.
    fn fields(&self) -> Vec<(&'static str, String)> {
        let (host, source, pin) = match &self.source {
            Source::Forge { forge, repo, pin } => {
                (Some(forge.host()), ("repo", repo.to_string()), Some(pin))
            }
            Source::Git { url, pin } => (None, ("git", url.to_string()), Some(pin)),
            Source::Path { dir, .. } => (None, ("path", dir.to_string_lossy().into_owned()), None),
        };
        [
            host.map(|host| ("host", host.to_owned())),
            Some(source),
            pin.and_then(Pin::field)
                .map(|(key, value)| (key, value.to_owned())),
            self.root().map(|root| ("root", root.to_string())),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    fn root(&self) -> Option<&RelPath> {
        match &self.contents {
            Contents::Subtree { root, .. } => root.as_ref(),
            Contents::Transitive => None,
        }
    }

    fn skills(&self) -> &[SkillName] {
        match &self.contents {
            Contents::Subtree {
                skills: SkillFilter::Only(skills),
                ..
            } => skills.as_slice(),
            _ => &[],
        }
    }

    fn linked(&self) -> bool {
        matches!(
            self.source,
            Source::Path {
                delivery: Delivery::Link,
                ..
            }
        )
    }

    /// Whether `other` declares the same package, however it deploys.
    fn same(&self, other: &Self) -> bool {
        let unlinked = |dependency: &Self| match &dependency.source {
            Source::Path { dir, .. } => Source::Path {
                dir: dir.clone(),
                delivery: Delivery::Copy,
            },
            source => source.clone(),
        };
        self.contents == other.contents && unlinked(self) == unlinked(other)
    }
}

impl PhoraRun {
    /// The generated phora.toml text.
    #[must_use]
    pub fn manifest(&self) -> &str {
        &self.manifest
    }

    /// The phora arguments.
    #[must_use]
    pub fn args(&self) -> &[String] {
        &self.args
    }
}

/// `henia.toml` as `henia.local.toml`, `henia.lock` as `henia.local.lock`.
#[must_use]
pub fn local(path: &Path) -> PathBuf {
    if let Some(extension) = path.extension() {
        path.with_extension(format!("local.{}", extension.to_string_lossy()))
    } else {
        let mut local = path.as_os_str().to_owned();
        local.push(".local");
        PathBuf::from(local)
    }
}

/// The dependencies a manifest declares, sorted by name, each path
/// expanded from `~/` against `home` and from relative against
/// `manifest_dir`.
///
/// # Errors
///
/// Every problem of the manifest's dependencies.
pub fn read(
    text: &str,
    manifest_dir: &Path,
    home: &Path,
) -> Result<Vec<Dependency>, Vec<DepsError>> {
    let manifest: wire::Manifest =
        toml::from_str(text).map_err(|error| vec![DepsError::Syntax(error.to_string())])?;
    declare(manifest.dependencies, manifest_dir, home)
}

/// The dependencies of the `[dependencies]` `entries`, as [`read`] expands
/// them.
fn declare(
    entries: impl IntoIterator<Item = (String, wire::Dependency)>,
    manifest_dir: &Path,
    home: &Path,
) -> Result<Vec<Dependency>, Vec<DepsError>> {
    let mut problems = Vec::new();
    let mut declared = Vec::new();
    for (key, mut wire) in entries {
        let name = match key.parse::<PackageName>() {
            Ok(name) => name,
            Err(source) => {
                problems.push(DepsError::Name { key, source });
                continue;
            }
        };
        wire.path = wire.path.map(|path| {
            let expanded = match path.strip_prefix("~/") {
                Some(rest) => home.join(rest),
                None => PathBuf::from(&path),
            };
            manifest_dir.join(expanded).to_string_lossy().into_owned()
        });
        match Dependency::try_from((name, wire)) {
            Ok(dependency) => declared.push(dependency),
            Err(errors) => problems.extend(errors),
        }
    }
    if problems.is_empty() {
        Ok(declared)
    } else {
        Err(problems)
    }
}

/// `text`, the manifest at `manifest`, with a `[dependencies.<name>]` block
/// for `dependency` appended.
///
/// # Errors
///
/// When the manifest does not parse or already declares the dependency.
pub fn add(text: &str, dependency: &Dependency, manifest: &Path) -> Result<String, DepsError> {
    let dir = manifest.parent().unwrap_or(Path::new(""));
    let declared = read(text, dir, Path::new("")).map_err(|problems| {
        problems
            .into_iter()
            .next()
            .unwrap_or_else(|| unreachable!("a failed read has a problem"))
    })?;
    if declared.iter().any(|known| known.name == dependency.name) {
        return Err(DepsError::Declared {
            name: dependency.name.clone(),
            manifest: manifest.to_owned(),
        });
    }
    let mut out = text.to_owned();
    if !out.is_empty() {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push('\n');
    }
    let _ = writeln!(out, "[dependencies.{}]", dependency.name);
    for (key, value) in dependency.fields() {
        let _ = writeln!(out, "{key} = {}", quote(&value));
    }
    if let skills @ [_, ..] = dependency.skills() {
        let quoted: Vec<String> = skills.iter().map(|skill| quote(skill.as_str())).collect();
        let _ = writeln!(out, "skills = [{}]", quoted.join(", "));
    }
    if dependency.linked() {
        out.push_str("link = true\n");
    }
    if dependency.contents == Contents::Transitive {
        out.push_str("transitive = true\n");
    }
    Ok(out)
}

/// `text`, the manifest at `manifest`, without the `[dependencies.<name>]`
/// block.
///
/// # Errors
///
/// When the manifest has no such block: it does not declare the dependency,
/// or declares it inline.
pub fn remove(text: &str, name: &PackageName, manifest: &Path) -> Result<String, DepsError> {
    let header = format!("[dependencies.{name}]");
    let mut offset = 0;
    let mut block = None;
    for line in text.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        match block {
            None => {
                let rest = line
                    .strip_prefix(header.as_str())
                    .and_then(|rest| rest.strip_suffix('\n'));
                let trailer = rest.map(|rest| rest.trim_start_matches([' ', '\t']));
                if trailer.is_some_and(|trailer| trailer.is_empty() || trailer.starts_with('#')) {
                    block = Some((start, text.len()));
                }
            }
            Some((begin, _)) if line.starts_with('[') => {
                block = Some((begin, start));
                break;
            }
            Some(_) => {}
        }
    }
    let Some((begin, end)) = block else {
        let inline = toml::from_str::<wire::Manifest>(text)
            .is_ok_and(|manifest| manifest.dependencies.contains_key(name.as_str()));
        let (name, manifest) = (name.clone(), manifest.to_owned());
        return Err(if inline {
            DepsError::Inline { name, manifest }
        } else {
            DepsError::Undeclared { name, manifest }
        });
    };
    let head = text[..begin].trim_end_matches('\n');
    let rest = text[end..].trim_start_matches('\n');
    let separator = match (head.is_empty(), rest.is_empty()) {
        (false, false) => "\n\n",
        (false, true) => "\n",
        (true, _) => "",
    };
    Ok(format!("{head}{separator}{rest}"))
}

/// The phora run that applies `operation` to `dependencies`: the phora.toml
/// declaring them, with the resources each carries into its skills, and
/// the phora arguments.
#[must_use]
pub fn plan(
    dependencies: &[Dependency],
    operation: Operation,
    layout: &StoreLayout,
    carried: &CarriedResources,
) -> PhoraRun {
    phora_run(dependencies, PhoraCommand::from(operation), layout, carried)
}

/// The phora command an operation runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PhoraCommand {
    Sync,
    Update,
}

impl From<Operation> for PhoraCommand {
    fn from(operation: Operation) -> Self {
        match operation {
            Operation::Update => Self::Update,
            Operation::Add(_) | Operation::Remove(_) | Operation::Sync => Self::Sync,
        }
    }
}

impl PhoraCommand {
    fn as_str(self) -> &'static str {
        match self {
            Self::Sync => "sync",
            Self::Update => "update",
        }
    }
}

fn phora_run(
    dependencies: &[Dependency],
    command: PhoraCommand,
    layout: &StoreLayout,
    carried: &CarriedResources,
) -> PhoraRun {
    let mut args = vec![command.as_str().to_owned(), "--prune".to_owned()];
    if command == PhoraCommand::Sync {
        args.extend(["--json".to_owned(), "--no-progress".to_owned()]);
    }
    PhoraRun {
        manifest: phora_manifest(dependencies, layout, carried),
        args,
    }
}

fn phora_manifest(
    dependencies: &[Dependency],
    layout: &StoreLayout,
    carried: &CarriedResources,
) -> String {
    let store = relative(&layout.state, &layout.store);
    let mut sorted: Vec<&Dependency> = dependencies.iter().collect();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    let mut out =
        "# Generated by henia from its [dependencies]; edits are overwritten.\n".to_owned();
    for dependency in sorted {
        let key = dependency.name.as_str();
        let _ = write!(out, "\n[sources.{key}]\n");
        for (field, value) in dependency.fields() {
            let _ = writeln!(out, "{field} = {}", quote(&value));
        }
        let linked = dependency.linked();
        if linked {
            out.push_str("deploy = \"link\"\n");
        }
        if dependency.contents == Contents::Transitive {
            out.push_str("transitive = true\n");
        }
        let offered = carried
            .offered
            .get(&dependency.name)
            .map_or(&[][..], Vec::as_slice);
        let carried = carried
            .resources
            .get(&dependency.name)
            .map_or(&[][..], Vec::as_slice);
        if let skills @ [_, ..] = dependency.skills() {
            let include: Vec<String> = ["henia.toml".to_owned(), ".henia/".to_owned()]
                .into_iter()
                .chain(skills.iter().map(|skill| format!("skills/{skill}/")))
                .chain(carried.iter().map(|resource| resource.source.clone()))
                .chain(offered.iter().cloned())
                .map(|path| quote(&path))
                .collect();
            let _ = writeln!(out, "include = [{}]", include.join(", "));
        }
        let target = store.join(key);
        let _ = write!(
            out,
            "
[targets.{key}]
path = {}
",
            quote(&target.to_string_lossy())
        );
        if carried.is_empty() {
            let _ = writeln!(out, "sources = [{}]", quote(key));
            continue;
        }
        let take: Vec<String> = std::iter::once(quote("**"))
            .chain(carried.iter().map(|resource| {
                format!(
                    "{{ {} = {} }}",
                    quote(&resource.source),
                    quote(resource.path.trim_end_matches('/'))
                )
            }))
            .collect();
        let collapse = if linked { ", collapse = false" } else { "" };
        let _ = write!(
            out,
            "
[targets.{key}.sources]
{key} = {{ take = [{}]{collapse} }}
",
            take.join(", ")
        );
    }
    out
}

/// A TOML basic string.
fn quote(text: &str) -> String {
    Value::String(text.to_owned()).to_string()
}

/// `path` relative to `base`.
fn relative(base: &Path, path: &Path) -> PathBuf {
    let base: Vec<_> = base.components().collect();
    let path: Vec<_> = path.components().collect();
    let common = base.iter().zip(&path).take_while(|(a, b)| a == b).count();
    std::iter::repeat_n(Component::ParentDir, base.len() - common)
        .chain(path[common..].iter().copied())
        .collect()
}

/// `fresh` with the `tracked` entries of the overridden packages, which a
/// shared run does not lock, sorted by name.
#[must_use]
pub fn merge_lock(
    fresh: &wire::Lock,
    tracked: &wire::Lock,
    overrides: &[PackageName],
) -> wire::Lock {
    let name = |entry: &BTreeMap<String, Value>| {
        entry
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let mut next = fresh.clone();
    next.sources.extend(
        tracked
            .sources
            .iter()
            .filter(|entry| overrides.iter().any(|key| key.as_str() == name(entry)))
            .cloned(),
    );
    next.sources.sort_by_key(name);
    if next.version == 0 {
        next.version = tracked.version;
    }
    next
}

/// The summary counts, skipped conflicts and failure detail of a phora run.
fn outcome(output: &PhoraOutput) -> (Summary, String) {
    let mut summary = Summary::default();
    for line in &output.events {
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let field = |key| event.get(key).and_then(Value::as_str);
        match field("type") {
            Some("summary") => {
                let count = |key| event.get(key).and_then(Value::as_u64).unwrap_or_default();
                summary.deployed = count("deployed");
                summary.removed = count("removed");
                summary.failures = count("failures");
            }
            Some("artifact_skipped") if field("reason") == Some("conflict") => {
                if let (Some(target), Some(artifact)) = (field("target"), field("artifact")) {
                    summary
                        .conflicts
                        .push((target.to_owned(), artifact.to_owned()));
                }
            }
            _ => {}
        }
    }
    (summary, phora::detail(output))
}

/// A phora run's `summary` event and the artifacts it skipped on a conflict.
#[derive(Debug, Default)]
struct Summary {
    deployed: u64,
    removed: u64,
    failures: u64,
    /// Each skipped artifact as its target and its path inside it.
    conflicts: Vec<(String, String)>,
}

/// Dependencies by name.
type Declared = BTreeMap<PackageName, Dependency>;

/// Syncs or updates the dependencies `layout.manifest` declares, with
/// their overrides in its local manifest, into the store: phora reruns
/// until the packages the store's packages declare and the resources their
/// skills carry stop changing. The tracked and local locks are seeded into
/// the state directory and copied back.
///
/// # Errors
///
/// When a manifest, lock or skill does not parse, two manifests declare a
/// package differently, phora fails, or an effect fails.
pub fn sync(
    host: &impl Host,
    layout: &StoreLayout,
    operation: Operation,
) -> Result<SyncReport, SyncError> {
    let command = PhoraCommand::from(operation);
    let top = declared_in(host, &layout.manifest, &layout.home)?;
    let overrides = declared_in(host, &local(&layout.manifest), &layout.home)?;
    let state = |name: &str| layout.state.join(name);
    copy(host, &layout.lock, &state("phora.lock"))?;
    copy(host, &local(&layout.lock), &state("phora.local.lock"))?;
    // The first pass already names the transitive packages the store holds:
    // phora keeps only the lock entries of the sources a manifest names. The
    // store may predate the manifest, so a conflict in it only drops the seed.
    let mut declared =
        stored_closure(host, &top, &overrides, layout).unwrap_or_else(|_| top.clone());
    let real = StoreLayout {
        state: resolved(host, &layout.state)?,
        store: resolved(host, &layout.store)?,
        ..layout.clone()
    };
    let mut report = SyncReport::default();
    loop {
        let written = manifests(host, &declared, &overrides, &real, command)?;
        host.write(&state("phora.toml"), written.0.manifest.as_bytes())?;
        match &written.1 {
            Some(run) => host.write(&state("phora.local.toml"), run.manifest.as_bytes())?,
            None => host.remove(&state("phora.local.toml"))?,
        }
        uncollapse_linked(host, &declared, &overrides, layout)?;
        let output = host.phora(&layout.state, &written.0.args)?;
        let (summary, detail) = outcome(&output);
        if summary.failures > 0 {
            return Err(SyncError::Phora {
                command: command.as_str(),
                detail,
            });
        }
        if !summary.conflicts.is_empty() {
            return Err(SyncError::Foreign {
                paths: summary
                    .conflicts
                    .iter()
                    .map(|(target, artifact)| layout.store.join(target).join(artifact))
                    .collect(),
            });
        }
        report.deployed += summary.deployed;
        report.removed += summary.removed;
        let next = stored_closure(host, &top, &overrides, layout)?;
        let stable = next.len() == declared.len()
            && next
                .iter()
                .zip(&declared)
                .all(|((a, x), (b, y))| a == b && x.same(y));
        if stable && manifests(host, &declared, &overrides, &real, command)? == written {
            break;
        }
        declared = next;
    }
    let mut effective = declared;
    effective.extend(overrides.clone());
    if effective.is_empty() {
        host.remove(&layout.lock)?;
    } else if overrides.is_empty() {
        copy(host, &state("phora.lock"), &layout.lock)?;
    } else {
        let tracked = lock_in(host, &layout.lock)?;
        let fresh = lock_in(host, &state("phora.lock"))?;
        let keys: Vec<PackageName> = overrides.keys().cloned().collect();
        let merged = merge_lock(&fresh, &tracked, &keys);
        if merged != tracked {
            let text = toml::to_string(&merged).map_err(|error| SyncError::Lock {
                path: layout.lock.clone(),
                message: error.to_string(),
            })?;
            host.write(&layout.lock, text.as_bytes())?;
        }
    }
    copy(host, &state("phora.local.lock"), &local(&layout.lock))?;
    report.packages = effective.into_keys().collect();
    Ok(report)
}

/// The file's bytes, or none when it is missing.
fn read_optional(host: &impl Host, path: &Path) -> Result<Option<Vec<u8>>, HostError> {
    match host.read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(HostError::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Copies `from` to `to`, removing `to` when `from` is missing.
fn copy(host: &impl Host, from: &Path, to: &Path) -> Result<(), HostError> {
    match read_optional(host, from)? {
        Some(bytes) => host.write(to, &bytes),
        None => host.remove(to),
    }
}

/// The dependencies the manifest at `path` declares; none when it is missing.
fn declared_in(host: &impl Host, path: &Path, home: &Path) -> Result<Declared, SyncError> {
    let Some(bytes) = read_optional(host, path)? else {
        return Ok(Declared::new());
    };
    let dir = path.parent().unwrap_or(Path::new(""));
    let declared = read(&String::from_utf8_lossy(&bytes), dir, home).map_err(|problems| {
        SyncError::Manifest {
            path: path.to_owned(),
            problems,
        }
    })?;
    Ok(declared
        .into_iter()
        .map(|dependency| (dependency.name.clone(), dependency))
        .collect())
}

/// The manifest package loading selects in the package at `root`, its
/// `henia.toml`, else `.henia/henia.toml`, with its text.
fn package_manifest(host: &impl Host, root: &Path) -> Result<Option<(PathBuf, String)>, HostError> {
    for candidate in [root.join("henia.toml"), root.join(".henia/henia.toml")] {
        if let Some(bytes) = read_optional(host, &candidate)? {
            return Ok(Some((
                candidate,
                String::from_utf8_lossy(&bytes).into_owned(),
            )));
        }
    }
    Ok(None)
}

/// The `[package]` of the package manifest `text` read from `path`, and the
/// `[dependencies]` entries it requires, unparsed.
fn package_section(
    path: &Path,
    text: &str,
) -> Result<(wire::Requires, Vec<(String, toml::Value)>), SyncError> {
    let failed = |message: String| SyncError::Manifest {
        path: path.to_owned(),
        problems: vec![DepsError::Syntax(message)],
    };
    let mut table: toml::Table = toml::from_str(text).map_err(|error| failed(error.to_string()))?;
    let package: wire::Requires = match table.remove("package") {
        Some(package) => package
            .try_into()
            .map_err(|error| failed(format!("[package]: {error}")))?,
        None => wire::Requires::default(),
    };
    let required = match table.remove("dependencies") {
        Some(toml::Value::Table(entries)) => entries
            .into_iter()
            .filter(|(name, _)| package.requires.contains(name))
            .collect(),
        _ => Vec::new(),
    };
    Ok((package, required))
}

/// The dependencies the manifest package loading selects in the stored
/// package at `root` declares and names in its `[package] requires`, with
/// that manifest; none without a manifest.
fn required_in(
    host: &impl Host,
    root: &Path,
    home: &Path,
) -> Result<Option<(PathBuf, Vec<Dependency>)>, SyncError> {
    let Some((path, text)) = package_manifest(host, root)? else {
        return Ok(None);
    };
    let failed = |problems| SyncError::Manifest {
        path: path.clone(),
        problems,
    };
    let (_, required) = package_section(&path, &text)?;
    let entries = required
        .into_iter()
        .map(|(name, entry)| {
            entry
                .try_into()
                .map(|wire| (name.clone(), wire))
                .map_err(|error| {
                    failed(vec![DepsError::Syntax(format!(
                        "dependencies.{name}: {error}"
                    ))])
                })
        })
        .collect::<Result<Vec<(String, wire::Dependency)>, SyncError>>()?;
    let dir = path.parent().unwrap_or(Path::new(""));
    let dependencies = declare(entries, dir, home).map_err(failed)?;
    Ok(Some((path, dependencies)))
}

/// The lock at `path`; an empty one when it is missing.
fn lock_in(host: &impl Host, path: &Path) -> Result<wire::Lock, SyncError> {
    let Some(bytes) = read_optional(host, path)? else {
        return Ok(wire::Lock::default());
    };
    toml::from_str(&String::from_utf8_lossy(&bytes)).map_err(|error| SyncError::Lock {
        path: path.to_owned(),
        message: error.to_string(),
    })
}

/// The dependencies the stored package's manifest, its `henia.toml`, else
/// `.henia/henia.toml`, requires, by manifest.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StoredManifest(Vec<(PathBuf, Vec<Dependency>)>);

/// `top`, which `manifest` declares, with the packages its stored packages
/// require, transitively, and with `overrides` passing through; a package
/// without a stored manifest requires none, and `manifest`'s own declaration
/// of a package wins.
///
/// # Errors
///
/// When two stored manifests declare a package that is not overridden
/// differently.
pub fn closure(
    manifest: &Path,
    top: &[Dependency],
    overrides: &[Dependency],
    stored: &BTreeMap<PackageName, StoredManifest>,
) -> Result<BTreeMap<PackageName, Dependency>, SyncError> {
    let by_name = |dependencies: &[Dependency]| -> Declared {
        dependencies
            .iter()
            .map(|dependency| (dependency.name.clone(), dependency.clone()))
            .collect()
    };
    let mut declared = by_name(top);
    let overrides = by_name(overrides);
    let mut origin: BTreeMap<PackageName, PathBuf> = declared
        .keys()
        .map(|key| (key.clone(), manifest.to_owned()))
        .collect();
    let mut added = true;
    while added {
        added = false;
        let mut effective = declared.clone();
        effective.extend(overrides.clone());
        for key in effective.keys() {
            let Some(StoredManifest(files)) = stored.get(key) else {
                continue;
            };
            for (candidate, dependencies) in files {
                for dependency in dependencies {
                    let child = &dependency.name;
                    if let Some(existing) = declared.get(child) {
                        let own = origin.get(child).is_some_and(|first| first == manifest);
                        if !own && !overrides.contains_key(child) && !existing.same(dependency) {
                            return Err(SyncError::Conflict {
                                first: origin.get(child).cloned().unwrap_or_default(),
                                name: child.clone(),
                                second: candidate.clone(),
                            });
                        }
                    } else {
                        origin.insert(child.clone(), candidate.clone());
                        declared.insert(child.clone(), dependency.clone());
                        added = true;
                    }
                }
            }
        }
    }
    Ok(declared)
}

/// [`closure`] over the manifests the store holds, read until every
/// package it reaches has been read.
fn stored_closure(
    host: &impl Host,
    top: &Declared,
    overrides: &Declared,
    layout: &StoreLayout,
) -> Result<Declared, SyncError> {
    let top: Vec<Dependency> = top.values().cloned().collect();
    let overrides: Vec<Dependency> = overrides.values().cloned().collect();
    let mut stored = BTreeMap::new();
    loop {
        let declared = closure(&layout.manifest, &top, &overrides, &stored)?;
        let unread: Vec<PackageName> = declared
            .keys()
            .chain(overrides.iter().map(|dependency| &dependency.name))
            .filter(|key| !stored.contains_key(*key))
            .cloned()
            .collect();
        if unread.is_empty() {
            return Ok(declared);
        }
        for key in unread {
            let package = layout.store.join(key.as_str());
            let files = required_in(host, &package, &layout.home)?;
            stored.insert(key, StoredManifest(files.into_iter().collect()));
        }
    }
}

/// The shared phora run, without the overridden packages, and the local
/// run of the overrides, if any.
fn manifests(
    host: &impl Host,
    declared: &Declared,
    overrides: &Declared,
    layout: &StoreLayout,
    command: PhoraCommand,
) -> Result<(PhoraRun, Option<PhoraRun>), SyncError> {
    let mut effective = declared.clone();
    effective.extend(overrides.clone());
    let carried = carried(host, &effective, layout)?;
    let shared: Vec<Dependency> = declared
        .values()
        .filter(|dependency| !overrides.contains_key(&dependency.name))
        .cloned()
        .collect();
    let run = |dependencies: &[Dependency]| phora_run(dependencies, command, layout, &carried);
    let local: Vec<Dependency> = overrides.values().cloned().collect();
    Ok((run(&shared), (!local.is_empty()).then(|| run(&local))))
}

/// The resources each dependency's skills carry, and the files a
/// dependency taken by skills offers: a path dependency declares them in
/// its working tree, any other in its stored copy.
fn carried(
    host: &impl Host,
    dependencies: &Declared,
    layout: &StoreLayout,
) -> Result<CarriedResources, SyncError> {
    let mut carried = CarriedResources::default();
    for (name, dependency) in dependencies {
        let root = match &dependency.source {
            Source::Path { dir, .. } => dependency
                .root()
                .map_or_else(|| dir.clone(), |root| dir.join(root.as_path())),
            _ => layout.store.join(name.as_str()),
        };
        let resources = package_resources(host, name, &root, dependency.skills())?;
        if !resources.is_empty() {
            carried.resources.insert(name.clone(), resources);
        }
        if dependency.skills().is_empty() {
            continue;
        }
        if let Some((path, text)) = package_manifest(host, &root)? {
            let (package, _) = package_section(&path, &text)?;
            if !package.files.is_empty() {
                carried.offered.insert(name.clone(), package.files);
            }
        }
    }
    Ok(carried)
}

/// The package resources the skills at `root` declare, only `skills` when
/// named, each rooted at the package.
fn package_resources(
    host: &impl Host,
    name: &PackageName,
    root: &Path,
    skills: &[SkillName],
) -> Result<Vec<Carried>, SyncError> {
    let dir = root.join("skills");
    let skills: BTreeSet<String> = if skills.is_empty() {
        match host.tree(&dir) {
            Ok(files) => files
                .iter()
                .filter_map(|file| {
                    let skill = file.strip_prefix(&dir).ok()?.iter().next()?;
                    Some(skill.to_string_lossy().into_owned())
                })
                .collect(),
            Err(HostError::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                BTreeSet::new()
            }
            Err(error) => return Err(error.into()),
        }
    } else {
        skills.iter().map(ToString::to_string).collect()
    };
    let mut carried = Vec::new();
    for skill in skills {
        let path = dir.join(&skill).join("SKILL.md");
        let Some(bytes) = read_optional(host, &path)? else {
            continue;
        };
        let file = path.to_string_lossy();
        let source = Arc::new(satz::tree::Source::new(
            file,
            String::from_utf8_lossy(&bytes),
        ));
        let Some(frontmatter) = Frontmatter::parse(&source).value else {
            continue;
        };
        let Ok(frontmatter) =
            serde_norway::from_str::<artifact::wire::Frontmatter>(&frontmatter.text)
        else {
            continue;
        };
        let resources =
            artifact::skill_resources(&frontmatter).map_err(|problems| SyncError::Resources {
                name: name.clone(),
                skill: skill.clone(),
                problems,
            })?;
        let mut resources: Vec<Carried> = resources
            .package()
            .iter()
            .map(|(at, resource)| {
                let (source, slash) = match resource {
                    PackageResource::File(source) => (source, ""),
                    PackageResource::Directory(source) => (source, "/"),
                };
                Carried {
                    path: format!("skills/{skill}/{at}{slash}"),
                    source: format!("{source}{slash}"),
                }
            })
            .collect();
        resources.sort_by(|a, b| a.path.cmp(&b.path));
        carried.extend(resources);
    }
    Ok(carried)
}

/// Removes the directory links a linked package's deployment holds where its
/// package resources land, so phora does not write them through a link it
/// collapsed into the package's working tree: the first link on each
/// resource's path below the package's store directory.
fn uncollapse_linked(
    host: &impl Host,
    declared: &Declared,
    overrides: &Declared,
    layout: &StoreLayout,
) -> Result<(), SyncError> {
    let mut effective = declared.clone();
    effective.extend(overrides.clone());
    let linked: Declared = effective
        .into_iter()
        .filter(|(_, dependency)| dependency.linked())
        .collect();
    for (name, resources) in carried(host, &linked, layout)?.resources {
        let root = layout.store.join(name.as_str());
        for resource in resources {
            let mut segments: Vec<&str> = resource.path.trim_end_matches('/').split('/').collect();
            if !resource.path.ends_with('/') {
                segments.pop();
            }
            let mut at = root.clone();
            for segment in segments {
                at.push(segment);
                if host.is_link(&at)? {
                    host.remove(&at)?;
                    break;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
