//! Building one harness: the documents its packages render, expanded
//! together, with their resources, the catalog, support and config files.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use satz::Frontend as _;
use satz::lint::Severity;
use satz::markdown::{Document, Frontmatter};
use serde_json::Value;

use super::{
    ArtifactId, BuildError, DocumentOutcome, HarnessBuild, InstallScope, OutputContent, OutputFile,
    OutputOrigin, RenderContext, Warning,
};
use crate::artifact::{self, Artifact, Source, SupportFile, SupportOrigin};
use crate::component::{
    self, DeclOrigin, Declaration, Diagnostic, DiagnosticId, DocId, Expansion, Targets, Unit,
};
use crate::config::{ArtifactKind, Config, Environment, Layer};
use crate::library::{self, Library, LibrarySkill, Package, SkillId, Tier};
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
    configs(config, layers)?
        .iter()
        .map(|harness| {
            let plan = plan(library, config, declarations, harness, context)?;
            Build::new(library, config, harness, context).run(plan)
        })
        .collect()
}

/// Each harness `config` names, parsed from its table.
pub(crate) fn configs(
    config: &Config,
    layers: &ProfileLayers,
) -> Result<Vec<HarnessConfig>, BuildError> {
    config
        .harnesses()
        .tables()
        .iter()
        .map(|(name, table)| harness_config(name, table, config, layers))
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
/// `config`'s.
pub(crate) fn targets(config: &Config) -> BTreeMap<HarnessName, BTreeMap<VarName, String>> {
    let presets = defaults().harnesses().tables().clone();
    let mut targets: BTreeMap<HarnessName, BTreeMap<VarName, String>> = BTreeMap::new();
    for layer in [presets, config.harnesses().tables().clone()] {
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
/// When a command or agent neither parses nor yields a name.
pub(crate) fn plan<'a>(
    library: &'a Library,
    config: &Config,
    declarations: &[Declaration],
    harness: &HarnessConfig,
    context: &RenderContext,
) -> Result<Plan<'a>, BuildError> {
    let packages = Packages::new(library, declarations, context);
    let mut planner = Planner {
        library,
        packages: &packages,
        harness,
        known: known(library),
        checked: BTreeMap::new(),
        plan: Plan {
            units: Vec::new(),
            sources: Vec::new(),
            pending: Vec::new(),
            served: BTreeSet::new(),
            targets: Targets {
                target: harness.name().clone(),
                harnesses: targets(config),
            },
            projected: BTreeSet::new(),
            failures: Vec::new(),
            failed: BTreeMap::new(),
        },
    };
    planner.skills();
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

/// What each built package renders with: its components.
struct Packages<'a> {
    library: &'a Library,
    declarations: BTreeMap<PackageName, Vec<Declaration>>,
    context: &'a RenderContext,
}

impl<'a> Packages<'a> {
    fn new(library: &'a Library, project: &[Declaration], context: &'a RenderContext) -> Self {
        let declarations = library
            .packages()
            .iter()
            .map(|package| (package.name().clone(), components(package, project)))
            .collect();
        Self {
            library,
            declarations,
            context,
        }
    }

    fn package(&self, name: &PackageName) -> Option<&'a Package> {
        self.library
            .packages()
            .iter()
            .find(|package| package.name() == name)
    }
}

/// The components a package's documents expand with: the project's, or a
/// package's own over the built-ins and the user's.
pub(crate) fn components(package: &Package, project: &[Declaration]) -> Vec<Declaration> {
    if package.tier() == Tier::Project {
        return project.to_vec();
    }
    project
        .iter()
        .filter(|declaration| {
            matches!(
                declaration.origin(),
                DeclOrigin::Builtin(_) | DeclOrigin::User(_)
            )
        })
        .chain(package.components())
        .cloned()
        .collect()
}

/// A plan in the making.
struct Planner<'a, 'p> {
    library: &'a Library,
    packages: &'p Packages<'p>,
    harness: &'p HarnessConfig,
    known: BTreeMap<PackageName, BTreeSet<VarName>>,
    /// The documents of each package, for its source-stage checks.
    checked: BTreeMap<PackageName, Vec<Source>>,
    plan: Plan<'a>,
}

