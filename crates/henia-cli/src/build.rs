//! `build`: compile local canonical artifacts for the configured harnesses.

use std::path::{Path, PathBuf};

use henia::build::{self, DocumentOutcome, HarnessBuild, RenderContext};
use henia::component::{Declaration, Diagnostic};
use henia::config::{Config, Layer, LayerOrigin, wire};
use henia::host::{Host as _, HostError};
use henia::library::{self, Library, PackageConfig};
use henia::name::HarnessName;
use henia::profile::{HarnessConfig, ProfileLayers};
use henia::runtime::{Answers, Caller, Reading};

use crate::exit::Ended;
use crate::failure::{Failure, io_message};
use crate::load::Context;

#[derive(Debug, clap::Args)]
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

pub(crate) fn run(args: &Args, config: Option<&Path>) -> Result<Ended, Failure> {
    let cwd = std::env::current_dir().map_err(|error| Failure::new(error.to_string()))?;
    let source = args.source.clone().unwrap_or_else(|| project_source(&cwd));
    match std::fs::metadata(&source) {
        Err(error) => {
            return Err(Failure::new(format!(
                "source: stat {}: {}",
                source.display(),
                io_message(&error)
            )));
        }
        Ok(metadata) if !metadata.is_dir() => {
            return Err(Failure::new(
                "source must be a directory containing skills, commands or agents",
            ));
        }
        Ok(_) => {}
    }
    let given = source.clone();
    let source = std::path::absolute(&source).unwrap_or(source);
    let project = match source.parent() {
        Some(parent) if source.file_name().is_some_and(|name| name == ".henia") => parent,
        _ => &source,
    };
    let context = Context::new(Some(project))?;
    let (path, required) = match config {
        Some(path) => (
            std::path::absolute(path).unwrap_or_else(|_| path.to_owned()),
            true,
        ),
        None => source_config(&context, &cwd)?,
    };
    let context = context.configured_by(&path);
    let mut extra = Vec::new();
    if args.output.is_some() || args.clean {
        let table = wire::HeniaToml {
            build: Some(wire::BuildToml {
                output: args
                    .output
                    .as_ref()
                    .map(|output| output.to_string_lossy().into_owned()),
                clean: args.clean.then_some(true),
                ..wire::BuildToml::default()
            }),
            ..wire::HeniaToml::default()
        };
        extra.push(Layer::new(LayerOrigin::Defaults, table));
    }
    let prepared = Prepared::load(&context, &source, &path, required, &extra)?;
    let builds = prepared.harnesses(&args.harnesses, &RenderContext::Build)?;
    warn(
        builds.iter().map(|(build, _)| build),
        Some((&source, &given)),
    );
    let builds: Vec<HarnessBuild> = builds
        .into_iter()
        .map(|(build, config)| resolved(&context, &prepared, build, &config, Some(&source)))
        .collect();
    let published = build::publish(
        &context.host,
        &prepared.library,
        &prepared.config,
        &prepared.layers,
        &builds,
    )
    .map_err(|error| Failure::chain(&error))?;
    if !published.write_errors.is_empty() {
        let errors: Vec<String> = published
            .write_errors
            .iter()
            .map(|(path, error)| format!("{}: {error}", path.display()))
            .collect();
        return Err(Failure::joined(&errors));
    }
    let destination = args
        .output
        .clone()
        .unwrap_or_else(|| prepared.config.build().output().as_path().to_owned());
    let absolute = std::path::absolute(&destination).unwrap_or_else(|_| destination.clone());
    if let Some(dir) = absolute
        .ancestors()
        .find(|dir| dir.file_name().is_some_and(|name| name == ".henia"))
    {
        context
            .host
            .ensure_gitignore(dir)
            .map_err(|error| Failure::chain(&error))?;
    }
    failed(&builds)?;
    let built: usize = published.written.values().sum();
    if built == 0 && builds.iter().all(|build| build.files().is_empty()) {
        return Err(Failure::new("no artifacts found for selected harnesses"));
    }
    println!("Built {built} artifact(s) in {}", destination.display());
    Ok(Ended::Done)
}

/// What a build renders: the library of the source and its packages, the
/// merged config, the profile layers and the project's components.
pub(crate) struct Prepared {
    pub(crate) library: Library,
    pub(crate) config: Config,
    pub(crate) layers: ProfileLayers,
    declarations: Vec<Declaration>,
    removed: Vec<Diagnostic>,
    consumer: Option<PackageConfig>,
}

impl Prepared {
    /// The build of `source` with the config at `path`, `extra` layered
    /// last; the project's packages synced first when its store lacks one.
    pub(crate) fn load(
        context: &Context,
        source: &Path,
        path: &Path,
        required: bool,
        extra: &[Layer],
    ) -> Result<Self, Failure> {
        crate::packages::ensure(context)?;
        let loaded = context.config(path, required, extra)?;
        let mut packages = vec![context.project_package(source.to_owned(), path)];
        packages.extend(context.packages(&[]));
        Ok(Self {
            library: library::open(packages),
            config: loaded.config,
            layers: context.profile_layers(&[]),
            declarations: context.declarations(),
            removed: context.component_diagnostics(),
            consumer: None,
        })
    }

    /// The global packages with the user's `config`.
    pub(crate) fn global(context: &Context, config: Config) -> Self {
        Self {
            library: library::open(context.global_packages()),
            consumer: Some(context.user_consumer(config.clone())),
            config,
            layers: context.global_profile_layers(),
            declarations: henia::component::load(&context.host, None, Some(&context.dirs.config)).0,
            removed: Vec::new(),
        }
    }

