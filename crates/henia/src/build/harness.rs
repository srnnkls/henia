//! Building one harness: the documents its packages render, expanded
//! together, with their resources, the catalog, support and config files.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use satz::Frontend as _;
use satz::lint::Severity;
use satz::markdown::{Document, Frontmatter};
use serde_json::Value;

use super::{
    ArtifactId, BuildError, DocumentOutcome, HarnessBuild, InstallScope, OutputContent, OutputFile,
    OutputOrigin, RenderContext, Warning,
};
use crate::artifact::{self, Artifact, Source, SupportOrigin};
use crate::component::{
    self, DeclOrigin, Declaration, Diagnostic, DiagnosticId, DocId, Expansion, Targets, Unit,
};
use crate::config::{ArtifactKind, Config, Environment, Layer};
use crate::library::{self, Library, LibrarySkill, Package, PackageSettings, SkillId, Tier};
use crate::name::{ArtifactName, HarnessName, PackageName, RelPath, VarName};
use crate::profile::{self, Extensions, HarnessConfig, ProfileError, ProfileLayers};
use crate::reference::MARKDOWN;
use crate::template::{Binding, Scope};

/// Builds every harness `config` names.
pub(super) fn build(
    library: &Library,
    config: &Config,
    layers: &ProfileLayers,
    declarations: &[Declaration],
    context: &RenderContext,
) -> Result<Vec<HarnessBuild>, BuildError> {
    configs(library, config, layers, context)?
        .iter()
        .map(|harness| {
            let plan = plan(library, config, layers, declarations, harness, context)?;
            Build::new(library, config, harness, context).run(plan)
        })
        .collect()
}

/// Each harness `context` renders, parsed from [`tables`].
pub(crate) fn configs(
    library: &Library,
    config: &Config,
    layers: &ProfileLayers,
    context: &RenderContext,
) -> Result<Vec<HarnessConfig>, BuildError> {
    tables(library, config, context)
        .iter()
        .map(|(name, (table, owner))| harness_config(name, table, owner, layers))
        .collect()
}

