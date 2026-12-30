//! Layered henia.toml configuration and the runtime settings.

pub mod wire;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;

use satz::{Origin, Position};
use serde_json::{Map, Value};

use crate::library::SkillRef;
use crate::lint::{LintError, LintSettings, SemanticSettings};
use crate::name::{DottedPath, HarnessName, NameError, NonEmptySet, PackageName, SlotName};
use crate::preload::{self, PreloadConfigError};
use crate::problem::Problem;
use crate::profile;
use crate::slots::{Provision, SlotsError};

/// Why a henia.toml layer or the merged configuration does not parse.
#[derive(Debug, Clone, thiserror::Error)]
#[non_exhaustive]
pub enum ConfigError {
    /// Keys henia does not know.
    #[error("unknown henia.toml keys: {}", join(.0))]
    UnknownKeys(Vec<DottedPath>),
    /// An `artifacts` value that names no artifact kind.
    #[error("unknown artifact kind {0:?} (use skills, commands, agents or config)")]
    ArtifactKind(String),
    /// A top-level `[slots]` value that is not a table.
    #[error("slots.{0}: want a slot table")]
    SlotTable(String),
    /// A slot configured as both a dotted and a nested table.
    #[error("slots.{0}: configured twice; use one table per slot")]
    SlotTwice(String),
    /// A `[slots]` option that is not a list of strings.
    #[error("slots.{slot}.{option}: want a list of strings")]
    SlotOption {
        /// The slot.
        slot: String,
        /// The option.
        option: String,
    },
    /// A key or value that is not the name it should be.
    #[error("{key}")]
    Name {
        /// The dotted key.
        key: String,
        /// Why it does not parse.
        source: NameError,
    },
    /// A slot entry that does not parse.
    #[error("slots.{slot}")]
    Slots {
        /// The slot.
        slot: String,
        /// Why the entry does not parse.
        source: SlotsError,
    },
    /// `isolation` in a user config, which isolates no project.
    #[error("{0}: only a project's henia.toml or henia.local.toml sets it")]
    IsolationOutsideProject(String),
    /// `[lint]` settings henia refuses.
    #[error(transparent)]
    Lint(#[from] LintError),
    /// Merged tables whose values have the wrong types.
    #[error("henia.toml")]
    Malformed(#[source] Arc<serde_json::Error>),
    /// A layer that is not TOML or whose values have the wrong types.
    #[error("{0}")]
    Toml(String),
}

fn join(keys: &[DottedPath]) -> String {
    keys.iter()
        .map(DottedPath::as_str)
        .collect::<Vec<_>>()
        .join(", ")
}

/// One henia.toml and where it comes from.
#[derive(Debug, Clone)]
pub struct Layer {
    origin: LayerOrigin,
    table: wire::HeniaToml,
}

impl Layer {
    /// A layer read from `origin`.
    #[must_use]
    pub fn new(origin: LayerOrigin, table: wire::HeniaToml) -> Self {
        Self { origin, table }
    }

    /// henia's embedded defaults: the harness presets.
    #[must_use]
    pub fn defaults() -> Self {
        match Self::parse(LayerOrigin::Defaults, DEFAULTS) {
            Ok(layer) => layer,
            Err(_) => unreachable!("the embedded defaults parse"),
        }
    }

    /// A layer from the TOML `text` read from `origin`.
    ///
    /// # Errors
    ///
    /// The TOML error, at its line and column.
    pub fn parse(origin: LayerOrigin, text: &str) -> Result<Self, Vec<Problem<ConfigError>>> {
        match toml::from_str(text) {
            Ok(table) => Ok(Self::new(origin, table)),
            Err(error) => {
                let position = error.span().and_then(|span| position(text, span));
                Err(vec![Problem::new(
                    origin.origin().with_position(position),
                    ConfigError::Toml(error.message().to_owned()),
                )])
            }
        }
    }

    /// All a consumer reads of the package henia.toml `text` read from
    /// `origin`: its `[package]` and the `[dependencies]` entries its
    /// `requires` names.
    ///
    /// # Errors
    ///
    /// The TOML error of the file or of the sections read.
    pub fn package(origin: LayerOrigin, text: &str) -> Result<Self, Vec<Problem<ConfigError>>> {
        let mut table: toml::Table = match toml::from_str(text) {
            Ok(table) => table,
            Err(_) => return Self::parse(origin, text),
        };
        let mut read = toml::Table::new();
        if let Some(package) = table.remove("package") {
            let named: Vec<String> = package
                .get("requires")
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|name| name.as_str().map(str::to_owned))
                .collect();
            if let Some(toml::Value::Table(entries)) = table.remove("dependencies") {
                let required: toml::Table = entries
                    .into_iter()
                    .filter(|(name, _)| named.contains(name))
                    .collect();
                read.insert("dependencies".to_owned(), toml::Value::Table(required));
            }
            read.insert("package".to_owned(), package);
        }
        match toml::Value::Table(read).try_into() {
            Ok(table) => Ok(Self::new(origin, table)),
            Err(error) => Err(vec![Problem::new(
                origin.origin(),
                ConfigError::Toml(error.message().to_owned()),
            )]),
        }
    }
}

impl Layer {
    pub(crate) fn table(&self) -> &wire::HeniaToml {
        &self.table
    }

