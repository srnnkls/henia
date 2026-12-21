//! Projecting one canonical artifact into a harness: its frontmatter through
//! templates, renames, value maps and the profile; its body through
//! listings, links, references and directives; its output paths.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;

use satz::Frontend as _;
use satz::markdown::{Document, RenderFormat};
use serde_json::{Map, Value, json};

use super::compile::yaml;
use super::{
    ArtifactMode, ConfigInput, DirectiveFormat, FileId, HarnessConfig, Layout, PreloadSupport,
    Profiling, Schemas, SkillMode, SkillTarget, Statusline, StatuslineSource, Strictness,
};
use crate::artifact::{Artifact, SupportFile, SupportOrigin};
use crate::build::{
    ArtifactId, BuildError, DocumentOutcome, InstallScope, OutputContent, OutputFile, OutputOrigin,
    RenderContext, text,
};
use crate::config::{ArtifactKind, HENIA_SKILL};
use crate::library::Library;
use crate::name::{ArtifactName, HarnessName, RelPath, SkillName, VarName};
use crate::reference::{
    MARKDOWN, RefForm, RefKindTag, RefTarget, Reference, Resolution, ResolutionRecord,
};
use crate::template::{self, Binding, Rendered, Scope, Site, TemplateName};

/// Marks a rendered reference while directives render, so its span can be
/// found in the output.
// shortcut: authored text holding U+E000 or U+E001 loses its record; upgrade
// when satz renders with an offset map.
const OPEN: char = '\u{E000}';
const CLOSE: char = '\u{E001}';

/// A rendered artifact.
pub(crate) struct Projection {
    /// Its main file and sidecars.
    pub(crate) files: Vec<(RelPath, OutputFile)>,
    /// The references its main file renders.
    pub(crate) record: ResolutionRecord,
    /// What the profile omitted.
    pub(crate) warnings: Vec<String>,
}

/// Renders an artifact for a harness; with no library to resolve them, its
/// skill references render as their labels.
#[must_use]
#[expect(
    clippy::needless_pass_by_value,
    reason = "domain.md's profile workflow takes the context by value"
)]
pub fn project(
    artifact: &Artifact,
    harness: &HarnessConfig,
    context: RenderContext,
) -> DocumentOutcome {
    if let Artifact::Support(file) = artifact {
        return DocumentOutcome::Rendered(support(file, &context).into_iter().collect());
    }
    match harness.render(
        artifact,
        None,
        &BTreeSet::new(),
        &crate::library::open(Vec::new()),
    ) {
        Ok(projection) => DocumentOutcome::Rendered(projection.files),
        Err(error) => DocumentOutcome::Failed {
            error,
            canonical: source_file(artifact),
        },
    }
}

/// The output of a support file in `context`: a user file renders only for
/// a global install.
pub(crate) fn support(
    file: &SupportFile,
    context: &RenderContext,
) -> Option<(RelPath, OutputFile)> {
    if *file.origin() == SupportOrigin::User
        && *context != RenderContext::Install(InstallScope::Global)
    {
        return None;
    }
    let held = OutputContent::Support {
        source: file.source().to_owned(),
        replacements: file.replacements().to_vec(),
    };
    Some((
        file.output().clone(),
        OutputFile::new(held, OutputOrigin::Support).confined(file.confined().cloned()),
    ))
}

/// The file an artifact was read from.
pub(crate) fn source_file(artifact: &Artifact) -> String {
    match artifact {
        Artifact::Skill(skill) => skill.body().file.clone(),
        Artifact::Command(command) => command.body().file.clone(),
        Artifact::Agent(agent) => agent.body().file.clone(),
        Artifact::Support(file) => file.source().to_string_lossy().into_owned(),
    }
}

/// An artifact's harness frontmatter, its sidecars by path and the
/// profile's warnings.
type Prepared = (
    Map<String, Value>,
    BTreeMap<RelPath, (FileId, String)>,
    Warnings,
);

/// Problems that omit a field or break a schema.
type Warnings = Vec<String>;

/// A harness's config files, their schema warnings, and the harness inputs
/// its profile reads none of.
pub(crate) type RenderedConfig = (Vec<(RelPath, OutputFile)>, Warnings, Vec<String>);

/// How much of a skill body renders and how its links read.
#[derive(Debug, Clone, Copy)]
struct BodyView {
    /// The head alone, its in-page links as library addresses.
    head: bool,
    /// Markdown links rewritten; else as authored.
    links: bool,
    /// Every relative link as its library address.
    library_links: bool,
}

