//! `lint` and `lint test`: findings and the examples of every lint module.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use henia::artifact::Source;
use henia::build::{self, RenderContext};
use henia::config::{ArtifactKind, Layer, LayerOrigin, wire::HeniaToml};
use henia::host::{Host as _, System};
use henia::library::{self, Package, PackageManifest, PackageSettings, Tier};
use henia::lint::{
    self, LintOutcome, ModelSource, Module, RuleSet, SemanticLint, SemanticModel, wire::FindingJson,
};
use henia::name::{PackageName, RuleId, SlotName};
use henia::profile::ProfileLayers;

use crate::exit::{Ended, FailOn};
use crate::failure::{Failure, io_message};
use crate::load::{Context, Loaded, package_name};
use crate::runtime::json;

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

/// The lint view's harness renders build every document kind but config,
/// which lint renders itself.
const VIEW_ARTIFACTS: &str = "artifacts = [\"skills\", \"commands\", \"agents\"]\n";

/// The project and its henia.toml, `config` when given.
fn project(config: Option<&Path>) -> Result<(Context, PathBuf), Failure> {
    let context = Context::new(None)?;
    let path = match config {
        Some(path) => path.to_owned(),
        None => context.config_path()?,
    };
    Ok((context.configured_by(&path), path))
}

pub(crate) fn run(args: &Args, config: Option<&Path>) -> Result<Ended, Failure> {
    let fail_on = if args.strict {
        FailOn::Findings
    } else {
        FailOn::Errors
    };
    let (context, path) = project(config)?;
    let disabled = disable_layer(&args.disable)?;
    let loaded = context.config(&path, config.is_some(), &disabled)?;
    let external_slots = check_manifest(&context, &path)?;
    let others = context.packages(&[]);
    let modules = modules(&context)?;
    let rules =
        RuleSet::new(modules, loaded.config.lint()).map_err(|error| Failure::chain(&error))?;
    if let Some(Command::Test) = args.command {
        return test(&rules);
    }
    let paths = if args.paths.is_empty() {
        let contents = package_contents(&context.project, &loaded);
        if contents.is_empty() {
            return Err(Failure::new(
                "no package contents to lint: no skills, commands or agents under the project or its .henia; pass the paths to lint",
            ));
        }
        contents
    } else {
        args.paths.clone()
    };
    let files = collect(&context, &paths)?;
    if files.is_empty() {
        return Err(Failure::new(
            "no skills, commands, agents or skill resources found",
        ));
    }
    let view = View::of(&files, &context.project);
    let documents = view.documents(&context, &files)?;
    let instructions = view.instructions(
        &files,
        &crate::load::support_sources(&context.project, &loaded.config).collect(),
    );
    let mut packages = view.packages(&context);
    packages.extend(others);
    let library = library::open(packages);
    let mut extra = disabled;
    extra.push(
        Layer::parse(LayerOrigin::Defaults, VIEW_ARTIFACTS)
            .map_err(|problems| Failure::joined(&problems))?,
    );
    let build_config = context.config(&path, config.is_some(), &extra)?.config;
    let declarations = context.declarations();
    let profiles = context.profile_layers(&[]);
    let builds = build::build(
        &library.distinct(),
        &build_config,
        &profiles,
        &declarations,
        RenderContext::Build,
    )
    .map_err(|error| Failure::chain(&error))?;
    let env = lint::LintEnv::new(SystemTime::now(), model(&context, &loaded)?, profiles)
        .with_documents(documents)
        .with_load_diagnostics(context.component_diagnostics())
        .with_exists(|path| System.canonicalize(path).is_ok())
        .with_instructions(instructions)
        .with_fills(external_slots);
    let outcome = lint::lint(
        &library,
        &loaded.config,
        &loaded.texts,
        &declarations,
        &builds,
        &rules,
        &env,
    )
    .map_err(|error| Failure::chain(&error))?;
    let findings: Vec<FindingJson> = match &outcome {
        LintOutcome::Clean => Vec::new(),
        LintOutcome::Findings(found) => found
            .iter()
            .map(|finding| view.located(FindingJson::from(finding), &context.project))
            .collect(),
    };
    match args.format {
        Format::Json if findings.is_empty() => println!("null"),
        Format::Json => println!("{}", json(&findings)?),
        Format::Text => {
            for finding in &findings {
                print!("{}", text(finding));
            }
        }
    }
    if let LintOutcome::Findings(found) = &outcome
        && fail_on.fails(found.iter().map(lint::Finding::severity))
    {
        eprintln!("Error: lint found {} diagnostic(s)", findings.len());
    }
    Ok(Ended::Lint { outcome, fail_on })
}

