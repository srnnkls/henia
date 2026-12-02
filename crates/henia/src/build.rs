//! Building canonical artifacts into per-harness output trees.

mod harness;
mod publish;

pub(crate) use self::harness::{
    Plan, body, components, defaults, harness_config, known, manual, plan, scope, source_checks,
    targets, templated_body, untransformed,
};
pub(crate) use self::publish::materialize;
pub(crate) mod text;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::artifact::Confinement;
use crate::component::{Declaration, Diagnostic};
use crate::config::Config;
use crate::library::{Library, SkillId};
use crate::name::{ArtifactName, FileMode, HarnessName, NonEmpty, RelPath};
use crate::profile::{FileId, HarnessConfig, ProfileLayers};
use crate::reference::ResolutionRecord;

/// Why a build fails.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum BuildError {
    /// A `[harness.X]` table does not parse.
    #[error("harness {harness}: {message}")]
    Harness {
        /// The harness.
        harness: HarnessName,
        /// What is wrong.
        message: String,
    },
    /// A document does not render.
    #[error("{file}: {message}")]
    Document {
        /// The canonical file.
        file: String,
        /// Why.
        message: String,
    },
    /// Two outputs of a harness share a path.
    #[error("output collision at {path} (main file, resource or generated sidecar)")]
    Collision {
        /// The path.
        path: RelPath,
    },
    /// A skill maps a package path its package does not hold.
    #[error("{skill} declares the package resource {path}, which its package does not hold")]
    PackageResource {
        /// The skill.
        skill: SkillId,
        /// The package path.
        path: RelPath,
    },
    /// A projected skill takes the catalog skill's name.
    #[error(
        "skill \"henia\" collides with the generated catalog skill; rename it or set catalog = false in [harness.{0}.skills]"
    )]
    CatalogCollision(HarnessName),
    /// Two outputs resolve to one file.
    #[error("output collision at {}", path.display())]
    OutputCollision {
        /// The resolved file.
        path: PathBuf,
    },
    /// An output is both a file and the directory of another.
    #[error("output file/directory collision between {} and {}", file.display(), path.display())]
    FileDirectoryCollision {
        /// The file.
        file: PathBuf,
        /// The output below it.
        path: PathBuf,
    },
    /// An output lies inside a canonical skill directory.
    #[error("output {} is inside canonical skill directory {}", output.display(), skill.display())]
    InsideSkill {
        /// The output.
        output: PathBuf,
        /// The skill directory.
        skill: PathBuf,
    },
    /// An output resolves onto a canonical source.
    #[error("output {} would overwrite canonical source {}", output.display(), canonical.display())]
    OverwritesSource {
        /// The output.
        output: PathBuf,
        /// The canonical source.
        canonical: PathBuf,
    },
    /// An output resolves outside its harness directory.
    #[error("output {} escapes build output {}", output.display(), root.display())]
    EscapesOutput {
        /// The output.
        output: PathBuf,
        /// The harness directory.
        root: PathBuf,
    },
    /// A clean output holds a canonical source.
    #[error("clean output {} contains canonical source {}", output.display(), canonical.display())]
    CleanContainsSource {
        /// The output.
        output: PathBuf,
        /// The canonical source.
        canonical: PathBuf,
    },
    /// A clean output that is a symlink or a file.
    #[error("clean output must be a real directory: {}", .0.display())]
    CleanNotDirectory(PathBuf),
    /// A read or write of the publish failed.
    #[error("{0}")]
    Host(String),
}

/// What a render is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderContext {
    /// A build into the output directory.
    Build,
    /// An install.
    Install(InstallScope),
}

/// Where an install goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallScope {
    /// Into a project.
    Project {
        /// The harness directory relative to the project root.
        dir: PathBuf,
    },
    /// Into the harness home.
    Global,
}

/// A harness's build output.
#[derive(Debug, Clone, PartialEq)]
pub struct HarnessBuild {
    harness: HarnessName,
    files: BTreeMap<RelPath, OutputFile>,
    records: Vec<ResolutionRecord>,
    warnings: Vec<Warning>,
    failures: Vec<(ArtifactId, DocumentOutcome)>,
    transforms: BTreeMap<ArtifactId, String>,
    served: BTreeSet<String>,
}

impl HarnessBuild {
    /// The harness.
    #[must_use]
    pub fn harness(&self) -> &HarnessName {
        &self.harness
    }

    /// The files by path below the harness directory.
    #[must_use]
    pub fn files(&self) -> &BTreeMap<RelPath, OutputFile> {
        &self.files
    }

