//! What the read commands work on, read through the host: the project, its
//! config layers, the library of skill packages and the caller.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use henia::artifact::Source;
use henia::component::{self, DeclOrigin, Declaration};
use henia::config::{
    self, ArtifactKind, Config, Environment, Isolation, Layer, LayerOrigin, LocalOf,
    RuntimeSettings, RuntimeSources,
};
use henia::deps::StoreKey;
use henia::host::{Host, HostError, System, wire::Directories};
use henia::install::{InstallRecord, Location, RecordSet};
use henia::library::{
    self, Library, Package, PackageConfig, PackageManifest, PackageSettings, Tier,
};
use henia::lint::LayerSource;
use henia::name::{HarnessName, NonEmpty, PackageName, ProfileName};
use henia::problem::Problem;
use henia::profile::{Extensions, ProfileLayers, wire::HarnessTable};
use henia::runtime::{self, Caller, CallerEnv, InstalledRevisions};

use crate::failure::Failure;

/// The project and the host a command reads them through.
pub(crate) struct Context {
    pub(crate) host: System,
    pub(crate) dirs: Directories,
    pub(crate) env: Environment,
    pub(crate) project: PathBuf,
    /// Whether the project's readers leave out what the user installed or
    /// configured; what a `--global` command reads ignores it.
    isolation: Isolation,
}

impl Context {
    /// The context of the project at `project`, else the git checkout or
    /// directory the command runs in.
    pub(crate) fn new(project: Option<&Path>) -> Result<Self, Failure> {
        let host = System;
        let dirs = host.directories().map_err(|error| Failure::chain(&error))?;
        let home = std::env::home_dir().unwrap_or_default();
        let vars = std::env::vars_os()
            .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
            .collect();
        let project = project.map_or_else(project_root, Path::to_owned);
        let project = std::path::absolute(&project).unwrap_or(project);
        let context = Self {
            host,
            dirs,
            env: Environment::new(home, vars),
            project,
            isolation: Isolation::Shared,
        };
        let path = context.package_config_path();
        Ok(context.configured_by(&path))
    }

    /// The context with the henia.toml at `path` and its `.local` setting
    /// the project's isolation.
    pub(crate) fn configured_by(self, path: &Path) -> Self {
        let text = |path: &Path| self.text(path).ok().flatten();
        let isolation = Isolation::of(
            text(path).as_deref(),
            text(&henia::deps::local(path)).as_deref(),
        );
        Self { isolation, ..self }
    }

    pub(crate) fn isolation(&self) -> Isolation {
        self.isolation
    }

    /// The user config directory as the project reads it: none when the
    /// project is isolated.
    fn shared_config(&self) -> Option<&Path> {
        match self.isolation {
            Isolation::Shared => Some(&self.dirs.config),
            Isolation::Isolated => None,
        }
    }

    /// The directories of the user's lint modules and the project's.
    pub(crate) fn lint_dirs(&self) -> impl Iterator<Item = PathBuf> {
        let user = self.shared_config().map(|dir| dir.join("lint"));
        user.into_iter()
            .chain([self.project.join(".henia").join("lint")])
    }

    /// The package directories every project but an isolated one reads.
    fn shared_roots(&self) -> Vec<PathBuf> {
        match self.isolation {
            Isolation::Shared => self.global_roots(),
            Isolation::Isolated => Vec::new(),
        }
    }

    /// The project's henia.toml, `henia.toml` or `.henia/henia.toml`, or
    /// where it would be.
    pub(crate) fn config_path(&self) -> Result<PathBuf, Failure> {
        match self.host.find_config(&self.project) {
            Ok(path) => Ok(path),
            Err(HostError::Io { .. }) => Ok(self.project.join("henia.toml")),
            Err(error) => Err(Failure::chain(&error)),
        }
    }

    pub(crate) fn user_config(&self) -> PathBuf {
        self.dirs.config.join("config.toml")
    }

    /// The text of `path`, `None` when it does not exist.
    pub(crate) fn text(&self, path: &Path) -> Result<Option<String>, Failure> {
        match self.host.read(path) {
            Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
            Err(HostError::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
                Ok(None)
            }
            Err(error) => Err(Failure::chain(&error)),
        }
    }