impl Planner<'_, '_> {
    /// A unit per skill document of the built packages, resources included,
    /// and the skills the harness renders.
    fn skills(&mut self) {
        let library = self.library;
        for (package, _, skill) in library.ordered() {
            if !renders(self.packages.context, package.tier()) {
                continue;
            }
            let harness = self.harness.clone();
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
                let harness = self.harness.clone();
                let raw = profile::json_frontmatter(frontmatter);
                let scope = scope(
                    &self.known,
                    &self.plan.targets,
                    &harness,
                    package.name(),
                    &raw,
                );
                let lines = Frontmatter::parse(&Arc::new(satz::tree::Source::new(
                    source.path().to_string_lossy(),
                    source.text(),
                )))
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
            let file = match file.origin() {
                SupportOrigin::Package(package) => self.offered(file, package)?,
                SupportOrigin::Project
                    if !(file.source().is_relative()
                        && library::clean(&file.source().to_string_lossy())
                            .parse::<RelPath>()
                            .is_ok()) =>
                {
                    return Err(BuildError::Harness {
                        harness: self.harness.name().clone(),
                        message: format!(
                            "invalid supporting file source {:?}",
                            file.source().display()
                        ),
                    });
                }
                _ => file.clone(),
            };
            if let Some((path, output)) = profile::support(&file, self.context) {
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

    /// `file` with its source in `package`, which must offer it.
    fn offered(
        &self,
        file: &SupportFile,
        package: &PackageName,
    ) -> Result<SupportFile, BuildError> {
        let source = file.source().to_string_lossy();
        let refused = |message: String| BuildError::Harness {
            harness: self.harness.name().clone(),
            message: format!("files.{}: {message}", file.output()),
        };
        let owner = self
            .library
            .packages()
            .iter()
            .find(|known| {
                known.name() == package
                    && known.tier() != Tier::Project
                    && renders(self.context, known.tier())
            })
            .ok_or_else(|| refused(format!("no package {package} sources {source:?}")))?;
        let Some(confined) = owner.offer_of(&source) else {
            return Err(refused(format!(
                "package {package} does not offer {source:?} in its [package] files"
            )));
        };
        Ok(file.offered(owner.root().join(file.source()), confined))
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
    let origin = satz::Origin::new(
        Arc::new(satz::tree::Source::new(source.path().to_string_lossy(), "")),
        None,
    )
    .unwrap_or_else(|_| unreachable!("a whole-file origin fits any source"));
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
    let (head, shift) = Frontmatter::parse(&Arc::new(satz::tree::Source::new(file.as_ref(), text)))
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
    let parsed = Document::parse(&Arc::new(satz::tree::Source::new(file, rendered)), 0);
    Ok((
        past_frontmatter(parsed.value, shift),
        component::markup_diagnostics(parsed.problems, shift),
    ))
}

/// `text` with each code span and block in place of a placeholder, and the
/// code each placeholder stands for.
fn masked_code(file: &str, text: &str) -> (String, Vec<String>) {
    let tree = MARKDOWN.parse(&Arc::new(satz::tree::Source::new(file, text)));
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
    let (head, lines) = Frontmatter::parse(&Arc::new(satz::tree::Source::new(file.as_ref(), text)))
        .value
        .map_or((0, 0), |head| (head.body, head.lines));
    past_frontmatter(
        Document::parse(&Arc::new(satz::tree::Source::new(file, &text[head..])), 0).value,
        lines,
    )
}

/// `document`, parsed from a body below `lines` lines of frontmatter, with
/// each origin a line of its file.
fn past_frontmatter(mut document: Document, lines: u32) -> Document {
    fn shift(items: &mut [satz::markdown::Item], lines: u32) {
        for item in items {
            if let Ok(origin) = item
                .origin
                .with_position(item.origin.position().map(|at| at.shifted(lines)))
            {
                item.origin = origin;
            }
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