    /// One reference record per rendered document.
    #[must_use]
    pub fn records(&self) -> &[ResolutionRecord] {
        &self.records
    }

    /// The warnings.
    #[must_use]
    pub fn warnings(&self) -> &[Warning] {
        &self.warnings
    }

    /// The documents that failed or stopped; the rest of the harness built.
    #[must_use]
    pub fn failures(&self) -> &[(ArtifactId, DocumentOutcome)] {
        &self.failures
    }

    /// The transform a failed document failed in, as henia-go names it:
    /// `<source>: transform <name> for <harness>`.
    #[must_use]
    pub fn transform(&self, id: &ArtifactId) -> Option<&str> {
        self.transforms.get(id).map(String::as_str)
    }

    /// The skills the harness serves through `henia show`.
    pub(crate) fn served(&self) -> &BTreeSet<String> {
        &self.served
    }

    /// The build with each Markdown support file read through `host` from
    /// below `root`, expanded for `config`, passed through `resolve` and held
    /// as its bytes; a file that does not read stays as it is.
    #[must_use]
    pub fn resolve_support(
        mut self,
        host: &impl crate::host::Host,
        root: Option<&Path>,
        config: &HarnessConfig,
        library: &Library,
        resolve: impl Fn(&str) -> String,
    ) -> Self {
        for (path, file) in &mut self.files {
            let markdown = path
                .as_path()
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("md"));
            if !markdown || !matches!(file.content, OutputContent::Support { .. }) {
                continue;
            }
            let Ok((bytes, _)) = materialize(host, root, file, Some(config), library, &self.served)
            else {
                continue;
            };
            let resolved = match String::from_utf8(bytes) {
                Ok(text) => resolve(&text).into_bytes(),
                Err(error) => error.into_bytes(),
            };
            file.content = OutputContent::Bytes(resolved);
        }
        self
    }
}

/// A build warning for `harness`, about the document at `source` when it
/// names one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    pub(crate) source: Option<PathBuf>,
    pub(crate) harness: HarnessName,
    pub(crate) message: String,
}

impl Warning {
    /// The document's path, its directory for a main file.
    #[must_use]
    pub fn source(&self) -> Option<&Path> {
        self.source.as_deref()
    }

    /// The warning about the document at `source` instead.
    #[must_use]
    pub fn at(&self, source: PathBuf) -> Self {
        Self {
            source: Some(source),
            ..self.clone()
        }
    }
}

impl std::fmt::Display for Warning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.source {
            Some(source) => write!(f, "{} ({}): ", source.display(), self.harness)?,
            None => write!(f, "{}: ", self.harness)?,
        }
        f.write_str(&self.message)
    }
}

/// One output file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputFile {
    content: OutputContent,
    mode: FileMode,
    origin: OutputOrigin,
    confined: Option<Confinement>,
}

impl OutputFile {
    /// `content` from `origin`, written `0644`.
    pub(crate) fn new(content: OutputContent, origin: OutputOrigin) -> Self {
        Self {
            content,
            mode: FileMode::default(),
            origin,
            confined: None,
        }
    }

    /// The same file, the real path of its source within `confined`.
    pub(crate) fn confined(self, confined: Option<Confinement>) -> Self {
        Self { confined, ..self }
    }

    /// Rendered `bytes` from `origin`, written `0644`.
    pub(crate) fn bytes(bytes: Vec<u8>, origin: OutputOrigin) -> Self {
        Self::new(OutputContent::Bytes(bytes), origin)
    }

    /// The same file written with `mode`.
    pub(crate) fn with_mode(self, mode: FileMode) -> Self {
        Self { mode, ..self }
    }

    /// What it holds.
    #[must_use]
    pub fn content(&self) -> &OutputContent {
        &self.content
    }

    /// Its permissions.
    #[must_use]
    pub fn mode(&self) -> FileMode {
        self.mode
    }

    /// What it comes from.
    #[must_use]
    pub fn origin(&self) -> &OutputOrigin {
        &self.origin
    }
}

/// What an output file holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutputContent {
    /// Rendered bytes.
    Bytes(Vec<u8>),
    /// A resource, its bytes and mode copied from `source` at publish.
    Copy {
        /// The file to copy.
        source: PathBuf,
    },
    /// A support file, read at publish and passed through [`expand_support`].
    Support {
        /// The file to read.
        source: PathBuf,
        /// The replacements to apply.
        replacements: Vec<(String, String)>,
    },
}