    /// The merged config with `path` as the project layer: the defaults,
    /// the project's henia.toml and its `.local`, then `extra`; and the read
    /// layers, highest precedence first. The user config.toml reaches only a
    /// global install. A missing `path` is an error when `required`.
    pub(crate) fn config(
        &self,
        path: &Path,
        required: bool,
        extra: &[Layer],
    ) -> Result<Loaded, Failure> {
        let files = [
            (path.to_owned(), LayerOrigin::Project(path.to_owned())),
            (
                henia::deps::local(path),
                LayerOrigin::Local(LocalOf::Project(path.to_owned())),
            ),
        ];
        self.config_of(&files, required.then_some(path), extra)
    }

    /// The merged config of the user config.toml and its `.local` alone.
    pub(crate) fn user_settings(&self) -> Result<Config, Failure> {
        Ok(self.config_of(&self.user_layers(), None, &[])?.config)
    }

    /// The user config.toml and its `.local`, with their origins.
    fn user_layers(&self) -> [(PathBuf, LayerOrigin); 2] {
        let user = self.user_config();
        [
            (user.clone(), LayerOrigin::User(user.clone())),
            (
                henia::deps::local(&user),
                LayerOrigin::Local(LocalOf::User(user.clone())),
            ),
        ]
    }

    /// The defaults with `files` and `extra` layered over them; `required`
    /// is an error when missing.
    fn config_of(
        &self,
        files: &[(PathBuf, LayerOrigin)],
        required: Option<&Path>,
        extra: &[Layer],
    ) -> Result<Loaded, Failure> {
        let mut layers = vec![Layer::defaults()];
        let mut texts = Vec::new();
        let mut raw = Vec::new();
        for (file, origin) in files {
            let Some(text) = self.text(file)? else {
                if let Some(path) = required.filter(|path| path == file) {
                    return Err(Failure::new(format!(
                        "load config: open {}: no such file or directory",
                        path.display()
                    )));
                }
                continue;
            };
            layers.push(
                Layer::parse(origin.clone(), &text)
                    .map_err(|problems| Failure::joined(&problems))?,
            );
            raw.push(text.clone());
            texts.push(LayerSource::new(origin.clone(), text));
        }
        layers.extend(extra.iter().cloned());
        texts.reverse();
        let config = self
            .merge(layers)
            .map_err(|problems| Failure::joined(&problems))?;
        Ok(Loaded { config, texts, raw })
    }

    /// `layers` merged, each `[harness.X.statusline]` file read into its
    /// script.
    fn merge(&self, mut layers: Vec<Layer>) -> Result<Config, Vec<Problem<config::ConfigError>>> {
        let config = config::merge(&layers, &self.env, &Extensions::embedded())?;
        let mut scripts = BTreeMap::new();
        for (name, table) in config.harnesses().tables() {
            let Some(line) = &table.statusline else {
                continue;
            };
            let Some(serde_json::Value::String(file)) = line.get("file") else {
                continue;
            };
            let script = match self.text(Path::new(file)) {
                Ok(Some(script)) => script,
                Ok(None) => {
                    return Err(vec![unread_statusline(
                        name,
                        file,
                        "no such file or directory",
                    )]);
                }
                Err(failure) => {
                    return Err(vec![unread_statusline(name, file, &failure.to_string())]);
                }
            };
            let mut line = line.clone();
            line.remove("file");
            line.insert("script".to_owned(), serde_json::Value::String(script));
            let table = HarnessTable {
                statusline: Some(line),
                ..HarnessTable::default()
            };
            scripts.insert(name.to_string(), table);
        }
        if scripts.is_empty() {
            return Ok(config);
        }
        let table = config::wire::HeniaToml {
            harness: Some(scripts),
            ..config::wire::HeniaToml::default()
        };
        layers.push(Layer::new(LayerOrigin::Defaults, table));
        config::merge(&layers, &self.env, &Extensions::embedded())
    }

    /// The library: the project's `.henia` package, its dependencies, the
    /// `extra` package roots and, unless it is isolated, the global packages.
    pub(crate) fn library(&self, extra: &[PathBuf]) -> Library {
        let project_root = self.project.join(".henia");
        let path = self.package_config_path();
        let mut packages = vec![self.project_package(project_root, &path)];
        packages.extend(self.packages(extra));
        library::open(packages)
    }

