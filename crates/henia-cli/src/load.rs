//! What the read commands work on, read through the host: the project, its
//! config layers, the library of skill packages and the caller.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use henia::artifact::Source;
use henia::component::{self, DeclOrigin, Declaration};
use henia::config::{
    self, Config, Environment, Layer, LayerOrigin, LocalOf, RuntimeSettings, RuntimeSources,
};
use henia::deps::StoreKey;
use henia::host::{Host, HostError, System, wire::Directories};
use henia::install::{InstallRecord, Location, RecordSet};
use henia::library::{self, Library, Package, PackageConfig, PackageSettings, Tier};
use henia::lint::LayerSource;
use henia::name::{HarnessName, NonEmpty, PackageName, ProfileName};
use henia::problem::Problem;
use henia::profile::{Extensions, ProfileLayers, wire::HarnessTable};
use henia::runtime::{self, Caller, CallerEnv, InstalledRevisions, PackageLayers};

use crate::failure::Failure;

/// The project and the host a command reads them through.
pub(crate) struct Context {
    pub(crate) host: System,
    pub(crate) dirs: Directories,
    pub(crate) env: Environment,
    pub(crate) project: PathBuf,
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
        Ok(Self {
            host,
            dirs,
            env: Environment::new(home, vars),
            project,
        })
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

