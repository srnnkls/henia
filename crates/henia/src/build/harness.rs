//! Building one harness: the documents its packages render, expanded
//! together, with their resources, the catalog, support and config files.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use satz::markdown::{Document, Frontmatter};
use serde_json::Value;

use super::{
    ArtifactId, BuildError, DocumentOutcome, HarnessBuild, OutputContent, OutputFile, OutputOrigin,
    RenderContext, Warning,
};
use crate::artifact::{self, Artifact, Source};
use crate::component::{self, DeclOrigin, Declaration, DocId, Expansion, Targets, Unit};
use crate::config::{ArtifactKind, Config};
use crate::library::{self, Library, LibrarySkill, Package, PackageSettings, Tier};
use crate::name::{ArtifactName, HarnessName, PackageName, RelPath};
use crate::profile::{self, HarnessConfig, ProfileError, ProfileLayers};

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
    let targets: BTreeMap<_, _> = harnesses
        .iter()
        .map(|harness| (harness.name().clone(), harness.variables().clone()))
        .collect();
    let packages = Packages::new(library, declarations, layers);
    harnesses
        .iter()
        .map(|harness| {
            let targets = Targets {
                target: harness.name().clone(),
                harnesses: targets.clone(),
            };
            Build::new(library, config, &packages, harness, context).run(&targets)
        })
        .collect()
}

/// The harness `name` of `config` as `table` configures it.
fn harness_config(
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

/// What each built package renders with: its components and, for a
/// dependency that configures it, its own config.
struct Packages<'a> {
    library: &'a Library,
    declarations: BTreeMap<PackageName, Vec<Declaration>>,
    layers: &'a ProfileLayers,
}

impl<'a> Packages<'a> {
    fn new(library: &'a Library, project: &[Declaration], layers: &'a ProfileLayers) -> Self {
        let declarations = library
            .packages()
            .iter()
            .map(|package| (package.name().clone(), components(package, project)))
            .collect();
        Self {
            library,
            declarations,
            layers,
        }
    }