    /// `kind` at the layer's file.
    pub(crate) fn problem(&self, kind: ConfigError) -> Problem<ConfigError> {
        Problem::new(self.origin.origin(), kind)
    }
}

/// The embedded defaults henia.toml.
const DEFAULTS: &str = include_str!("../defaults/henia.toml");

/// The embedded henia skill, a minijinja template over the `skills` a
/// harness lacks.
pub const HENIA_SKILL: &str = include_str!("../defaults/henia/SKILL.md");

/// The 1-based lines and column of the byte `span` of `text`, the column
/// counted in characters.
pub(crate) fn position(text: &str, span: std::ops::Range<usize>) -> Option<Position> {
    let before = text.get(..span.start)?;
    let line = |text: &str| u32::try_from(text.matches('\n').count() + 1).ok();
    let first = line(before)?;
    let last = line(text.get(..span.end)?)?;
    let column = before
        .rsplit_once('\n')
        .map_or(before, |(_, column)| column)
        .chars()
        .count()
        + 1;
    Position::new(span, first..=last, u32::try_from(column).ok()?).ok()
}

/// Where a layer comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayerOrigin {
    /// henia's embedded defaults.
    Defaults,
    /// The user config.toml.
    User(PathBuf),
    /// The project henia.toml.
    Project(PathBuf),
    /// A package's own henia.toml.
    Package(PackageName, PathBuf),
    /// The `.local` overlay of another file.
    Local(LocalOf),
}

/// The file a `.local` overlay belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalOf {
    /// The user config.local.toml.
    User(PathBuf),
    /// The project henia.local.toml.
    Project(PathBuf),
}

impl LayerOrigin {
    fn is_user(&self) -> bool {
        matches!(self, Self::User(_) | Self::Local(LocalOf::User(_)))
    }

    fn path(&self) -> Option<&Path> {
        match self {
            Self::Defaults => None,
            Self::User(path)
            | Self::Project(path)
            | Self::Package(_, path)
            | Self::Local(LocalOf::User(path) | LocalOf::Project(path)) => Some(path),
        }
    }

    /// The directory relative paths resolve against: the file's directory,
    /// or the parent of a `.henia` directory.
    fn root(&self) -> Option<&Path> {
        let dir = self.path()?.parent()?;
        Some(match dir.file_name() {
            Some(name) if name == ".henia" => dir.parent().unwrap_or(dir),
            _ => dir,
        })
    }

    fn origin(&self) -> Origin {
        let file = self
            .path()
            .map(|path| path.to_string_lossy().into_owned())
            .filter(|file| !file.is_empty())
            .unwrap_or_else(|| "embedded defaults".to_owned());
        match Origin::new(file, None) {
            Ok(origin) => origin,
            Err(_) => unreachable!("the origin names a file"),
        }
    }
}

/// The merged configuration.
#[derive(Debug, Clone)]
pub struct Config {
    artifacts: ArtifactKinds,
    harnesses: Harnesses,
    shared: SharedTable,
    build: BuildSettings,
    lint: LintSettings,
    slots: BTreeMap<SlotName, SlotSettings>,
    install: BTreeMap<HarnessName, InstallTarget>,
    #[cfg_attr(not(test), expect(dead_code, reason = "read in HRS-016"))]
    catalog_skill: CatalogSkill,
}

impl Config {
    /// The artifact kinds to build.
    #[must_use]
    pub fn artifacts(&self) -> &ArtifactKinds {
        &self.artifacts
    }

    /// The merged `[harness.<name>]` tables and which harnesses build.
    #[must_use]
    pub fn harnesses(&self) -> &Harnesses {
        &self.harnesses
    }

    /// `[shared]`.
    #[must_use]
    pub fn shared(&self) -> &SharedTable {
        &self.shared
    }

    /// `[build]`.
    #[must_use]
    pub fn build(&self) -> &BuildSettings {
        &self.build
    }

    /// `[lint]`.
    #[must_use]
    pub fn lint(&self) -> &LintSettings {
        &self.lint
    }

    /// `[slots]`, keyed by full slot name.
    #[must_use]
    pub fn slots(&self) -> &BTreeMap<SlotName, SlotSettings> {
        &self.slots
    }

    /// `[install]`.
    #[must_use]
    pub fn install(&self) -> &BTreeMap<HarnessName, InstallTarget> {
        &self.install
    }
}

/// The configured harnesses, as merged wire tables.
#[derive(Debug, Clone)]
pub struct Harnesses {
    tables: BTreeMap<HarnessName, profile::wire::HarnessTable>,
    user_files: BTreeMap<HarnessName, BTreeSet<String>>,
    selection: Selection,
}

impl Harnesses {
    /// The merged table of each harness.
    #[must_use]
    pub fn tables(&self) -> &BTreeMap<HarnessName, profile::wire::HarnessTable> {
        &self.tables
    }

    /// The `[harness.<name>.files]` keys only the user layer declares.
    #[must_use]
    pub fn user_files(&self) -> &BTreeMap<HarnessName, BTreeSet<String>> {
        &self.user_files
    }

    /// Which harnesses a build renders.
    #[must_use]
    pub fn selection(&self) -> Selection {
        self.selection
    }
}

/// Which harnesses a build renders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selection {
    /// No layer names a harness: every preset.
    AllPresets,
    /// Only the harnesses the layers name.
    Named,
}

/// `[shared]`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SharedTable(BTreeMap<String, Value>);

impl SharedTable {
    /// The table.
    #[must_use]
    pub fn as_map(&self) -> &BTreeMap<String, Value> {
        &self.0
    }
}

/// The artifact kinds to build; `skills` when unset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactKinds(pub(crate) NonEmptySet<ArtifactKind>);

impl ArtifactKinds {
    /// Whether `kind` builds.
    #[must_use]
    pub fn contains(&self, kind: ArtifactKind) -> bool {
        self.0.contains(&kind)
    }
}