    /// The project package rooted at `root`, configured by `config`.
    pub(crate) fn project_package(&self, root: PathBuf, config: &Path) -> (Package, Vec<Source>) {
        let settings = self.project_settings(config);
        self.package(project_name(), Tier::Project, root, settings)
    }

    /// The project package's henia.toml: `.henia/henia.toml`, else
    /// `henia.toml`.
    fn package_config_path(&self) -> PathBuf {
        [
            self.project.join(".henia").join("henia.toml"),
            self.project.join("henia.toml"),
        ]
        .into_iter()
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| self.project.join("henia.toml"))
    }

    /// The packages besides the project's: its dependencies, the `extra`
    /// package roots and, unless it is isolated, the global packages.
    pub(crate) fn packages(&self, extra: &[PathBuf]) -> Vec<(Package, Vec<Source>)> {
        let mut packages = Vec::new();
        for root in self.dependency_roots(&self.package_config_path()) {
            packages.extend(self.read_package(root, Tier::Dependency));
        }
        for root in extra
            .iter()
            .map(|root| absolute(root))
            .chain(self.shared_roots())
        {
            packages.extend(self.read_package(root, Tier::Global));
        }
        packages
    }

    /// The global packages.
    pub(crate) fn global_packages(&self) -> Vec<(Package, Vec<Source>)> {
        self.global_roots()
            .into_iter()
            .filter_map(|root| self.read_package(root, Tier::Global))
            .collect()
    }

    /// The package directories of the global store and the sources.
    pub(crate) fn global_roots(&self) -> Vec<PathBuf> {
        [
            self.dirs.data.join("packages").join("global"),
            self.dirs.data.join("sources"),
        ]
        .iter()
        .flat_map(|dir| entries(dir))
        .collect()
    }

    /// The package directories of the project's store.
    pub(crate) fn dependencies(&self) -> Vec<PathBuf> {
        self.dependency_roots(&self.package_config_path())
    }

    fn dependency_roots(&self, manifest: &Path) -> Vec<PathBuf> {
        let store = match self.store_key(manifest) {
            StoreKey::Project(key) => key.to_string(),
            StoreKey::Locked(key) => key.to_string(),
        };
        entries(&self.dirs.data.join("packages").join(store))
    }

    /// The key of the store holding the packages `manifest` declares.
    pub(crate) fn store_key(&self, manifest: &Path) -> StoreKey {
        let real = self
            .host
            .canonicalize(&self.project)
            .unwrap_or_else(|_| self.project.clone());
        let key = library::project_key(&real);
        let Ok(Some(text)) = self.text(manifest) else {
            return StoreKey::Project(key);
        };
        let file = |path: &Path| self.text(path).ok().flatten();
        let lock = manifest.with_file_name("henia.lock");
        let files = library::wire::StoreFiles {
            manifest: text,
            local_manifest: file(&henia::deps::local(manifest)),
            local_lock: file(&henia::deps::local(&lock)),
            lock: file(&lock),
        };
        library::store_key(key, &files)
    }

    /// The package at `root` named by its directory, with its manifest and
    /// its own components.
    fn read_package(&self, root: PathBuf, tier: Tier) -> Option<(Package, Vec<Source>)> {
        let name = package_name(root.file_name()?.to_str()?)?;
        let settings = self.package_settings(&name, &root);
        let (declarations, _) =
            component::load(&self.host, Some(library::project_root(&root)), None);
        let (package, sources) = self.package(name, tier, root, settings);
        Some((
            package.with_components(own_components(&declarations)),
            sources,
        ))
    }

    /// The package `name` of `tier` at `root` with `settings`, and the
    /// sources of the artifacts it offers.
    pub(crate) fn package(
        &self,
        name: PackageName,
        tier: Tier,
        root: PathBuf,
        settings: PackageSettings,
    ) -> (Package, Vec<Source>) {
        let sources = self
            .sources(&root)
            .into_iter()
            .filter(|source| {
                [
                    ArtifactKind::Skills,
                    ArtifactKind::Commands,
                    ArtifactKind::Agents,
                ]
                .into_iter()
                .find(|kind| source.path().starts_with(root.join(kind.to_string())))
                .is_none_or(|kind| settings.offers_artifacts(kind))
            })
            .collect();
        (Package::new(name, tier, root, settings), sources)
    }

    /// The settings of the package `name` at `root`: its henia.toml's
    /// manifest, else unconfigured.
    pub(crate) fn package_settings(&self, name: &PackageName, root: &Path) -> PackageSettings {
        match manifest_path(root) {
            Some(path) => self.manifest(name, &path),
            None => PackageSettings::Unconfigured,
        }
    }

    /// The `[package]` manifest of the package `name`'s henia.toml at
    /// `path`.
    fn manifest(&self, name: &PackageName, path: &Path) -> PackageSettings {
        let text = match self.text(path) {
            Ok(text) => text.unwrap_or_default(),
            Err(failure) => return broken(path, &failure),
        };
        Layer::package(LayerOrigin::Package(name.clone(), path.to_owned()), &text)
            .and_then(|layer| PackageManifest::parse(path.to_owned(), &layer))
            .map_or_else(
                |problems| broken_with(path, problems),
                |manifest| PackageSettings::Manifest(Box::new(manifest)),
            )
    }

    /// The files of the package at `root`: its skills, commands and
    /// agents, and every file when a skill maps package resources.
    pub(crate) fn sources(&self, root: &Path) -> Vec<Source> {
        let mut paths: Vec<PathBuf> = ["skills", "commands", "agents"]
            .iter()
            .flat_map(|dir| self.host.walk(&root.join(dir)).unwrap_or_default())
            .collect();
        let maps_resources = paths.iter().any(|path| {
            path.file_name().is_some_and(|name| name == "SKILL.md")
                && self
                    .text(path)
                    .ok()
                    .flatten()
                    .is_some_and(|text| frontmatter_of(&text).contains("package"))
        });
        if maps_resources {
            match self.host.walk_package(root) {
                Ok(all) => paths = all,
                Err(error) => eprintln!(
                    "Warning: {}: package resources not read: {}",
                    root.display(),
                    Failure::chain(&error)
                ),
            }
        }
        paths.sort();
        paths.dedup();
        self.read_sources(paths)
    }

    /// The UTF-8 files of `paths`.
    fn read_sources(&self, paths: Vec<PathBuf>) -> Vec<Source> {
        paths
            .into_iter()
            .filter_map(|path| {
                let bytes = self.host.read(&path).ok()?;
                let text = String::from_utf8(bytes).ok()?;
                Some(Source::new(path, text))
            })
            .collect()
    }

    /// The project package's settings: the project config and its harness
    /// tables as written.
    pub(crate) fn project_settings(&self, path: &Path) -> PackageSettings {
        let loaded = match self.config(path, false, &[]) {
            Ok(loaded) => loaded,
            Err(failure) => return broken(path, &failure),
        };
        PackageSettings::Configured(Box::new(PackageConfig::new(
            path.to_owned(),
            loaded.config,
            self.harness_tables(path),
        )))
    }

    /// The user's consumer config: `config` and the user config.toml's
    /// harness tables as written.
    pub(crate) fn user_consumer(&self, config: Config) -> PackageConfig {
        let user = self.user_config();
        let harnesses = self.harness_tables(&user);
        PackageConfig::new(user, config, harnesses)
    }

    /// The `[harness.X]` tables of the henia.toml at `path`, as written.
    fn harness_tables(&self, path: &Path) -> BTreeMap<HarnessName, HarnessTable> {
        self.text(path)
            .ok()
            .flatten()
            .and_then(|text| toml::from_str::<config::wire::HeniaToml>(&text).ok())
            .and_then(|table| table.harness)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(name, table)| Some((name.parse().ok()?, table)))
            .collect()
    }

    /// The diagnostics the project's components raise in its documents.
    pub(crate) fn component_diagnostics(&self) -> Vec<component::Diagnostic> {
        let (_, problems) = component::load(&self.host, Some(&self.project), self.shared_config());
        component::load_diagnostics(&problems)
    }

    /// The components in effect for the project.
    pub(crate) fn declarations(&self) -> Vec<Declaration> {
        component::load(&self.host, Some(&self.project), self.shared_config()).0
    }

    /// The profile layers the project reads: the user's and the project's,
    /// with the profiles its dependencies, the `extra` package roots and
    /// the global packages offer; nothing of the user's when it is isolated.
    pub(crate) fn profile_layers(&self, extra: &[PathBuf]) -> ProfileLayers {
        let mut roots = self.dependencies();
        roots.extend(extra.iter().map(|root| absolute(root)));
        roots.extend(self.shared_roots());
        ProfileLayers::new(
            self.shared_config()
                .map_or_default(|dir| self.profiles_in(&dir.join("harnesses"))),
            self.profiles_in(&self.project.join(".henia").join("harnesses")),
        )
        .with_packages(self.offered_profiles(&roots))
    }

    /// The profile layers a global install reads: the user's, with the
    /// profiles the global packages offer.
    pub(crate) fn global_profile_layers(&self) -> ProfileLayers {
        ProfileLayers::new(
            self.profiles_in(&self.dirs.config.join("harnesses")),
            BTreeMap::new(),
        )
        .with_packages(self.offered_profiles(&self.global_roots()))
    }

    /// The `transform.toml` of each profile the package at each of `roots`
    /// offers, the first package of a name winning.
    fn offered_profiles(
        &self,
        roots: &[PathBuf],
    ) -> BTreeMap<PackageName, BTreeMap<ProfileName, String>> {
        let mut offered = BTreeMap::new();
        for root in roots {
            let Some(name) = root.file_name().and_then(|dir| package_name(dir.to_str()?)) else {
                continue;
            };
            let PackageSettings::Manifest(manifest) = self.package_settings(&name, root) else {
                continue;
            };
            let profiles = self.profiles_in(&root.join(".henia").join("harnesses"));
            offered.entry(name).or_insert_with(|| {
                profiles
                    .into_iter()
                    .filter(|(profile, _)| manifest.profiles().contains(profile))
                    .collect()
            });
        }
        offered
    }

    /// The `transform.toml` of each profile directory in `dir`.
    fn profiles_in(&self, dir: &Path) -> BTreeMap<ProfileName, String> {
        entries(dir)
            .into_iter()
            .filter_map(|profile| {
                let name = profile.file_name()?.to_str()?.parse().ok()?;
                let text = self.text(&profile.join("transform.toml")).ok()??;
                Some((name, text))
            })
            .collect()
    }

    /// The preload, disclosure and link settings of the user's and the
    /// project's henia.toml; of the user's, only the preload settings when
    /// the project is isolated.
    pub(crate) fn runtime(&self) -> RuntimeSettings {
        let raw = |path: &Path| {
            self.text(path)
                .ok()
                .flatten()
                .and_then(|text| toml::from_str::<config::wire::RuntimeToml>(&text).ok())
        };
        let project = self.config_path().ok();
        let sources = RuntimeSources::new(
            raw(&self.user_config()),
            project.as_deref().and_then(raw),
            project
                .as_deref()
                .and_then(|path| raw(&henia::deps::local(path))),
        );
        config::runtime(match self.isolation {
            Isolation::Shared => sources,
            Isolation::Isolated => sources.isolated(),
        })
    }

    /// The caller: `flag`, else the environment and ancestor processes.
    pub(crate) fn caller(&self, flag: Option<&HarnessName>) -> Caller {
        let var = |name: &str| std::env::var(name).ok();
        let env = CallerEnv {
            henia_harness: var("HENIA_HARNESS"),
            ai_agent: var("AI_AGENT"),
            codex_thread_id: var("CODEX_THREAD_ID"),
            claude_code: var("CLAUDECODE"),
        };
        let ancestors = if flag.is_none() && env.henia_harness.as_deref().is_none_or(str::is_empty)
        {
            self.ancestors()
        } else {
            Vec::new()
        };
        runtime::detect(flag, &env, &ancestors).0
    }

    /// The argument vectors of the processes above this one, parent first.
    fn ancestors(&self) -> Vec<Vec<String>> {
        let Ok(processes) = self.host.processes() else {
            return Vec::new();
        };
        let parent = |pid: u32| processes.iter().find(|process| process.pid == pid);
        let mut ancestors = Vec::new();
        let mut pid = parent(std::process::id()).map_or(0, |process| process.parent);
        while pid > 1 && ancestors.len() < 64 {
            let Some(process) = parent(pid) else {
                break;
            };
            ancestors.push(process.argv.clone());
            pid = process.parent;
        }
        ancestors
    }

    /// The skill revisions the caller's install manifests record.
    pub(crate) fn installed(&self, caller: &Caller) -> InstalledRevisions {
        let Caller::Harness(harness) = caller else {
            return InstalledRevisions::default();
        };
        let read = |location: Location| {
            InstallRecord::read(&self.host, harness.clone(), location)
                .ok()
                .and_then(|record| record.active().map(RecordSet::revisions).cloned())
                .unwrap_or_default()
        };
        InstalledRevisions::new(
            read(Location::Project {
                root: self.project.clone(),
            }),
            read(Location::Global {
                state: self.dirs.state.clone(),
            }),
        )
    }
}

