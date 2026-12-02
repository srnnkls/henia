//! `[harness.X]` tables parsed into `HarnessConfig`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::LazyLock;

use serde_json::Value;

use super::load::directive_format;
use super::wire::{self, ArtifactsToml, FrontmatterToml};
use super::{
    AgentProfile, ArtifactMode, ArtifactModes, ArtifactProfile, ArtifactTarget, Catalog,
    DefaultConfig, DirectiveFormat, FileId, FrontmatterMapping, HarnessConfig, HarnessProfile,
    Layout, NativeConfig, ProfileError, ProfileLayers, Profiling, SkillMode, SkillModes,
    SkillTarget, Statusline, StatuslineSource, Strictness,
};
use crate::artifact::{SupportFile, SupportOrigin};
use crate::config::ArtifactKinds;
use crate::name::{FileName, HarnessName, NameError, NonEmptySet, ProfileRef};
use crate::reference::RefKindTag;
use crate::template::{self, TemplateName};

/// The profile of each harness preset, which decides the harness's config
/// files and builtins.
static PRESETS: LazyLock<BTreeMap<String, String>> = LazyLock::new(crate::config::preset_profiles);

/// The profile that decides `harness`'s config files and builtins: its
/// preset's, else the one its table names.
pub(crate) fn deciding_profile(harness: &str, named: Option<&str>) -> Option<ProfileRef> {
    PRESETS
        .get(harness)
        .map(String::as_str)
        .or(named.filter(|named| !named.is_empty()))?
        .parse()
        .ok()
}

/// A merged `[harness.X]` table, the profile layers it resolves profiles in,
/// the `[harness.X.files]` keys only the user layer declares and the
/// config-level artifacts, which an unset or empty harness list takes.
type HarnessInput<'a> = (
    HarnessName,
    wire::HarnessTable,
    &'a ProfileLayers,
    &'a BTreeSet<String>,
    &'a ArtifactKinds,
);

impl TryFrom<HarnessInput<'_>> for HarnessConfig {
    type Error = Vec<ProfileError>;

    fn try_from(
        (name, table, layers, user_files, artifacts): HarnessInput<'_>,
    ) -> Result<Self, Vec<ProfileError>> {
        let mut parse = Parse {
            harness: &name,
            layers,
            errors: Vec::new(),
        };
        let config = parse.config(table, user_files, artifacts);
        match config {
            Some(config) if parse.errors.is_empty() => Ok(config),
            _ => Err(parse.errors),
        }
    }
}

/// One table's parse, collecting its problems.
struct Parse<'a> {
    harness: &'a HarnessName,
    layers: &'a ProfileLayers,
    errors: Vec<ProfileError>,
}