/// `lint test`: every example of every module.
fn test(rules: &RuleSet) -> Result<Ended, Failure> {
    let failures = lint::test(rules).map_err(|error| Failure::chain(&error))?;
    let count = lint::checks(rules);
    for failure in &failures {
        println!("{failure}");
    }
    if failures.is_empty() {
        println!("{count} lint examples passed");
        return Ok(Ended::Done);
    }
    eprintln!("Error: {} of {count} lint examples failed", failures.len());
    Ok(Ended::CheckFailed)
}

/// The layer that disables the `--disable` rules.
fn disable_layer(rules: &[RuleId]) -> Result<Vec<Layer>, Failure> {
    if rules.is_empty() {
        return Ok(Vec::new());
    }
    let quoted: Vec<String> = rules
        .iter()
        .map(|rule| format!("{:?}", rule.as_str()))
        .collect();
    let text = format!("[lint]\ndisable = [{}]\n", quoted.join(", "));
    Ok(vec![
        Layer::parse(LayerOrigin::Defaults, &text)
            .map_err(|problems| Failure::joined(&problems))?,
    ])
}

/// The slots the project's own `[package]` manifest at `path` fills, once
/// it has no problem: an offered file or profile that does not exist, an
/// offered profile that declares `[config]` or takes a preset's name, or a
/// `requires` entry outside `[dependencies]`.
fn check_manifest(context: &Context, path: &Path) -> Result<BTreeSet<SlotName>, Failure> {
    let Some(text) = context.text(path)? else {
        return Ok(BTreeSet::new());
    };
    let table: HeniaToml =
        toml::from_str(&text).map_err(|error| Failure::new(error.to_string()))?;
    if table.package.is_none() {
        return Ok(BTreeSet::new());
    }
    let layer = Layer::parse(LayerOrigin::Project(path.to_owned()), &text)
        .map_err(|problems| Failure::joined(&problems))?;
    let manifest = PackageManifest::parse(path.to_owned(), &layer)
        .map_err(|problems| Failure::joined(&problems))?;
    let root = library::project_root(path.parent().unwrap_or(&context.project));
    let mut problems = Vec::new();
    for file in manifest.files() {
        let offered = root.join(file);
        let exists = match file.strip_suffix('/') {
            Some(_) => offered.is_dir(),
            None => offered.is_file(),
        };
        if !exists {
            problems.push(format!("[package] files: {file} does not exist"));
        }
    }
    let presets = ProfileLayers::default();
    for profile in manifest.profiles() {
        let transform = root
            .join(".henia/harnesses")
            .join(profile.as_str())
            .join("transform.toml");
        if presets.load(profile).is_ok() {
            problems.push(format!(
                "[package] profiles: {profile} is a preset profile and cannot be offered"
            ));
        }
        match context.text(&transform)? {
            None => problems.push(format!(
                "[package] profiles: {profile} has no {}",
                transform.display()
            )),
            Some(text)
                if toml::from_str::<toml::Table>(&text)
                    .is_ok_and(|profile| profile.contains_key("config")) =>
            {
                problems.push(format!(
                    "[package] profiles: {profile} declares [config]; the harness decides its config files"
                ));
            }
            Some(_) => {}
        }
    }
    let declared = table.dependencies.unwrap_or_default();
    for name in manifest.requires() {
        if !declared.contains_key(name.as_str()) {
            problems.push(format!(
                "[package] requires: {name} is not a [dependencies] entry"
            ));
        }
    }
    if problems.is_empty() {
        return Ok(manifest.fills().clone());
    }
    Err(Failure::joined(
        &problems
            .iter()
            .map(|problem| format!("{}: {problem}", path.display()))
            .collect::<Vec<_>>(),
    ))
}