/// A merged config and the layer texts it was read from, highest
/// precedence first.
pub(crate) struct Loaded {
    pub(crate) config: Config,
    pub(crate) texts: Vec<LayerSource>,
    /// The texts of the read layers, in merge order.
    pub(crate) raw: Vec<String>,
}

/// The checkout the command runs in, else its working directory.
fn project_root() -> PathBuf {
    let cwd = std::env::current_dir().unwrap_or_default();
    Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .filter(|root| !root.is_empty())
        .map_or(cwd, PathBuf::from)
}

/// The package a directory holds, named after it; characters a package
/// name cannot hold become `-`.
pub(crate) fn package_name(dir: &str) -> Option<PackageName> {
    dir.parse().ok().or_else(|| {
        let kept: String = dir
            .to_lowercase()
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        kept.trim_start_matches(|c: char| !c.is_ascii_alphanumeric())
            .parse()
            .ok()
    })
}

fn project_name() -> PackageName {
    "project"
        .parse()
        .unwrap_or_else(|_| unreachable!("project is a package name"))
}

/// The directories and directory links in `dir`, sorted.
fn entries(dir: &Path) -> Vec<PathBuf> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = read
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    found.sort();
    found
}

/// The YAML between a leading `---` line and the next.
fn frontmatter_of(text: &str) -> &str {
    text.strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---").map(|(head, _)| head))
        .unwrap_or("")
}

