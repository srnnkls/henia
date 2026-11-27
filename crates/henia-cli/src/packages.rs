//! `add`, `rm`, `sync` and `update`: skill package dependencies.

use std::path::PathBuf;

use henia::name::{PackageName, SkillName};

use crate::exit::Ended;
use crate::failure::Failure;

#[derive(Debug, clap::Args)]
#[expect(dead_code, reason = "read in HRS-022")]
pub(crate) struct AddArgs {
    /// The package.
    name: PackageName,
    #[arg(
        long,
        value_name = "OWNER/REPO",
        help = "Forge repository of the package: owner/repo, <host>:<owner>/<repo> or <domain>/<owner>/<repo>"
    )]
    repo: Option<String>,
    /// Forge of --repo owner/repo (default github)
    #[arg(long)]
    host: Option<String>,
    /// Git URL of the package
    #[arg(long, value_name = "URL")]
    git: Option<String>,
    /// Local directory of the package
    #[arg(long, value_name = "DIR")]
    path: Option<PathBuf>,
    /// Branch to follow
    #[arg(long)]
    branch: Option<String>,
    /// Tag to pin
    #[arg(long)]
    tag: Option<String>,
    /// Commit to pin
    #[arg(long)]
    rev: Option<String>,
    /// Subdirectory of the repository holding the package
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Take only these skills (repeatable)
    #[arg(long = "skill", value_name = "SKILL", value_delimiter = ',')]
    skills: Vec<SkillName>,
    /// Fetch the package with the dependencies its phora.toml declares
    #[arg(long)]
    transitive: bool,
    /// Use the user henia.toml and the shared package store
    #[arg(long)]
    global: bool,
    /// Only record the dependency
    #[arg(long)]
    no_sync: bool,
}

#[derive(Debug, clap::Args)]
#[expect(dead_code, reason = "read in HRS-022")]
pub(crate) struct RmArgs {
    /// The package.
    name: PackageName,
    #[command(flatten)]
    scope: Scope,
}

/// Which manifest a package command changes and whether it installs after.
#[derive(Debug, clap::Args)]
#[expect(dead_code, reason = "read in HRS-022")]
pub(crate) struct Scope {
    /// Use the user henia.toml and the shared package store
    #[arg(long)]
    global: bool,
    /// Do not install afterwards
    #[arg(long)]
    no_install: bool,
}

#[expect(clippy::todo, reason = "ported in HRS-022")]
pub(crate) fn add(args: &AddArgs) -> Result<Ended, Failure> {
    let _ = args;
    todo!()
}

#[expect(clippy::todo, reason = "ported in HRS-022")]
pub(crate) fn rm(args: &RmArgs) -> Result<Ended, Failure> {
    let _ = args;
    todo!()
}

#[expect(clippy::todo, reason = "ported in HRS-022")]
pub(crate) fn sync(scope: &Scope) -> Result<Ended, Failure> {
    let _ = scope;
    todo!()
}

#[expect(clippy::todo, reason = "ported in HRS-022")]
pub(crate) fn update(scope: &Scope) -> Result<Ended, Failure> {
    let _ = scope;
    todo!()
}