/// The lint modules: each dependency's `.henia/lint` its manifest offers,
/// named after its package, then the user's and the project's.
fn modules(context: &Context) -> Result<Vec<Module>, Failure> {
    let mut dirs: Vec<(PathBuf, Option<String>)> = context
        .dependencies()
        .into_iter()
        .filter_map(|root| {
            let dir = root.file_name()?.to_string_lossy().into_owned();
            let offered = package_name(&dir)
                .is_none_or(|name| context.package_settings(&name, &root).offers_lint());
            offered.then(|| (root.join(".henia").join("lint"), Some(dir)))
        })
        .collect();
    dirs.extend(context.lint_dirs().map(|dir| (dir, None)));
    let mut modules = Vec::new();
    for (dir, prefix) in dirs {
        let mut files = context.host.walk(&dir).unwrap_or_default();
        files.sort();
        for file in files {
            if file.extension() != Some(OsStr::new("md")) {
                continue;
            }
            let Ok(rel) = file.strip_prefix(&dir) else {
                continue;
            };
            let rel = prefix
                .as_ref()
                .map_or_else(|| rel.to_owned(), |prefix| Path::new(prefix).join(rel));
            let bytes = context
                .host
                .read(&file)
                .map_err(|error| Failure::chain(&error))?;
            let module = Module::parse(&rel, &String::from_utf8_lossy(&bytes))
                .map_err(|error| Failure::chain(&error))?
                .read_from(file);
            modules.push(module);
        }
    }
    Ok(modules)
}

/// The semantic model lint compares meaning with, when semantic lint runs.
fn model(context: &Context, loaded: &Loaded) -> Result<Option<SemanticModel>, Failure> {
    let semantic = loaded.config.lint().semantic();
    if semantic.lint() != SemanticLint::Enabled {
        return Ok(None);
    }
    let name = match semantic.model() {
        Some(ModelSource::Local(dir)) => dir.as_path().display().to_string(),
        Some(ModelSource::Hub { repo, .. }) => repo.to_string(),
        None => return Ok(None),
    };
    let cache = henia::similarity::hub_cache(&context.env);
    let Some(dir) = henia::similarity::model_dir(&context.host, None, semantic, &cache)
        .map_err(|error| Failure::chain(&error))?
    else {
        return Ok(None);
    };
    let embed =
        satz::similarity::Model2Vec::load(dir.as_path()).map_err(|error| Failure::chain(&error))?;
    let name = name.parse().map_err(|error| Failure::chain(&error))?;
    Ok(Some(SemanticModel::new(name, Arc::new(embed))))
}

/// What `henia lint` without paths lints: the artifact directories of the
/// project and its `.henia`, and the sources of its harness files.
fn package_contents(project: &Path, loaded: &Loaded) -> Vec<PathBuf> {
    let set = loaded.raw.iter().any(|text| {
        toml::from_str::<HeniaToml>(text).is_ok_and(|table| {
            table.artifacts.is_some()
                || table
                    .harness
                    .iter()
                    .flatten()
                    .any(|(_, harness)| harness.artifacts.is_some())
        })
    });
    let tables = loaded.config.harnesses().tables();
    let kinds: Vec<ArtifactKind> = [
        ArtifactKind::Skills,
        ArtifactKind::Commands,
        ArtifactKind::Agents,
    ]
    .into_iter()
    .filter(|kind| {
        !set || loaded.config.artifacts().contains(*kind)
            || tables.values().any(|table| {
                table
                    .artifacts
                    .iter()
                    .flatten()
                    .any(|named| *named == kind.to_string())
            })
    })
    .collect();
    let mut paths = Vec::new();
    let mut add = |path: PathBuf| {
        if path.exists() && !paths.contains(&path) {
            paths.push(path);
        }
    };
    for root in [project.to_owned(), project.join(".henia")] {
        for kind in &kinds {
            add(root.join(kind.to_string()));
        }
    }
    for source in crate::load::support_sources(project, &loaded.config) {
        add(source);
    }
    paths
}

