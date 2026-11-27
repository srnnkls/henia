//! The runtime commands: `show` and `context`.

use std::collections::BTreeMap;

use crate::build::BuildError;
use crate::component::Diagnostic;
use crate::config::RuntimeSettings;
use crate::library::{Address, AddressError, Library, Miss, SkillId, SkillRef};
use crate::name::{Anchor, HarnessName, NonEmpty, Revision12, SkillName};
use crate::preload::PreloadConfigError;

/// Why a runtime command cannot run.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum RuntimeError {}

/// The harness a command renders for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Caller {
    /// No harness: neutral rendering.
    Neutral,
    /// A harness.
    Harness(HarnessName),
}

/// How the caller was detected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detection {
    /// `--harness`.
    Flag,
    /// `$HENIA_HARNESS`.
    Env,
    /// An ancestor process.
    Ancestor,
    /// `$AI_AGENT`.
    AiAgent,
    /// `$CODEX_THREAD_ID`.
    CodexThread,
    /// `$CLAUDECODE`.
    ClaudeCode,
    /// Nothing detected.
    None,
}

/// How much of a skill `show` prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShowView {
    /// The whole body.
    Full,
    /// The head.
    Head,
    /// The table of contents.
    Toc,
}

/// That an installed skill is older than the library's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stale {
    installed: Revision12,
    current: Revision12,
}

/// A skill's sections and resources, printed instead of an oversized body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillContents {
    sections: Vec<Anchor>,
    resources: Vec<String>,
}

/// A skill `context` relates to another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelatedSkill {
    skill: SkillId,
    text: String,
}

/// What `show` prints.
#[derive(Clone)]
pub enum Shown {
    /// The rendered body.
    Body {
        /// The text.
        text: String,
        /// Whether the installed copy is stale.
        stale: Option<Stale>,
        /// Whether preloads ran.
        preloads: PreloadsRun,
    },
    /// The body is over the budget; its contents print instead.
    OverBudget {
        /// What is over.
        of: BudgetScope,
        /// The contents.
        contents: SkillContents,
    },
    /// The address names nothing.
    Missing(Miss),
    /// The address does not parse.
    Invalid(AddressError),
    /// The skill has no such section.
    NoSection {
        /// The skill.
        skill: SkillId,
        /// The section.
        anchor: Anchor,
        /// The skill's contents.
        contents: SkillContents,
    },
    /// Diagnostics stopped the render.
    RenderStopped(NonEmpty<Diagnostic>),
    /// The render failed.
    RenderFailed {
        /// Why.
        cause: BuildError,
        /// The canonical source.
        canonical: String,
    },
}

/// What is over the budget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BudgetScope {
    /// The whole skill.
    Skill,
    /// A section.
    Section(Anchor),
}

/// Whether a body's preloads ran.
#[derive(Debug, Clone)]
pub enum PreloadsRun {
    /// They ran.
    Ran,
    /// They did not; prints `henia: preloads not run: <err>`.
    NotRun(PreloadConfigError),
}

/// The revisions in the tier's install manifest.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InstalledRevisions(BTreeMap<SkillName, Revision12>);

/// What `context` prints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContextShown {
    /// The related skills.
    Related {
        /// The skills.
        skills: NonEmpty<RelatedSkill>,
        /// Whether the budget cut the list.
        cut: Cut,
    },
    /// The skill references nothing.
    NoReferences(SkillRef),
    /// The skill is not in the library.
    Missing(Miss),
    /// The address does not parse.
    Invalid(AddressError),
}

/// Whether the budget cut a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cut {
    /// Everything printed.
    Complete,
    /// The budget cut it.
    AtBudget,
}

/// Renders a skill or a part of one for the caller.
#[must_use]
#[expect(clippy::todo, reason = "ported in HRS-021")]
pub fn show(
    library: &Library,
    address: Result<Address, AddressError>,
    view: ShowView,
    caller: &Caller,
    installed: &InstalledRevisions,
    settings: &RuntimeSettings,
) -> Shown {
    let _ = (library, address, view, caller, installed, settings);
    todo!()
}

/// Lists the skills a skill references.
#[must_use]
#[expect(clippy::todo, reason = "ported in HRS-021")]
pub fn context(
    library: &Library,
    skill: Result<SkillRef, AddressError>,
    caller: &Caller,
) -> ContextShown {
    let _ = (library, skill, caller);
    todo!()
}