    fn user_config(&self) -> PathBuf {
        self.dirs.config.join("henia.toml")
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
    /// the user henia.toml and its `.local`, the project's and its
    /// `.local`, then `extra`; and the read layers, highest precedence
    /// first. A missing `path` is an error when `required`.
    pub(crate) fn config(
        &self,
        path: &Path,
        required: bool,
        extra: &[Layer],
    ) -> Result<Loaded, Failure> {
        let mut files = self.user_layers().to_vec();
        files.extend([
            (path.to_owned(), LayerOrigin::Project(path.to_owned())),
            (
                henia::deps::local(path),
                LayerOrigin::Local(LocalOf::Project(path.to_owned())),
            ),
        ]);
        self.config_of(&files, required.then_some(path), extra)
    }

    /// The merged config of the project henia.toml at `path` and its
    /// `.local` alone.
    pub(crate) fn project_only(&self, path: &Path) -> Result<Config, Failure> {
        let files = [
            (path.to_owned(), LayerOrigin::Project(path.to_owned())),
            (
                henia::deps::local(path),
                LayerOrigin::Local(LocalOf::Project(path.to_owned())),
            ),
        ];
        Ok(self.config_of(&files, Some(path), &[])?.config)
    }

    /// The merged config of the user henia.toml and its `.local` alone.
    pub(crate) fn user_settings(&self) -> Result<Config, Failure> {
        Ok(self.config_of(&self.user_layers(), None, &[])?.config)
    }

    /// The user henia.toml and its `.local`, with their origins.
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
    /// `extra` package roots and the global packages.
    pub(crate) fn library(&self, extra: &[PathBuf]) -> Library {
        let project_root = self.project.join(".henia");
        let path = self.package_config_path();
        let mut packages = vec![self.project_package(project_root, &path)];
        packages.extend(self.packages(self.config_path().ok().as_deref(), extra));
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

    /// The packages besides the project's: its dependencies, under the
    /// project config at `config`, the `extra` package roots and the global
    /// packages.
    pub(crate) fn packages(
        &self,
        config: Option<&Path>,
        extra: &[PathBuf],
    ) -> Vec<(Package, Vec<Source>)> {
        let mut packages = Vec::new();
        for root in self.dependency_roots(&self.package_config_path()) {
            packages.extend(self.read_package(root, Tier::Dependency, config));
        }
        for root in extra {
            let root = std::path::absolute(root).unwrap_or_else(|_| root.clone());
            packages.extend(self.read_package(root, Tier::Global, None));
        }
        packages.extend(self.global_packages());
        packages
    }

    /// The global packages.
    pub(crate) fn global_packages(&self) -> Vec<(Package, Vec<Source>)> {
        self.global_roots()
            .into_iter()
            .filter_map(|root| self.read_package(root, Tier::Global, None))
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

    /// The package at `root` named by its directory, with its own config;
    /// a dependency's under the project config at `project`.
    fn read_package(
        &self,
        root: PathBuf,
        tier: Tier,
        project: Option<&Path>,
    ) -> Option<(Package, Vec<Source>)> {
        let name = package_name(root.file_name()?.to_str()?)?;
        let config = [
            root.join("henia.toml"),
            root.join(".henia").join("henia.toml"),
        ]
        .into_iter()
        .find(|candidate| candidate.is_file());
        let settings = match config {
            Some(path) => self.package_settings(
                &name,
                &path,
                &root,
                project.filter(|_| tier == Tier::Dependency),
            ),
            None => PackageSettings::Unconfigured,
        };
        Some(self.package(name, tier, root, settings))
    }

    pub(crate) fn package(
        &self,
        name: PackageName,
        tier: Tier,
        root: PathBuf,
        settings: PackageSettings,
    ) -> (Package, Vec<Source>) {
        let sources = self.sources(&root);
        (Package::new(name, tier, root, settings), sources)
    }

    /// The files of the package at `root`: its skills, commands and
    /// agents, and every file when a skill maps package resources.
    fn sources(&self, root: &Path) -> Vec<Source> {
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
            paths = self.host.walk(root).unwrap_or_default();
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

    /// The project package's settings: the project config, its harness
    /// tables as written and its components.
    pub(crate) fn project_settings(&self, path: &Path) -> PackageSettings {
        let loaded = match self.config(path, false, &[]) {
            Ok(loaded) => loaded,
            Err(failure) => return broken(path, &failure),
        };
        let harnesses = self.harness_tables(path);
        let components = own_components(&self.declarations());
        PackageSettings::Configured(Box::new(PackageConfig::new(
            path.to_owned(),
            loaded.config.clone(),
            harnesses,
            loaded.config.slots().clone(),
            components,
        )))
    }

    /// A package's settings: its henia.toml and `.local` under the user's,
    /// then, for a dependency, the tables of the harnesses it configures in
    /// the project config at `project`.
    fn package_settings(
        &self,
        name: &PackageName,
        path: &Path,
        root: &Path,
        project: Option<&Path>,
    ) -> PackageSettings {
        let user = self.user_config();
        let files = [
            (
                path.to_owned(),
                LayerOrigin::Package(name.clone(), path.to_owned()),
            ),
            (
                henia::deps::local(path),
                LayerOrigin::Local(LocalOf::Package(name.clone(), path.to_owned())),
            ),
            (user.clone(), LayerOrigin::User(user.clone())),
            (
                henia::deps::local(&user),
                LayerOrigin::Local(LocalOf::User(user.clone())),
            ),
        ];
        let mut layers = vec![Layer::defaults()];
        for (file, origin) in files {
            match self.text(&file) {
                Ok(Some(text)) => match Layer::parse(origin, &text) {
                    Ok(layer) => layers.push(layer),
                    Err(problems) => return broken_with(path, problems),
                },
                Ok(None) => {}
                Err(failure) => return broken(path, &failure),
            }
        }
        if let Some(project) = project {
            layers.extend(self.project_override(path, project));
        }
        let config = match self.merge(layers) {
            Ok(config) => config,
            Err(problems) => return broken_with(path, problems),
        };
        let project_root = if root.file_name().is_some_and(|name| name == ".henia") {
            root.parent().unwrap_or(root)
        } else {
            root
        };
        let (declarations, _) = component::load(&self.host, Some(project_root), None);
        PackageSettings::Configured(Box::new(PackageConfig::new(
            path.to_owned(),
            config.clone(),
            self.harness_tables(path),
            config.slots().clone(),
            own_components(&declarations),
        )))
    }

    /// The tables of the project config at `project` and its `.local` of
    /// the harnesses the package config at `package` or its `.local`
    /// declares, without the keys that assign modes and the support files,
    /// which the build roots in the project.
    fn project_override(&self, package: &Path, project: &Path) -> Vec<Layer> {
        let tables = |path: &Path| {
            self.text(path)
                .ok()
                .flatten()
                .and_then(|text| toml::from_str::<config::wire::HeniaToml>(&text).ok())
                .and_then(|table| table.harness)
                .unwrap_or_default()
        };
        let own: Vec<String> = [package.to_owned(), henia::deps::local(package)]
            .iter()
            .flat_map(|path| tables(path).into_keys())
            .collect();
        [project.to_owned(), henia::deps::local(project)]
            .into_iter()
            .filter_map(|path| {
                let harness: BTreeMap<String, HarnessTable> = tables(&path)
                    .into_iter()
                    .filter(|(name, _)| own.contains(name))
                    .map(|(name, table)| {
                        let table = HarnessTable {
                            files: None,
                            ..without_modes(table)
                        };
                        (name, table)
                    })
                    .collect();
                (!harness.is_empty()).then(|| {
                    let table = config::wire::HeniaToml {
                        harness: Some(harness),
                        ..config::wire::HeniaToml::default()
                    };
                    Layer::new(LayerOrigin::ProjectOverride(path), table)
                })
            })
            .collect()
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
        let (_, problems) =
            component::load(&self.host, Some(&self.project), Some(&self.dirs.config));
        component::load_diagnostics(&problems)
    }

    /// The components in effect for the project.
    pub(crate) fn declarations(&self) -> Vec<Declaration> {
        component::load(&self.host, Some(&self.project), Some(&self.dirs.config)).0
    }

    /// Each package's profile layers: the user's, and those below the
    /// package's project root.
    pub(crate) fn package_layers(&self, library: &Library) -> PackageLayers {
        PackageLayers::new(library, |project| self.profile_layers_at(project))
    }

    /// The user's `transform.toml` profile layers and those of the project
    /// at `project`.
    fn profile_layers_at(&self, project: &Path) -> ProfileLayers {
        ProfileLayers::new(
            self.profiles_in(&self.dirs.config.join("harnesses")),
            self.profiles_in(&project.join(".henia").join("harnesses")),
        )
    }

    /// The profile layers a build reads: the user's, and the project's with
    /// each profile only a package root in `roots` defines.
    pub(crate) fn build_profile_layers(&self, roots: &[PathBuf]) -> ProfileLayers {
        let project = self.profiles_in(&self.project.join(".henia").join("harnesses"));
        self.profile_layers_over(project, roots)
    }

    /// The profile layers a global install reads: the user's, and those of
    /// the global packages.
    pub(crate) fn global_profile_layers(&self) -> ProfileLayers {
        self.profile_layers_over(BTreeMap::new(), &self.global_roots())
    }

    /// The user's profile layer, and `project` with each profile only a
    /// package root in `roots` defines.
    fn profile_layers_over(
        &self,
        mut project: BTreeMap<ProfileName, String>,
        roots: &[PathBuf],
    ) -> ProfileLayers {
        for root in roots {
            for (name, text) in self.profiles_in(&root.join(".henia").join("harnesses")) {
                project.entry(name).or_insert(text);
            }
        }
        ProfileLayers::new(
            self.profiles_in(&self.dirs.config.join("harnesses")),
            project,
        )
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
    /// project's henia.toml.
    pub(crate) fn runtime(&self) -> RuntimeSettings {
        let raw = |path: &Path| {
            self.text(path)
                .ok()
                .flatten()
                .and_then(|text| toml::from_str::<config::wire::RuntimeToml>(&text).ok())
        };
        let project = self.config_path().ok();
        config::runtime(RuntimeSources::new(
            raw(&self.user_config()),
            project.as_deref().and_then(raw),
            project
                .as_deref()
                .and_then(|path| raw(&henia::deps::local(path))),
        ))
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
fn package_name(dir: &str) -> Option<PackageName> {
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

/// `table` without the keys of its artifact tables that assign modes.
pub(crate) fn without_modes(mut table: HarnessTable) -> HarnessTable {
    for modes in [&mut table.skills, &mut table.agents, &mut table.commands]
        .into_iter()
        .flatten()
    {
        modes.default = None;
        modes.static_names = None;
        modes.dynamic = None;
        modes.hybrid = None;
    }
    table
}

/// The declarations a package adds to the built-ins.
fn own_components(declarations: &[Declaration]) -> Vec<Declaration> {
    declarations
        .iter()
        .filter(|declaration| !matches!(declaration.origin(), DeclOrigin::Builtin(_)))
        .cloned()
        .collect()
}

/// The sources of `config`'s harness files, below `project`.
pub(crate) fn support_sources<'a>(
    project: &'a Path,
    config: &'a Config,
) -> impl Iterator<Item = PathBuf> + 'a {
    config
        .harnesses()
        .tables()
        .values()
        .flat_map(|table| table.files.iter().flatten())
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