impl Default for ArtifactKinds {
    fn default() -> Self {
        Self(NonEmptySet::from_one(ArtifactKind::Skills))
    }
}

/// A kind of artifact henia builds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ArtifactKind {
    /// `skills`.
    Skills,
    /// `commands`.
    Commands,
    /// `agents`.
    Agents,
    /// `config`.
    Config,
}

impl FromStr for ArtifactKind {
    type Err = ConfigError;

    fn from_str(text: &str) -> Result<Self, ConfigError> {
        match text {
            "skills" => Ok(Self::Skills),
            "commands" => Ok(Self::Commands),
            "agents" => Ok(Self::Agents),
            "config" => Ok(Self::Config),
            other => Err(ConfigError::ArtifactKind(other.to_owned())),
        }
    }
}

impl fmt::Display for ArtifactKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Skills => "skills",
            Self::Commands => "commands",
            Self::Agents => "agents",
            Self::Config => "config",
        })
    }
}

/// `[build]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildSettings {
    output: OutputDir,
    clean: Clean,
}

impl BuildSettings {
    /// The output directory.
    #[must_use]
    pub fn output(&self) -> &OutputDir {
        &self.output
    }

    /// Whether the output is removed before building.
    #[must_use]
    pub fn clean(&self) -> Clean {
        self.clean
    }
}

/// The build output directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputDir(PathBuf);

impl OutputDir {
    /// The directory.
    #[must_use]
    pub fn as_path(&self) -> &Path {
        &self.0
    }
}

/// What a build does with an existing output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clean {
    /// Writes over it.
    Keep,
    /// Removes it first.
    Replace,
}

/// An `[install.<harness>] path`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallPath(PathBuf);

impl InstallPath {
    /// The path as written.
    pub(crate) fn as_path(&self) -> &Path {
        &self.0
    }
}

/// `[install.<harness>]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallTarget {
    /// The harness installs.
    Enabled {
        /// Where, when not the harness's default.
        path: Option<InstallPath>,
    },
    /// The harness does not install; what henia wrote is removed.
    Disabled,
}

/// Whether global installs add the henia skill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogSkill {
    /// They add it.
    Install,
    /// They do not.
    Skip,
}

/// Whether a project reads the user's packages, components, profiles, lint
/// modules and `[resources]` beside its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Isolation {
    /// It reads them.
    Shared,
    /// It reads its own and its dependencies' alone.
    Isolated,
}

impl Isolation {
    /// The isolation the texts of a project's henia.toml and its `.local`
    /// set, the `.local` winning.
    ///
    /// Readers that serve a project whose config is broken ask this too, so
    /// it reads past TOML errors, and a value that is no boolean isolates.
    #[must_use]
    pub fn of(project: Option<&str>, local: Option<&str>) -> Self {
        let set = |text: &str| {
            let (table, _) = toml::de::DeTable::parse_recoverable(text);
            let value = table.get_ref().get("isolation")?;
            Some(value.get_ref().as_bool() != Some(false))
        };
        if local.and_then(set).or_else(|| project.and_then(set)) == Some(true) {
            Self::Isolated
        } else {
            Self::Shared
        }
    }
}

/// Whether `show` lists a skill's resources.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Disclosure {
    /// It lists them.
    Listed,
    /// It does not.
    Hidden,
}

/// How package resources reach skills.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceLinks {
    /// Copied at build.
    Copied,
    /// Linked into the checkout.
    Linked,
}

/// `[slots.<slot>]`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SlotSettings {
    provide: Vec<Provision>,
    disable: Vec<SkillRef>,
}

impl SlotSettings {
    /// The skills the config provides for the slot.
    #[must_use]
    pub fn provide(&self) -> &[Provision] {
        &self.provide
    }

    /// The providers the config disables for the slot and its sub-slots.
    #[must_use]
    pub fn disable(&self) -> &[SkillRef] {
        &self.disable
    }

    /// Adds a later layer's entries: provides not yet present, then disables.
    fn extend(&mut self, later: Self) {
        for provision in later.provide {
            if !self.provide.contains(&provision) {
                self.provide.push(provision);
            }
        }
        self.disable.extend(later.disable);
    }
}

/// The home directory and environment variables layer paths expand.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Environment {
    home: PathBuf,
    vars: BTreeMap<String, String>,
}

impl Environment {
    /// `home` for `~/` and `vars` for `$VAR` and `${VAR}`.
    #[must_use]
    pub fn new(home: PathBuf, vars: BTreeMap<String, String>) -> Self {
        Self { home, vars }
    }

    /// The home directory.
    #[must_use]
    pub fn home(&self) -> &Path {
        &self.home
    }

    /// The value of variable `name`, when set.
    #[must_use]
    pub fn var(&self, name: &str) -> Option<&str> {
        self.vars.get(name).map(String::as_str)
    }
}

