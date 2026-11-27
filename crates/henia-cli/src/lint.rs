//! `lint` and `lint test`: findings and the examples of every lint module.

use std::path::{Path, PathBuf};

use henia::name::RuleId;

use crate::exit::{Ended, FailOn};
use crate::failure::Failure;

#[derive(Debug, clap::Args)]
#[command(args_conflicts_with_subcommands = true)]
pub(crate) struct Args {
    #[command(subcommand)]
    command: Option<Command>,
    /// The paths to lint.
    paths: Vec<PathBuf>,
    /// Diagnostic output
    #[arg(long, value_enum, default_value_t = Format::Text)]
    format: Format,
    /// Exit unsuccessfully on warnings as well as errors
    #[arg(long)]
    strict: bool,
    /// Disable lint rules (comma-separated)
    #[arg(long, value_name = "RULE", value_delimiter = ',')]
    disable: Vec<RuleId>,
}

#[derive(Debug, clap::Subcommand)]
enum Command {
    /// Run the Matches and Passes examples of every lint module.
    Test,
}

/// How findings print.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum Format {
    Text,
    Json,
}

#[expect(clippy::todo, reason = "ported in HRS-021")]
pub(crate) fn run(args: &Args, config: Option<&Path>) -> Result<Ended, Failure> {
    let fail_on = if args.strict {
        FailOn::Findings
    } else {
        FailOn::Errors
    };
    let _ = (
        &args.command,
        &args.paths,
        args.format,
        &args.disable,
        fail_on,
        config,
    );
    todo!()
}