/// An artifact's kind, name and identity.
struct Identity {
    kind: ArtifactKind,
    name: String,
    id: ArtifactId,
}

impl HarnessConfig {
    /// The harness.
    #[must_use]
    pub fn name(&self) -> &HarnessName {
        &self.name
    }

    /// Whether problems warn or fail.
    pub(crate) fn strictness(&self) -> Strictness {
        self.strictness
    }

    /// The profile's config files; none for an unprofiled harness.
    pub(crate) fn config_layout(&self) -> Option<&BTreeMap<FileId, super::ConfigFile>> {
        match &self.profiling {
            Profiling::Profiled { profile, .. } => Some(&profile.config_files),
            Profiling::Unprofiled => None,
        }
    }

    /// `[harness.X.default_config]` by config file name.
    pub(crate) fn default_config(&self) -> Option<&BTreeMap<crate::name::FileName, Value>> {
        match &self.profiling {
            Profiling::Profiled { default_config, .. } => Some(&default_config.0),
            Profiling::Unprofiled => None,
        }
    }

    /// Its variables.
    pub(crate) fn variables(&self) -> &BTreeMap<VarName, String> {
        &self.variables
    }

    /// The text before and after the name in the code span a skill
    /// reference renders as; none when its format templates anything else.
    // shortcut: a format holding `*`, `[` or `]` renders outside a code span and is not read back; upgrade when a harness writes one.
    pub(crate) fn skill_syntax(&self) -> Option<(&str, &str)> {
        let source = self.references.get(&RefKindTag::Skill)?.source();
        let (prefix, suffix) = source.split_once("{{ name }}")?;
        let literal = |part: &str| !part.contains("{{") && !part.contains("{%");
        let spanned = !source.contains(['*', '[', ']']);
        (literal(prefix) && literal(suffix) && spanned).then_some((prefix, suffix))
    }

