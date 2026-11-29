//! `add`, `rm`, `sync` and `update`: skill package dependencies.

use std::path::{Path, PathBuf};
use std::time::Duration;

use henia::deps::{self, Dependency, Forge, Operation, StoreLayout, SyncReport};
use henia::host::Host as _;
use henia::name::{PackageName, SkillName};

use crate::exit::Ended;
use crate::failure::Failure;
use crate::load::Context;

#[derive(Debug, clap::Args)]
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
pub(crate) struct RmArgs {
    /// The package.
    name: PackageName,
    #[command(flatten)]
    scope: Scope,
}

/// Which manifest a package command changes and whether it installs after.
#[derive(Debug, clap::Args)]
pub(crate) struct Scope {
    /// Use the user henia.toml and the shared package store
    #[arg(long)]
    global: bool,
    /// Do not install afterwards
    #[arg(long)]
    no_install: bool,
}

/// How long a project store nothing uses survives.
const STORE_RETENTION: Duration = Duration::from_hours(30 * 24);

pub(crate) fn add(args: &AddArgs) -> Result<Ended, Failure> {
    let context = Context::new(None)?;
    let dependency = dependency(args)?;
    let manifest = manifest(&context, args.global)?;
    let text = context.text(&manifest)?.unwrap_or_default();
    let text = deps::add(&text, &dependency, &manifest).map_err(|error| Failure::chain(&error))?;
    write(&context, &manifest, &text)?;
    if args.no_sync {
        return Ok(Ended::Done);
    }
    let scope = Scope {
        global: args.global,
        no_install: false,
    };
    sync_then_install(&context, &scope, false)
}

pub(crate) fn rm(args: &RmArgs) -> Result<Ended, Failure> {
    let context = Context::new(None)?;
    let manifest = manifest(&context, args.scope.global)?;
    let text = context.text(&manifest)?.unwrap_or_default();
    let text =
        deps::remove(&text, &args.name, &manifest).map_err(|error| Failure::chain(&error))?;
    write(&context, &manifest, &text)?;
    sync_then_install(&context, &args.scope, false)
}

pub(crate) fn sync(scope: &Scope) -> Result<Ended, Failure> {
    sync_then_install(&Context::new(None)?, scope, false)
}

pub(crate) fn update(scope: &Scope) -> Result<Ended, Failure> {
    sync_then_install(&Context::new(None)?, scope, true)
}

/// Syncs the project's packages when its store misses one it declares.
pub(crate) fn ensure(context: &Context) -> Result<(), Failure> {
    let layout = project_layout(context)?;
    let Some(text) = context.text(&layout.manifest)? else {
        return Ok(());
    };
    let dir = layout.manifest.parent().unwrap_or(Path::new(""));
    let declared =
        deps::read(&text, dir, &layout.home).map_err(|problems| Failure::joined(&problems))?;
    if declared
        .iter()
        .all(|dependency| layout.store.join(dependency.name().as_str()).exists())
    {
        return Ok(());
    }
    let (report, _) = sync_project(context, false)?;
    eprintln!(
        "Synced {} package(s): {}",
        report.packages.len(),
        names(&report)
    );
    Ok(())
}

fn sync_then_install(context: &Context, scope: &Scope, update: bool) -> Result<Ended, Failure> {
    let (report, layout) = if scope.global {
        let layout = global_layout(context);
        let operation = if update {
            Operation::Update
        } else {
            Operation::Sync
        };
        let report = deps::sync(&context.host, &layout, operation)
            .map_err(|error| Failure::chain(&error))?;
        (report, layout)
    } else {
        sync_project(context, update)?
    };
    let verb = if update { "Updated" } else { "Synced" };
    if report.packages.is_empty() {
        println!(
            "{verb}: no packages declared in {}",
            layout.manifest.display()
        );
    } else {
        println!(
            "{verb} {} package(s) into {}: {}",
            report.packages.len(),
            layout.store.display(),
            names(&report)
        );
    }
    if scope.no_install {
        return Ok(Ended::Done);
    }
    if scope.global {
        crate::install::global(context, &[], false, false)
    } else {
        crate::install::project(context, &[], false, false)
    }
}