/// Each harness `context` renders, its table and the config the table
/// parses against: `config`'s, or, for a harness a package that owns its
/// harness configures, the first such package's own with the project's
/// modes and strictness and the project's support files beside its own.
/// With such packages, `config` adds only the harnesses it names.
pub(crate) fn tables<'c>(
    library: &'c Library,
    config: &'c Config,
    context: &RenderContext,
) -> BTreeMap<HarnessName, (profile::wire::HarnessTable, &'c Config)> {
    let mut owned: BTreeMap<HarnessName, (profile::wire::HarnessTable, &'c Config)> =
        BTreeMap::new();
    for package in library.packages() {
        let PackageSettings::Configured(own) = package.settings() else {
            continue;
        };
        if !owns_harness(context, package.tier()) {
            continue;
        }
        for name in own.harnesses().keys() {
            let Some(table) = own.build().harnesses().tables().get(name) else {
                continue;
            };
            if let Entry::Vacant(free) = owned.entry(name.clone()) {
                let table = owner_table(library, config, context, name, package, table);
                free.insert((table, own.build()));
            }
        }
    }
    let project = config.harnesses().tables().iter();
    if owned.is_empty() {
        return project
            .map(|(name, table)| (name.clone(), (table.clone(), config)))
            .collect();
    }
    if config.harnesses().selection() == crate::config::Selection::Named {
        for (name, table) in project {
            owned
                .entry(name.clone())
                .or_insert_with(|| (table.clone(), config));
        }
    }
    owned
}

/// The table `package` gives the harness `name`: its support file sources
/// rooted in the package, then the project's own beside them; the
/// project's mode lists applied and its strictness.
fn owner_table(
    library: &Library,
    config: &Config,
    context: &RenderContext,
    name: &HarnessName,
    package: &Package,
    table: &profile::wire::HarnessTable,
) -> profile::wire::HarnessTable {
    let mut table = table.clone();
    for file in table.files.iter_mut().flat_map(BTreeMap::values_mut) {
        if let Some(source) = file.source.as_mut()
            && std::path::Path::new(source.as_str()).is_relative()
        {
            *source = package
                .root()
                .join(source.as_str())
                .to_string_lossy()
                .into_owned();
        }
    }
    let project = config.harnesses().tables().get(name);
    if let Some(files) = project.and_then(|project| project.files.as_ref()) {
        let own = table.files.get_or_insert_with(BTreeMap::new);
        for (path, file) in files {
            own.entry(path.clone()).or_insert_with(|| file.clone());
        }
    }
    table.strict = Some(project.and_then(|project| project.strict).unwrap_or(false));
    owner_modes(library, config, context, name, table)
}

/// `table` with the project's mode lists for the harness `name` applied,
/// outside a global install.
fn owner_modes(
    library: &Library,
    config: &Config,
    context: &RenderContext,
    name: &HarnessName,
    mut table: profile::wire::HarnessTable,
) -> profile::wire::HarnessTable {
    if matches!(context, RenderContext::Install(InstallScope::Global)) {
        return table;
    }
    let project = config.harnesses().tables().get(name);
    let own = |kind: ArtifactKind| own_artifacts(library, kind);
    let listed =
        |kind: fn(&profile::wire::HarnessTable) -> &Option<profile::wire::ArtifactsToml>| {
            project.and_then(|project| kind(project).as_ref())
        };
    table.skills = Some(project_modes(
        table.skills.take(),
        listed(|table| &table.skills),
        &own(ArtifactKind::Skills),
    ));
    table.commands = Some(project_modes(
        table.commands.take(),
        listed(|table| &table.commands),
        &own(ArtifactKind::Commands),
    ));
    table.agents = Some(project_modes(
        table.agents.take(),
        listed(|table| &table.agents),
        &own(ArtifactKind::Agents),
    ));
    table
}

/// The names of the project package's artifacts of `kind`.
fn own_artifacts(library: &Library, kind: ArtifactKind) -> Vec<String> {
    let project = |package: &PackageName| {
        library
            .packages()
            .iter()
            .any(|known| known.name() == package && known.tier() == Tier::Project)
    };
    let documents = match kind {
        ArtifactKind::Skills => {
            return library
                .ordered()
                .filter(|(package, _, _)| package.tier() == Tier::Project)
                .map(|(_, id, _)| id.name().to_string())
                .collect();
        }
        ArtifactKind::Commands => library.commands(),
        ArtifactKind::Agents => library.agents(),
        ArtifactKind::Config => return Vec::new(),
    };
    documents
        .iter()
        .filter(|document| project(&document.package))
        .filter_map(|document| artifact::document_name(document.main.path(), kind).ok())
        .map(|name| name.to_string())
        .collect()
}

/// `modes` with the project's `listed` modes applied, and the project's
/// `own` artifacts it does not list given its default, static when it sets
/// none.
fn project_modes(
    modes: Option<profile::wire::ArtifactsToml>,
    listed: Option<&profile::wire::ArtifactsToml>,
    own: &[String],
) -> profile::wire::ArtifactsToml {
    let mut modes = modes.unwrap_or_default();
    let empty = profile::wire::ArtifactsToml::default();
    let listed = listed.unwrap_or(&empty);
    let fallback = listed
        .default
        .clone()
        .unwrap_or_else(|| "static".to_owned());
    let mut assigned: BTreeMap<String, String> = own
        .iter()
        .map(|name| (name.clone(), fallback.clone()))
        .collect();
    for (mode, names) in [
        ("static", &listed.static_names),
        ("dynamic", &listed.dynamic),
        ("hybrid", &listed.hybrid),
    ] {
        for name in names.iter().flatten() {
            assigned.insert(name.clone(), mode.to_owned());
        }
    }
    let mut lists: BTreeMap<String, Vec<String>> = [
        ("static", modes.static_names.take()),
        ("dynamic", modes.dynamic.take()),
        ("hybrid", modes.hybrid.take()),
    ]
    .into_iter()
    .map(|(mode, names)| (mode.to_owned(), names.unwrap_or_default()))
    .collect();
    for (name, mode) in assigned {
        for names in lists.values_mut() {
            names.retain(|listed| *listed != name);
        }
        lists.entry(mode).or_default().push(name);
    }
    let mut take = |mode: &str| lists.remove(mode).filter(|names| !names.is_empty());
    modes.static_names = take("static");
    modes.dynamic = take("dynamic");
    modes.hybrid = take("hybrid");
    modes
}

/// The harness `name` of `config` as `table` configures it.
pub(crate) fn harness_config(
    name: &HarnessName,
    table: &profile::wire::HarnessTable,
    config: &Config,
    layers: &ProfileLayers,
) -> Result<HarnessConfig, BuildError> {
    let none = BTreeSet::new();
    let user_files = config.harnesses().user_files().get(name).unwrap_or(&none);
    HarnessConfig::try_from((
        name.clone(),
        table.clone(),
        layers,
        user_files,
        config.artifacts(),
    ))
    .map_err(|errors| BuildError::Harness {
        harness: name.clone(),
        message: errors
            .iter()
            .map(|error| match error {
                ProfileError::Harness { message, .. } => message.clone(),
                other => other.to_string(),
            })
            .collect::<Vec<_>>()
            .join("; "),
    })
}

/// Each harness's variables as components read them: the presets', then
/// each dependency's tables, then `config`'s.
pub(crate) fn targets(
    library: &Library,
    config: &Config,
) -> BTreeMap<HarnessName, BTreeMap<VarName, String>> {
    let presets = defaults().harnesses().tables().clone();
    let dependencies = library
        .packages()
        .iter()
        .filter_map(|package| match package.settings() {
            PackageSettings::Configured(own) => Some(own.build().harnesses().tables().clone()),
            _ => None,
        });
    let mut targets: BTreeMap<HarnessName, BTreeMap<VarName, String>> = BTreeMap::new();
    for layer in std::iter::once(presets)
        .chain(dependencies)
        .chain(std::iter::once(config.harnesses().tables().clone()))
    {
        for (name, table) in layer {
            let variables = targets.entry(name).or_default();
            for (key, value) in table.variables.into_iter().flatten() {
                if let Ok(key) = key.parse() {
                    variables.insert(key, value);
                }
            }
        }
    }
    targets
}

/// The config of the embedded defaults alone.
pub(crate) fn defaults() -> Config {
    crate::config::merge(
        &[Layer::defaults()],
        &Environment::default(),
        &Extensions::embedded(),
    )
    .unwrap_or_else(|_| unreachable!("the embedded defaults merge"))
}

/// What one harness expands and renders, for build and lint alike.
pub(crate) struct Plan<'a> {
    /// A unit per document of the built packages, resources included.
    pub(crate) units: Vec<Unit>,
    /// The tier and source of each unit, by index.
    pub(crate) sources: Vec<(Tier, Source)>,
    /// The documents the harness renders.
    pub(crate) pending: Vec<Pending<'a>>,
    /// The skills the harness serves through `henia show`.
    pub(crate) served: BTreeSet<String>,
    /// The harness expanded for and every harness's variables.
    pub(crate) targets: Targets,
    /// The skills built into the harness.
    pub(crate) projected: BTreeSet<SkillId>,
    /// The documents that do not compile.
    pub(crate) failures: Vec<(ArtifactId, DocumentOutcome)>,
    /// The errors each file holds before expansion: its source-stage
    /// component checks, and a frontmatter that does not transform.
    pub(crate) failed: BTreeMap<String, Vec<Diagnostic>>,
}