/// Merges layers in order and parses the result: tables merge, arrays
/// concatenate and scalars replace, except that `artifacts`,
/// `harness.*.artifacts` and `harness.*.statusline` replace whole, `[shared]`
/// and `harness.*.config` replace arrays except at the profile's `extend`
/// paths `extensions` gives the harness's profile, and a layer naming a
/// semantic model drops the earlier layers' model. Paths resolve in their
/// declaring layer,
/// `~/` and `$VAR` through `env`; slot entries and semantic settings report
/// the file that sets them.
///
/// # Errors
///
/// Every problem of every layer and of the merged table.
pub fn merge(
    layers: &[Layer],
    env: &Environment,
    extensions: &profile::Extensions,
) -> Result<Config, Vec<Problem<ConfigError>>> {
    let mut problems = Vec::new();
    let mut user_files: BTreeMap<HarnessName, BTreeSet<String>> = BTreeMap::new();
    let mut merged = Map::new();
    let mut named = BTreeSet::new();
    let mut set_by: BTreeMap<String, Origin> = BTreeMap::new();
    let mut slots: BTreeMap<SlotName, SlotSettings> = BTreeMap::new();
    let last = layers.last().map_or_else(
        || LayerOrigin::Defaults.origin(),
        |layer| layer.origin.origin(),
    );
    for layer in layers {
        let origin = layer.origin.origin();
        let mut report = |kind| problems.push(Problem::new(origin.clone(), kind));
        let unknown = unknown_keys(&layer.table);
        if !unknown.is_empty() {
            report(ConfigError::UnknownKeys(unknown));
        }
        check_scalars(layer, &mut report);
        if layer.origin != LayerOrigin::Defaults {
            named.extend(layer.table.harness.iter().flat_map(BTreeMap::keys).cloned());
        }
        track_user_files(layer, &mut user_files, &mut report);
        let table = resolve_paths(layer.table.clone(), &layer.origin, env);
        let mut value = match serde_json::to_value(table) {
            Ok(Value::Object(value)) => value,
            Ok(_) => Map::new(),
            Err(source) => {
                report(ConfigError::Malformed(Arc::new(source)));
                continue;
            }
        };
        if let Err(problem) = flatten_slots(&mut value) {
            report(problem);
            continue;
        }
        for (slot, options) in value
            .remove("slots")
            .into_iter()
            .flat_map(|slots| match slots {
                Value::Object(slots) => slots,
                _ => Map::new(),
            })
        {
            match parse_slot(&slot, &options) {
                Ok((name, settings)) => slots.entry(name).or_default().extend(settings),
                Err(errors) => errors.into_iter().for_each(&mut report),
            }
        }
        if let Some(Value::Object(semantic)) =
            value.get("lint").and_then(|lint| lint.get("semantic"))
        {
            for key in semantic.keys() {
                set_by.insert(format!("lint.semantic.{key}"), origin.clone());
            }
        }
        if names_model(&value)
            && let Some(Value::Object(semantic)) = merged
                .get_mut("lint")
                .and_then(|lint| lint.get_mut("semantic"))
        {
            for key in ["model", "revision", "model_path"] {
                semantic.remove(key);
            }
        }
        for key in value.keys() {
            set_by.insert(key.clone(), origin.clone());
        }
        merge_layer(&mut merged, value, &|harness, table| {
            extend_paths(extensions, harness, table)
        });
    }
    user_files.retain(|_, files| !files.is_empty());
    let selection = select(&mut merged, &named);
    let origin_of = |key: &str| set_by.get(key).cloned().unwrap_or_else(|| last.clone());
    let table: wire::HeniaToml = match serde_json::from_value(Value::Object(merged)) {
        Ok(table) => table,
        Err(source) => {
            problems.push(Problem::new(
                last.clone(),
                ConfigError::Malformed(Arc::new(source)),
            ));
            return Err(problems);
        }
    };
    let harnesses = Harnesses {
        tables: BTreeMap::new(),
        user_files,
        selection,
    };
    let config = parse(table, harnesses, slots, &origin_of, &mut problems);
    if problems.is_empty() {
        Ok(config)
    } else {
        Err(problems)
    }
}

fn parse(
    table: wire::HeniaToml,
    harnesses: Harnesses,
    slots: BTreeMap<SlotName, SlotSettings>,
    origin_of: &dyn Fn(&str) -> Origin,
    problems: &mut Vec<Problem<ConfigError>>,
) -> Config {
    let mut report = |key: &str, kind| problems.push(Problem::new(origin_of(key), kind));
    let artifacts = table
        .artifacts
        .unwrap_or_default()
        .iter()
        .filter_map(|kind| kind.parse().ok())
        .collect();
    let artifacts = NonEmptySet::new(artifacts).map_or_else(ArtifactKinds::default, ArtifactKinds);
    let build = table.build.unwrap_or_default();
    let build = BuildSettings {
        output: OutputDir(PathBuf::from(
            build
                .output
                .filter(|output| !output.is_empty())
                .unwrap_or_else(|| ".henia/build".to_owned()),
        )),
        clean: if build.clean.unwrap_or(false) {
            Clean::Replace
        } else {
            Clean::Keep
        },
    };
    let lint_table = table.lint.unwrap_or_default();
    let semantic = SemanticSettings::try_from(lint_table.semantic.clone().unwrap_or_default())
        .unwrap_or_else(|errors| {
            for error in errors {
                let key = match error {
                    LintError::ModelAndPath | LintError::RepoId(_) => "lint.semantic.model",
                    LintError::RevisionWithoutModel => "lint.semantic.revision",
                    LintError::ModelRequired => "lint.semantic.enabled",
                    LintError::Rules(_) => "lint",
                };
                report(key, ConfigError::Lint(error));
            }
            SemanticSettings::default()
        });
    let lint = LintSettings::new(lint_table, semantic);
    let install = parse_install(table.install.unwrap_or_default(), &mut report);
    let tables = table
        .harness
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(harness, table)| Some((harness.parse().ok()?, table)))
        .collect();
    Config {
        artifacts,
        harnesses: Harnesses {
            tables,
            ..harnesses
        },
        shared: SharedTable(table.shared.unwrap_or_default()),
        build,
        lint,
        slots,
        install,
        catalog_skill: if table.install_henia_skill == Some(false) {
            CatalogSkill::Skip
        } else {
            CatalogSkill::Install
        },
    }
}

