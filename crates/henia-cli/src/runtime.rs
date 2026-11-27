//! The commands skills call at runtime: `ls`, `show`, `context`, `preload`.

use std::path::PathBuf;

use henia::library::{Address, SkillRef};
use henia::name::{CommandLine, HarnessName};
use henia::runtime::{ContextShown, ShowView, Shown};

use crate::exit::{Ended, PreloadExit};
use crate::failure::Failure;

/// The library a runtime command reads and the harness it renders for.
#[derive(Debug, clap::Args)]
pub(crate) struct Runtime {
    /// Project root whose .henia library is read
    #[arg(long, value_name = "DIR")]
    project: Option<PathBuf>,
    #[arg(
        long = "package",
        value_name = "DIR",
        help = "Additional skill package root, read before the installed packages (repeatable)"
    )]
    packages: Vec<PathBuf>,
    #[arg(
        long,
        value_name = "NAME",
        help = "Harness to render for (default: HENIA_HARNESS, then the calling agent)"
    )]
    harness: Option<HarnessName>,
}

impl Runtime {
    /// The first library flag given, by name.
    pub(crate) fn library_flag(&self) -> Option<&'static str> {
        [
            ("project", self.project.is_some()),
            ("package", !self.packages.is_empty()),
            ("harness", self.harness.is_some()),
        ]
        .into_iter()
        .find_map(|(name, given)| given.then_some(name))
    }
}

#[derive(Debug, clap::Args)]
#[expect(dead_code, reason = "read in HRS-021")]
pub(crate) struct LsArgs {
    /// Emit the catalog as JSON
    #[arg(long)]
    json: bool,
    #[command(flatten)]
    runtime: Runtime,
}

#[derive(Debug, clap::Args)]
pub(crate) struct ShowArgs {
    /// The skill address: skill[.module…][#section]
    address: String,
    #[arg(
        long,
        help = "Print the skill's :::head blocks, contents and related contents"
    )]
    head: bool,
    /// Print the skill's contents
    #[arg(long)]
    toc: bool,
    #[command(flatten)]
    runtime: Runtime,
}

#[derive(Debug, clap::Args)]
pub(crate) struct ContextArgs {
    /// The skill.
    skill: String,
    #[command(flatten)]
    runtime: Runtime,
}

#[derive(Debug, clap::Args)]
pub(crate) struct PreloadArgs {
    /// Skill the preload belongs to
    #[arg(long)]
    skill: String,
    /// Exit 1 when the preload is refused, fails or is blocked
    #[arg(long)]
    exit_code: bool,
    /// The preload's command.
    command: CommandLine,
    #[command(flatten)]
    runtime: Runtime,
}

#[expect(clippy::todo, reason = "ported in HRS-021")]
pub(crate) fn ls(args: &LsArgs) -> Result<Ended, Failure> {
    let _ = args;
    todo!()
}

#[expect(clippy::todo, reason = "ported in HRS-021")]
pub(crate) fn show(args: &ShowArgs) -> Shown {
    let address = args.address.parse::<Address>();
    let view = match (args.head, args.toc) {
        (true, _) => ShowView::Head,
        (false, true) => ShowView::Toc,
        (false, false) => ShowView::Full,
    };
    let _ = (address, view, &args.runtime);
    todo!()
}

#[expect(clippy::todo, reason = "ported in HRS-021")]
pub(crate) fn context(args: &ContextArgs) -> ContextShown {
    let skill = args.skill.parse::<SkillRef>();
    let _ = (skill, &args.runtime);
    todo!()
}

#[expect(clippy::todo, reason = "ported in HRS-022")]
pub(crate) fn preload(args: &PreloadArgs) -> Ended {
    let exit = if args.exit_code {
        PreloadExit::Outcome
    } else {
        PreloadExit::Success
    };
    let skill = args.skill.parse::<SkillRef>();
    let _ = (skill, &args.command, &args.runtime, exit);
    todo!()
}