/// A document the harness renders, with its package's harness and the
/// files beside it.
pub(crate) struct Pending<'a> {
    pub(crate) doc: DocId,
    pub(crate) id: ArtifactId,
    pub(crate) artifact: Artifact,
    pub(crate) harness: HarnessConfig,
    pub(crate) files: &'a [(RelPath, Source)],
}

/// The plan of `harness` over the packages of `library` that `context`
/// renders.
///
/// # Errors
///
/// When a dependency's harness table does not parse, or a command or agent
/// neither parses nor yields a name.
pub(crate) fn plan<'a>(
    library: &'a Library,
    config: &Config,
    layers: &ProfileLayers,
    declarations: &[Declaration],
    harness: &HarnessConfig,
    context: &RenderContext,
) -> Result<Plan<'a>, BuildError> {
    let packages = Packages::new(library, config, declarations, layers, context);
    let mut planner = Planner {
        library,
        packages: &packages,
        harness,
        known: known(library),
        harnesses: BTreeMap::new(),
        checked: BTreeMap::new(),
        plan: Plan {
            units: Vec::new(),
            sources: Vec::new(),
            pending: Vec::new(),
            served: BTreeSet::new(),
            targets: Targets {
                target: harness.name().clone(),
                harnesses: targets(library, config),
            },
            projected: BTreeSet::new(),
            failures: Vec::new(),
            failed: BTreeMap::new(),
        },
    };
    planner.skills()?;
    planner.documents()?;
    planner.check();
    let mut plan = planner.plan;
    plan.served = built_skills(library, context)
        .filter(|skill| !plan.projected.contains(skill.id()) || manual(skill))
        .map(|skill| skill.id().name().to_string())
        .collect();
    Ok(plan)
}

/// Whether only the user invokes `skill`: its `henia.auto_invoke` is false.
pub(crate) fn manual(skill: &LibrarySkill) -> bool {
    skill
        .frontmatter()
        .get("henia")
        .and_then(|henia| henia.get("auto_invoke"))
        == Some(&Value::Bool(false))
}

/// The skills of the packages `context` renders.
fn built_skills<'a>(
    library: &'a Library,
    context: &RenderContext,
) -> impl Iterator<Item = &'a LibrarySkill> {
    library
        .ordered()
        .filter(|(package, _, _)| renders(context, package.tier()))
        .map(|(_, _, skill)| skill)
}

/// Whether `context` renders the packages of `tier`: a global install the
/// global packages only, every other render all but them.
fn renders(context: &RenderContext, tier: Tier) -> bool {
    let global = matches!(context, RenderContext::Install(InstallScope::Global));
    (tier == Tier::Global) == global
}

/// Whether a package of `tier` renders `context` with its own config's
/// harness table: a global package in a global install, a dependency
/// otherwise.
fn owns_harness(context: &RenderContext, tier: Tier) -> bool {
    match context {
        RenderContext::Install(InstallScope::Global) => tier == Tier::Global,
        _ => tier == Tier::Dependency,
    }
}

/// The names each package's skills know: their frontmatter keys and
/// `henia.variables`.
pub(crate) fn known(library: &Library) -> BTreeMap<PackageName, BTreeSet<VarName>> {
    let mut known: BTreeMap<PackageName, BTreeSet<VarName>> = BTreeMap::new();
    for (package, _, skill) in library.ordered() {
        let frontmatter = skill.frontmatter();
        let variables = frontmatter
            .get("henia")
            .and_then(|henia| henia.get("variables"))
            .and_then(Value::as_object)
            .into_iter()
            .flat_map(serde_json::Map::keys);
        known.entry(package.name().clone()).or_default().extend(
            frontmatter
                .keys()
                .chain(variables)
                .filter_map(|key| key.parse().ok()),
        );
    }
    known
}

/// What each built package renders with: its components and, for a
/// package that owns its harness, its own config.
struct Packages<'a> {
    library: &'a Library,
    config: &'a Config,
    declarations: BTreeMap<PackageName, Vec<Declaration>>,
    layers: &'a ProfileLayers,
    context: &'a RenderContext,
}

