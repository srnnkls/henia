//! The `henia` command: results go to stdout and errors to stderr, with the
//! exit status of each command's outcome (AD-12).
#![deny(unsafe_code)]

mod build;
mod completion;
mod exit;
mod failure;
mod fmt;
mod install;
mod lint;
mod load;
mod packages;
mod query;
mod run;
mod runtime;
mod slots;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{ArgAction, CommandFactory, Parser, Subcommand};

use self::exit::Ended;
use self::failure::Failure;

/// Build and lint portable AI skills.
#[derive(Debug, Parser)]
#[command(
    name = "henia",
    version = concat!("version ", env!("CARGO_PKG_VERSION")),
    disable_version_flag = true
)]
struct Cli {
    /// Config file path (default henia.toml)
    #[arg(long, global = true, value_name = "FILE")]
    config: Option<PathBuf>,
    /// Print version
    #[arg(short = 'v', long, action = ArgAction::Version)]
    version: Option<bool>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Compile local canonical artifacts for multiple harnesses
    Build(build::Args),
    /// Check skill metadata, references, duplication and freshness
    Lint(lint::Args),
    /// Resolve the providers of skill slots across the library
    Slots(slots::Args),
    /// List the skills in the library
    Ls(runtime::LsArgs),
    /// Print a library skill or one of its sections, rendered for the caller
    Show(runtime::ShowArgs),
    /// Print a skill's runtime context
    Context(runtime::ContextArgs),
    /// Run one skill preload under Henia's sandbox and refusal rules
    Preload(runtime::PreloadArgs),
    /// Query the library or Markdown files with a tq pattern
    #[command(visible_alias = "q")]
    Query(query::Args),
    /// Declare a skill package dependency and fetch it
    Add(packages::AddArgs),
    /// Remove a skill package dependency and its files
    Rm(packages::RmArgs),
    /// Fetch the declared skill packages at their locked commits
    Sync(packages::Scope),
    /// Move the declared skill packages to their latest commits
    Update(packages::Scope),
    /// Write the project build, or the global packages, into harness directories
    Install(install::Args),
    /// Launch a harness, apart from its global setup in an isolated project
    Run(run::Args),
    /// Print the variables that isolate a harness, for a shell to evaluate
    Env(run::EnvArgs),
    /// Rewrite directive fence lengths to their canonical nesting
    Fmt(fmt::Args),
    /// Generate the autocompletion script for the specified shell
    #[command(subcommand)]
    Completion(completion::Shell),
}

impl Command {
    /// Prints `failure` where the command prints its errors.
    fn report(&self, failure: &Failure) {
        match self {
            Self::Query(_) => println!("henia query: {failure}"),
            _ => eprintln!("Error: {failure}"),
        }
    }
}

fn main() -> ExitCode {
    henia::preload::sandbox::helper(&std::env::args_os().collect::<Vec<_>>());
    let cli = Cli::parse();
    let ended = run(&cli);
    if let Err(failure) = &ended {
        cli.command.report(failure);
    }
    exit::code(&ended)
}

fn run(cli: &Cli) -> Result<Ended, Failure> {
    let config = cli.config.as_deref();
    match &cli.command {
        Command::Build(args) => build::run(args, config),
        Command::Lint(args) => lint::run(args, config),
        Command::Slots(args) => slots::run(args),
        Command::Ls(args) => runtime::ls(args),
        Command::Show(args) => Ok(Ended::Shown(runtime::show(args))),
        Command::Context(args) => Ok(Ended::Context(runtime::context(args))),
        Command::Preload(args) => runtime::preload(args),
        Command::Query(args) => query::run(args, config),
        Command::Add(args) => packages::add(args),
        Command::Rm(args) => packages::rm(args),
        Command::Sync(scope) => packages::sync(scope),
        Command::Update(scope) => packages::update(scope),
        Command::Install(args) => install::run(args),
        Command::Run(args) => run::run(args, config),
        Command::Env(args) => run::env(args, config),
        Command::Fmt(args) => fmt::run(args),
        Command::Completion(shell) => Ok(completion::run(*shell, &mut Cli::command())),
    }
}

#[cfg(test)]
mod tests;