    fn package(&self, name: &PackageName) -> Option<&'a Package> {
        self.library
            .packages()
            .iter()
            .find(|package| package.name() == name)
    }

    fn built(&self, name: &PackageName) -> bool {
        self.package(name)
            .is_some_and(|package| package.tier() != Tier::Global)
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
                PackageSettings::Configured(config) if package.tier() == Tier::Dependency => {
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
fn components(package: &Package, project: &[Declaration]) -> Vec<Declaration> {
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

/// A document of the build, how it renders and the files beside it.
struct Pending<'a> {
    doc: DocId,
    id: ArtifactId,
    artifact: Artifact,
    harness: HarnessConfig,
    files: &'a [(RelPath, Source)],
}

/// One harness's build.
struct Build<'a> {
    library: &'a Library,
    config: &'a Config,
    packages: &'a Packages<'a>,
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
        packages: &'a Packages<'a>,
        harness: &'a HarnessConfig,
        context: &'a RenderContext,
    ) -> Self {
        Self {
            library,
            config,
            packages,
            harness,
            context,
            files: BTreeMap::new(),
            records: Vec::new(),
            warnings: Vec::new(),
            failures: Vec::new(),
        }
    }

    fn skills(&self) -> impl Iterator<Item = &'a LibrarySkill> + use<'a> {
        let packages = self.packages;
        self.library
            .ordered()
            .filter(move |(package, _, _)| packages.built(package.name()))
            .map(|(_, _, skill)| skill)
    }

    fn run(mut self, targets: &Targets) -> Result<HarnessBuild, BuildError> {
        let projected: BTreeSet<_> = self
            .skills()
            .filter(|skill| self.harness.projects_skill(skill.id().name()))
            .map(|skill| skill.id().clone())
            .collect();
        let served: BTreeSet<String> = self
            .skills()
            .filter(|skill| {
                let manual = skill
                    .frontmatter()
                    .get("henia")
                    .and_then(|henia| henia.get("auto_invoke"))
                    == Some(&Value::Bool(false));
                !projected.contains(skill.id()) || manual
            })
            .map(|skill| skill.id().name().to_string())
            .collect();
        let (units, pending) = self.documents(&projected)?;
        let expansions = component::expand(&units, targets, self.library)
            .into_iter()
            .collect();
        self.render(pending, expansions, &served)?;
        let failed: BTreeSet<_> = self.failures.iter().map(|(id, _)| id.clone()).collect();
        let built: Vec<_> = self
            .skills()
            .filter(|skill| {
                projected.contains(skill.id())
                    && !failed.contains(&ArtifactId::Skill(skill.id().clone()))
            })
            .collect();
        for skill in built {
            self.resources(skill)?;
        }
        self.catalog(&projected)?;
        for file in self.harness.support_files() {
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
        let (files, warnings) = self
            .harness
            .config_files(
                &self.config.shared().as_map().clone().into_iter().collect(),
                self.context,
                &output.to_string_lossy(),
            )
            .map_err(|message| BuildError::Harness {
                harness: self.harness.name().clone(),
                message,
            })?;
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

    /// A unit per document of the built packages, resources included, and
    /// the documents the harness renders.
    fn documents(
        &mut self,
        projected: &BTreeSet<library::SkillId>,
    ) -> Result<(Vec<Unit>, Vec<Pending<'a>>), BuildError> {
        let mut units = Vec::new();
        let mut pending = Vec::new();
        let mut harnesses: BTreeMap<PackageName, HarnessConfig> = BTreeMap::new();
        for skill in self.skills() {
            let package = skill.id().package();
            let harness = self.package_harness(&mut harnesses, package)?;
            let doc = DocId::Skill(skill.id().clone());
            let raw: serde_json::Map<String, Value> =
                skill.frontmatter().clone().into_iter().collect();
            let scope = harness.scope(&raw);
            let declarations = self.packages.declarations[package].clone();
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
                units.push(Unit {
                    doc: DocId::Resource(skill.id().clone(), rel),
                    document: body(source),
                    declarations: declarations.clone(),
                    scope: scope.clone(),
                });
            }
            let main = Source::new(skill.main(), skill.main_text().to_owned());
            units.push(Unit {
                doc: doc.clone(),
                document: body(&main),
                declarations,
                scope,
            });
            if !projected.contains(skill.id()) {
                continue;
            }
            let id = ArtifactId::Skill(skill.id().clone());
            match artifact::compile(skill, &harness) {
                Ok(compiled) => pending.push(Pending {
                    doc,
                    id,
                    artifact: Artifact::Skill(Box::new(compiled)),
                    harness,
                    files: &[],
                }),
                Err(problems) => self.fail(id, &skill.main(), &problems),
            }
        }
        self.artifact_documents(&mut harnesses, &mut units, &mut pending)?;
        Ok((units, pending))
    }

    /// A unit per command and agent of the built packages, and those the
    /// harness renders.
    fn artifact_documents(
        &mut self,
        harnesses: &mut BTreeMap<PackageName, HarnessConfig>,
        units: &mut Vec<Unit>,
        pending: &mut Vec<Pending<'a>>,
    ) -> Result<(), BuildError> {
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
                let (package, source) = (&entry.package, &entry.main);
                if !self.packages.built(package) {
                    continue;
                }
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
                let harness = self.package_harness(harnesses, package)?;
                units.push(Unit {
                    doc: doc.clone(),
                    document: document.clone(),
                    declarations: self.packages.declarations[package].clone(),
                    scope: harness.scope(&profile::json_frontmatter(frontmatter)),
                });
                if self.harness.projects(kind, name) {
                    pending.push(Pending {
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
        self.failures
            .push((id, DocumentOutcome::Failed { error, canonical }));
    }

    /// The harness the documents of `package` render for, once per package.
    fn package_harness(
        &self,
        harnesses: &mut BTreeMap<PackageName, HarnessConfig>,
        package: &PackageName,
    ) -> Result<HarnessConfig, BuildError> {
        if let Some(harness) = harnesses.get(package) {
            return Ok(harness.clone());
        }
        let harness = self.packages.harness(package, self.harness)?;
        harnesses.insert(package.clone(), harness.clone());
        Ok(harness)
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
    fn catalog(&mut self, projected: &BTreeSet<library::SkillId>) -> Result<(), BuildError> {
        if !self.harness.catalog() {
            return Ok(());
        }
        let mut entries = Vec::new();
        for skill in self.skills() {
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

/// The body of the Markdown file `source`, its frontmatter left out.
fn body(source: &Source) -> Document {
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