impl Parse<'_> {
    fn fail(&mut self, message: impl Into<String>) {
        self.errors.push(ProfileError::Harness {
            harness: self.harness.clone(),
            message: message.into(),
        });
    }

    fn ok<T, E: ToString>(&mut self, result: Result<T, E>) -> Option<T> {
        result.map_err(|error| self.fail(error.to_string())).ok()
    }

    fn load(&mut self, profile: &str) -> Option<HarnessProfile> {
        let profile: ProfileRef = self.ok(profile.parse())?;
        self.ok(self.layers.load_ref(&profile))
    }

    fn config(
        &mut self,
        table: wire::HarnessTable,
        user_files: &BTreeSet<String>,
        configured: &ArtifactKinds,
    ) -> Option<HarnessConfig> {
        let profile = table.profile.as_deref().and_then(|name| self.load(name));
        let directives = match table.directives.as_deref() {
            Some(text) => self.ok(directive_format(text)),
            None => Some(
                profile
                    .as_ref()
                    .map_or(DirectiveFormat::Xml, |p| p.directives),
            ),
        };
        let layout = self.layout(table.layout.as_deref(), "layout");
        let kinds: BTreeSet<_> = table
            .artifacts
            .unwrap_or_default()
            .iter()
            .filter_map(|kind| self.ok(kind.parse()))
            .collect();
        let artifacts = NonEmptySet::new(kinds).map_or_else(|| configured.clone(), ArtifactKinds);
        let skills = self.skills(
            table.skills.unwrap_or_default(),
            table.profile.as_deref(),
            profile.as_ref(),
            layout,
        );
        let agents = self.target(
            "agents",
            table.agents.unwrap_or_default(),
            table.profile.as_deref(),
            profile.as_ref(),
            layout,
        );
        let commands = self.target(
            "commands",
            table.commands.unwrap_or_default(),
            table.profile.as_deref(),
            profile.as_ref(),
            layout,
        );
        let decides = self.deciding(table.profile.as_deref(), profile);
        let profiling = self.profiling(
            decides,
            table.config.unwrap_or_default(),
            table.default_config.unwrap_or_default(),
            table.statusline,
        );
        let frontmatter = self.frontmatter(table.frontmatter.unwrap_or_default());
        let variables = self.names(table.variables.unwrap_or_default());
        let tools = self.names(table.tools.unwrap_or_default());
        let references = table
            .references
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(kind, source)| {
                let tag = self.ok(ref_kind(&kind))?;
                let name = TemplateName::new(format!("harness.{}.references.{kind}", self.harness));
                let template = self.ok(
                    template::parse(name, source).map_err(|problem| problem.kind().to_string())
                )?;
                Some((tag, template))
            })
            .collect();
        let files = table
            .files
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(output, file)| {
                let origin = match &file.package {
                    Some(package) => SupportOrigin::Package(self.ok(package.parse())?),
                    None if user_files.contains(&output) => SupportOrigin::User,
                    None => SupportOrigin::Project,
                };
                let path: crate::name::RelPath = self.ok(output.parse())?;
                let replacements = file.replace.unwrap_or_default().into_iter().collect();
                let source = PathBuf::from(file.source.unwrap_or_default());
                Some((
                    path.clone(),
                    SupportFile::new(path, source, replacements, origin),
                ))
            })
            .collect();
        Some(HarnessConfig {
            name: self.harness.clone(),
            profiling: profiling?,
            strictness: if table.strict == Some(true) {
                Strictness::Fail
            } else {
                Strictness::Warn
            },
            directives: directives?,
            artifacts,
            skills: skills?,
            agents: agents?,
            commands: commands?,
            frontmatter: frontmatter?,
            variables: variables?,
            tools: tools?,
            references,
            files,
        })
    }

    /// The [`deciding_profile`] of a table that names a profile, `loaded`
    /// when it names that one; none for an unprofiled table.
    fn deciding(
        &mut self,
        named: Option<&str>,
        loaded: Option<HarnessProfile>,
    ) -> Option<HarnessProfile> {
        match named.and_then(|_| deciding_profile(self.harness.as_str(), named)) {
            Some(profile) if named != Some(profile.to_string().as_str()) => {
                self.ok(self.layers.load_ref(&profile))
            }
            _ => loaded,
        }
    }

    /// The layout `layout` names; none when unset or invalid, the problem
    /// recorded.
    fn layout(&mut self, layout: Option<&str>, label: &str) -> Option<Layout> {
        match layout {
            None => None,
            Some("flat") => Some(Layout::Flat),
            Some("nested") => Some(Layout::Nested),
            Some(other) => {
                self.fail(format!("{label} must be flat or nested, got {other:?}"));
                None
            }
        }
    }

    /// The profile a kind renders with: its own, or the harness's; none
    /// when its own does not load, the problem recorded.
    fn section_profile(
        &mut self,
        own: Option<&str>,
        harness: Option<&str>,
        loaded: Option<&HarnessProfile>,
    ) -> Option<HarnessProfile> {
        match own {
            Some(own) if Some(own) != harness => self.load(own),
            _ => loaded.cloned(),
        }
    }

    fn skills(
        &mut self,
        skills: ArtifactsToml,
        harness: Option<&str>,
        loaded: Option<&HarnessProfile>,
        layout: Option<Layout>,
    ) -> Option<SkillTarget> {
        let layout = self
            .layout(skills.layout.as_deref(), "skills.layout")
            .or(layout)
            .unwrap_or(Layout::Nested);
        let profile = self.section_profile(skills.profile.as_deref(), harness, loaded);
        let default = match skills.default.as_deref() {
            None => None,
            Some("static") => Some(SkillMode::Static),
            Some("dynamic") => Some(SkillMode::Dynamic),
            Some("hybrid") => Some(SkillMode::Hybrid),
            Some(other) => {
                self.fail(format!(
                    "skills.default must be static, dynamic or hybrid, got {other:?}"
                ));
                return None;
            }
        };
        let lists = [
            (SkillMode::Static, skills.static_names.unwrap_or_default()),
            (SkillMode::Dynamic, skills.dynamic.unwrap_or_default()),
            (SkillMode::Hybrid, skills.hybrid.unwrap_or_default()),
        ];
        let listed = self.listed("skills", &lists, mode_name)?;
        let default =
            default.unwrap_or(if listed.values().any(|mode| *mode != SkillMode::Dynamic) {
                SkillMode::Dynamic
            } else {
                SkillMode::Static
            });
        let modes = SkillModes { default, listed };
        let catalog = if skills.catalog == Some(false) {
            Catalog::Skip
        } else {
            Catalog::Generate
        };
        match profile.and_then(|profile| profile.skill) {
            Some(_) if layout == Layout::Flat => {
                self.fail("skill profiles require the nested layout");
                None
            }
            Some(profile) => Some(SkillTarget::Profiled {
                profile,
                modes,
                catalog,
            }),
            None => Some(SkillTarget::Unprofiled {
                layout,
                modes,
                catalog,
            }),
        }
    }

    fn target(
        &mut self,
        kind: &str,
        toml: ArtifactsToml,
        harness: Option<&str>,
        loaded: Option<&HarnessProfile>,
        layout: Option<Layout>,
    ) -> Option<ArtifactTarget> {
        let layout = self
            .layout(toml.layout.as_deref(), &format!("{kind}.layout"))
            .or(layout)
            .unwrap_or(Layout::Nested);
        let per_type = toml.profile.is_some();
        let profile = self.section_profile(toml.profile.as_deref(), harness, loaded);
        if toml
            .hybrid
            .as_ref()
            .is_some_and(|hybrid| !hybrid.is_empty())
        {
            self.fail("hybrid applies to skills only");
            return None;
        }
        if toml.catalog.is_some() {
            self.fail("catalog applies to skills only");
            return None;
        }
        let default = match toml.default.as_deref() {
            None => None,
            Some("static") => Some(ArtifactMode::Static),
            Some("dynamic") => Some(ArtifactMode::Dynamic),
            Some(other) => {
                self.fail(format!(
                    "{kind}.default must be static, dynamic or hybrid, got {other:?}"
                ));
                return None;
            }
        };
        let lists = [
            (ArtifactMode::Static, toml.static_names.unwrap_or_default()),
            (ArtifactMode::Dynamic, toml.dynamic.unwrap_or_default()),
        ];
        let listed = self.listed(kind, &lists, |mode| match mode {
            ArtifactMode::Static => "static",
            ArtifactMode::Dynamic => "dynamic",
        })?;
        let default = default.unwrap_or(
            if listed.values().any(|mode| *mode == ArtifactMode::Static) {
                ArtifactMode::Dynamic
            } else {
                ArtifactMode::Static
            },
        );
        let preloads = profile
            .as_ref()
            .filter(|_| per_type && kind == "commands")
            .and_then(|profile| profile.skill.clone());
        let profile_name = profile.as_ref().map(|profile| profile.name.clone());
        let profile = match kind {
            "agents" => profile.and_then(|profile| agent_section(profile, per_type)),
            _ => None,
        };
        Some(ArtifactTarget {
            layout,
            modes: ArtifactModes { default, listed },
            profile_name: profile_name.filter(|_| profile.is_some()),
            profile,
            preloads,
        })
    }

    /// The names each mode lists, one mode per name.
    fn listed<N: Ord + std::str::FromStr<Err = NameError>, M: Copy + PartialEq>(
        &mut self,
        kind: &str,
        lists: &[(M, Vec<String>)],
        label: fn(M) -> &'static str,
    ) -> Option<BTreeMap<N, M>> {
        let mut listed: BTreeMap<String, M> = BTreeMap::new();
        for (mode, names) in lists {
            for name in names {
                if let Some(other) = listed.insert(name.clone(), *mode)
                    && other != *mode
                {
                    self.fail(format!(
                        "{kind} {name:?} is listed as both {} and {}",
                        label(other),
                        label(*mode)
                    ));
                    return None;
                }
            }
        }
        listed
            .into_iter()
            .map(|(name, mode)| Some((self.ok(name.parse())?, mode)))
            .collect()
    }

    fn profiling(
        &mut self,
        profile: Option<HarnessProfile>,
        config: BTreeMap<String, Value>,
        default_config: BTreeMap<String, Value>,
        statusline: Option<BTreeMap<String, Value>>,
    ) -> Option<Profiling> {
        let Some(profile) = profile else {
            if !config.is_empty() || statusline.is_some() {
                self.errors.push(ProfileError::NeedsProfile);
                return None;
            }
            return Some(Profiling::Unprofiled);
        };
        let config = self.native(&profile, config, "config")?;
        let default_config = self.native(&profile, default_config, "default_config")?;
        if let Some(id) = default_config.keys().find(|id| {
            !profile
                .config_files
                .get(*id)
                .is_some_and(|file| matches!(file.content, super::ConfigContent::Merged { .. }))
        }) {
            let path = &profile.config_files[id].path;
            self.fail(format!(
                "default_config.{}: {path} is not a merged config file",
                file_name(id)
            ));
            return None;
        }
        let statusline = match statusline {
            Some(line) => Some(self.statusline(&line)?),
            None => None,
        };
        Some(Profiling::Profiled {
            profile: Box::new(profile),
            config: NativeConfig(by_file_name(config)),
            default_config: DefaultConfig(by_file_name(default_config)),
            statusline,
        })
    }

    fn native(
        &mut self,
        profile: &HarnessProfile,
        native: BTreeMap<String, Value>,
        label: &str,
    ) -> Option<BTreeMap<FileId, serde_json::Map<String, Value>>> {
        let native = Value::Object(native.into_iter().collect());
        self.ok(profile
            .natives(&native)
            .map_err(|message| format!("{label}: {message}")))
    }

    fn statusline(&mut self, line: &BTreeMap<String, Value>) -> Option<Statusline> {
        let text = |key: &str| line.get(key).and_then(Value::as_str);
        let sources = [text("command"), text("script"), text("file")];
        let source = match sources {
            [Some(command), None, None] => StatuslineSource::Command(self.ok(command.parse())?),
            [None, Some(script), None] => StatuslineSource::Script(script.to_owned()),
            [None, None, Some(file)] => StatuslineSource::File(PathBuf::from(file)),
            _ => {
                self.fail("statusline takes exactly one of command, script or file");
                return None;
            }
        };
        let number = |key: &str| {
            line.get(key)
                .and_then(Value::as_u64)
                .and_then(|number| u32::try_from(number).ok())
        };
        Some(Statusline {
            source,
            padding: number("padding"),
            refresh_interval: number("refresh_interval"),
            hide_vim_mode: line.get("hide_vim_mode").and_then(Value::as_bool),
        })
    }

    fn frontmatter(&mut self, toml: FrontmatterToml) -> Option<FrontmatterMapping> {
        let rename = self.names(toml.rename.unwrap_or_default())?;
        let rename = rename
            .into_iter()
            .map(|(from, to): (_, String)| Some((from, self.ok(to.parse())?)))
            .collect::<Option<_>>()?;
        let values = self.names(toml.values.unwrap_or_default())?;
        Some(FrontmatterMapping { rename, values })
    }

    /// `table` with its keys parsed as names.
    fn names<N: Ord + std::str::FromStr<Err = NameError>, V>(
        &mut self,
        table: BTreeMap<String, V>,
    ) -> Option<BTreeMap<N, V>> {
        table
            .into_iter()
            .map(|(key, value)| Some((self.ok(key.parse())?, value)))
            .collect()
    }
}

