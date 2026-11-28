mod cli;
mod migrate;
mod records;
mod units;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use meros::Force;
use serde_json::Value;

use super::{
    AbsDir, FileOutcome, InstallError, InstallOutcome, Location, Report, Request, Roots, Trigger,
    install,
};
use crate::artifact::Source;
use crate::build::{self, HarnessBuild, InstallScope, RenderContext};
use crate::component::{self, Declaration};
use crate::config::{Config, Environment, Layer, LayerOrigin, merge};
use crate::host::System;
use crate::library::{self, Library, Package, PackageSettings, Tier};
use crate::name::{PackageName, Revision12};
use crate::profile::{Extensions, HarnessConfig, ProfileLayers, Schemas};

const CLAUDE_SCHEMA: &str = "https://www.schemastore.org/claude-code-settings.json";

fn parsed<T: std::str::FromStr>(text: &str) -> T
where
    T::Err: std::fmt::Display,
{
    text.parse()
        .unwrap_or_else(|error| panic!("{text:?} parses: {error}"))
}

/// The lowercase hex sha256 of `bytes`.
fn sha256(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    sha2::Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

/// henia-go's `build.Digest`: the first 12 hex characters of the sha256.
fn digest(text: &str) -> Revision12 {
    parsed(&sha256(text.as_bytes())[..12])
}

/// henia-go's parked-set key of `target`: hex of the first 6 sha256 bytes.
fn parked_key(target: &Path) -> String {
    sha256(target.as_os_str().as_encoded_bytes())[..12].to_owned()
}

fn abs(path: &Path) -> AbsDir {
    AbsDir::try_from(path.to_owned())
        .unwrap_or_else(|error| panic!("{} is absolute: {error}", path.display()))
}

static SCRATCH: AtomicUsize = AtomicUsize::new(0);

/// A directory below the system temp directory, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "henia-install-{}-{}",
            std::process::id(),
            SCRATCH.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap_or_else(|error| panic!("{dir:?}: {error}"));
        Self(
            dir.canonicalize()
                .unwrap_or_else(|error| panic!("{dir:?}: {error}")),
        )
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Whether installs go into a project or the user's harness homes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scope {
    Project,
    Global,
}

/// A scratch tree: the project at `p`, the home at `home`, henia's state
/// directory at `state/henia` and the user config at `config/henia`.
struct Fixture {
    scratch: Scratch,
    scope: Scope,
}

/// One install of a harness.
struct Run<'a> {
    harness: &'a str,
    target: PathBuf,
    config: &'a Config,
    library: &'a Library,
    force: Force,
    trigger: Trigger,
    schemas: Schemas,
}

impl Fixture {
    fn project() -> Self {
        Self {
            scratch: Scratch::new(),
            scope: Scope::Project,
        }
    }

    fn global() -> Self {
        Self {
            scratch: Scratch::new(),
            scope: Scope::Global,
        }
    }

    /// `rel` below the scratch tree.
    fn at(&self, rel: &str) -> PathBuf {
        self.scratch.0.join(rel)
    }

    fn root(&self) -> PathBuf {
        self.at("p")
    }

    fn home(&self) -> PathBuf {
        self.at("home")
    }

    fn state(&self) -> PathBuf {
        self.at("state/henia")
    }

    fn location(&self) -> Location {
        match self.scope {
            Scope::Project => Location::Project { root: self.root() },
            Scope::Global => Location::Global {
                state: self.state(),
            },
        }
    }

    /// The install record file `name`, where henia-go keeps it.
    fn record(&self, name: &str) -> PathBuf {
        match self.scope {
            Scope::Project => self.root().join(".henia/state/install").join(name),
            Scope::Global => self.state().join("install").join(name),
        }
    }

    fn write(&self, rel: &str, text: &str) -> PathBuf {
        let path = self.at(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap_or_else(|error| panic!("{parent:?}: {error}"));
        }
        std::fs::write(&path, text).unwrap_or_else(|error| panic!("{path:?}: {error}"));
        path
    }