/// The Markdown files below `paths` lint reads: artifact documents, the
/// files of skill directories and every named file.
fn collect(context: &Context, paths: &[PathBuf]) -> Result<Vec<PathBuf>, Failure> {
    let mut files = BTreeSet::new();
    let mut skills: BTreeMap<PathBuf, bool> = BTreeMap::new();
    for root in paths {
        let root = std::path::absolute(root).unwrap_or_else(|_| root.clone());
        if root
            .file_name()
            .is_some_and(|name| henia::host::SKIPPED_DIRS.iter().any(|dir| name == *dir))
        {
            continue;
        }
        let found = context.host.walk(&root).map_err(|error| match error {
            henia::host::HostError::Io { path, source } => {
                Failure::new(format!("lstat {}: {}", path.display(), io_message(&source)))
            }
            other => Failure::chain(&other),
        })?;
        for path in found {
            let markdown = path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("md"));
            let skipped = path.ancestors().any(|dir| {
                dir.parent().and_then(Path::file_name) == Some(OsStr::new(".henia"))
                    && dir.file_name().is_some_and(|name| {
                        ["build", "cache", "state", "lint"].contains(&name.to_str().unwrap_or(""))
                    })
            });
            if !markdown || skipped {
                continue;
            }
            let keep = path == root
                || library::artifact_kind(&path).is_some()
                || path.parent().is_some_and(|dir| in_skill(dir, &mut skills));
            if keep {
                files.insert(path);
            }
        }
    }
    Ok(files.into_iter().collect())
}

/// Whether `dir` or a directory above it holds a `SKILL.md`.
fn in_skill(dir: &Path, known: &mut BTreeMap<PathBuf, bool>) -> bool {
    if let Some(found) = known.get(dir) {
        return *found;
    }
    let found = dir.join("SKILL.md").is_file()
        || dir.parent().is_some_and(|parent| in_skill(parent, known));
    known.insert(dir.to_owned(), found);
    found
}

/// The project packages lint reads the collected files under the project
/// as: each file in the package layout that makes it a library member, a
/// skill outside a `skills` directory under a stand-in root, its findings
/// mapped back.
struct View {
    /// Each package root's files, by their path in the package.
    roots: BTreeMap<PathBuf, Vec<(PathBuf, PathBuf)>>,
}

/// The directory below a file's parent that stands in for a package root.
const STAND_IN: &str = ".henia-lint";

impl View {
    fn of(files: &[PathBuf], project: &Path) -> Self {
        let mut roots: BTreeMap<PathBuf, Vec<(PathBuf, PathBuf)>> = BTreeMap::new();
        let skill_dirs: BTreeSet<&Path> = files
            .iter()
            .filter(|file| file.file_name() == Some(OsStr::new("SKILL.md")))
            .filter_map(|file| file.parent())
            .collect();
        for file in files.iter().filter(|file| file.starts_with(project)) {
            let skill = file
                .ancestors()
                .skip(1)
                .find(|dir| skill_dirs.contains(dir) || dir.join("SKILL.md").is_file());
            let (root, member) = match skill {
                Some(dir) => {
                    let parent = dir.parent().unwrap_or(dir);
                    let name = dir.file_name().unwrap_or_default();
                    let rel = file.strip_prefix(dir).unwrap_or(file);
                    if parent.file_name() == Some(OsStr::new("skills")) {
                        (parent.parent().unwrap_or(parent).to_owned(), file.clone())
                    } else {
                        let root = parent.join(STAND_IN);
                        let member = root.join("skills").join(name).join(rel);
                        (root, member)
                    }
                }
                None => match library::artifact_kind(file) {
                    Some(kind)
                        if file.parent().and_then(Path::file_name)
                            == Some(OsStr::new(&kind.to_string())) =>
                    {
                        let dir = file.parent().unwrap_or(file);
                        (dir.parent().unwrap_or(dir).to_owned(), file.clone())
                    }
                    _ => continue,
                },
            };
            roots.entry(root).or_default().push((member, file.clone()));
        }
        Self { roots }
    }

    /// Each packaged file's path in its package, by its real path.
    fn members(&self) -> BTreeMap<&Path, &Path> {
        self.roots
            .values()
            .flatten()
            .map(|(member, real)| (real.as_path(), member.as_path()))
            .collect()
    }