fn parse_install(
    tables: BTreeMap<String, wire::InstallToml>,
    report: &mut impl FnMut(&str, ConfigError),
) -> BTreeMap<HarnessName, InstallTarget> {
    let mut install = BTreeMap::new();
    for (harness, target) in tables {
        match harness.parse() {
            Ok(name) => {
                let target = if target.enabled == Some(false) {
                    InstallTarget::Disabled
                } else {
                    InstallTarget::Enabled {
                        path: target
                            .path
                            .filter(|path| !path.is_empty())
                            .map(|path| InstallPath(PathBuf::from(path))),
                    }
                };
                install.insert(name, target);
            }
            Err(source) => report(
                "install",
                ConfigError::Name {
                    key: format!("install.{harness}"),
                    source,
                },
            ),
        }
    }
    install
}

/// Reports a layer's `artifacts` that name no kind and an `isolation` no
/// project sets.
fn check_scalars(layer: &Layer, report: &mut impl FnMut(ConfigError)) {
    if layer.origin.is_user() {
        if layer.table.isolation.is_some() {
            report(ConfigError::IsolationOutsideProject("isolation".to_owned()));
        }
        for (name, table) in layer.table.harness.iter().flatten() {
            if table.isolation.is_some() {
                let key = format!("harness.{name}.isolation");
                report(ConfigError::IsolationOutsideProject(key));
            }
        }
    }
    for kind in layer.table.artifacts.iter().flatten() {
        if let Err(problem) = kind.parse::<ArtifactKind>() {
            report(problem);
        }
    }
}

/// Parses a layer's harness names, reporting those that do not parse, and
/// tracks the `[harness.X.files]` keys only user layers declare: a user layer
/// adds its keys, a later layer redeclaring one removes it.
fn track_user_files(
    layer: &Layer,
    user_files: &mut BTreeMap<HarnessName, BTreeSet<String>>,
    report: &mut impl FnMut(ConfigError),
) {
    let user = layer.origin.is_user();
    for (harness, table) in layer.table.harness.iter().flatten() {
        let name = match harness.parse::<HarnessName>() {
            Ok(name) => name,
            Err(source) => {
                report(ConfigError::Name {
                    key: format!("harness.{harness}"),
                    source,
                });
                continue;
            }
        };
        let files = table.files.iter().flat_map(BTreeMap::keys);
        if user {
            user_files.entry(name).or_default().extend(files.cloned());
        } else if let Some(owned) = user_files.get_mut(&name) {
            files.for_each(|file| {
                owned.remove(file);
            });
        }
    }
}

/// The provides of a `[package.slots]` table, keyed by full slot name.
pub(crate) fn package_slots(
    slots: BTreeMap<String, Value>,
) -> Result<BTreeMap<SlotName, SlotSettings>, Vec<ConfigError>> {
    let mut table = Map::from_iter([(
        "slots".to_owned(),
        Value::Object(slots.into_iter().collect()),
    )]);
    flatten_slots(&mut table).map_err(|error| vec![error])?;
    let mut parsed = BTreeMap::new();
    let mut errors = Vec::new();
    for (slot, options) in table
        .remove("slots")
        .into_iter()
        .flat_map(|slots| match slots {
            Value::Object(slots) => slots,
            _ => Map::new(),
        })
    {
        match parse_slot(&slot, &options) {
            Ok((name, settings)) => {
                parsed.insert(name, settings);
            }
            Err(slot_errors) => errors.extend(slot_errors),
        }
    }
    if errors.is_empty() {
        Ok(parsed)
    } else {
        Err(errors)
    }
}

fn parse_slot(slot: &str, options: &Value) -> Result<(SlotName, SlotSettings), Vec<ConfigError>> {
    let mut errors = Vec::new();
    let name = slot
        .parse::<SlotName>()
        .map_err(|source| {
            errors.push(ConfigError::Name {
                key: format!("slots.{slot}"),
                source,
            });
        })
        .ok();
    let mut entries = |option: &str| -> Vec<String> {
        match options.get(option) {
            None => Vec::new(),
            Some(value) => serde_json::from_value(value.clone()).unwrap_or_else(|_| {
                errors.push(ConfigError::SlotOption {
                    slot: slot.to_owned(),
                    option: option.to_owned(),
                });
                Vec::new()
            }),
        }
    };
    let (provide, disable) = (entries("provide"), entries("disable"));
    let mut settings = SlotSettings::default();
    for entry in provide {
        match entry.parse::<Provision>() {
            Ok(provision) if !settings.provide.contains(&provision) => {
                settings.provide.push(provision);
            }
            Ok(_) => {}
            Err(source) => errors.push(ConfigError::Slots {
                slot: slot.to_owned(),
                source,
            }),
        }
    }
    for entry in disable {
        match entry.parse::<SkillRef>() {
            Ok(skill) => settings.disable.push(skill),
            Err(source) => errors.push(ConfigError::Slots {
                slot: slot.to_owned(),
                source: SlotsError::Disable { entry, source },
            }),
        }
    }
    match name {
        Some(name) if errors.is_empty() => Ok((name, settings)),
        _ => Err(errors),
    }
}

