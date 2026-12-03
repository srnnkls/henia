//! `install`: write the project build or the global packages into harnesses.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use henia::build::{InstallScope, RenderContext};
use henia::config::InstallTarget;
use henia::host::{Host as _, HostError};
use henia::install::{
    self, AbsDir, FileOutcome, HarnessTarget, InstallOutcome, Location, Report, Request, Roots,
    TargetScope, Trigger,
};
use henia::name::HarnessName;
use henia::profile::{HarnessConfig, Schemas, wire::HarnessTable};

use crate::build::{Prepared, project_source};
use crate::exit::Ended;
use crate::failure::Failure;
use crate::load::Context;

#[derive(Debug, clap::Args)]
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

pub(crate) fn run(args: &Args) -> Result<Ended, Failure> {
    let context = Context::new(None)?;
    if args.global {
        global(&context, &args.harnesses, args.force, true)
    } else {
        project(&context, &args.harnesses, args.force, true)
    }
}

/// Installs the project build into the harness directories under the
/// project root. Unless `explicit`, a project without a henia.toml installs
/// nothing, and one without `[install]` tables reports failures without
/// returning them.
pub(crate) fn project(
    context: &Context,
    selected: &[HarnessName],
    force: bool,
    explicit: bool,
) -> Result<Ended, Failure> {
    let root = &context.project;
    let path = match context.host.find_config(root) {
        Ok(path) => path,
        Err(HostError::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            if !explicit {
                return Ok(Ended::Done);
            }
            return Err(Failure::new(format!(
                "no henia.toml in {} or {}; pass --global to install the global packages",
                root.display(),
                root.join(".henia").display()
            )));
        }
        Err(error) => return Err(Failure::chain(&error)),
    };
    let location = Location::Project { root: root.clone() };
    let prepared = Prepared::load(context, &project_source(root), &path, true, &[])?;
    let tables = prepared.config.install();
    uninstall_disabled(context, &prepared, tables, &location)?;
    let strict = explicit || !tables.is_empty();
    let produced = match produced(&prepared, selected, &RenderContext::Build) {
        Ok(produced) => produced,
        Err(failure) if strict => return Err(failure),
        Err(failure) => {
            eprintln!("henia: {} not installed: {failure}", root.display());
            return Ok(Ended::Done);
        }
    };
    let targets = install::targets(tables, &context.env, TargetScope::Project(root), &produced)
        .map_err(|error| Failure::chain(&error))?;
    if targets.is_empty() && explicit {
        println!(
            "Nothing to install: the project build produces no harness with a project directory"
        );
    }
    let roots = Roots {
        project: Some(abs(root.clone())?),
        home: abs(context.env.home().to_owned())?,
    };
    for target in targets {
        let dir = target
            .dir
            .as_path()
            .strip_prefix(root)
            .map_or_else(|_| target.dir.as_path().to_owned(), Path::to_owned);
        let render = RenderContext::Install(InstallScope::Project { dir });
        let installed = inside(context, root, &target)
            .and_then(|()| {
                harness(
                    context, &prepared, &target, &render, &location, &roots, force,
                )
            })
            .and_then(|()| {
                context
                    .host
                    .ensure_gitignore(&root.join(".henia"))
                    .map_err(|error| Failure::chain(&error))
            });
        if let Err(failure) = installed {
            let failure = Failure::new(format!("install {}: {failure}", target.harness));
            if strict || target.explicit {
                return Err(failure);
            }
            eprintln!("henia: {} not installed: {failure}", target.harness);
        }
    }
    Ok(Ended::Done)
}

/// Refuses `target` when its real path, through its nearest existing
/// directory, leaves the project at `root`.
fn inside(context: &Context, root: &Path, target: &HarnessTarget) -> Result<(), Failure> {
    let dir = target.dir.as_path();
    let real = |path: &Path| context.host.canonicalize(path).ok();
    let leaves = dir
        .ancestors()
        .find_map(real)
        .zip(real(root))
        .is_some_and(|(dir, root)| !dir.starts_with(root));
    if leaves {
        return Err(Failure::new(format!(
            "install.{}: path {} resolves outside the project",
            target.harness,
            dir.display()
        )));
    }
    Ok(())
}