/// An artifact by kind and name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ArtifactId {
    /// A skill.
    Skill(SkillId),
    /// A command.
    Command(ArtifactName),
    /// An agent.
    Agent(ArtifactName),
}

/// What an output file comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutputOrigin {
    /// An artifact's main file.
    Main(ArtifactId),
    /// An artifact's resource.
    Resource(ArtifactId, RelPath),
    /// An artifact's sidecar.
    Sidecar(ArtifactId, FileId),
    /// A support file.
    Support,
    /// A harness config file.
    Config(FileId),
    /// The skill catalog.
    Catalog,
}

/// What rendering one document yields.
#[derive(Debug, Clone, PartialEq)]
pub enum DocumentOutcome {
    /// The output files.
    Rendered(Vec<(RelPath, OutputFile)>),
    /// Diagnostics stopped the render.
    Stopped(NonEmpty<Diagnostic>),
    /// The render failed.
    Failed {
        /// Why.
        error: BuildError,
        /// The canonical source.
        canonical: String,
    },
}

/// How a skill reaches a harness at runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Served {
    /// Built into the harness output.
    Projected,
    /// Served by `henia show`.
    ServedByShow,
}

/// Builds every configured harness.
///
/// # Errors
///
/// When a harness table does not parse, a document does not render, or two
/// outputs of a harness collide.
#[expect(
    clippy::needless_pass_by_value,
    reason = "domain.md's build workflow takes the context by value"
)]
pub fn build(
    library: &Library,
    config: &Config,
    layers: &ProfileLayers,
    declarations: &[Declaration],
    context: RenderContext,
) -> Result<Vec<HarnessBuild>, BuildError> {
    harness::build(library, config, layers, declarations, &context)
}

/// The config of each harness table of `config`.
///
/// # Errors
///
/// When a harness table does not parse.
pub fn harnesses(
    config: &Config,
    layers: &ProfileLayers,
) -> Result<Vec<HarnessConfig>, BuildError> {
    harness::configs(config, layers)
}

/// What a publish wrote and which documents it left out.
#[derive(Debug, Clone, PartialEq)]
pub struct Published {
    /// The artifacts published per harness.
    pub written: BTreeMap<HarnessName, usize>,
    /// The documents that failed or stopped, by harness.
    pub failures: Vec<(HarnessName, ArtifactId, DocumentOutcome)>,
    /// The files a keep-mode publish failed to write, and why; the rest
    /// were written.
    pub write_errors: Vec<(PathBuf, BuildError)>,
}

/// Writes `builds` below `config`'s output through `host`: in place, a
/// failed write recorded and the rest written, or, for a clean build, into
/// a staging sibling swapped in whole, and only when no document failed. Copied resources keep their mode; support files are
/// read from the project and passed through [`expand_support`].
///
/// # Errors
///
/// When an output collides, leaves its harness directory or replaces a
/// canonical source, a clean output is unsafe, or a clean build's read or
/// write fails.
pub fn publish(
    host: &impl crate::host::Host,
    library: &Library,
    config: &Config,
    layers: &ProfileLayers,
    builds: &[HarnessBuild],
) -> Result<Published, BuildError> {
    publish::publish(host, library, config, layers, builds)
}

/// A support file's `bytes`, read from `path`: a Markdown file's references
/// rendered for `harness` and resolved in `library`, then its `:slot`,
/// `:contents` and `:related` directives naming a skill rendered as
/// preloads; then each `replacements` match replaced once, leftmost first.
#[must_use]
pub fn expand_support(
    path: &Path,
    bytes: &[u8],
    replacements: &[(String, String)],
    harness: &HarnessConfig,
    library: &Library,
) -> Vec<u8> {
    expand_served(
        path,
        bytes,
        replacements,
        harness,
        library,
        &BTreeSet::new(),
    )
}

/// [`expand_support`] with references to a `served` skill rendered as its
/// `henia show` command.
pub(crate) fn expand_served(
    path: &Path,
    bytes: &[u8],
    replacements: &[(String, String)],
    harness: &HarnessConfig,
    library: &Library,
    served: &BTreeSet<String>,
) -> Vec<u8> {
    let markdown = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("md"));
    let expanded = std::str::from_utf8(bytes)
        .ok()
        .filter(|_| markdown)
        .map(|text| {
            let text = harness.render_references(text, served, library);
            text::listings(&crate::slots::expand(&text), None).into_bytes()
        });
    text::replace(expanded.as_deref().unwrap_or(bytes), replacements)
}

#[cfg(test)]
mod tests;