impl<'a> Packages<'a> {
    fn new(
        library: &'a Library,
        config: &'a Config,
        project: &[Declaration],
        layers: &'a ProfileLayers,
        context: &'a RenderContext,
    ) -> Self {
        let declarations = library
            .packages()
            .iter()
            .map(|package| (package.name().clone(), components(package, project)))
            .collect();
        Self {
            library,
            config,
            declarations,
            layers,
            context,
        }
    }

    fn package(&self, name: &PackageName) -> Option<&'a Package> {
        self.library
            .packages()
            .iter()
            .find(|package| package.name() == name)
    }

    /// The harness a package's documents render for: its own config's
    /// table with the project's mode lists when it writes one for the
    /// harness, else the project's.
    fn harness(
        &self,
        name: &PackageName,
        project: &HarnessConfig,
    ) -> Result<HarnessConfig, BuildError> {
        let harness = project.name();
        let owner = self
            .package(name)
            .and_then(|package| match package.settings() {
                PackageSettings::Configured(own)
                    if owns_harness(self.context, package.tier())
                        && own.harnesses().contains_key(harness) =>
                {
                    let table = own.build().harnesses().tables().get(harness)?;
                    Some((own.build(), table))
                }
                _ => None,
            });
        let Some((own, table)) = owner else {
            return Ok(project.clone());
        };
        let table = owner_modes(
            self.library,
            self.config,
            self.context,
            harness,
            table.clone(),
        );
        harness_config(harness, &table, own, self.layers)
    }
}

/// The components a package's documents expand with: the project's, or a
/// dependency's own over the built-ins.
pub(crate) fn components(package: &Package, project: &[Declaration]) -> Vec<Declaration> {
    if package.tier() == Tier::Project {
        return project.to_vec();
    }
    let builtins = project
        .iter()
        .filter(|declaration| matches!(declaration.origin(), DeclOrigin::Builtin(_)))
        .cloned();
    match package.settings() {
        PackageSettings::Configured(config) => builtins
            .chain(config.components().iter().cloned())
            .collect(),
        _ => builtins.collect(),
    }
}

/// A plan in the making.
struct Planner<'a, 'p> {
    library: &'a Library,
    packages: &'p Packages<'p>,
    harness: &'p HarnessConfig,
    known: BTreeMap<PackageName, BTreeSet<VarName>>,
    harnesses: BTreeMap<PackageName, HarnessConfig>,
    /// The documents of each package, for its source-stage checks.
    checked: BTreeMap<PackageName, Vec<Source>>,
    plan: Plan<'a>,
}

