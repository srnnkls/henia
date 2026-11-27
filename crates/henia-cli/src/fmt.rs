//! `fmt`: rewrite directive fence lengths to their canonical nesting.

use std::path::PathBuf;

use crate::exit::Ended;
use crate::failure::Failure;

#[derive(Debug, clap::Args)]
#[expect(dead_code, reason = "read in HRS-022")]
pub(crate) struct Args {
    /// The paths to format.
    paths: Vec<PathBuf>,
    /// List files whose fences would change and exit unsuccessfully; write nothing
    #[arg(long)]
    check: bool,
    /// Rewrite deprecated backticked references
    #[arg(long)]
    references: bool,
}

#[expect(clippy::todo, reason = "ported in HRS-022")]
pub(crate) fn run(args: &Args) -> Result<Ended, Failure> {
    let _ = args;
    todo!()
}
