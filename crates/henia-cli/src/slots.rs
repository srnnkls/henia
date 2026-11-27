//! `slots`: the providers of skill slots across the library.

use henia::library::SkillRef;
use henia::slots::SlotName;

use crate::exit::Ended;
use crate::failure::Failure;
use crate::runtime::Runtime;

#[derive(Debug, clap::Args)]
#[expect(dead_code, reason = "read in HRS-021")]
#[expect(clippy::struct_excessive_bools, reason = "henia-go's flags")]
pub(crate) struct Args {
    /// The slots to resolve.
    slots: Vec<SlotName>,
    /// Report problems of every provider and fail when any exist
    #[arg(long)]
    check: bool,
    #[arg(
        long,
        help = "Show why each provider of the requested slots is selected, shadowed, disabled or unknown"
    )]
    explain: bool,
    /// List the providers of the requested slots as Markdown pointers
    #[arg(long)]
    markdown: bool,
    /// Print the content of the providers of the requested slots
    #[arg(long)]
    inline: bool,
    #[arg(
        long,
        help = "Emit declarations, providers and problems of the requested slots, or of all, as JSON"
    )]
    json: bool,
    /// Add every slot the skill applies (repeatable)
    #[arg(long = "skill", value_name = "SKILL")]
    skills: Vec<SkillRef>,
    /// Request each slot --skill adds as <slot>.<key> (repeatable)
    #[arg(long = "key", value_name = "KEY")]
    keys: Vec<String>,
    #[command(flatten)]
    runtime: Runtime,
}

#[expect(clippy::todo, reason = "ported in HRS-021")]
pub(crate) fn run(args: &Args) -> Result<Ended, Failure> {
    let _ = args;
    todo!()
}