impl Planner<'_, '_> {
    /// A unit per skill document of the built packages, resources included,
    /// and the skills the harness renders.
    fn skills(&mut self) -> Result<(), BuildError> {
        let library = self.library;
        for (package, _, skill) in library.ordered() {
            if !renders(self.packages.context, package.tier()) {
                continue;
            }
            let harness = self.package_harness(package.name())?;
            let doc = DocId::Skill(skill.id().clone());
            let raw: serde_json::Map<String, Value> =
                skill.frontmatter().clone().into_iter().collect();
            let scope = scope(
                &self.known,
                &self.plan.targets,
                &harness,
                package.name(),
                &raw,
            );
            let mut untemplated = None;
            for source in skill.files() {
                let Some(rel) = skill
                    .relative(source)
                    .and_then(|rel| rel.parse::<RelPath>().ok())
                else {
                    continue;
                };
                let markdown = rel
                    .as_path()
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("md"));
                if rel.as_str() == "SKILL.md" || !markdown {
                    continue;
                }
                let resource = DocId::Resource(skill.id().clone(), rel);
                let document = templated_body(source, &scope).map_or_else(
                    |message| {
                        untemplated.get_or_insert((source.path().to_owned(), message));
                        body(source)
                    },
                    |(document, _)| document,
                );
                self.unit(
                    resource,
                    package,
                    source.clone(),
                    document,
                    &scope,
                    &harness,
                );
            }
            let main = Source::new(skill.main(), skill.main_text().to_owned());
            let document = match templated_body(&main, &scope) {
                Ok((document, _)) => document,
                Err(message) => {
                    untemplated.get_or_insert((main.path().to_owned(), message));
                    body(&main)
                }
            };
            self.untransformed(&main, &raw, &harness);
            self.unit(doc.clone(), package, main, document, &scope, &harness);
            if !harness.projects_skill(skill.id().name()) {
                continue;
            }
            self.plan.projected.insert(skill.id().clone());
            let id = ArtifactId::Skill(skill.id().clone());
            if let Some((file, message)) = untemplated {
                let canonical = file.to_string_lossy().into_owned();
                let error = BuildError::Document {
                    file: canonical.clone(),
                    message: format!("error [invalid-template] {message}"),
                };
                self.plan
                    .failures
                    .push((id, DocumentOutcome::Failed { error, canonical }));
                continue;
            }
            match artifact::compile(skill, &harness) {
                Ok(compiled) => self.plan.pending.push(Pending {
                    doc,
                    id,
                    artifact: Artifact::Skill(Box::new(compiled)),
                    harness,
                    files: &[],
                }),
                Err(problems) => self.fail(id, &skill.main(), &problems),
            }
        }
        Ok(())
    }

    /// A unit per command and agent of the built packages, and those the
    /// harness renders.
    fn documents(&mut self) -> Result<(), BuildError> {
        let library = self.library;
        for (kind, documents) in [
            (ArtifactKind::Commands, library.commands()),
            (ArtifactKind::Agents, library.agents()),
        ] {
            let identify = |name: ArtifactName| match kind {
                ArtifactKind::Agents => ArtifactId::Agent(name),
                _ => ArtifactId::Command(name),
            };
            for entry in documents {
                let source = &entry.main;
                let Some(package) = self
                    .packages
                    .package(&entry.package)
                    .filter(|package| renders(self.packages.context, package.tier()))
                else {
                    continue;
                };
                let parsed = match artifact::parse_document(source.clone(), kind) {
                    Ok(parsed) => parsed,
                    Err(problems) => {
                        let error = BuildError::Document {
                            file: source.path().to_string_lossy().into_owned(),
                            message: joined(&problems),
                        };
                        let Ok(name) = artifact::document_name(source.path(), kind) else {
                            return Err(error);
                        };
                        self.fail(identify(name), source.path(), &problems);
                        continue;
                    }
                };
                let (name, document, frontmatter) = match &parsed {
                    Artifact::Command(command) => {
                        (command.name(), command.body(), command.frontmatter())
                    }
                    Artifact::Agent(agent) => (agent.name(), agent.body(), agent.frontmatter()),
                    Artifact::Skill(_) | Artifact::Support(_) => continue,
                };
                let id = identify(name.clone());
                let doc = match kind {
                    ArtifactKind::Agents => DocId::Agent(id.clone()),
                    _ => DocId::Command(id.clone()),
                };
                let harness = self.package_harness(package.name())?;
                let raw = profile::json_frontmatter(frontmatter);
                let scope = scope(
                    &self.known,
                    &self.plan.targets,
                    &harness,
                    package.name(),
                    &raw,
                );
                let lines = Frontmatter::parse(&source.path().to_string_lossy(), source.text())
                    .value
                    .map_or(0, |head| head.lines);
                self.untransformed(source, &raw, &harness);
                self.unit(
                    doc.clone(),
                    package,
                    source.clone(),
                    past_frontmatter(document.clone(), lines),
                    &scope,
                    &harness,
                );
                if self.harness.projects(kind, name) {
                    self.plan.pending.push(Pending {
                        doc,
                        id,
                        artifact: parsed,
                        harness,
                        files: &entry.files,
                    });
                }
            }
        }
        Ok(())
    }

    fn unit(
        &mut self,
        doc: DocId,
        package: &Package,
        source: Source,
        document: Document,
        scope: &Scope,
        harness: &HarnessConfig,
    ) {
        self.checked
            .entry(package.name().clone())
            .or_default()
            .push(source.clone());
        self.plan.units.push(Unit {
            doc,
            document,
            declarations: self.packages.declarations[package.name()].clone(),
            scope: scope.clone(),
            variables: harness.variables().clone(),
        });
        self.plan.sources.push((package.tier(), source));
    }

    /// Records the error of the document `source` when its frontmatter
    /// `raw` does not transform for `harness`.
    fn untransformed(
        &mut self,
        source: &Source,
        raw: &serde_json::Map<String, Value>,
        harness: &HarnessConfig,
    ) {
        if let Some(diagnostic) = untransformed(source, raw, harness) {
            let file = diagnostic.origin().file().to_owned();
            self.plan.failed.entry(file).or_default().push(diagnostic);
        }
    }

    /// Adds the errors of the source-stage component checks of each
    /// package's documents.
    fn check(&mut self) {
        let checked = std::mem::take(&mut self.checked);
        let packages = checked.iter().map(|(package, sources)| {
            let declarations = self.packages.declarations[package].as_slice();
            (package, sources.as_slice(), declarations)
        });
        for (file, errors) in source_checks(packages, &self.known, &self.plan.targets) {
            self.plan.failed.entry(file).or_default().extend(errors);
        }
    }

    /// Records that the document `id`, read from `file`, failed with
    /// `problems`.
    fn fail<E: std::fmt::Display>(
        &mut self,
        id: ArtifactId,
        file: &std::path::Path,
        problems: &[crate::problem::Problem<E>],
    ) {
        let canonical = file.to_string_lossy().into_owned();
        let error = BuildError::Document {
            file: canonical.clone(),
            message: joined(problems),
        };
        self.plan
            .failures
            .push((id, DocumentOutcome::Failed { error, canonical }));
    }

    /// The harness the documents of `package` render for, once per package.
    fn package_harness(&mut self, package: &PackageName) -> Result<HarnessConfig, BuildError> {
        if let Some(harness) = self.harnesses.get(package) {
            return Ok(harness.clone());
        }
        let harness = self.packages.harness(package, self.harness)?;
        self.harnesses.insert(package.clone(), harness.clone());
        Ok(harness)
    }
}

/// One harness's build.
struct Build<'a> {
    library: &'a Library,
    config: &'a Config,
    harness: &'a HarnessConfig,
    context: &'a RenderContext,
    files: BTreeMap<RelPath, OutputFile>,
    records: Vec<crate::reference::ResolutionRecord>,
    warnings: Vec<Warning>,
    failures: Vec<(ArtifactId, DocumentOutcome)>,
    transforms: BTreeMap<ArtifactId, String>,
}