/// Installs the global packages into the harness homes the user config.toml
/// names or that exist. Unless `explicit`, a failed harness the user does
/// not list is reported without failing.
pub(crate) fn global(
    context: &Context,
    selected: &[HarnessName],
    force: bool,
    explicit: bool,
) -> Result<Ended, Failure> {
    let prepared = Prepared::global(context, context.user_settings()?);
    let location = Location::Global {
        state: context.dirs.state.clone(),
    };
    let render = RenderContext::Install(InstallScope::Global);
    let configured = produced(&prepared, &[], &render)?;
    let present: BTreeSet<PathBuf> = install::homes(&context.env)
        .into_iter()
        .map(|(_, home)| home.as_path().to_owned())
        .filter(|home| home.is_dir())
        .collect();
    let tables = prepared.config.install();
    let targets = install::targets(
        tables,
        &context.env,
        TargetScope::Global(&present),
        &configured,
    )
    .map_err(|error| Failure::chain(&error))?;
    uninstall_disabled(context, &prepared, tables, &location)?;
    if targets.is_empty() && explicit {
        println!(
            "Nothing to install: no harness the user config names, else no preset, is found on this machine"
        );
    }
    let roots = Roots {
        project: None,
        home: abs(context.env.home().to_owned())?,
    };
    for target in targets {
        if !selected.is_empty() && !selected.contains(&target.harness) {
            continue;
        }
        if let Err(failure) = harness(
            context, &prepared, &target, &render, &location, &roots, force,
        ) {
            let failure = Failure::new(format!("install {}: {failure}", target.harness));
            if explicit || target.explicit {
                return Err(failure);
            }
            eprintln!("henia: {} not installed: {failure}", target.harness);
        }
    }
    Ok(Ended::Done)
}

/// Builds `target`'s harness for `render` and installs it.
fn harness(
    context: &Context,
    prepared: &Prepared,
    target: &HarnessTarget,
    render: &RenderContext,
    location: &Location,
    roots: &Roots,
    force: bool,
) -> Result<(), Failure> {
    let selected = [target.harness.clone()];
    let Some((build, config)) = prepared.harnesses(&selected, render)?.pop() else {
        return Ok(());
    };
    crate::build::warn([&build], None);
    crate::build::failed([&build])?;
    let build = crate::build::resolved(
        context,
        prepared,
        build,
        &config,
        roots.project.as_ref().map(AbsDir::as_path),
    );
    let schemas = Schemas::pinned();
    let request = Request {
        config: &config,
        build: &build,
        library: &prepared.library,
        location: location.clone(),
        target: target.dir.clone(),
        roots: roots.clone(),
        force: if force {
            meros::Force::On
        } else {
            meros::Force::Off
        },
        trigger: Trigger::Explicit,
        schemas: &schemas,
    };
    match install::install(&context.host, &request).map_err(|error| Failure::chain(&error))? {
        InstallOutcome::Installed(report) => {
            print_report(&target.harness, &target.dir, &report);
            Ok(())
        }
        InstallOutcome::Conflicts(report) => {
            let conflicts = conflicts(&report);
            if !conflicts.is_empty() {
                print_migrations(&report);
                return Err(Failure::new(format!(
                    "{}: not installed by henia or edited since: {}; edit the Henia config to match, move the files away, or pass --force",
                    target.harness,
                    conflicts.join("; ")
                )));
            }
            print_report(&target.harness, &target.dir, &report);
            let refused: Vec<String> = report
                .refused()
                .iter()
                .map(|(file, cause)| {
                    format!("{}: {}", file.as_path().display(), Failure::chain(cause))
                })
                .collect();
            Err(Failure::new(refused.join("; ")))
        }
        InstallOutcome::Uninstalled { .. } | InstallOutcome::NothingToInstall(_) => Ok(()),
    }
}

/// Removes what henia installed for each harness `tables` disable, as its
/// build configures it, else as its embedded preset does.
fn uninstall_disabled(
    context: &Context,
    prepared: &Prepared,
    tables: &BTreeMap<HarnessName, InstallTarget>,
    location: &Location,
) -> Result<(), Failure> {
    let disabled: Vec<&HarnessName> = tables
        .iter()
        .filter(|(_, target)| matches!(target, InstallTarget::Disabled))
        .map(|(name, _)| name)
        .collect();
    if disabled.is_empty() {
        return Ok(());
    }
    let configs = prepared.configs()?;
    for name in disabled {
        let config = match configs.iter().find(|config| config.name() == name) {
            Some(config) => config.clone(),
            None => preset(prepared, name)?,
        };
        let removed = install::uninstall(&context.host, &config, location).map_err(|error| {
            Failure::new(format!("uninstall {name}: {}", Failure::chain(&error)))
        })?;
        if let InstallOutcome::Uninstalled { removed } = removed
            && removed > 0
        {
            println!("Removed {removed} file(s) henia installed for {name}");
        }
    }
    Ok(())
}