/// The henia.toml of the package at `root`: `henia.toml`, else
/// `.henia/henia.toml`.
fn manifest_path(root: &Path) -> Option<PathBuf> {
    [
        root.join("henia.toml"),
        root.join(".henia").join("henia.toml"),
    ]
    .into_iter()
    .find(|candidate| candidate.is_file())
}

fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_owned())
}

/// The declarations a package adds to the built-ins.
fn own_components(declarations: &[Declaration]) -> Vec<Declaration> {
    declarations
        .iter()
        .filter(|declaration| !matches!(declaration.origin(), DeclOrigin::Builtin(_)))
        .cloned()
        .collect()
}

/// The sources of `config`'s harness files, below `project`; a file a
/// package offers is the package's.
pub(crate) fn support_sources<'a>(
    project: &'a Path,
    config: &'a Config,
) -> impl Iterator<Item = PathBuf> + 'a {
    config
        .harnesses()
        .tables()
        .values()
        .flat_map(|table| table.files.iter().flatten())
        .filter(|(_, file)| file.package.is_none())
        .filter_map(|(_, file)| file.source.as_ref())
        .map(|source| project.join(source))
}

/// The problem of the `[harness.<name>.statusline]` file `file` that does
/// not read.
fn unread_statusline(name: &HarnessName, file: &str, cause: &str) -> Problem<config::ConfigError> {
    let origin =
        satz::Origin::new(file, None).unwrap_or_else(|_| unreachable!("the origin names a file"));
    Problem::new(
        origin,
        config::ConfigError::Toml(format!(
            "harness {name}: statusline.file: open {file}: {cause}"
        )),
    )
}

fn broken(path: &Path, failure: &Failure) -> PackageSettings {
    let origin = satz::Origin::new(path.to_string_lossy(), None)
        .unwrap_or_else(|_| unreachable!("the origin names a file"));
    let problem = Problem::new(origin, config::ConfigError::Toml(failure.to_string()));
    broken_with(path, vec![problem])
}

fn broken_with(path: &Path, problems: Vec<Problem<config::ConfigError>>) -> PackageSettings {
    match NonEmpty::new(problems) {
        Some(problems) => PackageSettings::Broken {
            path: path.to_owned(),
            problems,
        },
        None => PackageSettings::Unconfigured,
    }
}