/// Every unknown key of a layer, as dotted paths.
pub(crate) fn unknown_keys(table: &wire::HeniaToml) -> Vec<DottedPath> {
    let mut keys = Vec::new();
    let mut add = |prefix: &str, unknown: &BTreeMap<String, Value>| {
        keys.extend(unknown.keys().map(|key| {
            if prefix.is_empty() {
                key.clone()
            } else {
                format!("{prefix}.{key}")
            }
        }));
    };
    add("", &table.unknown);
    if let Some(build) = &table.build {
        add("build", &build.unknown);
    }
    if let Some(lint) = &table.lint {
        add("lint", &lint.unknown);
        for rule in lint.rules.iter().flatten() {
            add("lint.rules", &rule.unknown);
        }
        if let Some(semantic) = &lint.semantic {
            add("lint.semantic", &semantic.unknown);
        }
    }
    if let Some(preload) = &table.preload {
        add("preload", &preload.unknown);
        for rule in preload.refuse.iter().flatten() {
            add("preload.refuse", &rule.unknown);
        }
    }
    if let Some(resources) = &table.resources {
        add("resources", &resources.unknown);
    }
    for (name, dependency) in table.dependencies.iter().flatten() {
        add(&format!("dependencies.{name}"), &dependency.unknown);
    }
    for (name, target) in table.install.iter().flatten() {
        add(&format!("install.{name}"), &target.unknown);
    }
    for (name, harness) in table.harness.iter().flatten() {
        let prefix = format!("harness.{name}");
        add(&prefix, &harness.unknown);
        for (file, support) in harness.files.iter().flatten() {
            add(&format!("{prefix}.files.{file}"), &support.unknown);
        }
        if let Some(frontmatter) = &harness.frontmatter {
            add(&format!("{prefix}.frontmatter"), &frontmatter.unknown);
        }
        for (kind, artifacts) in [
            ("skills", &harness.skills),
            ("agents", &harness.agents),
            ("commands", &harness.commands),
        ] {
            if let Some(artifacts) = artifacts {
                add(&format!("{prefix}.{kind}"), &artifacts.unknown);
                if let Some(frontmatter) = &artifacts.frontmatter {
                    add(
                        &format!("{prefix}.{kind}.frontmatter"),
                        &frontmatter.unknown,
                    );
                }
            }
        }
    }
    let mut slot_keys = Vec::new();
    for (slot, options) in table.slots.iter().flatten() {
        collect_slot_keys(
            "slots",
            slot,
            options,
            &["provide", "disable"],
            &mut slot_keys,
        );
    }
    if let Some(package) = &table.package {
        add("package", &package.unknown);
        for (slot, options) in package.slots.iter().flatten() {
            collect_slot_keys("package.slots", slot, options, &["provide"], &mut slot_keys);
        }
    }
    keys.extend(slot_keys);
    keys.sort();
    keys.into_iter()
        .filter_map(|key| key.parse().ok())
        .collect()
}

fn collect_slot_keys(
    prefix: &str,
    name: &str,
    table: &Value,
    known: &[&str],
    keys: &mut Vec<String>,
) {
    let Value::Object(table) = table else { return };
    for (key, value) in table {
        if value.is_object() {
            collect_slot_keys(prefix, &format!("{name}.{key}"), value, known, keys);
        } else if !known.contains(&key.as_str()) {
            keys.push(format!("{prefix}.{name}.{key}"));
        }
    }
}

/// Resolves a layer's paths: `build.output` against its root;
/// `lint.semantic.model_path`, variables expanded, and
/// `harness.*.statusline.file` through [`layer_file`], as are a user layer's
/// `harness.*.files.*.source`.
fn resolve_paths(
    mut table: wire::HeniaToml,
    origin: &LayerOrigin,
    env: &Environment,
) -> wire::HeniaToml {
    let root = origin.root();
    let user = matches!(
        origin,
        LayerOrigin::User(_) | LayerOrigin::Local(LocalOf::User(_))
    );
    if let (Some(output), Some(root)) = (
        table.build.as_mut().and_then(|build| build.output.as_mut()),
        root,
    ) && !output.is_empty()
        && Path::new(output.as_str()).is_relative()
    {
        *output = root.join(output.as_str()).to_string_lossy().into_owned();
    }
    if let Some(path) = table
        .lint
        .as_mut()
        .and_then(|lint| lint.semantic.as_mut())
        .and_then(|semantic| semantic.model_path.as_mut())
        .filter(|path| !path.is_empty())
    {
        *path = layer_file(&expand_vars(path, env), root, env);
    }
    for harness in table.harness.iter_mut().flat_map(BTreeMap::values_mut) {
        if let Some(Value::String(file)) = harness
            .statusline
            .as_mut()
            .and_then(|statusline| statusline.get_mut("file"))
        {
            *file = layer_file(file, root, env);
        }
        if user {
            for source in harness
                .files
                .iter_mut()
                .flat_map(BTreeMap::values_mut)
                .filter(|file| file.package.is_none())
                .filter_map(|file| file.source.as_mut())
            {
                *source = layer_file(source, root, env);
            }
        }
    }
    table
}

/// A path a layer points to: `~/` under the home directory, an absolute path
/// as written, a relative one under the layer's root.
fn layer_file(path: &str, root: Option<&Path>, env: &Environment) -> String {
    let resolved = match (path.strip_prefix("~/"), root) {
        (Some(rest), _) => env.home.join(rest),
        (None, Some(root)) if Path::new(path).is_relative() => root.join(path),
        (None, _) => return path.to_owned(),
    };
    resolved.to_string_lossy().into_owned()
}