    /// The name the code span `text` references in a skill syntax, as
    /// henia-go's `ReferenceSyntax` reads it: an [`ArtifactName`].
    pub(crate) fn syntax_skill<'t>(
        text: &'t str,
        (prefix, suffix): (&str, &str),
    ) -> Option<&'t str> {
        let name = text.strip_prefix(prefix)?.strip_suffix(suffix)?;
        name.parse::<ArtifactName>().is_ok().then_some(name)
    }

    /// Its support files.
    pub(crate) fn support_files(&self) -> impl Iterator<Item = &SupportFile> {
        self.files.values()
    }

    /// Whether the skill `name` is built into the harness rather than
    /// served by `henia show`.
    pub(crate) fn projects_skill(&self, name: &SkillName) -> bool {
        let (SkillTarget::Profiled { modes, .. } | SkillTarget::Unprofiled { modes, .. }) =
            &self.skills;
        self.artifacts.contains(ArtifactKind::Skills)
            && modes.listed.get(name).copied().unwrap_or(modes.default) != SkillMode::Dynamic
    }

    /// Whether the skill `name` is built as its head, the rest served by
    /// `henia show`.
    pub(crate) fn hybrid_skill(&self, name: &SkillName) -> bool {
        let (SkillTarget::Profiled { modes, .. } | SkillTarget::Unprofiled { modes, .. }) =
            &self.skills;
        modes.listed.get(name).copied().unwrap_or(modes.default) == SkillMode::Hybrid
    }

    fn hybrid(&self, identity: &Identity) -> bool {
        identity.kind == ArtifactKind::Skills
            && identity
                .name
                .parse()
                .is_ok_and(|name| self.hybrid_skill(&name))
    }

    /// `body` of a skill or command with its preloads in the form the
    /// harness takes, a hybrid skill's head given its listings, and the
    /// tools native preloads need added to `frontmatter`'s allowed tools.
    fn preloaded(
        &self,
        identity: &Identity,
        mut body: String,
        frontmatter: &mut Map<String, Value>,
    ) -> String {
        let profile = match (identity.kind, &self.skills) {
            (ArtifactKind::Skills, SkillTarget::Profiled { profile, .. }) => Some(profile),
            (ArtifactKind::Skills, SkillTarget::Unprofiled { .. }) => None,
            (ArtifactKind::Commands, _) => self.commands.preloads.as_ref(),
            _ => return body,
        };
        let native = profile.is_some_and(|profile| profile.preloads == PreloadSupport::Native);
        let name = &identity.name;
        if self.hybrid(identity) && native {
            body = format!("!`henia show {name} --head`\n");
        } else if self.hybrid(identity) {
            for command in [
                format!("henia show {name} --toc"),
                format!("henia context {name}"),
            ] {
                let listed = crate::preload::find(&body)
                    .iter()
                    .any(|preload| preload.command().as_str() == command);
                if !listed {
                    body = format!("{}\n\n!`{command}`\n", body.trim_end_matches('\n'));
                }
            }
        }
        let (body, tools) = text::preloads(&body, name, native);
        let field = profile.is_some_and(|profile| {
            profile
                .fields
                .iter()
                .any(|field| field.as_str() == "allowed-tools")
        });
        for tool in tools.into_iter().filter(|_| native) {
            match frontmatter.get_mut("allowed-tools") {
                None if field => {
                    frontmatter.insert("allowed-tools".to_owned(), Value::String(tool));
                }
                Some(Value::String(allowed)) if !allowed.is_empty() && !allowed.contains(&tool) => {
                    allowed.push_str(", ");
                    allowed.push_str(&tool);
                }
                Some(Value::Array(allowed)) if !allowed.contains(&Value::String(tool.clone())) => {
                    allowed.push(Value::String(tool));
                }
                _ => {}
            }
        }
        body
    }

    /// Whether the command or agent `name` of `kind` is built.
    pub(crate) fn projects(&self, kind: ArtifactKind, name: &ArtifactName) -> bool {
        let target = match kind {
            ArtifactKind::Agents => &self.agents,
            _ => &self.commands,
        };
        self.artifacts.contains(kind)
            && target
                .modes
                .listed
                .get(name)
                .copied()
                .unwrap_or(target.modes.default)
                == ArtifactMode::Static
    }

    fn layout(&self, kind: ArtifactKind) -> Layout {
        match (kind, &self.skills) {
            (ArtifactKind::Skills, SkillTarget::Unprofiled { layout, .. }) => *layout,
            (ArtifactKind::Skills | ArtifactKind::Config, _) => Layout::Nested,
            (ArtifactKind::Agents, _) => self.agents.layout,
            (ArtifactKind::Commands, _) => self.commands.layout,
        }
    }

    /// The main file of the artifact `name` of `kind`.
    pub(crate) fn main_path(&self, kind: ArtifactKind, name: &str) -> RelPath {
        let path = match (self.layout(kind), crate::artifact::main_file_name(kind)) {
            (Layout::Nested, Some(main)) => format!("{kind}/{name}/{main}"),
            _ => format!("{kind}/{name}.md"),
        };
        path.parse()
            .unwrap_or_else(|_| unreachable!("artifact names are path segments"))
    }

    /// The values a document's templates read: its frontmatter, its
    /// `henia.variables`, then the harness's variables.
    pub(crate) fn scope(&self, frontmatter: &Map<String, Value>) -> Scope {
        let variables = frontmatter
            .get("henia")
            .and_then(|henia| henia.get("variables"))
            .and_then(Value::as_object)
            .into_iter()
            .flatten();
        let harness = self
            .variables
            .iter()
            .map(|(name, value)| (name.clone(), Binding::Value(Value::String(value.clone()))));
        frontmatter
            .iter()
            .chain(variables)
            .filter_map(|(key, value)| Some((key.parse().ok()?, Binding::Value(value.clone()))))
            .chain(harness)
            .collect()
    }

    /// Renders `artifact` with `body` in place of its own; references
    /// resolve in `library`, and references and links to a `served` skill
    /// render as its `henia show` command.
    pub(crate) fn render(
        &self,
        artifact: &Artifact,
        body: Option<&Document>,
        served: &BTreeSet<String>,
        library: &Library,
    ) -> Result<Projection, BuildError> {
        self.project(artifact, body, served, library, true)
    }

    /// [`Self::render`] with every Markdown link as authored, as lint reads
    /// a rendered body.
    pub(crate) fn render_authored(
        &self,
        artifact: &Artifact,
        body: Option<&Document>,
        served: &BTreeSet<String>,
        library: &Library,
    ) -> Result<Projection, BuildError> {
        self.project(artifact, body, served, library, false)
    }

    fn project(
        &self,
        artifact: &Artifact,
        body: Option<&Document>,
        served: &BTreeSet<String>,
        library: &Library,
        links: bool,
    ) -> Result<Projection, BuildError> {
        let (identity, raw, own) = match artifact {
            Artifact::Skill(skill) => (
                Identity {
                    kind: ArtifactKind::Skills,
                    name: skill.id().name().to_string(),
                    id: ArtifactId::Skill(skill.id().clone()),
                },
                skill.frontmatter().into_iter().collect(),
                skill.body(),
            ),
            Artifact::Command(command) => (
                Identity {
                    kind: ArtifactKind::Commands,
                    name: command.name().to_string(),
                    id: ArtifactId::Command(command.name().clone()),
                },
                json_frontmatter(command.frontmatter()),
                command.body(),
            ),
            Artifact::Agent(agent) => (
                Identity {
                    kind: ArtifactKind::Agents,
                    name: agent.name().to_string(),
                    id: ArtifactId::Agent(agent.name().clone()),
                },
                json_frontmatter(agent.frontmatter()),
                agent.body(),
            ),
            Artifact::Support(_) => {
                return Ok(Projection {
                    files: Vec::new(),
                    record: ResolutionRecord::new(Vec::new()),
                    warnings: Vec::new(),
                });
            }
        };
        let body = body.unwrap_or(own);
        let fail = |message: String| BuildError::Document {
            file: body.file.clone(),
            message,
        };
        let (mut frontmatter, sidecars, warnings) =
            self.frontmatter(&identity, &raw).map_err(fail)?;
        let hybrid = self.hybrid(&identity);
        let view = BodyView {
            head: hybrid,
            links,
            library_links: hybrid,
        };
        let (rendered, references) = self
            .body(&identity, body, served, library, view)
            .map_err(fail)?;
        let rendered = self.preloaded(&identity, rendered, &mut frontmatter);
        let (text, spans) = unmarked(&rendered);
        let (document, shift) = document(&frontmatter, &text).map_err(fail)?;
        let spans = spans
            .into_iter()
            .zip(references)
            .filter_map(|(span, reference)| {
                let span = span.start.checked_sub(shift)?..span.end.checked_sub(shift)?;
                Some((
                    span.start + document.header..span.end + document.header,
                    reference,
                ))
            })
            .collect();
        let main = self.main_path(identity.kind, &identity.name);
        let mut files = vec![(
            main,
            OutputFile::bytes(
                document.text.into_bytes(),
                OutputOrigin::Main(identity.id.clone()),
            ),
        )];
        files.extend(sidecars.into_iter().map(|(path, (id, text))| {
            (
                path,
                OutputFile::bytes(
                    text.into_bytes(),
                    OutputOrigin::Sidecar(identity.id.clone(), id),
                ),
            )
        }));
        Ok(Projection {
            files,
            record: ResolutionRecord::new(spans),
            warnings,
        })
    }

    /// Why the frontmatter `raw` does not transform, as its render fails.
    pub(crate) fn untransformed(&self, raw: &Map<String, Value>) -> Option<String> {
        let scope = self.scope(raw);
        raw.iter()
            .find_map(|(key, value)| transformed(key, value, &scope).err())
    }

    /// The harness frontmatter of `raw`, the sidecars by path and the
    /// profile's warnings.
    fn frontmatter(
        &self,
        identity: &Identity,
        raw: &Map<String, Value>,
    ) -> Result<Prepared, String> {
        let scope = self.scope(raw);
        let mut frontmatter = Map::new();
        for (key, value) in raw {
            let value = transformed(key, value, &scope)?;
            let key = key
                .parse()
                .ok()
                .and_then(|field| self.frontmatter.rename.get(&field))
                .map_or_else(|| key.clone(), ToString::to_string);
            frontmatter.insert(key, value);
        }
        for (key, value) in &mut frontmatter {
            let mapped = key
                .parse()
                .ok()
                .and_then(|field| self.frontmatter.values.get(&field))
                .zip(value.as_str())
                .and_then(|(values, text)| values.get(text));
            if let Some(mapped) = mapped {
                *value = Value::String(mapped.clone());
            }
        }
        let mut ctx = self.context("");
        let profile = match (identity.kind, &self.skills) {
            (ArtifactKind::Skills, SkillTarget::Profiled { profile, .. }) => Some(profile),
            (ArtifactKind::Agents, _) => {
                if let (Value::Object(ctx), Some(name)) = (&mut ctx, &self.agents.profile_name) {
                    ctx.insert("profile".to_owned(), Value::String(name.to_string()));
                }
                self.agents.profile.as_ref()
            }
            _ => None,
        };
        let Some(profile) = profile else {
            return Ok((frontmatter, BTreeMap::new(), Vec::new()));
        };
        let compiled = profile
            .compile(&identity.name, &Value::Object(frontmatter), &ctx)
            .map_err(|error| error.to_string())?;
        if self.strictness == Strictness::Fail && !compiled.warnings.is_empty() {
            return Err(format!(
                "unsupported skill metadata: {}",
                compiled.warnings.join("; ")
            ));
        }
        let sidecars = compiled
            .files
            .into_iter()
            .map(|(path, text)| {
                let id = profile
                    .sidecars
                    .iter()
                    .find(|(_, sidecar)| {
                        sidecar.path.0.replace("{name}", &identity.name) == path.as_str()
                    })
                    .map_or(FileId::Main, |(id, _)| FileId::Named(id.clone()));
                (path, (id, text))
            })
            .collect();
        Ok((compiled.frontmatter, sidecars, compiled.warnings))
    }

    /// The render context profile values read.
    fn context(&self, path: &str) -> Value {
        let profile = match &self.profiling {
            Profiling::Profiled { profile, .. } => profile.name.to_string(),
            Profiling::Unprofiled => String::new(),
        };
        json!({
            "name": self.name.as_str(),
            "profile": profile,
            "path": path,
            "variables": texts(&self.variables),
            "tools": texts(&self.tools),
            "keys": texts(&self.frontmatter.rename),
        })
    }

    /// The rendered body, its references marked, and those references in
    /// order.
    fn body(
        &self,
        identity: &Identity,
        body: &Document,
        served: &BTreeSet<String>,
        library: &Library,
        view: BodyView,
    ) -> Result<(String, Vec<Reference>), String> {
        let skill = identity.kind == ArtifactKind::Skills;
        let mut text = crate::slots::expand(&body.to_string());
        if skill {
            text = text::listings(&text, Some(&identity.name));
        }
        let mut document = Document::parse(
            &Arc::new(satz::tree::Source::new(body.file.as_str(), text.as_str())),
            0,
        )
        .value;
        let head = document.unwrap_directive("head");
        let mut text = if view.head { head } else { document }.to_string();
        if skill && view.links {
            let own = view.library_links.then_some(identity.name.as_str());
            text = text::links(&text, served, own, view.head);
        }
        let own = skill.then_some(identity.name.as_str());
        let (text, references) = self.references(&text, own, served, library);
        let mut document = Document::parse(
            &Arc::new(satz::tree::Source::new(body.file.as_str(), text.as_str())),
            0,
        )
        .value;
        let format = match self.directives {
            DirectiveFormat::Xml => RenderFormat::Xml,
            DirectiveFormat::Markdown => RenderFormat::Markdown,
            DirectiveFormat::Keep => RenderFormat::Keep,
        };
        let problems = document.render(format);
        if !problems.is_empty() {
            let problems: Vec<String> = problems.iter().map(ToString::to_string).collect();
            return Err(format!("render directives: {}", problems.join("; ")));
        }
        Ok((document.to_string(), references))
    }

    /// The body `henia show` prints of skill `id` from its expanded `body`: its
    /// head alone when `head`, every relative link as its library address,
    /// and references and links to a `served` skill as its `henia show`
    /// command.
    pub(crate) fn render_shown(
        &self,
        id: &crate::library::SkillId,
        body: &Document,
        served: &BTreeSet<String>,
        library: &Library,
        head: bool,
    ) -> Result<String, BuildError> {
        let identity = Identity {
            kind: ArtifactKind::Skills,
            name: id.name().to_string(),
            id: ArtifactId::Skill(id.clone()),
        };
        let view = BodyView {
            head,
            links: true,
            library_links: true,
        };
        let (text, _) = self
            .body(&identity, body, served, library, view)
            .map_err(|message| BuildError::Document {
                file: body.file.clone(),
                message,
            })?;
        Ok(unmarked(&text).0)
    }

    /// `text` with its references rendered, without markers, and those to a
    /// `served` skill as its `henia show` command: the support file form.
    pub(crate) fn render_references(
        &self,
        text: &str,
        served: &BTreeSet<String>,
        library: &Library,
    ) -> String {
        unmarked(&self.references(text, None, served, library).0).0
    }

    /// `text` with each reference the harness renders replaced, between
    /// markers, and those references.
    fn references(
        &self,
        text: &str,
        own: Option<&str>,
        served: &BTreeSet<String>,
        library: &Library,
    ) -> (String, Vec<Reference>) {
        let tree = MARKDOWN.parse(&Arc::new(satz::tree::Source::new("", text)));
        let shift = text.len() - tree.root().node().body.len();
        let mut out = String::with_capacity(text.len());
        let mut rendered = Vec::new();
        let mut at = 0;
        for reference in crate::reference::recognize(&tree) {
            let Some(span) = reference.origin().position().map(satz::Position::span) else {
                continue;
            };
            let span = span.start + shift..span.end + shift;
            if span.start < at {
                continue;
            }
            let written = &text[span.clone()];
            let replacement = match crate::reference::resolve(&reference, library, self) {
                Resolution::Unresolved { label } => {
                    String::from_utf8_lossy(label.as_bytes()).into_owned()
                }
                Resolution::Resolved { rendered, .. } => {
                    match self.reference(&reference, written, own, served) {
                        Some(replacement) => replacement,
                        None if reference.form() == RefForm::Deprecated => continue,
                        None => rendered,
                    }
                }
            };
            out.push_str(&text[at..span.start]);
            out.push(OPEN);
            out.push_str(&replacement);
            out.push(CLOSE);
            at = span.end;
            rendered.push(reference);
        }
        out.push_str(&text[at..]);
        (out, rendered)
    }

    /// What `reference`, written as `written`, renders to; none when the
    /// harness has no format for it.
    fn reference(
        &self,
        reference: &Reference,
        written: &str,
        own: Option<&str>,
        served: &BTreeSet<String>,
    ) -> Option<String> {
        let (kind, name, anchor) = match reference.target() {
            RefTarget::Tool(tool) => return self.tools.get(tool).map(|tool| format!("`{tool}`")),
            RefTarget::Skill(address) => {
                let address = address.to_string();
                let (name, anchor) = address
                    .split_once('#')
                    .map_or((address.as_str(), None), |(name, anchor)| {
                        (name, Some(anchor))
                    });
                if served.contains(name) && own != Some(name) {
                    return Some(format!("`{}`", crate::slots::show(&address)));
                }
                (
                    RefKindTag::Skill,
                    name.to_owned(),
                    anchor.map(str::to_owned),
                )
            }
            RefTarget::Command(name) => (RefKindTag::Command, name.to_string(), None),
            RefTarget::Agent(name) => (RefKindTag::Agent, name.to_string(), None),
            RefTarget::File { path, anchor } => (
                RefKindTag::File,
                path.to_string(),
                anchor.as_ref().map(ToString::to_string),
            ),
        };
        let format = self.references.get(&kind)?;
        let raw = written.trim_matches('`').trim_start_matches(':');
        let bindings = [
            ("name", Some(name)),
            ("kind", Some(kind.to_string())),
            ("type", Some(kind.to_string())),
            ("raw", Some(raw.to_owned())),
            ("anchor", anchor),
        ];
        let scope = bindings
            .into_iter()
            .filter_map(|(key, value)| {
                let binding = value.map_or(Binding::Absent, |value| {
                    Binding::Value(Value::String(value))
                });
                Some((key.parse().ok()?, binding))
            })
            .collect();
        match template::render(format, &scope, Site::ReferenceFormat(kind)) {
            Rendered::Text(output) if output.contains(['*', '[', ']']) => Some(output),
            Rendered::Text(output) => Some(format!("`{output}`")),
            Rendered::Undefined { .. } | Rendered::Failed { .. } => None,
        }
    }

    /// Whether the catalog skill renders.
    pub(crate) fn catalog(&self) -> bool {
        let (SkillTarget::Profiled { catalog, .. } | SkillTarget::Unprofiled { catalog, .. }) =
            &self.skills;
        *catalog == super::Catalog::Generate && self.artifacts.contains(ArtifactKind::Skills)
    }

    /// The catalog skill listing the served skills `entries`, names and
    /// descriptions.
    pub(crate) fn catalog_file(
        &self,
        entries: &[(String, String)],
    ) -> Result<(RelPath, OutputFile), String> {
        let catalog = crate::library::frontmatter(std::path::Path::new("henia"), HENIA_SKILL)
            .unwrap_or_default();
        let head = satz::markdown::Frontmatter::parse(&Arc::new(satz::tree::Source::new(
            "henia",
            HENIA_SKILL,
        )))
        .value
        .map_or(0, |head| head.body);
        let mut frontmatter: Map<String, Value> = ["name", "description"]
            .into_iter()
            .filter_map(|key| Some((key.to_owned(), catalog.get(key)?.clone())))
            .collect();
        if let SkillTarget::Profiled { profile, .. } = &self.skills
            && profile
                .fields
                .iter()
                .any(|field| field.as_str() == "allowed-tools")
        {
            frontmatter.insert(
                "allowed-tools".to_owned(),
                Value::String(
                    "Bash(henia ls *), Bash(henia show *), Bash(henia query *)".to_owned(),
                ),
            );
        }
        let template = template::parse(
            TemplateName::new("henia".to_owned()),
            HENIA_SKILL[head..].to_owned(),
        )
        .map_err(|problem| problem.kind().to_string())?;
        let skills: Vec<Value> = entries
            .iter()
            .map(|(name, description)| json!({"name": name, "description": description}))
            .collect();
        let scope = std::iter::once((
            "skills"
                .parse()
                .unwrap_or_else(|_| unreachable!("skills is a variable name")),
            Binding::Value(Value::Array(skills)),
        ))
        .collect();
        let body = match template::render(&template, &scope, Site::Catalog) {
            Rendered::Text(body) => body,
            Rendered::Undefined { names, .. } => {
                return Err(format!("catalog: {} is undefined", names.first()));
            }
            Rendered::Failed { message, .. } => return Err(format!("catalog: {message}")),
        };
        let body = format!("{}\n", body.trim_end_matches('\n'));
        let (document, _) = document(&frontmatter, &body)?;
        Ok((
            self.main_path(ArtifactKind::Skills, "henia"),
            OutputFile::bytes(document.text.into_bytes(), OutputOrigin::Catalog),
        ))
    }

    /// The config files the profile renders for `context`, with `shared`
    /// and the harness's native config, their schema warnings, and the
    /// harness inputs the profile reads none of.
    pub(crate) fn config_files(
        &self,
        shared: &Map<String, Value>,
        context: &RenderContext,
        output: &str,
    ) -> Result<RenderedConfig, String> {
        let Profiling::Profiled {
            profile,
            config,
            statusline,
            ..
        } = &self.profiling
        else {
            return Ok((Vec::new(), Vec::new(), Vec::new()));
        };
        if !self.artifacts.contains(ArtifactKind::Config) {
            return Ok((Vec::new(), Vec::new(), Vec::new()));
        }
        let (install, install_dir) = match context {
            RenderContext::Build => (Value::Null, Value::Null),
            RenderContext::Install(InstallScope::Project { dir }) => (
                json!("project"),
                Value::String(dir.to_string_lossy().into_owned()),
            ),
            RenderContext::Install(InstallScope::Global) => (json!("global"), Value::Null),
        };
        let mut ctx = self.context(output);
        if let Value::Object(ctx) = &mut ctx {
            ctx.insert("install".to_owned(), install);
            ctx.insert("install_dir".to_owned(), install_dir);
        }
        let input = ConfigInput {
            shared: Value::Object(shared.clone()),
            harness: statusline
                .as_ref()
                .map_or(Value::Null, |line| json!({"statusline": line.input()})),
            native: Value::Object(
                config
                    .0
                    .iter()
                    .map(|(name, value)| (name.to_string(), value.clone()))
                    .collect(),
            ),
            ctx,
        };
        let rendered = profile
            .render_config(&input, &Schemas::pinned(), self.strictness)
            .map_err(|error| error.to_string())?;
        let mut omitted = Vec::new();
        if statusline.is_some() {
            let unread = ConfigInput {
                harness: Value::Null,
                ..input
            };
            let without = profile
                .render_config(&unread, &Schemas::pinned(), self.strictness)
                .map_err(|error| error.to_string())?;
            if without.files == rendered.files {
                omitted.push("statusline".to_owned());
            }
        }
        let files = rendered
            .files
            .into_iter()
            .map(|(path, text)| {
                let id = profile
                    .config_files
                    .iter()
                    .find(|(_, file)| file.path == path)
                    .map_or(FileId::Main, |(id, _)| id.clone());
                let mode = rendered.modes.get(&path).copied().unwrap_or_default();
                let file =
                    OutputFile::bytes(text.into_bytes(), OutputOrigin::Config(id)).with_mode(mode);
                (path, file)
            })
            .collect();
        Ok((files, rendered.warnings, omitted))
    }

    /// The warnings a build gives for the harness inputs `omitted`.
    ///
    /// # Errors
    ///
    /// When the harness is strict and omits any.
    pub(crate) fn omissions(&self, omitted: &[String]) -> Result<Warnings, String> {
        let profile = match &self.profiling {
            Profiling::Profiled { profile, .. } => profile.name.to_string(),
            Profiling::Unprofiled => String::new(),
        };
        let warnings: Warnings = omitted
            .iter()
            .map(|input| format!("profile {profile} has no status line; config.{input} omitted"))
            .collect();
        if self.strictness == Strictness::Fail && !warnings.is_empty() {
            return Err(format!("invalid config: {}", warnings.join("; ")));
        }
        Ok(warnings)
    }
}

