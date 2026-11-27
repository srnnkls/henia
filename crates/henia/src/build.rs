//! Building canonical artifacts into per-harness output trees.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::component::{Declaration, Diagnostic};
use crate::config::Config;
use crate::library::{Library, SkillId};
use crate::name::{ArtifactName, FileMode, HarnessName, NonEmpty, RelPath};
use crate::profile::FileId;
use crate::reference::ResolutionRecord;

/// Why a build fails.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum BuildError {}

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
}

/// A build warning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning(String);

/// One output file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputFile {
    bytes: Vec<u8>,
    mode: FileMode,
    origin: OutputOrigin,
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
#[derive(Debug, Clone)]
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
/// When a harness cannot build.
#[must_use]
#[expect(clippy::todo, reason = "ported in HRS-013")]
pub fn build(
    library: &Library,
    config: &Config,
    declarations: &[Declaration],
    context: RenderContext,
) -> Result<Vec<HarnessBuild>, BuildError> {
    let _ = (library, config, declarations, context);
    todo!()
}
