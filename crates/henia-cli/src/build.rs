//! `build`: compile local canonical artifacts for the configured harnesses.

use std::path::{Path, PathBuf};

use henia::name::HarnessName;

use crate::exit::Ended;
use crate::failure::Failure;

#[derive(Debug, clap::Args)]
#[expect(dead_code, reason = "read in HRS-022")]
pub(crate) struct Args {
    /// The source directory.
    source: Option<PathBuf>,
    /// Replace the entire output tree after a successful build
    #[arg(long)]
    clean: bool,
    /// Build output directory (default .henia/build; overrides [build].output)
    #[arg(short, long, value_name = "DIR")]
    output: Option<PathBuf>,
    /// Harnesses to build (comma-separated; default all configured)
    #[arg(long = "harness", value_name = "NAME", value_delimiter = ',')]
    harnesses: Vec<HarnessName>,
}

#[expect(clippy::todo, reason = "ported in HRS-022")]
pub(crate) fn run(args: &Args, config: Option<&Path>) -> Result<Ended, Failure> {
    let _ = (args, config);
    todo!()
}