impl Statusline {
    /// The status line as config values read it: an inline script, given a
    /// shebang when it has none, is its `content`.
    fn input(&self) -> Value {
        let mut line = match &self.source {
            StatuslineSource::Command(command) => json!({"command": command.as_str()}),
            StatuslineSource::Script(script) => {
                let content = if script.starts_with("#!") {
                    script.clone()
                } else {
                    format!("#!/bin/sh\n{script}")
                };
                json!({"script": script, "content": content})
            }
            StatuslineSource::File(file) => json!({"file": file.to_string_lossy()}),
        };
        if let Value::Object(line) = &mut line {
            line.extend(self.padding.map(|n| ("padding".to_owned(), json!(n))));
            line.extend(
                self.refresh_interval
                    .map(|n| ("refresh_interval".to_owned(), json!(n))),
            );
            line.extend(
                self.hide_vim_mode
                    .map(|hide| ("hide_vim_mode".to_owned(), json!(hide))),
            );
        }
        line
    }
}

/// A command's or agent's frontmatter as JSON.
pub(crate) fn json_frontmatter(frontmatter: &satz::markdown::Frontmatter) -> Map<String, Value> {
    match frontmatter.root.as_ref().map(crate::library::json) {
        Some(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

/// `map` as a JSON table of strings.
fn texts<K: ToString, V: ToString>(map: &BTreeMap<K, V>) -> Value {
    Value::Object(
        map.iter()
            .map(|(key, value)| (key.to_string(), Value::String(value.to_string())))
            .collect(),
    )
}

/// The frontmatter value `value` of `key` rendered over `scope`.
fn transformed(key: &str, value: &Value, scope: &Scope) -> Result<Value, String> {
    templated(value, scope).map_err(|message| format!("transform frontmatter {key:?}: {message}"))
}

/// `value` with each string rendered as a template over `scope`, a name
/// outside it blank, as henia-go renders a missing key.
fn templated(value: &Value, scope: &Scope) -> Result<Value, String> {
    Ok(match value {
        Value::String(text) if text.contains("{{") || text.contains("{%") => {
            let template = template::parse(TemplateName::new("content".to_owned()), text.clone())
                .map_err(|problem| format!("parse template: {}", problem.kind()))?;
            let blank = |names: &crate::name::NonEmpty<VarName>| -> Scope {
                scope
                    .clone()
                    .into_iter()
                    .chain(names.iter().map(|name| (name.clone(), Binding::Absent)))
                    .collect()
            };
            match template::render(&template, scope, Site::Frontmatter) {
                Rendered::Text(text) => Value::String(text),
                Rendered::Undefined { names, .. } => {
                    match template::render(&template, &blank(&names), Site::Frontmatter) {
                        Rendered::Text(text) => Value::String(text),
                        Rendered::Undefined { names, .. } => {
                            return Err(format!("{} is undefined", names.first()));
                        }
                        Rendered::Failed { message, .. } => return Err(message),
                    }
                }
                Rendered::Failed { message, .. } => return Err(message),
            }
        }
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| templated(item, scope))
                .collect::<Result<_, _>>()?,
        ),
        Value::Object(table) => Value::Object(
            table
                .iter()
                .map(|(key, item)| Ok((key.clone(), templated(item, scope)?)))
                .collect::<Result<_, String>>()?,
        ),
        other => other.clone(),
    })
}

/// `rendered` without its reference markers, and the spans they marked.
fn unmarked(rendered: &str) -> (String, Vec<Range<usize>>) {
    let mut text = String::with_capacity(rendered.len());
    let mut spans = Vec::new();
    let mut start = 0;
    for c in rendered.chars() {
        match c {
            OPEN => start = text.len(),
            CLOSE => spans.push(start..text.len()),
            c => text.push(c),
        }
    }
    (text, spans)
}

/// A rendered document and the length of its frontmatter header.
struct Written {
    text: String,
    header: usize,
}

/// `body` under its `frontmatter`, as henia-go's `Artifact.Render` writes
/// it, and the leading newlines dropped from a `body` without frontmatter.
fn document(frontmatter: &Map<String, Value>, body: &str) -> Result<(Written, usize), String> {
    if frontmatter.is_empty() {
        let trimmed = body.trim_start_matches('\n');
        return Ok((
            Written {
                text: trimmed.to_owned(),
                header: 0,
            },
            body.len() - trimmed.len(),
        ));
    }
    let header = format!("---\n{}---\n\n", yaml(&Value::Object(frontmatter.clone()))?);
    Ok((
        Written {
            header: header.len(),
            text: header + body,
        },
        0,
    ))
}