    fn read(&self, rel: &str) -> String {
        let path = self.at(rel);
        std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path:?}: {error}"))
    }

    fn json(&self, rel: &str) -> Value {
        serde_json::from_str(&self.read(rel))
            .unwrap_or_else(|error| panic!("{rel} is JSON: {error}"))
    }

    /// Rewrites the JSON file `rel` as a user would.
    fn edit(&self, rel: &str, change: impl FnOnce(&mut Value)) {
        let mut doc = self.json(rel);
        change(&mut doc);
        let text = serde_json::to_string_pretty(&doc)
            .unwrap_or_else(|error| panic!("{rel} encodes: {error}"));
        self.write(rel, &text);
    }

    fn exists(&self, rel: &str) -> bool {
        std::fs::symlink_metadata(self.at(rel)).is_ok()
    }

    /// The layer `text` from the project or the user henia.toml.
    fn layer(&self, text: &str) -> Layer {
        let origin = match self.scope {
            Scope::Project => LayerOrigin::Project(self.root().join("henia.toml")),
            Scope::Global => LayerOrigin::User(self.at("config/henia/henia.toml")),
        };
        layer(origin, text)
    }

    /// The henia.toml of the package `name`.
    fn package_layer(&self, name: &str, text: &str) -> Layer {
        layer(
            LayerOrigin::Package(parsed(name), self.at(&format!("{name}/henia.toml"))),
            text,
        )
    }

    /// The embedded defaults, then `layers`.
    fn config_layers(&self, layers: Vec<Layer>) -> Config {
        let layers: Vec<Layer> = std::iter::once(Layer::defaults()).chain(layers).collect();
        merge(
            &layers,
            &Environment::new(self.home(), BTreeMap::new()),
            &Extensions::embedded(),
        )
        .unwrap_or_else(|problems| {
            panic!(
                "layers merge: {:#?}",
                problems.iter().map(ToString::to_string).collect::<Vec<_>>()
            )
        })
    }

    /// The embedded defaults, then the project or user henia.toml `text`.
    fn config(&self, text: &str) -> Config {
        self.config_layers(vec![self.layer(text)])
    }

    /// The project package, or the global package `tropos`, holding
    /// `skills`.
    fn package(&self, skills: &[&str]) -> (Package, Vec<Source>) {
        match self.scope {
            Scope::Project => package(
                "project",
                Tier::Project,
                &self.root().join(".henia"),
                skills,
            ),
            Scope::Global => package("tropos", Tier::Global, &self.at("tropos"), skills),
        }
    }

    fn library(&self, skills: &[&str]) -> Library {
        library::open(vec![self.package(skills)])
    }

    fn context(&self, target: &Path) -> RenderContext {
        RenderContext::Install(match self.scope {
            Scope::Project => InstallScope::Project {
                dir: target
                    .strip_prefix(self.root())
                    .unwrap_or(target)
                    .to_owned(),
            },
            Scope::Global => InstallScope::Global,
        })
    }

    fn roots(&self) -> Roots {
        Roots {
            project: (self.scope == Scope::Project).then(|| abs(&self.root())),
            home: abs(&self.home()),
        }
    }

    fn run(&self, run: &Run<'_>) -> Result<InstallOutcome, InstallError> {
        let config = harness_config(run.config, run.harness);
        let build = harness_build(
            run.library,
            run.config,
            run.harness,
            self.context(&run.target),
        );
        install(
            &System,
            &Request {
                config: &config,
                build: &build,
                library: run.library,
                location: self.location(),
                target: abs(&run.target),
                roots: self.roots(),
                force: run.force,
                trigger: run.trigger,
                schemas: &run.schemas,
            },
        )
    }

    /// Installs `harness` into `target`, below the scratch tree.
    fn install(
        &self,
        harness: &str,
        target: &str,
        config: &Config,
        library: &Library,
        force: Force,
    ) -> InstallOutcome {
        self.run(&Run {
            harness,
            target: self.at(target),
            config,
            library,
            force,
            trigger: Trigger::Explicit,
            schemas: Schemas::pinned(),
        })
        .unwrap_or_else(|error| panic!("{harness} installs into {target}: {error}"))
    }
}

fn layer(origin: LayerOrigin, text: &str) -> Layer {
    Layer::parse(origin, text).unwrap_or_else(|problems| panic!("{text:?} parses: {problems:#?}"))
}

fn skill_md(name: &str) -> String {
    format!("---\nname: {name}\ndescription: The {name} skill.\n---\n\n# {name}\n")
}