/// Go's `os.ExpandEnv` over `env`: `$NAME` and `${NAME}` expand, unset names
/// to nothing.
fn expand_vars(text: &str, env: &Environment) -> String {
    let mut expanded = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('$') {
        expanded.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let (name, width) = shell_name(after);
        match name {
            Some(name) => expanded.push_str(env.vars.get(name).map_or("", String::as_str)),
            None if width == 0 => expanded.push('$'),
            None => {}
        }
        rest = &after[width..];
    }
    expanded.push_str(rest);
    expanded
}

/// The variable name after a `$` and the bytes it spans, as Go's
/// `getShellName` reads them; no name with a width means malformed syntax the
/// expansion drops.
fn shell_name(text: &str) -> (Option<&str>, usize) {
    let special = |byte: u8| {
        matches!(
            byte,
            b'*' | b'#' | b'$' | b'@' | b'!' | b'?' | b'-' | b'0'..=b'9'
        )
    };
    match text.as_bytes() {
        [b'{', byte, b'}', ..] if special(*byte) => (text.get(1..2), 3),
        [b'{', ..] => match text[1..].find('}') {
            Some(0) => (None, 2),
            Some(end) => (text.get(1..=end), end + 2),
            None => (None, 1),
        },
        [byte, ..] if special(*byte) => (text.get(..1), 1),
        _ => {
            let end = text
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(text.len());
            (text.get(..end).filter(|name| !name.is_empty()), end)
        }
    }
}

/// Keys a layer's `[slots]` by full slot name: arrays are options, tables
/// extend the name.
fn flatten_slots(layer: &mut Map<String, Value>) -> Result<(), ConfigError> {
    fn walk(
        name: &str,
        table: Map<String, Value>,
        flat: &mut Map<String, Value>,
    ) -> Result<(), ConfigError> {
        let mut options = Map::new();
        for (key, value) in table {
            let full = if name.is_empty() {
                key.clone()
            } else {
                format!("{name}.{key}")
            };
            match value {
                Value::Object(sub) => walk(&full, sub, flat)?,
                _ if name.is_empty() => return Err(ConfigError::SlotTable(key)),
                value => {
                    options.insert(key, value);
                }
            }
        }
        if options.is_empty() {
            return Ok(());
        }
        if flat.contains_key(name) {
            return Err(ConfigError::SlotTwice(name.to_owned()));
        }
        flat.insert(name.to_owned(), Value::Object(options));
        Ok(())
    }
    let Some(Value::Object(slots)) = layer.remove("slots") else {
        return Ok(());
    };
    let mut flat = Map::new();
    walk("", slots, &mut flat)?;
    layer.insert("slots".to_owned(), Value::Object(flat));
    Ok(())
}

fn names_model(layer: &Map<String, Value>) -> bool {
    layer
        .get("lint")
        .and_then(|lint| lint.get("semantic"))
        .is_some_and(|semantic| {
            semantic.get("model").is_some() || semantic.get("model_path").is_some()
        })
}

/// The config paths of a harness, given its merged table, whose arrays
/// later layers extend.
type Extender<'a> = dyn Fn(&str, &Map<String, Value>) -> &'a [DottedPath] + 'a;

/// Merges a later layer into the merged tables.
fn merge_layer(
    merged: &mut Map<String, Value>,
    mut layer: Map<String, Value>,
    extend: &Extender<'_>,
) {
    let artifacts = layer.remove("artifacts");
    let shared = layer.remove("shared");
    let mut harness_overrides = BTreeMap::new();
    if let Some(Value::Object(harnesses)) = layer.get_mut("harness") {
        for (name, table) in harnesses.iter_mut() {
            let Value::Object(table) = table else {
                continue;
            };
            let overrides: Vec<(&str, Value)> = ["artifacts", "config", "statusline"]
                .into_iter()
                .filter_map(|key| table.remove(key).map(|value| (key, value)))
                .collect();
            harness_overrides.insert(name.clone(), overrides);
        }
    }
    profile::merge_tables(merged, layer, true);
    if let Some(artifacts) = artifacts {
        merged.insert("artifacts".to_owned(), artifacts);
    }
    if let Some(shared) = shared {
        merge_value(merged, "shared", shared, false);
    }
    for (name, overrides) in harness_overrides {
        let harnesses = merged
            .entry("harness")
            .or_insert_with(|| Value::Object(Map::new()));
        let Value::Object(harnesses) = harnesses else {
            continue;
        };
        let target = harnesses
            .entry(name.clone())
            .or_insert_with(|| Value::Object(Map::new()));
        let Value::Object(target) = target else {
            continue;
        };
        for (key, value) in overrides {
            if key == "config" {
                merge_config(target, extend(&name, target), value);
            } else {
                target.insert(key.to_owned(), value);
            }
        }
    }
}

/// Merges a later layer's `config` into a harness table: arrays replace,
/// except at the `extend` paths, where they keep the earlier items and add
/// the later ones not among them.
fn merge_config(harness: &mut Map<String, Value>, extend: &[DottedPath], config: Value) {
    let before = harness.get("config").and_then(Value::as_object).cloned();
    let later = config.as_object().cloned();
    merge_value(harness, "config", config, false);
    if let Some(Value::Object(merged)) = harness.get_mut("config") {
        for path in extend {
            let path: Vec<&str> = path.as_str().split('.').collect();
            extend_arrays(merged, before.as_ref(), later.as_ref(), &path);
        }
    }
}

