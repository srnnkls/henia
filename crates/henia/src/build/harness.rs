//! Building one harness: the documents its packages render, expanded
//! together, with their resources, the catalog, support and config files.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use satz::markdown::{Document, Frontmatter};
use serde_json::Value;

use super::{
    ArtifactId, BuildError, DocumentOutcome, HarnessBuild, InstallScope, OutputContent, OutputFile,
    OutputOrigin, RenderContext, Warning,
};
use crate::artifact::{self, Artifact, Source, SupportOrigin};
use crate::component::{self, DeclOrigin, Declaration, DocId, Expansion, Targets, Unit};
use crate::config::{ArtifactKind, Config, Environment, Layer};
use crate::library::{self, Library, LibrarySkill, Package, PackageSettings, SkillId, Tier};
use crate::name::{ArtifactName, HarnessName, PackageName, RelPath, VarName};
use crate::profile::{self, Extensions, HarnessConfig, ProfileError, ProfileLayers};
use crate::template::{Binding, Scope};

/// Builds every harness `config` names.
pub(super) fn build(
    library: &Library,
    config: &Config,
    layers: &ProfileLayers,
    declarations: &[Declaration],
    context: &RenderContext,
) -> Result<Vec<HarnessBuild>, BuildError> {
    let harnesses = config
        .harnesses()
        .tables()
        .iter()
        .map(|(name, table)| harness_config(name, table, config, layers))
        .collect::<Result<Vec<_>, _>>()?;
    harnesses
        .iter()
        .map(|harness| {
            let plan = plan(library, config, layers, declarations, harness, context)?;
            Build::new(library, config, harness, context).run(plan)
        })
        .collect()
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
    let packages = Packages::new(library, declarations, layers, context);
    let projected: BTreeSet<SkillId> = built_skills(library, context)
        .filter(|skill| harness.projects_skill(skill.id().name()))
        .map(|skill| skill.id().clone())
        .collect();
    let served = built_skills(library, context)
        .filter(|skill| !projected.contains(skill.id()) || manual(skill))
        .map(|skill| skill.id().name().to_string())
        .collect();
    let mut planner = Planner {
        library,
        packages: &packages,
        harness,
        known: known(library),
        harnesses: BTreeMap::new(),
        plan: Plan {
            units: Vec::new(),
            sources: Vec::new(),
            pending: Vec::new(),
            served,
            targets: Targets {
                target: harness.name().clone(),
                harnesses: targets(library, config),
            },
            projected,
            failures: Vec::new(),
        },
    };
    planner.skills()?;
    planner.documents()?;
    Ok(planner.plan)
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
    declarations: BTreeMap<PackageName, Vec<Declaration>>,
    layers: &'a ProfileLayers,
    context: &'a RenderContext,
}

impl<'a> Packages<'a> {
    fn new(
        library: &'a Library,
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
    /// table, the project's settings layered over it, when it configures
    /// the harness.
    fn harness(
        &self,
        name: &PackageName,
        project: &HarnessConfig,
    ) -> Result<HarnessConfig, BuildError> {
        let own = self
            .package(name)
            .and_then(|package| match package.settings() {
                PackageSettings::Configured(config)
                    if owns_harness(self.context, package.tier()) =>
                {
                    Some(config.build())
                }
                _ => None,
            });
        let table =
            own.and_then(|config| Some((config, config.harnesses().tables().get(project.name())?)));
        match table {
            Some((config, table)) => harness_config(project.name(), table, config, self.layers),
            None => Ok(project.clone()),
        }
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
                let document = body(source);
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
            let document = body(&main);
            self.unit(doc.clone(), package, main, document, &scope, &harness);
            if !self.plan.projected.contains(skill.id()) {
                continue;
            }
            let id = ArtifactId::Skill(skill.id().clone());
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
                self.unit(
                    doc.clone(),
                    package,
                    source.clone(),
                    document.clone(),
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
        self.plan.units.push(Unit {
            doc,
            document,
            declarations: self.packages.declarations[package.name()].clone(),
            scope: scope.clone(),
            variables: harness.variables().clone(),
        });
        self.plan.sources.push((package.tier(), source));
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
            ..
        } = plan;
        self.failures = failures;
        let expansions = component::expand(&units, &targets, self.library)
            .into_iter()
            .collect();
        self.render(pending, expansions, &served)?;
        let failed: BTreeSet<_> = self.failures.iter().map(|(id, _)| id.clone()).collect();
        let built: Vec<_> = built_skills(self.library, self.context)
            .filter(|skill| {
                projected.contains(skill.id())
                    && !self.harness.hybrid_skill(skill.id().name())
                    && !failed.contains(&ArtifactId::Skill(skill.id().clone()))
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
            if file.origin() == SupportOrigin::Project && !local {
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
        self.warnings.extend(
            warnings
                .into_iter()
                .map(|warning| Warning(format!("{}: {warning}", self.harness.name()))),
        );
        Ok(HarnessBuild {
            harness: self.harness.name().clone(),
            files: self.files,
            records: self.records,
            warnings: self.warnings,
            failures: self.failures,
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
            let body = match expansions.remove(&document.doc) {
                Some(Expansion::Expanded(body)) => body,
                Some(Expansion::Diagnostics(diagnostics)) => {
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
            let warnings = projection.warnings.into_iter().map(|warning| {
                Warning(format!(
                    "{} ({}): {warning}",
                    body.file,
                    self.harness.name()
                ))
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

/// The body of the Markdown file `source`, its frontmatter left out.
pub(crate) fn body(source: &Source) -> Document {
    let file = source.path().to_string_lossy();
    let text = source.text();
    let head = Frontmatter::parse(&file, text)
        .value
        .map_or(0, |head| head.body);
    Document::parse(&file, &text[head..]).value
}

fn joined<E: std::fmt::Display>(problems: &[crate::problem::Problem<E>]) -> String {
    problems
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}