/// The package `name` of `tier` at `root` holding `skills`.
fn package(name: &str, tier: Tier, root: &Path, skills: &[&str]) -> (Package, Vec<Source>) {
    (
        Package::new(
            parsed::<PackageName>(name),
            tier,
            root.to_owned(),
            PackageSettings::Unconfigured,
        ),
        skills
            .iter()
            .map(|skill| {
                Source::new(
                    root.join(format!("skills/{skill}/SKILL.md")),
                    skill_md(skill),
                )
            })
            .collect(),
    )
}

fn declarations() -> Vec<Declaration> {
    let (declarations, problems) = component::load(&System, None, None);
    assert!(problems.is_empty(), "built-ins load: {problems:?}");
    declarations
}

fn harness_config(config: &Config, harness: &str) -> HarnessConfig {
    let name = parsed(harness);
    let table = config
        .harnesses()
        .tables()
        .get(&name)
        .unwrap_or_else(|| panic!("{harness} is configured"))
        .clone();
    let none = BTreeSet::new();
    let user_files = config.harnesses().user_files().get(&name).unwrap_or(&none);
    HarnessConfig::try_from((
        name,
        table,
        &ProfileLayers::default(),
        user_files,
        config.artifacts(),
    ))
    .unwrap_or_else(|errors| panic!("harness {harness} parses: {errors:?}"))
}

fn harness_build(
    library: &Library,
    config: &Config,
    harness: &str,
    context: RenderContext,
) -> HarnessBuild {
    build::build(
        library,
        config,
        &ProfileLayers::default(),
        &declarations(),
        context,
    )
    .unwrap_or_else(|error| panic!("the build succeeds: {error}"))
    .into_iter()
    .find(|build| build.harness().as_str() == harness)
    .unwrap_or_else(|| panic!("{harness} builds"))
}

/// The report of an install that installed everything.
fn installed(outcome: &InstallOutcome) -> &Report {
    match outcome {
        InstallOutcome::Installed(report) => report,
        other => panic!("installs without conflicts: {other:?}"),
    }
}

/// The report of an install that met conflicts.
fn conflicted(outcome: &InstallOutcome) -> &Report {
    match outcome {
        InstallOutcome::Conflicts(report) => report,
        other => panic!("meets conflicts: {other:?}"),
    }
}

/// What the install did to the whole file `path`.
fn file_outcome(report: &Report, path: &Path) -> Option<FileOutcome> {
    report
        .files()
        .iter()
        .find(|(file, _)| file.as_path() == path)
        .map(|(_, outcome)| *outcome)
}

/// The outcome of each unit of the config file `path`, by unit key.
fn unit_outcomes(report: &Report, path: &Path) -> BTreeMap<String, meros::Outcome> {
    report
        .units()
        .iter()
        .find(|(file, _)| file.as_path() == path)
        .map(|(_, units)| {
            units
                .iter()
                .map(|(key, outcome)| (key.as_str().to_owned(), outcome.clone()))
                .collect()
        })
        .unwrap_or_default()
}

/// The keys of the units of `path` that conflict.
fn conflicts(report: &Report, path: &Path) -> BTreeSet<String> {
    unit_outcomes(report, path)
        .into_iter()
        .filter(|(_, outcome)| matches!(outcome, meros::Outcome::Conflict(_)))
        .map(|(key, _)| key)
        .collect()
}

fn names(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// A henia-go install manifest: `target`, `files` and, when any,
/// `revisions`, as `json.MarshalIndent(record, "", "  ")` writes it.
fn go_manifest(target: &Path, files: &[(&str, &str)], revisions: &[(&str, &str)]) -> String {
    let string = |text: &str| serde_json::to_string(text).unwrap_or_else(|_| unreachable!());
    let map = |entries: &[(&str, &str)]| {
        if entries.is_empty() {
            return "{}".to_owned();
        }
        let lines: Vec<String> = entries
            .iter()
            .map(|(key, value)| format!("    {}: {}", string(key), string(value)))
            .collect();
        format!("{{\n{}\n  }}", lines.join(",\n"))
    };
    let mut text = format!(
        "{{\n  \"target\": {},\n  \"files\": {}",
        string(&target.to_string_lossy()),
        map(files)
    );
    if !revisions.is_empty() {
        let _ = write!(text, ",\n  \"revisions\": {}", map(revisions));
    }
    text.push_str("\n}");
    text
}