/// Sets the array at `path` of `merged`, or each array of the table there,
/// to the `left` items followed by the `right` items not among them.
fn extend_arrays(
    merged: &mut Map<String, Value>,
    left: Option<&Map<String, Value>>,
    right: Option<&Map<String, Value>>,
    path: &[&str],
) {
    let Some((key, parents)) = path.split_last() else {
        return;
    };
    let (mut merged, mut left, mut right) = (Some(merged), left, right);
    for parent in parents {
        merged = merged
            .and_then(|table| table.get_mut(*parent))
            .and_then(Value::as_object_mut);
        left = left
            .and_then(|table| table.get(*parent))
            .and_then(Value::as_object);
        right = right
            .and_then(|table| table.get(*parent))
            .and_then(Value::as_object);
    }
    let Some(merged) = merged else { return };
    match (
        left.and_then(|table| table.get(*key)),
        right.and_then(|table| table.get(*key)),
    ) {
        (Some(Value::Object(left)), Some(Value::Object(right))) => {
            if let Some(Value::Object(table)) = merged.get_mut(*key) {
                for name in right.keys() {
                    extend_arrays(table, Some(left), Some(right), &[name]);
                }
            }
        }
        (Some(Value::Array(left)), Some(Value::Array(right))) => {
            let mut items = left.clone();
            for item in right {
                if !items.contains(item) {
                    items.push(item.clone());
                }
            }
            merged.insert((*key).to_owned(), Value::Array(items));
        }
        _ => {}
    }
}

/// Keeps only the `named` harnesses of `merged`, when a layer names any.
fn select(merged: &mut Map<String, Value>, named: &BTreeSet<String>) -> Selection {
    if named.is_empty() {
        return Selection::AllPresets;
    }
    if let Some(Value::Object(harnesses)) = merged.get_mut("harness") {
        harnesses.retain(|name, _| named.contains(name));
    }
    Selection::Named
}

/// The profile the embedded defaults give each harness.
pub(crate) fn preset_profiles() -> BTreeMap<String, String> {
    Layer::defaults()
        .table
        .harness
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(harness, table)| Some((harness, table.profile?)))
        .collect()
}

/// The paths `extensions` gives the profile of the harness's preset, which
/// decides its config files, or else the profile `table` names.
fn extend_paths<'a>(
    extensions: &'a profile::Extensions,
    harness: &str,
    table: &Map<String, Value>,
) -> &'a [DottedPath] {
    profile::deciding_profile(harness, table.get("profile").and_then(Value::as_str))
        .filter(|profile| profile.package().is_none())
        .map_or(&[], |profile| extensions.paths(profile.name()))
}

fn merge_value(table: &mut Map<String, Value>, key: &str, value: Value, concat: bool) {
    profile::merge_tables(table, Map::from_iter([(key.to_owned(), value)]), concat);
}

/// The raw files runtime settings read.
#[derive(Debug, Clone, Default)]
pub struct RuntimeSources {
    user: Option<wire::RuntimeToml>,
    project: Option<wire::RuntimeToml>,
    project_local: Option<wire::RuntimeToml>,
}

impl RuntimeSources {
    /// The user file, the project file and the project's `.local`, which
    /// feeds only `resources.link`.
    #[must_use]
    pub fn new(
        user: Option<wire::RuntimeToml>,
        project: Option<wire::RuntimeToml>,
        project_local: Option<wire::RuntimeToml>,
    ) -> Self {
        Self {
            user,
            project,
            project_local,
        }
    }

    /// The sources an isolated project reads: of the user's, `[preload]`
    /// alone, whose limits on what runs no project lifts.
    #[must_use]
    pub fn isolated(mut self) -> Self {
        if let Some(user) = &mut self.user {
            user.resources = None;
        }
        self
    }
}

/// Preload, disclosure and link settings, read beside the merged config.
#[derive(Debug, Clone)]
pub struct RuntimeSettings {
    preload: Result<preload::Settings, PreloadConfigError>,
    disclosure: Disclosure,
    links: ResourceLinks,
}

impl RuntimeSettings {
    /// The preload settings, or the setting henia refuses.
    #[must_use]
    pub fn preload(&self) -> &Result<preload::Settings, PreloadConfigError> {
        &self.preload
    }

    /// Whether `show` lists resources.
    #[must_use]
    pub fn disclosure(&self) -> Disclosure {
        self.disclosure
    }

    /// How package resources reach skills.
    #[must_use]
    pub fn links(&self) -> ResourceLinks {
        self.links
    }
}

/// Reads the runtime settings: `preload` and `resources.disclosure` from the
/// user and project files, project scalars winning and refuse rules
/// concatenating; `resources.link` from the project file and its `.local`.
#[must_use]
pub fn runtime(sources: RuntimeSources) -> RuntimeSettings {
    let resources = |layer: &Option<wire::RuntimeToml>| {
        layer.as_ref().and_then(|layer| layer.resources.clone())
    };
    let last = |layers: [Option<bool>; 2]| layers.into_iter().flatten().last();
    let disclosure = last([
        resources(&sources.user).and_then(|resources| resources.disclosure),
        resources(&sources.project).and_then(|resources| resources.disclosure),
    ]);
    let link = last([
        resources(&sources.project).and_then(|resources| resources.link),
        resources(&sources.project_local).and_then(|resources| resources.link),
    ]);
    let preload = |layer: Option<wire::RuntimeToml>| layer.and_then(|layer| layer.preload);
    RuntimeSettings {
        preload: preload::Settings::from_layers(preload(sources.user), preload(sources.project)),
        disclosure: if disclosure == Some(false) {
            Disclosure::Hidden
        } else {
            Disclosure::Listed
        },
        links: if link == Some(true) {
            ResourceLinks::Linked
        } else {
            ResourceLinks::Copied
        },
    }
}

#[cfg(test)]
mod tests;