impl<'a> Build<'a> {
    fn new(
        library: &'a Library,
        config: &'a Config,
        harness: &'a HarnessConfig,
        context: &'a RenderContext,
    ) -> Self {
        Self {
            library,
            config,
            harness,
            context,
            files: BTreeMap::new(),
            records: Vec::new(),
            warnings: Vec::new(),
            failures: Vec::new(),
            transforms: BTreeMap::new(),
        }
    }

    fn run(mut self, plan: Plan<'a>) -> Result<HarnessBuild, BuildError> {
        let Plan {
            units,
            pending,
            served,
            targets,
            projected,
            failures,
            failed,
            ..
        } = plan;
        self.failures = failures;
        let expansions: BTreeMap<DocId, Expansion> =
            component::expand_for_render(&units, &targets, self.library, &failed)
                .into_iter()
                .collect();
        let whole: BTreeSet<ArtifactId> = pending
            .iter()
            .filter(|document| match &document.id {
                ArtifactId::Skill(id) => !document.harness.hybrid_skill(id.name()),
                _ => false,
            })
            .map(|document| document.id.clone())
            .collect();
        self.render(pending, expansions, &served)?;
        let failed: BTreeSet<_> = self.failures.iter().map(|(id, _)| id.clone()).collect();
        let built: Vec<_> = built_skills(self.library, self.context)
            .filter(|skill| {
                let id = ArtifactId::Skill(skill.id().clone());
                whole.contains(&id) && !failed.contains(&id)
            })
            .collect();
        for skill in built {
            self.resources(skill)?;
        }
        self.catalog(&projected)?;
        for file in self.harness.support_files() {
            let source = file.source();
            let local = source.is_relative()
                && library::clean(&source.to_string_lossy())
                    .parse::<RelPath>()
                    .is_ok();
            let packaged = source.is_absolute()
                && self.library.packages().iter().any(|package| {
                    package.tier() != Tier::Project && source.starts_with(package.root())
                });
            if file.origin() == SupportOrigin::Project && !local && !packaged {
                return Err(BuildError::Harness {
                    harness: self.harness.name().clone(),
                    message: format!("invalid supporting file source {:?}", source.display()),
                });
            }
            if let Some((path, output)) = profile::support(file, self.context) {
                self.insert(path, output)?;
            }
        }
        let output = self
            .config
            .build()
            .output()
            .as_path()
            .join(self.harness.name().as_str());
        let invalid = |message| BuildError::Harness {
            harness: self.harness.name().clone(),
            message,
        };
        let (files, mut warnings, omitted) = self
            .harness
            .config_files(
                &self.config.shared().as_map().clone().into_iter().collect(),
                self.context,
                &output.to_string_lossy(),
            )
            .map_err(invalid)?;
        warnings.extend(self.harness.omissions(&omitted).map_err(invalid)?);
        for (path, file) in files {
            self.insert(path, file)?;
        }
        self.warnings
            .extend(warnings.into_iter().map(|message| Warning {
                source: None,
                harness: self.harness.name().clone(),
                message,
            }));
        Ok(HarnessBuild {
            harness: self.harness.name().clone(),
            files: self.files,
            records: self.records,
            warnings: self.warnings,
            failures: self.failures,
            transforms: self.transforms,
            served,
        })
    }

    /// Renders each pending document from its expansion; a document that
    /// stops or fails joins the failures.
    fn render(
        &mut self,
        pending: Vec<Pending<'a>>,
        mut expansions: BTreeMap<DocId, Expansion>,
        served: &BTreeSet<String>,
    ) -> Result<(), BuildError> {
        for document in pending {
            let name = match &document.id {
                ArtifactId::Skill(id) => id.name().to_string(),
                ArtifactId::Agent(name) | ArtifactId::Command(name) => name.to_string(),
            };
            let transform = format!(
                "{}: transform {name} for {}",
                source_path(&document.artifact),
                self.harness.name()
            );
            let body = match expansions.remove(&document.doc) {
                Some(Expansion::Expanded(body)) => body,
                Some(Expansion::Diagnostics(diagnostics)) => {
                    self.transforms.insert(document.id.clone(), transform);
                    self.failures
                        .push((document.id, DocumentOutcome::Stopped(diagnostics)));
                    continue;
                }
                None => continue,
            };
            let projection =
                match document
                    .harness
                    .render(&document.artifact, Some(&body), served, self.library)
                {
                    Ok(projection) => projection,
                    Err(error) => {
                        let canonical = profile::source_file(&document.artifact);
                        self.transforms.insert(document.id.clone(), transform);
                        self.failures
                            .push((document.id, DocumentOutcome::Failed { error, canonical }));
                        continue;
                    }
                };
            for (path, file) in projection.files {
                self.insert(path, file)?;
            }
            let dir = match &document.id {
                ArtifactId::Agent(name) => format!("{}/{name}", ArtifactKind::Agents),
                ArtifactId::Command(name) => format!("{}/{name}", ArtifactKind::Commands),
                ArtifactId::Skill(id) => format!("{}/{}", ArtifactKind::Skills, id.name()),
            };
            for (rel, source) in document.files {
                self.resource(&document.id, &dir, rel.clone(), source)?;
            }
            self.records.push(projection.record);
            let warnings = projection.warnings.into_iter().map(|message| Warning {
                source: Some(source_path(&document.artifact).into()),
                harness: self.harness.name().clone(),
                message,
            });
            self.warnings.extend(warnings);
        }
        Ok(())
    }