/// Syncs the project into the store its lock keys. Checkouts on one lock
/// share that store, so an update resolves the new lock in a store of its
/// own, discarded afterwards; a sync that moves the lock syncs once more
/// into the store the moved lock keys.
fn sync_project(context: &Context, update: bool) -> Result<(SyncReport, StoreLayout), Failure> {
    let mut layout = project_layout(context)?;
    let mut run = layout.clone();
    let staged = update.then(|| {
        let key = format!("update-{}", henia::library::project_key(&real(context)));
        run.state = context.dirs.state.join("packages").join(&key);
        run.store = context.dirs.data.join("packages").join(&key);
        [run.state.clone(), run.store.clone()]
    });
    for dir in staged.iter().flatten() {
        context
            .host
            .remove(dir)
            .map_err(|error| Failure::chain(&error))?;
    }
    let operation = if update {
        Operation::Update
    } else {
        Operation::Sync
    };
    let synced = deps::sync(&context.host, &run, operation);
    for dir in staged.iter().flatten() {
        context
            .host
            .remove(dir)
            .map_err(|error| Failure::chain(&error))?;
    }
    let mut report = synced.map_err(|error| Failure::chain(&error))?;
    let moved = project_layout(context)?;
    if update || moved.store != layout.store {
        layout = moved;
        report = deps::sync(&context.host, &layout, Operation::Sync)
            .map_err(|error| Failure::chain(&error))?;
    }
    context
        .host
        .link_resources(
            &crate::build::project_source(&context.project),
            context.runtime().links(),
        )
        .map_err(|error| Failure::chain(&error))?;
    let key = context.store_key(&layout.manifest);
    let now = std::time::SystemTime::now();
    for dir in [&layout.store, &layout.state] {
        if let Ok(file) = std::fs::File::open(dir) {
            let _ = file.set_modified(now);
        }
    }
    context
        .host
        .prune_stores(&context.dirs, &key, STORE_RETENTION)
        .map_err(|error| Failure::chain(&error))?;
    Ok((report, layout))
}

/// Where the project declares, locks, stages and stores its packages.
fn project_layout(context: &Context) -> Result<StoreLayout, Failure> {
    let manifest = context.config_path()?;
    let key = context.store_key(&manifest);
    let key = match &key {
        deps::StoreKey::Project(key) => key.to_string(),
        deps::StoreKey::Locked(key) => key.to_string(),
    };
    Ok(StoreLayout {
        lock: manifest.with_file_name("henia.lock"),
        state: context.dirs.state.join("packages").join(&key),
        store: context.dirs.data.join("packages").join(&key),
        home: context.env.home().to_owned(),
        manifest,
    })
}

/// Where the user declares, locks, stages and stores the global packages.
fn global_layout(context: &Context) -> StoreLayout {
    StoreLayout {
        manifest: context.dirs.config.join("henia.toml"),
        lock: context.dirs.config.join("henia.lock"),
        state: context.dirs.state.join("packages").join("global"),
        store: context.dirs.data.join("packages").join("global"),
        home: context.env.home().to_owned(),
    }
}

fn manifest(context: &Context, global: bool) -> Result<PathBuf, Failure> {
    if global {
        Ok(context.dirs.config.join("henia.toml"))
    } else {
        context.config_path()
    }
}

fn write(context: &Context, path: &Path, text: &str) -> Result<(), Failure> {
    context
        .host
        .write(path, text.as_bytes())
        .map_err(|error| Failure::chain(&error))
}

fn real(context: &Context) -> PathBuf {
    context
        .host
        .canonicalize(&context.project)
        .unwrap_or_else(|_| context.project.clone())
}

/// The dependency `add` declares; `--repo` read as a forge shorthand.
fn dependency(args: &AddArgs) -> Result<Dependency, Failure> {
    let text = |path: &PathBuf| path.to_string_lossy().into_owned();
    let mut wire = deps::wire::Dependency {
        host: args.host.clone(),
        git: args.git.clone(),
        path: args.path.as_ref().map(text),
        branch: args.branch.clone(),
        tag: args.tag.clone(),
        rev: args.rev.clone(),
        root: args.root.as_ref().map(text),
        skills: (!args.skills.is_empty())
            .then(|| args.skills.iter().map(ToString::to_string).collect()),
        transitive: args.transitive.then_some(true),
        ..deps::wire::Dependency::default()
    };
    if let Some(repo) = &args.repo {
        let (forge, slug, root) = Forge::shorthand(repo).map_err(|error| Failure::chain(&error))?;
        let named = repo.contains(':')
            || repo
                .split('/')
                .next()
                .is_some_and(|first| first.contains('.'));
        let host = host_name(&forge);
        if let Some(given) = &args.host
            && named
            && *given != host
        {
            return Err(Failure::new(format!(
                "--repo {repo} names the forge {host}, not {given}"
            )));
        }
        if let (Some(root), Some(_)) = (&root, &args.root) {
            return Err(Failure::new(format!(
                "--repo {repo} names the root {root}; drop --root"
            )));
        }
        wire.repo = Some(slug.to_string());
        if named || wire.host.is_none() {
            wire.host = Some(host);
        }
        if let Some(root) = root {
            wire.root = Some(root.to_string());
        }
    }
    Dependency::try_from((args.name.clone(), wire)).map_err(|problems| Failure::joined(&problems))
}

/// The `host` value naming `forge`.
fn host_name(forge: &Forge) -> String {
    match forge {
        Forge::GitHub => "github",
        Forge::GitLab => "gitlab",
        Forge::Codeberg => "codeberg",
        Forge::SourceHut => "sr.ht",
        Forge::Bitbucket => "bitbucket",
        Forge::Other(host) => host.as_str(),
    }
    .to_owned()
}

fn names(report: &SyncReport) -> String {
    report
        .packages
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}
