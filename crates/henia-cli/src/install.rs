//! `install`: write the project build or the global packages into harnesses.

use henia::name::HarnessName;

use crate::exit::Ended;
use crate::failure::Failure;

#[derive(Debug, clap::Args)]
#[expect(dead_code, reason = "read in HRS-022")]
pub(crate) struct Args {
    /// Harnesses to install (comma-separated; default all)
    #[arg(long = "harness", value_name = "NAME", value_delimiter = ',')]
    harnesses: Vec<HarnessName>,
    /// Replace files henia did not install
    #[arg(long)]
    force: bool,
    /// Install the global packages into the user's harness homes
    #[arg(long)]
    global: bool,
}

#[expect(clippy::todo, reason = "ported in HRS-022")]
pub(crate) fn run(args: &Args) -> Result<Ended, Failure> {
    let _ = args;
    todo!()
}