    /// The `files` in a skill's directory or among `support`, the sources of
    /// harness files, at the paths [`View::documents`] gives them.
    fn instructions(&self, files: &[PathBuf], support: &BTreeSet<PathBuf>) -> BTreeSet<PathBuf> {
        let members = self.members();
        let mut skills = BTreeMap::new();
        files
            .iter()
            .filter(|file| {
                support.contains(*file)
                    || file.parent().is_some_and(|dir| in_skill(dir, &mut skills))
            })
            .map(|file| {
                members
                    .get(file.as_path())
                    .copied()
                    .unwrap_or(file)
                    .to_owned()
            })
            .collect()
    }

    /// The collected UTF-8 `files`, each library member at its path in its
    /// package.
    ///
    /// # Errors
    ///
    /// When a file cannot be read.
    fn documents(&self, context: &Context, files: &[PathBuf]) -> Result<Vec<Source>, Failure> {
        let members = self.members();
        let mut documents = Vec::new();
        for file in files {
            let bytes = context
                .host
                .read(file)
                .map_err(|error| Failure::chain(&error))?;
            let Ok(text) = String::from_utf8(bytes) else {
                continue;
            };
            let path = members.get(file.as_path()).copied().unwrap_or(file);
            documents.push(Source::new(path.to_owned(), text));
        }
        Ok(documents)
    }

    /// A project package per root, named `project` and `project.<n>`, with
    /// the package files outside its artifact directories that its skills
    /// map as resources.
    fn packages(&self, context: &Context) -> Vec<(Package, Vec<Source>)> {
        self.roots
            .iter()
            .enumerate()
            .filter_map(|(at, (root, files))| {
                let name: PackageName = if at == 0 {
                    "project".parse().ok()?
                } else {
                    format!("project.{at}").parse().ok()?
                };
                let artifacts = ["skills", "commands", "agents"].map(|dir| root.join(dir));
                let resources = if root.ends_with(STAND_IN) {
                    Vec::new()
                } else {
                    context.sources(root)
                };
                let sources = files
                    .iter()
                    .filter_map(|(member, real)| {
                        let text = String::from_utf8(context.host.read(real).ok()?).ok()?;
                        Some(Source::new(member.clone(), text))
                    })
                    .chain(resources.into_iter().filter(|source| {
                        !artifacts.iter().any(|dir| source.path().starts_with(dir))
                    }))
                    .collect();
                Some((
                    Package::new(
                        name,
                        Tier::Project,
                        root.clone(),
                        PackageSettings::Unconfigured,
                    ),
                    sources,
                ))
            })
            .collect()
    }

    /// `finding` at the real paths of its files, relative to `project`
    /// below it.
    fn located(&self, mut finding: FindingJson, project: &Path) -> FindingJson {
        let real: BTreeMap<String, String> = self
            .roots
            .values()
            .flatten()
            .map(|(member, real)| (member.display().to_string(), real.display().to_string()))
            .collect();
        let place = |path: &str| -> String {
            let path = real.get(path).map_or(path, String::as_str);
            Path::new(path)
                .strip_prefix(project)
                .map_or_else(|_| path.to_owned(), |rel| rel.display().to_string())
        };
        finding.path = place(&finding.path);
        for related in finding.related.iter_mut().flatten() {
            related.path = place(&related.path);
        }
        let prefix = format!("{}/", project.display());
        for note in finding.notes.iter_mut().flatten() {
            for (member, path) in &real {
                *note = note.replace(member, path);
            }
            *note = note.replace(&prefix, "");
        }
        finding
    }
}

/// A finding as a text line, its notes below it.
fn text(finding: &FindingJson) -> String {
    let location = if finding.line > 0 {
        format!("{}:{}:{}", finding.path, finding.line, finding.column)
    } else {
        finding.path.clone()
    };
    let message = match &finding.harness {
        Some(harness) => format!("{harness}: {}", finding.message),
        None => finding.message.clone(),
    };
    let mut out = format!(
        "{location}: {} [{}] {message}\n",
        finding.severity, finding.rule
    );
    for note in finding.notes.iter().flatten() {
        let _ = writeln!(out, "  note: {note}");
    }
    out
}
