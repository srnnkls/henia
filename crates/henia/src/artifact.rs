//! Canonical artifacts: skills, commands, agents and harness support files.

pub mod wire;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use satz::markdown::{Document, Frontmatter};
use serde_json::Value;

use crate::config::{ArtifactKind, Disclosure};
use crate::library::{LibrarySkill, PackageRoot, SkillId};
use crate::name::{ArtifactName, ProfileName, RelPath, RuleId, SlotName, ToolName, VarName};
use crate::problem::Problem;
use crate::profile::HarnessConfig;
use crate::slots::{Offer, SlotType};

/// Why an artifact or its frontmatter does not parse.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ArtifactError {}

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
#[expect(dead_code, reason = "read in HRS-011")]
pub struct Skill {
    id: SkillId,
    dir: PackageRoot,
    frontmatter: SkillFrontmatter,
    body: Document,
    resources: Vec<RelPath>,
}

/// A command.
#[derive(Clone)]
#[expect(dead_code, reason = "read in HRS-005")]
pub struct Command {
    name: ArtifactName,
    frontmatter: Frontmatter,
    body: Document,
}

/// An agent.
#[derive(Clone)]
#[expect(dead_code, reason = "read in HRS-005")]
pub struct Agent {
    name: ArtifactName,
    frontmatter: Frontmatter,
    body: Document,
}

/// A `[harness.X.files]` support file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupportFile {
    output: RelPath,
    source: PathBuf,
    replacements: Vec<(String, String)>,
    origin: SupportOrigin,
}

/// The layer that declares a support file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupportOrigin {
    /// The user henia.toml; renders only for a global install.
    User,
    /// The project henia.toml.
    Project,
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
    tools: Vec<ToolName>,
    tools_policy: ToolsPolicy,
    enabled: Enabled,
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
#[expect(clippy::todo, reason = "ported in HRS-011")]
pub fn compile(
    skill: &LibrarySkill,
    harness: &HarnessConfig,
) -> Result<Skill, Vec<Problem<ArtifactError>>> {
    let _ = (skill, harness);
    todo!()
}

/// Parses a document of the given kind.
///
/// # Errors
///
/// Every problem of the document.
#[expect(clippy::todo, reason = "ported in HRS-005")]
pub fn parse_document(
    source: Source,
    kind: ArtifactKind,
) -> Result<Artifact, Vec<Problem<ArtifactError>>> {
    let _ = (source, kind);
    todo!()
}