    fn insert(&mut self, path: RelPath, file: OutputFile) -> Result<(), BuildError> {
        match self.files.entry(path) {
            Entry::Occupied(taken) => Err(BuildError::Collision {
                path: taken.key().clone(),
            }),
            Entry::Vacant(free) => {
                free.insert(file);
                Ok(())
            }
        }
    }

    /// The skill's own files and the package files it maps, beside its main
    /// file.
    fn resources(&mut self, skill: &LibrarySkill) -> Result<(), BuildError> {
        let id = ArtifactId::Skill(skill.id().clone());
        let dir = format!("{}/{}", ArtifactKind::Skills, skill.id().name());
        let mut own = BTreeSet::new();
        for source in skill.files() {
            let Some(rel) = skill
                .relative(source)
                .and_then(|rel| rel.parse::<RelPath>().ok())
            else {
                continue;
            };
            if rel.as_str() == "SKILL.md" {
                continue;
            }
            own.insert(rel.clone());
            self.resource(&id, &dir, rel, source)?;
        }
        let Ok(declared) = library::skill_resources(&skill.main(), skill.main_text()) else {
            return Ok(());
        };
        for (path, source) in skill.package_files() {
            if !own.contains(path) {
                self.resource(&id, &dir, path.clone(), source)?;
            }
        }
        let placed: Vec<&RelPath> = own
            .iter()
            .chain(skill.package_files().iter().map(|(path, _)| path))
            .collect();
        for (at, resource) in declared.package() {
            let held = placed.iter().any(|path| {
                declared
                    .mapping(path)
                    .is_some_and(|(mapping, _)| mapping == at)
            });
            if !held {
                let (artifact::PackageResource::File(path)
                | artifact::PackageResource::Directory(path)) = resource.clone();
                return Err(BuildError::PackageResource {
                    skill: skill.id().clone(),
                    path,
                });
            }
        }
        Ok(())
    }

    /// The file `source` copied to `rel` below the artifact directory `dir`.
    fn resource(
        &mut self,
        id: &ArtifactId,
        dir: &str,
        rel: RelPath,
        source: &Source,
    ) -> Result<(), BuildError> {
        let path = format!("{dir}/{rel}").parse().unwrap_or_else(|_| {
            unreachable!("an artifact directory and a relative path join to one")
        });
        let file = OutputFile::new(
            OutputContent::Copy {
                source: source.path().to_owned(),
            },
            OutputOrigin::Resource(id.clone(), rel),
        );
        self.insert(path, file)
    }

    /// The catalog skill listing the skills the harness serves.
    fn catalog(&mut self, projected: &BTreeSet<SkillId>) -> Result<(), BuildError> {
        if !self.harness.catalog() {
            return Ok(());
        }
        let mut entries = Vec::new();
        for skill in built_skills(self.library, self.context) {
            let name = skill.id().name().to_string();
            if projected.contains(skill.id()) {
                if name == "henia" {
                    return Err(BuildError::CatalogCollision(self.harness.name().clone()));
                }
                continue;
            }
            let description = skill
                .frontmatter()
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let description = description.split_whitespace().collect::<Vec<_>>().join(" ");
            entries.push((name, description));
        }
        if entries.is_empty() {
            return Ok(());
        }
        entries.sort();
        let (path, file) =
            self.harness
                .catalog_file(&entries)
                .map_err(|message| BuildError::Harness {
                    harness: self.harness.name().clone(),
                    message,
                })?;
        self.insert(path, file)
    }
}

/// The error of the document `source` when its frontmatter `raw` does not
/// transform for `harness`.
pub(crate) fn untransformed(
    source: &Source,
    raw: &serde_json::Map<String, Value>,
    harness: &HarnessConfig,
) -> Option<Diagnostic> {
    let message = harness.untransformed(raw)?;
    let origin = satz::Origin::new(source.path().to_string_lossy(), None)
        .unwrap_or_else(|_| unreachable!("the origin names a file"));
    Some(Diagnostic::error(
        DiagnosticId::Untransformed,
        origin,
        message,
    ))
}

/// The errors of the source-stage component checks of each package's
/// documents with its components, by file; a template field reads every name
/// its package knows and every harness variable.
pub(crate) fn source_checks<'s>(
    packages: impl IntoIterator<Item = (&'s PackageName, &'s [Source], &'s [Declaration])>,
    known: &BTreeMap<PackageName, BTreeSet<VarName>>,
    targets: &Targets,
) -> BTreeMap<String, Vec<Diagnostic>> {
    let variables = targets.harnesses.values().flat_map(BTreeMap::keys);
    let mut failed: BTreeMap<String, Vec<Diagnostic>> = BTreeMap::new();
    for (package, sources, declarations) in packages {
        let known: BTreeSet<VarName> = known
            .get(package)
            .into_iter()
            .flatten()
            .chain(variables.clone())
            .cloned()
            .collect();
        let checked = component::check(sources, declarations, &known);
        for diagnostic in checked {
            if diagnostic.severity() != Severity::Error {
                continue;
            }
            let errors = failed
                .entry(diagnostic.origin().file().to_owned())
                .or_default();
            if !errors.contains(&diagnostic) {
                errors.push(diagnostic);
            }
        }
    }
    failed
}

