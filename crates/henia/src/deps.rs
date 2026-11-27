//! Dependencies: where a package comes from and what it ships.

pub mod wire;

use std::path::PathBuf;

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
    /// The user henia.toml.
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
#[derive(Debug, Clone, PartialEq)]
pub struct PhoraInvocation {
    manifest: wire::PhoraToml,
    args: Vec<String>,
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

/// The phora run that applies an operation to the scope's dependencies.
#[must_use]
#[expect(clippy::todo, reason = "ported in HRS-018")]
pub fn plan(
    dependencies: &[Dependency],
    operation: Operation,
    scope: DepsScope,
) -> PhoraInvocation {
    let _ = (dependencies, operation, scope);
    todo!()
}