/// The harness `name` as its embedded preset profile configures it.
fn preset(prepared: &Prepared, name: &HarnessName) -> Result<HarnessConfig, Failure> {
    let table = HarnessTable {
        profile: Some(name.to_string()),
        ..HarnessTable::default()
    };
    HarnessConfig::try_from((
        name.clone(),
        table,
        &prepared.layers,
        &BTreeSet::new(),
        prepared.config.artifacts(),
    ))
    .map_err(|errors| Failure::joined(&errors))
}

/// The `selected` harnesses whose build for `render` holds a file.
fn produced(
    prepared: &Prepared,
    selected: &[HarnessName],
    render: &RenderContext,
) -> Result<BTreeSet<HarnessName>, Failure> {
    let builds = prepared.build(selected, render)?;
    crate::build::failed(&builds)?;
    Ok(builds
        .into_iter()
        .filter(|build| !build.files().is_empty())
        .map(|build| build.harness().clone())
        .collect())
}

fn abs(dir: PathBuf) -> Result<AbsDir, Failure> {
    AbsDir::try_from(dir).map_err(|error| Failure::chain(&error))
}

/// The files and units a conflicting install did not write, as henia-go
/// names them.
fn conflicts(report: &Report) -> Vec<String> {
    let files = report
        .files()
        .iter()
        .filter(|(_, outcome)| matches!(outcome, FileOutcome::Conflict(_)))
        .map(|(file, _)| file.as_path().display().to_string());
    let units = report.units().iter().filter_map(|(file, units)| {
        let conflicting: Vec<&str> = units
            .iter()
            .filter(|(_, outcome)| matches!(outcome, meros::Outcome::Conflict(_)))
            .map(|(unit, _)| unit.as_str())
            .collect();
        (!conflicting.is_empty()).then(|| {
            format!(
                "{}: {} not installed by henia or edited since",
                file.as_path().display(),
                conflicting.join(", ")
            )
        })
    });
    files.chain(units).collect()
}

/// The install's outcomes henia-go had no text for, one per line, then
/// its summary.
fn print_report(harness: &HarnessName, target: &AbsDir, report: &Report) {
    print_migrations(report);
    let (mut written, mut removed) = (0, 0);
    for (file, outcome) in report.files() {
        let file = file.as_path().display();
        match outcome {
            FileOutcome::Written | FileOutcome::Unchanged => written += 1,
            FileOutcome::Removed => removed += 1,
            FileOutcome::KeptEdited => println!("{file}: kept, edited since henia installed it"),
            FileOutcome::Forced(_) => {
                written += 1;
                println!("{file}: forced");
            }
            FileOutcome::Conflict(_) => {}
        }
    }
    for (file, units) in report.units() {
        let file = file.as_path().display();
        for (unit, outcome) in units {
            match outcome {
                meros::Outcome::Forced(_) => println!("{file}: {} forced", unit.as_str()),
                meros::Outcome::Released => {
                    println!("{file}: {} released; the value stays", unit.as_str());
                }
                _ => {}
            }
        }
    }
    for warning in report.warnings() {
        eprintln!("Warning: {harness}: {warning}");
    }
    let target = target.as_path().display();
    if removed > 0 {
        println!("Installed {written} file(s) for {harness} into {target}, removed {removed}");
    } else {
        println!("Installed {written} file(s) for {harness} into {target}");
    }
    if !report.units().is_empty() {
        let files: Vec<String> = report
            .units()
            .keys()
            .map(|file| file.as_path().display().to_string())
            .collect();
        println!("Merged config for {harness} into {}", files.join(", "));
    }
}

/// The henia-go install records the install migrated, one per line.
fn print_migrations(report: &Report) {
    for (file, migration) in report.migrated() {
        let file = file.as_path().display();
        println!("Migrated the henia-go units of {file}");
        for unit in migration.user_owned() {
            println!("{file}: {} is user-owned", unit.as_str());
        }
    }
}