/// The scope of a document of `package` with frontmatter `raw`: every name
/// its package knows and every variable of the target, then its own and its
/// harness's values, so another package's variables stay blank in it.
pub(crate) fn scope(
    known: &BTreeMap<PackageName, BTreeSet<VarName>>,
    targets: &Targets,
    harness: &HarnessConfig,
    package: &PackageName,
    raw: &serde_json::Map<String, Value>,
) -> Scope {
    let target = targets.harnesses.get(&targets.target).into_iter().flatten();
    known
        .get(package)
        .into_iter()
        .flatten()
        .chain(target.map(|(name, _)| name))
        .map(|name| (name.clone(), Binding::Absent))
        .chain(harness.scope(raw))
        .collect()
}

/// The body of the Markdown file `source` rendered as a template over
/// `scope`, its code spans and blocks kept literal, and the problems of its
/// markup.
///
/// # Errors
///
/// When the body is no template or reads a name outside `scope`.
pub(crate) fn templated_body(
    source: &Source,
    scope: &Scope,
) -> Result<(Document, Vec<Diagnostic>), String> {
    let file = source.path().to_string_lossy();
    let text = source.text();
    let (head, shift) = Frontmatter::parse(&file, text)
        .value
        .map_or((0, 0), |head| (head.body, head.lines));
    let text = &text[head..];
    let rendered = if text.contains("{{") || text.contains("{%") {
        let (masked, code) = masked_code(&file, text);
        let template = crate::template::parse(
            crate::template::TemplateName::new(file.clone().into_owned()),
            masked,
        )
        .map_err(|problem| problem.kind().to_string())?;
        match crate::template::render(&template, scope, crate::template::Site::Body) {
            crate::template::Rendered::Text(rendered) => unmasked(rendered, &code),
            crate::template::Rendered::Undefined { names, .. } => {
                return Err(format!("{} is undefined", names.first()));
            }
            crate::template::Rendered::Failed { message, .. } => return Err(message),
        }
    } else {
        text.to_owned()
    };
    let parsed = Document::parse(&file, &rendered);
    Ok((
        past_frontmatter(parsed.value, shift),
        component::markup_diagnostics(parsed.problems, shift),
    ))
}

/// `text` with each code span and block in place of a placeholder, and the
/// code each placeholder stands for.
fn masked_code(file: &str, text: &str) -> (String, Vec<String>) {
    let tree = MARKDOWN.parse(file, text);
    let mut spans: Vec<_> = tree
        .root()
        .descendants()
        .filter(|node| node.node().kind == "code")
        .filter_map(|node| Some(node.node().position.as_ref()?.span()))
        .collect();
    spans.sort_by_key(|span| span.start);
    let mut masked = String::with_capacity(text.len());
    let mut code = Vec::new();
    let mut at = 0;
    for span in spans {
        if span.start < at {
            continue;
        }
        masked.push_str(&text[at..span.start]);
        masked.push_str(&placeholder(code.len()));
        code.push(text[span.clone()].to_owned());
        at = span.end;
    }
    masked.push_str(&text[at..]);
    (masked, code)
}

/// `rendered` with each placeholder of [`masked_code`] its code again.
fn unmasked(mut rendered: String, code: &[String]) -> String {
    for (index, code) in code.iter().enumerate() {
        rendered = rendered.replace(&placeholder(index), code);
    }
    rendered
}

fn placeholder(index: usize) -> String {
    format!("\u{E000}{index}\u{E001}")
}

/// The source of `artifact` as henia-go names it: a skill's directory, and
/// an agent's or a command's directory or file.
fn source_path(artifact: &Artifact) -> String {
    let file = std::path::PathBuf::from(profile::source_file(artifact));
    let main = [
        ArtifactKind::Skills,
        ArtifactKind::Agents,
        ArtifactKind::Commands,
    ]
    .into_iter()
    .filter_map(artifact::main_file_name)
    .any(|main| file.file_name().is_some_and(|name| name == main));
    match file.parent() {
        Some(dir) if main => dir.to_string_lossy().into_owned(),
        _ => file.to_string_lossy().into_owned(),
    }
}

/// The body of the Markdown file `source`, its frontmatter left out.
pub(crate) fn body(source: &Source) -> Document {
    let file = source.path().to_string_lossy();
    let text = source.text();
    let (head, lines) = Frontmatter::parse(&file, text)
        .value
        .map_or((0, 0), |head| (head.body, head.lines));
    past_frontmatter(Document::parse(&file, &text[head..]).value, lines)
}

/// `document`, parsed from a body below `lines` lines of frontmatter, with
/// each origin a line of its file.
fn past_frontmatter(mut document: Document, lines: u32) -> Document {
    fn shift(items: &mut [satz::markdown::Item], lines: u32) {
        for item in items {
            item.origin = item
                .origin
                .with_position(item.origin.position().map(|at| at.shifted(lines)));
            shift(&mut item.children, lines);
        }
    }
    shift(&mut document.children, lines);
    document
}

fn joined<E: std::fmt::Display>(problems: &[crate::problem::Problem<E>]) -> String {
    problems
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}