/// The profile agents render with: `[agent]`, or `[skill]` for a per-type
/// profile without one.
fn agent_section(profile: HarnessProfile, per_type: bool) -> Option<ArtifactProfile> {
    match profile.agent {
        AgentProfile::Own(agent) => Some(agent),
        AgentProfile::SkillProfile if per_type => profile.skill,
        AgentProfile::SkillProfile | AgentProfile::Unmapped => None,
    }
}

fn mode_name(mode: SkillMode) -> &'static str {
    match mode {
        SkillMode::Static => "static",
        SkillMode::Dynamic => "dynamic",
        SkillMode::Hybrid => "hybrid",
    }
}

fn ref_kind(kind: &str) -> Result<RefKindTag, String> {
    RefKindTag::of_name(kind).ok_or_else(|| format!("unknown reference kind {kind:?}"))
}

fn file_name(id: &FileId) -> &str {
    match id {
        FileId::Main => "main",
        FileId::Named(name) => name.as_str(),
    }
}

fn by_file_name(
    files: BTreeMap<FileId, serde_json::Map<String, Value>>,
) -> BTreeMap<FileName, Value> {
    files
        .into_iter()
        .filter_map(|(id, table)| Some((file_name(&id).parse().ok()?, Value::Object(table))))
        .collect()
}