    /// The builds of the `selected` harnesses, every one when none is, for
    /// `render`.
    ///
    /// # Errors
    ///
    /// When the project holds removed composition, no harness is
    /// configured, a harness table does not parse or a selected harness is
    /// unknown.
    pub(crate) fn build(
        &self,
        selected: &[HarnessName],
        render: &RenderContext,
    ) -> Result<Vec<HarnessBuild>, Failure> {
        Ok(self
            .harnesses(selected, render)?
            .into_iter()
            .map(|(build, _)| build)
            .collect())
    }

    /// [`Self::build`] with each build's harness config.
    pub(crate) fn harnesses(
        &self,
        selected: &[HarnessName],
        render: &RenderContext,
    ) -> Result<Vec<(HarnessBuild, HarnessConfig)>, Failure> {
        if !self.removed.is_empty() {
            return Err(Failure::joined(&self.removed));
        }
        let configs = self.configs()?;
        let builds = build::build(
            &self.library,
            &self.config,
            &self.layers,
            &self.declarations,
            render.clone(),
        )
        .map_err(|error| Failure::chain(&error))?;
        if builds.is_empty() {
            return Err(Failure::new("no harnesses configured"));
        }
        if let Some(unknown) = selected
            .iter()
            .find(|name| !builds.iter().any(|build| build.harness() == *name))
        {
            return Err(Failure::new(format!(
                "unknown harness {:?}",
                unknown.as_str()
            )));
        }
        Ok(builds
            .into_iter()
            .zip(configs)
            .filter(|(build, _)| selected.is_empty() || selected.contains(build.harness()))
            .collect())
    }

    /// The config of each harness the config names.
    pub(crate) fn configs(&self) -> Result<Vec<HarnessConfig>, Failure> {
        build::harnesses(&self.config, &self.layers).map_err(|error| Failure::chain(&error))
    }
}

/// Prints the warnings of `builds`; with `source`, a warning naming a path
/// under the absolute source names it under the source as given.
pub(crate) fn warn<'a>(
    builds: impl IntoIterator<Item = &'a HarnessBuild>,
    source: Option<(&Path, &Path)>,
) {
    for build in builds {
        for warning in build.warnings() {
            let given = source.and_then(|(absolute, given)| {
                let rest = warning.source()?.strip_prefix(absolute).ok()?;
                let path: PathBuf = given
                    .join(rest)
                    .components()
                    .filter(|part| *part != std::path::Component::CurDir)
                    .collect();
                Some(warning.at(path))
            });
            eprintln!("Warning: {}", given.as_ref().unwrap_or(warning));
        }
    }
}

/// The failed and stopped documents of `builds`, one per line.
///
/// # Errors
///
/// When a document failed or stopped.
pub(crate) fn failed<'a>(
    builds: impl IntoIterator<Item = &'a HarnessBuild>,
) -> Result<(), Failure> {
    let failures: Vec<String> = builds
        .into_iter()
        .flat_map(|build| {
            build
                .failures()
                .iter()
                .filter_map(|(id, outcome)| failure(outcome, build.transform(id)))
        })
        .collect();
    if failures.is_empty() {
        Ok(())
    } else {
        Err(Failure::joined(&failures))
    }
}

/// `build` with henia's own preloads in its Markdown support files, read
/// from below `root`, answered for its harness over the library the
/// project's runtime commands read, the global packages' without a project.
pub(crate) fn resolved(
    context: &Context,
    prepared: &Prepared,
    build: HarnessBuild,
    config: &HarnessConfig,
    root: Option<&Path>,
) -> HarnessBuild {
    let runtime;
    let library = match root {
        Some(_) => {
            runtime = context.library(&[]);
            &runtime
        }
        None => &prepared.library,
    };
    let caller = Caller::Harness(build.harness().clone());
    let answers = Answers::new(Reading {
        library,
        caller: &caller,
        layers: &prepared.layers,
        declarations: &prepared.declarations,
        consumer: prepared
            .consumer
            .as_ref()
            .or_else(|| henia::runtime::consumer(library)),
    });
    build.resolve_support(&context.host, root, config, &prepared.library, |text| {
        crate::runtime::expand_own(&answers, text)
    })
}

/// The text of a failed or stopped document, after the `transform` it
/// failed in.
fn failure(outcome: &DocumentOutcome, transform: Option<&str>) -> Option<String> {
    let text = match outcome {
        DocumentOutcome::Rendered(_) => return None,
        DocumentOutcome::Stopped(stopped) => Failure::joined(stopped.as_slice()).to_string(),
        DocumentOutcome::Failed { error, canonical } => {
            let message = error.to_string();
            if transform.is_some() || message.starts_with(canonical.as_str()) {
                message
            } else {
                format!("{canonical}: {message}")
            }
        }
    };
    Some(match transform {
        Some(transform) => format!("{transform}: {text}"),
        None => text,
    })
}

/// The directory a project builds: its `.henia` when that holds skills,
/// commands or agents and the project directory does not.
pub(crate) fn project_source(project: &Path) -> PathBuf {
    let dir = project.join(".henia");
    if holds_artifacts(&dir) && !holds_artifacts(project) {
        dir
    } else {
        project.to_owned()
    }
}

fn holds_artifacts(dir: &Path) -> bool {
    ["skills", "commands", "agents"]
        .iter()
        .any(|kind| dir.join(kind).is_dir())
}

/// The config a build without `--config` reads: the project's, else the
/// working directory's, else none.
fn source_config(context: &Context, cwd: &Path) -> Result<(PathBuf, bool), Failure> {
    for dir in [context.project.as_path(), cwd] {
        match context.host.find_config(dir) {
            Ok(path) => return Ok((path, true)),
            Err(HostError::Io { .. }) => {}
            Err(error) => return Err(Failure::chain(&error)),
        }
    }
    Ok((cwd.join("henia.toml"), false))
}
