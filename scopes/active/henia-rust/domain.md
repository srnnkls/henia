# Domain model: henia-rust

The henia crate models its domain as functional DDD: values are newtypes that exist only after parsing, states are sum types, workflows are pure functions from parsed values to outcomes, and every external format has its own wire type. henia-go's behaviour is the oracle (AD-9); its Go representation is not. Evidence for every wire shape, state and rule below is in `research/` (henia-go v0.1.0-alpha.37, file:line cited there).

## Layers

| Layer | Holds | Rules |
|---|---|---|
| Wire | One type per external format: `henia.toml` layers, profile TOML, frontmatter YAML, component frontmatter, install record JSON, phora TOML and lock, lint/query/slots/ls JSON, policy JSON, clap argument structs | Mirrors the format exactly (field names, optionality, `#[serde(deny_unknown_fields)]` where henia-go is strict); `String`, `Option`, `Vec` and maps only; derives `Deserialize`/`Serialize`; no invariants; lives in `<context>/wire.rs` |
| Domain | Newtypes, sum types, aggregates | Private fields; constructed only by parsing a wire value or another domain value; no `Deserialize`; no `Option` standing for a state; no `bool` standing for a mode; no `String` where a named value exists |
| Parse | `TryFrom<Wire> for Domain`, `FromStr` for grammars | Runs once at the boundary; reports every problem of one input (`Vec<Problem>`) with its source location and henia-go's message text where a ported block asserts it |
| Workflow | Pure functions over domain values | Return an outcome sum type; `Result::Err` only for failures that stop the command (unreadable input, malformed configuration); a miss, a refusal or a finding is an outcome, not an error |
| Effects | `host::Host` and the CLI | Return wire values (bytes, text, process lists); the CLI reads, parses, calls the workflow, renders the outcome to its wire type and maps it to an exit code (AD-12, AD-14) |

Workflow bodies not yet ported are `todo!()` under `#[expect(clippy::todo, reason = "ported in HRS-0xx")]`; no error enum carries a scaffolding variant. A domain type whose fields only unported workflows read carries `#[expect(dead_code, reason = "read in HRS-0xx")]` until its port lands.

Errors are one `thiserror` enum per context (`#[non_exhaustive]`, sources kept). A variant with a source does not print it in its own `Display`; the CLI walks the chain joined by `: `, as satz-cli does, so each cause prints once. A parse problem is `Problem { origin: satz::Origin, kind: ProblemKind }`, where `ProblemKind` is the context's enum.

## Shared kernel (`name`)

Every newtype parses from text, displays as its canonical text and exposes `as_str`.

| Type | Grammar | Used by |
|---|---|---|
| `PackageName` | `^[a-z0-9][a-z0-9._-]*$`, not `skill`, `agent`, `command`; `project` names the project package (`project:shared`), and a dependency cannot take it | deps, library, addresses |
| `SkillName` | `^[a-z0-9][a-z0-9_-]*$` (no dot: a dot starts a module) | library, addresses, slots |
| `ArtifactName` | `^[a-z0-9][a-z0-9._-]*$` | commands, agents, references |
| `HarnessName` | `^[a-z0-9][a-z0-9_-]*$` | profiles, build, lint, caller |
| `SlotName` | `^[A-Za-z0-9_-]+(\.[A-Za-z0-9_-]+)*$` | slots, components |
| `ModuleSegment` | `^[A-Za-z0-9_-]+$` | addresses |
| `Anchor` | non-empty heading anchor | addresses, slots |
| `ComponentName` | directive name grammar `[A-Za-z_][A-Za-z0-9_.-]*` | components |
| `VarName`, `FieldName`, `ToolName` | identifier text | templates, profiles, references |
| `RelPath` | relative, normalized, no `..`, no `\`, not `.` | every path inside a root |
| `DottedPath` | non-empty `.`-joined segments | profile config, install |
| `Sha256` | 64 lowercase hex | install records |
| `Revision12` | 12 lowercase hex (sha256 prefix) | install revisions, parked sets |
| `CommitId` | 40 lowercase hex | locks, model snapshots |
| `CommandLine` | non-empty text | preloads, slot offers |
| `RuleId` | `satz::lint::RuleId` | lint |
| `ProfileName` | `HarnessName` grammar; names an embedded or layered profile | profiles, frontmatter targets |
| `FileName` | `^[A-Za-z0-9_-]+$`; a profile `[*.files.<id>]` or `[config.<id>]` key | profiles |
| `FileMode` | octal permissions, `0644` when absent | profiles, build |

`Value` is `serde_json::Value` everywhere: frontmatter values, variables, computed fields, config content. Types a sketch names without defining (`Controls`, `Builtins`, `FileRecord`, `InstallPlan`, `NothingReason`, `BuildError`, `AddressError`, `TemplateName`, `ComputeInput`, `RunResult`, `SkillContents`, `Diagnostic`, `PhoraInvocation`, `FmtMode`, `Formatted`, `RelatedSkill`, `Stale`) are plain data owned by the task that ports their context, under the layer rules above.

## Configuration (`config`)

Wire: `wire::HeniaToml` per file (project, `.local`, user, package, embedded defaults), every table as henia-go reads it.

```rust
pub struct Layer { origin: LayerOrigin, table: wire::HeniaToml }
pub enum LayerOrigin { Defaults, User(PathBuf), Project(PathBuf), Package(PackageName, PathBuf), ProjectOverride(PathBuf), Local(LocalOf) }
pub enum LocalOf { User(PathBuf), Project(PathBuf), Package(PackageName, PathBuf) }
pub struct Config {
    artifacts: ArtifactKinds,                   // [harness.X] artifacts overrides per harness
    harnesses: Harnesses,                       // see Harness profiles
    shared: SharedTable,
    build: BuildSettings,
    lint: LintSettings,
    slots: BTreeMap<SlotName, SlotSettings>,
    install: BTreeMap<HarnessName, InstallTarget>,
    catalog_skill: CatalogSkill,
}
pub struct Harnesses { tables: BTreeMap<HarnessName, wire::HarnessTable>, user_files: BTreeMap<HarnessName, BTreeSet<String>>, selection: Selection }   // merged; profile::HarnessConfig::try_from parses each (HRS-011); user_files: [harness.X.files] keys only the user layer declares
pub enum Selection { AllPresets, Named }                   // a layer naming any [harness.X] keeps only the named
pub struct ArtifactKinds(NonEmptySet<ArtifactKind>);       // defaults to [skills]
pub enum ArtifactKind { Skills, Commands, Agents, Config }
pub struct BuildSettings { output: OutputDir, clean: Clean }
pub enum Clean { Keep, Replace }
pub enum InstallTarget { Enabled { path: Option<InstallPath> }, Disabled }
pub enum CatalogSkill { Install, Skip }
pub enum Disclosure { Listed, Hidden }
pub enum ResourceLinks { Copied, Linked }
pub struct SlotSettings { provide: Vec<Provision>, disable: Vec<SkillRef> }
```

`fn merge(layers: &[Layer], env: &Environment, extensions: &profile::Extensions) -> Result<Config, Vec<Problem>>` applies henia-go's merge on wire values, then parses the merged table once:

- tables merge, arrays concatenate, scalars replace;
- `artifacts` and `statusline` replace whole;
- `[shared]` and `harness.*.config` merge tables, a later array replacing the earlier one, except profile `extend` paths, whose arrays concatenate deduplicated;
- a layer that sets `lint.semantic.model` or `model_path` drops the earlier layers' `model`, `revision` and `model_path`;
- user and project configs never layer (HRS-037): `Install(Global)` merges the user file and its `.local` over the defaults, and every project workflow merges the project file and its `.local` over the defaults, so user harness tables, files and `config` reach only global destinations and project ones only project destinations;
- `profile::Extensions` (profile name → its `extend` paths, merged across embedded, user and project profile layers) is data the profile module produces and the CLI passes in; merge looks up each harness's profile in it, so config holds no profile registry.

Paths resolve before merging through `Environment { home, vars }`, passed in by the CLI from `Host`: `lint.semantic.model_path` expands `$VAR` as Go's `os.ExpandEnv` does, `model_path` and `statusline.file` expand a leading `~/`, and a remaining relative path resolves against its declaring layer's root. `[slots.*]` provide and disable parse per layer; `lint.semantic` parses merged, because its rules span layers, and each of its problems takes the origin of the layer that set the key it names. Every problem carries the origin of the file that holds it. Unknown keys are `ProblemKind::UnknownKeys(Vec<DottedPath>)` with henia-go's text.

Runtime settings are a second source, and `Config` carries neither `preload` nor `resources`. `preload` and `resources.disclosure` parse from the user file and the project file read raw, without `.local` and ignoring unknown keys; `refuse` lists concatenate and project scalars override user scalars. `resources.link` reads only the project file and its `.local`, never the user file. `config::runtime(RuntimeSources) -> RuntimeSettings` owns these rules.

```rust
pub struct RuntimeSources { user: Option<wire::RuntimeToml>, project: Option<wire::RuntimeToml>, project_local: Option<wire::RuntimeToml> }   // project_local feeds links only
pub struct RuntimeSettings { preload: Result<preload::Settings, PreloadConfigError>, disclosure: Disclosure, links: ResourceLinks }   // a preload config error is delivered, never fatal
```

A dependency's config is never merged: consumers read only its `[package]` manifest (see Package manifest).

## Dependencies (`deps`)

Wire: `wire::Dependency` (`repo`, `host`, `git`, `path`, `branch`, `tag`, `rev`, `root`, `skills`, `link`, `transitive`), `wire::PhoraToml`, `wire::Lock`.

```rust
pub struct Dependency { name: PackageName, source: Source, contents: Contents }
pub enum Source {
    Forge { forge: Forge, repo: RepoSlug, pin: Pin },
    Git { url: GitUrl, pin: Pin },
    Path { dir: PathBuf, delivery: Delivery },        // no pin: unrepresentable
}
pub enum Forge { GitHub, GitLab, Codeberg, SourceHut, Bitbucket, Other(ForgeHost) }
pub enum Pin { Default, Branch(BranchName), Tag(TagName), Rev(Rev) }
pub enum Delivery { Copy, Link }                         // link exists only for Path
pub enum Contents {
    Subtree { root: Option<RelPath>, skills: SkillFilter },
    Transitive,                                          // no root, no skills
}
pub enum SkillFilter { All, Only(NonEmpty<SkillName>) }
pub enum DepsScope { Project { root: PathBuf }, Global }
pub enum Operation { Add(Dependency), Remove(PackageName), Sync, Update }
pub enum StoreKey { Project(ProjectKey), Locked(LockKey) }
```

henia-go's rules (exactly one source, `host` needs `repo`, at most one pin, no pin on a path, `link` needs `path`, `transitive` excludes `root` and `skills`) are the shape of `Source` and `Contents`; their messages are the parse errors of `TryFrom<wire::Dependency>`. `Forge` parses `--repo` shorthand (`owner/repo`, `<host>:<owner>/<repo>`, `<domain>/<owner>/<repo>`).

## Library and addresses (`library`)

Wire: `wire::Entry` (the `ls --json` row: `id`, `name`, `package`, `tier`, `path`, `description`, `digest`, `sections: [{anchor, title, level, start, end}]`), directory listings from `Host`.

```rust
pub enum Tier { Project, Dependency, Global }
pub struct Package { name: PackageName, tier: Tier, root: PackageRoot, settings: PackageSettings }
pub enum PackageSettings { Unconfigured, Manifest(Box<PackageManifest>), Broken { path: PathBuf, problems: NonEmpty<Problem> } }   // the project package carries the consumer Config instead
pub struct PackageManifest { path: PathBuf, artifacts: BTreeSet<ArtifactKind>, profiles: BTreeSet<ProfileName>, files: Vec<String>, lint: bool, requires: BTreeSet<PackageName>, slots: BTreeMap<SlotName, SlotSettings> }   // parsed by Layer::package from [package] and the required [dependencies] entries only
pub struct Confinement { manifest: PathBuf, depth: usize, offer: String }   // an offered file's bounds: the package's working tree (where its manifest really lives, so a linked dependency's declared path) and the offered entry
pub struct Library { packages: Vec<Package>, skills: BTreeMap<SkillId, LibrarySkill> }   // SkillId = (PackageName, SkillName)   // also carries each package's commands and agents (Library::commands, Library::agents) and the files henia.resources.package maps into a skill
pub struct LibrarySkill { dir: PathBuf, frontmatter: wire::Frontmatter, description: Option<String>, problems: Vec<Problem> }
pub struct Digest(Sha256);                                 // sorted relpath\0data\0 of the skill's real directory
pub struct SkillRef { package: Option<PackageName>, name: SkillName }

pub struct Address { skill: SkillRef, part: Part }
pub enum Part {
    Whole,
    Section(Anchor),
    Module { path: NonEmpty<ModuleSegment>, section: Option<Anchor> },
    File { path: RelPath, section: Option<Anchor> },
}
pub enum Resolved { Skill(SkillId), Module(SkillId, ResourceFile), Directory(SkillId, ResourceDir), File(SkillId, ResourceFile) }
pub enum Lookup { Found(Resolved), Missing(Miss) }
pub enum Miss {
    NoSkill { name: SkillName },
    Ambiguous { name: SkillName, candidates: NonEmpty<SkillId> },
    NoModule { skill: SkillId, path: NonEmpty<ModuleSegment> },
    FileAndDirectory { skill: SkillId, path: NonEmpty<ModuleSegment> },
    OutsideSkill { skill: SkillId, path: RelPath },
}
```

Library load is henia-go's lenient `Scan`: a skill whose YAML parses joins the library under its directory name with its raw frontmatter; frontmatter `name` is ignored for identity; a skill whose YAML does not parse is kept with its LibrarySkill.problems so lint reports it as a metadata error, and every other consumer (ls, show, query, build) skips it as henia-go's Scan does. Canonical and `henia` table rules parse where a profile compiles the skill, so `ls`, `show` and `context` serve a skill a profiled build rejects. Consumers read only a package's `[package]` manifest: `show`, `context`, `build` and `install` render every package's documents under the consumer's harness table and profile layers, each with its own package's components; `slots` adds each non-project package's `[package.slots]` provides (`Broken` becomes a slot problem).

`Address: FromStr` reads `[skill:][package:]skill[.module…|/path][#anchor]`; `agent:` and `command:` are the parse error "the library serves skills, not …"; `show` and `context` narrow a `DocAddress` (References) to this type. `RelPath` makes a lexical escape unrepresentable; `ResourceFile` is constructed only by the resolver after `Host` canonicalisation, so a symlink escape is a `Miss::OutsideSkill`, not a value. Precedence project → dependency → global and the `Ambiguous` rule are henia-go's `Resolve`.

## Package manifest (HRS-037)

Owner decision 2026-12-02: a package offers to consumers only what its `[package]` section declares; every other section of its henia.toml (and its `.local`) is the package's own config, read only when the package is the project. Consumers state their own config, explicitly. No henia-go compatibility applies.

```toml
[package]
artifacts = ["skills", "agents"]         # conventional dirs consumers load; default skills, commands, agents
profiles  = ["pi-omp", "portable-agent"] # .henia/harnesses/<name>; default none; preset names are not offerable
files     = ["instructions/AGENTS.md"]   # package-relative files a consumer may source; trailing "/" offers a directory; default none
lint      = true                         # .henia/lint modules join consumers' lint, prefixed <package>.
requires  = ["loqui", "ponytail"]        # entries of this file's [dependencies] that consumers sync with the package

[package.slots."implement.approach"]
provide = ["ponytail:ponytail"]          # provides only
```

- A missing `[package]` equals an empty one, so packages without henia.toml keep offering skills, commands, agents and lint modules.
- A consumer sources an offered file as `{ package = "tropos", source = "instructions/AGENTS.md" }` (`SupportOrigin::Package`), checked against `files`; it names an offered profile `<package>:<profile>` (`ProfileRef { package: Option<PackageName>, name: ProfileName }`) in `[harness.X]` and in its `skills`/`agents`/`commands` tables. An unqualified profile resolves through the embedded, user and project layers only; package `.henia/harnesses` never patch a consumer's layers.
- The harness decides its config files and builtins: they come from the harness's preset profile (`defaults/henia.toml` `[harness.<name>].profile`) with the consumer's layers of that name; the table's `profile` selects the artifact transform and default `directives`. pi and omp sharing `tropos:pi-omp` write `~/.pi/agent/settings.json` and `~/.omp/agent/config.yml`.
- `install --global` installs the harnesses the user config names, else the presets; a project build writes only under the project and `install --global` only under the user homes.
- `requires` closes the sync over the named dependencies; a consumer's own declaration of a name wins. A package's `[slots]`, `[harness.*]`, `[dependencies]` outside `requires`, `[shared]` and `.local` never reach a consumer.
- `.henia/components/` expand the package's own documents only, whether or not it has a henia.toml.
- `runtime::Reading` takes the consumer `PackageConfig` explicitly: the project's for project workflows, the user's for `install --global`, so support-file preloads and inlined slot providers render under the consumer's table, variables and `[slots]`.
- `profile::deciding_profile` owns the rule that the harness preset decides config files and builtins; a table naming no profile stays unprofiled.
- A project build or install sources `{ package, source }` only from its dependencies, `install --global` only from global packages; an offered file whose real path leaves the package's working tree or its offered entry is refused.
- A project `[install.X] path` that is absolute, starts with `~`, or resolves (through `..` or a symlink) outside the project root is refused; global install paths are unaffected.
- User components still reach package documents in every workflow; components are not harness tables.
- In its own repo `henia lint` checks the manifest: listed files and profiles exist, `requires` names `[dependencies]` entries, offered profiles declare no `[config]`.

## Artifacts and frontmatter (`artifact`)

Wire: `wire::Frontmatter` (YAML mapping as read), `artifact::Source { path, text }` from `Host`.

`host::System` is the real `Host`. `Host::walk(root)` lists every file under a root that git does not ignore (`git ls-files --exclude-standard`, the user's global excludes included), skipping `.git`, `node_modules` and `vendor` and following symlinks (a cycle is an error); lint and query read it. `Host::tree(root)` lists every file unfiltered, following symlinks; build discovery and resource copying read it, as henia-go's `Discover` and `Walk` do. `Host::read(path)` returns a file's bytes, `Host::is_link(path)` says whether a path is a symlink without following it, and `Host::find_config(project)` finds `henia.toml` or `.henia/henia.toml` (both is henia-go's "keep one" error). Artifact discovery is pure over a listing: henia-go's dir and file filters, the main-file names (`SKILL.md`, `COMMAND.md`, `AGENT.md`), the kind from the path (`ArtifactKind`), and the namespaced full name `ns.name`, which is an `ArtifactName`. Rendering an artifact back to text belongs to profile compile and build.

```rust
pub enum Artifact { Skill(Skill), Command(Command), Agent(Agent), Support(SupportFile) }
pub struct Skill { id: SkillId, dir: PackageRoot, frontmatter: SkillFrontmatter, body: satz::markdown::Document, resources: Vec<RelPath> }   // parsed at profile compile from a LibrarySkill
pub struct Command { name: ArtifactName, frontmatter: Frontmatter, body: Document }
pub struct Agent { name: ArtifactName, frontmatter: Frontmatter, body: Document }
pub struct SupportFile { output: RelPath, source: PathBuf, replacements: Vec<(String, String)>, origin: SupportOrigin }   // [harness.X.files]
pub enum SupportOrigin { User, Project }

pub struct SkillFrontmatter { canonical: Canonical, henia: HeniaTable, rest: satz::markdown::Frontmatter }
pub struct Canonical { name: CanonicalName, description: Option<Description>, model_tier: Option<ModelTier>, tools: Option<Vec<ToolName>>, tools_policy: Option<ToolsPolicy>, enabled: Option<Enabled> }   // None: key absent, so the frontmatter round-trips as written
pub struct HeniaTable {
    model_invocation: ModelInvocation,     // auto_invoke
    user_invocation: UserInvocation,       // user_invocable
    variables: BTreeMap<VarName, Value>,
    slots: BTreeMap<SlotName, SlotType>,
    provides: BTreeMap<SlotName, Offer>,
    resources: SkillResources,
    lint: LintOverrides,
    targets: BTreeMap<ProfileName, NativeTable>,   // henia.targets.<profile>
}
pub enum ModelInvocation { Auto, Manual }
pub enum UserInvocation { Invocable, Hidden }
pub enum Enabled { Yes, No }
pub struct SkillResources { disclosure: Option<Disclosure>, package: BTreeMap<RelPath, PackageResource> }
pub enum PackageResource { File(RelPath), Directory(RelPath) }      // both-or-neither trailing slash
```

`CanonicalName` is henia-go's profile rule: 1–64 lowercase letters, digits or single hyphens, equal to the directory name. `Description` is non-empty and at most 1024 chars, so an empty description is a profile-compile problem, as in henia-go. The unknown-`henia`-key, type and length rules are `TryFrom<wire::Frontmatter>` problems at profile compile. `henia.layout` is accepted by the wire table and parses to the removed-composition diagnostic, never to an unknown-field problem.

## Templates (`template`)

```rust
pub struct Template { name: TemplateName, source: String, undeclared: BTreeSet<VarName> }   // compiled per render in an owned minijinja::Environment
pub enum Site { Frontmatter, Body, Component(ComponentName), ReferenceFormat(RefKindTag), Computed(FieldName), ConfigValue(FileId), Catalog }
pub struct Scope { bindings: BTreeMap<VarName, Binding> }
pub enum Binding { Value(Value), Absent }        // known name without a value: prints blank
pub enum Rendered { Text(String), Undefined { site: Site, names: NonEmpty<VarName> }, Failed { site: Site, message: String } }   // Undefined: the name whose evaluation failed; Failed: require and other evaluation errors
```

Strict undefined applies to names outside `Scope`; a name the package knows (frontmatter keys, `henia.variables`, harness variables) binds `Absent` and renders blank, which is henia-go's absent-value blanking (HRS-031). `Template` parses at load, and `undeclared` drives the source-stage `unknown-field` check over the whole template, dead branches included.

## Slots (`slots`)

Wire: frontmatter `henia.slots`, `henia.provides`, `[slots.*]`; `wire::ResolutionJson` for `--json`.

```rust
pub struct SlotType { composer: Composer, value: ValueKind }   // null type = keyed(list) of Skill
pub enum Composer { List, Unique, KeyedList, KeyedUnique }
pub enum ValueKind { Skill, Command, Text, Path }
pub struct Offer { payload: Payload, priority: OfferPriority }
pub enum Payload { Skill, Section(Anchor), Command(CommandLine), Text(String), Path(RelPath) }
pub enum OfferPriority { Implied, Authored(AuthoredPriority) }
pub enum AuthoredPriority { Force, Normal, Fallback }
pub enum Priority { Force, Normal, Dependency, Fallback }      // Ord: winning first; Dependency only from Tier
pub struct Provision { skill: SkillRef, section: Option<Anchor> }       // [slots.X] provide
pub struct Application { slots: NonEmpty<SlotName>, presentation: Presentation }   // :slot[a b]{.inline}
pub enum Presentation { Markdown, Inline }

pub enum Typing { Typed(BTreeMap<SlotName, Owner>), Untyped }   // Untyped: no declaration anywhere in the library
pub struct Owner { ty: SlotType, by: SkillId }
pub enum Status { Selected, Shadowed { by: ProviderId, cause: Shadowing }, Disabled, Unknown(UnknownCause), Invalid(InvalidCause) }
pub enum Shadowing { Priority, MoreSpecific }
pub enum UnknownCause { NotKeyed { owner: SlotName, ty: SlotType }, NoDeclaration }
pub enum InvalidCause { Payload { expected: ValueKind, found: ValueKind }, MissingPath(RelPath), Frontmatter(String), NoSkill(SkillRef) }
pub struct Provider { id: ProviderId, slot: SlotName, skill: SkillId, tier: Tier, offer: Offer, status: Status }   // priority() derives from tier and offer
pub struct Consumer { slot: SlotName, skill: SkillId, tier: Tier }
pub enum Row { Provider { slot: SlotName, tier: Tier, provider: ProviderId }, NoProvider { slot: SlotName }, Problem(SlotProblem) }
pub enum SlotProblem {
    Invalid { slot: SlotName, at: ProblemSite, cause: InvalidCause },
    Unknown { slot: SlotName, provider: ProviderId, cause: UnknownCause },
    Undeclared { slot: SlotName, by: UndeclaredBy },   // UndeclaredBy { Request, Consumer(SkillId) }: henia-go's `-` row and `<skill>/SKILL.md` row
    Conflict(Conflict),
}
pub enum ProblemSite { Skill(SkillId), Config(PathBuf) }
pub enum Conflict { Types { slot: SlotName, owners: NonEmpty<SkillId> }, Unique { slot: SlotName, selected: NonEmpty<ProviderId> } }
pub struct Resolution { typing: Typing, providers: Vec<Provider>, consumers: Vec<Consumer>, problems: Vec<SlotProblem> }
```

An offer carries exactly one payload, so "an offer takes one of command, text and path" and "a section offers the skill" are its shape. `Path` offers become `ResourceFile` at resolution or an `Invalid` status. The `Row` sum replaces henia-go's overloaded `Kind` string and its `"-"` path sentinel.

## Components (`component`)

Wire: `wire::Declaration` (component frontmatter, `deny_unknown_fields`), satz directive nodes for calls.

```rust
pub struct Declaration { name: ComponentName, forms: FormSet, attributes: BTreeMap<AttrName, Attribute>, body: BodySpec, render: Render, template: Template, origin: DeclOrigin, doc: Option<String> }
pub enum DeclOrigin { Builtin(Builtin), Project(PathBuf), User(PathBuf), OverriddenHead(PathBuf) }   // only head is overridable
pub enum Builtin { Head, Include, When, Unless, Slot, Contents, Related, Body }
pub struct FormSet(NonEmptySet<Form>);
pub enum Form { Container, Leaf, Text }
pub struct Attribute { ty: AttrType, presence: Presence, matches: Option<Pattern> }   // matches applies to a scalar and to each list item, as henia-go
pub enum Presence { Required, Optional { default: Option<AttrValue> } }   // no default: the type's zero value
pub enum AttrType { String, Boolean, Number, Enum(NonEmpty<String>), Slot, Skill, Ref, List(ItemType) }
pub enum ItemType { String, Slot, Skill, Ref }
pub enum BodySpec { Markdown { children: Children, presence: BodyPresence }, Text { presence: BodyPresence }, None }
pub enum BodyPresence { Required, Optional }
pub enum Children { Any, Only(NonEmptySet<ComponentName>) }
pub enum Render { Expand, Keep }

pub struct AttrName(String);                           // directive attribute key grammar
pub enum AttrValue { String(String), Boolean(bool), Number(f64), List(Vec<String>) }
pub struct Call { component: ComponentName, form: Form, args: BTreeMap<AttrName, AttrValue>, body: Option<Document>, origin: satz::Origin }
pub enum Include { Ref { target: DocAddress }, Component { name: ComponentName, args: BTreeMap<AttrName, AttrValue> } }
pub struct Condition { targets: Vec<HarnessName>, variables: BTreeMap<VarName, String> }   // when / unless
pub enum Expansion { Expanded(Document), Diagnostics(NonEmpty<Diagnostic>) }
```

"values only for enum", "of only for list" and "a required attribute has no default" are the shape of `AttrType` and `Presence`. `head must have form container` is the parse of an `OverriddenHead`.

## References (`reference`)

```rust
pub struct Reference { target: RefTarget, form: RefForm, label: Label, origin: satz::Origin }
pub enum RefTarget { Skill(Address), Command(ArtifactName), Agent(ArtifactName), Tool(ToolName), File { path: RelPath, anchor: Option<Anchor> } }   // a file reference keeps its optional anchor (reference design AD-1)
pub enum RefKindTag { Skill, Command, Agent, Tool, File }   // keys [harness.X.references] formats
pub enum DocAddress { Skill(Address), Agent(ArtifactAddress), Command(ArtifactAddress) }   // skill:git, $git, git; agent:reviewer, @reviewer; command:plan, /plan
pub struct ArtifactAddress { package: Option<PackageName>, name: ArtifactName, anchor: Option<Anchor> }   // whole name: no module, no path
pub enum RefForm { Directive, Sugar, Deprecated }        // :skill[git], :$git, `$git`
pub struct Label(Vec<u8>);                               // raw bytes (reference design)
pub enum Resolution { Resolved { target: RefTarget, rendered: String }, Unresolved { label: Label } }   // unresolved renders its label
pub struct ResolutionRecord { spans: Vec<(Range<usize>, Reference)> }   // rendered span -> source reference
// reference::TYPE_SPEC: the `reference` node (keys kind, name, anchor, label) that annotate emits; the corpus and lint SchemaSpec compose it
```

`DocAddress: FromStr` reads a kind by prefix or sigil, then the skill address grammar for a skill or a whole `ArtifactName` for an agent or command (`@reviewer.v2` is agent `reviewer.v2`); a kind without a document (`!bash`) is the parse error "!bash names a tool, which has no document", and text with no name before its anchor (`#x`) is "#x is not an address". Includes and `AttrType::Ref` take a `DocAddress`. The target carries its kind's payload, so a file reference is a path and a skill reference is an address; there is no kind string beside an untyped name.

## Harness profiles (`profile`)

Wire: `wire::ProfileToml` (embedded, user, project layers, `deny_unknown_fields`), `wire::HarnessTable` (`[harness.X]`).

```rust
pub struct HarnessConfig {
    name: HarnessName, profiling: Profiling, strictness: Strictness, directives: DirectiveFormat,
    artifacts: ArtifactKinds, skills: SkillTarget, agents: ArtifactTarget, commands: ArtifactTarget,
    frontmatter: FrontmatterMapping, variables: BTreeMap<VarName, String>, tools: BTreeMap<ToolName, String>,
    references: BTreeMap<RefKindTag, Template>, files: BTreeMap<RelPath, SupportFile>,
}
pub enum Profiling {
    Profiled { profile: HarnessProfile, config: NativeConfig, default_config: DefaultConfig, statusline: Option<Statusline> },
    Unprofiled,                                          // config and statusline need a profile with [config] files
}
pub struct NativeConfig(BTreeMap<FileName, Value>);       // [harness.X.config.<id>]
pub struct DefaultConfig(BTreeMap<FileName, Value>);
pub enum Strictness { Warn, Fail }
pub enum DirectiveFormat { Xml, Markdown, Keep }          // "md" parses to Markdown; unset takes the profile's
pub enum SkillTarget { Profiled { profile: SkillProfile, modes: SkillModes, catalog: Catalog }, Unprofiled { layout: Layout, modes: SkillModes, catalog: Catalog } }   // a skill profile implies nested layout
pub struct ArtifactTarget { layout: Layout, modes: ArtifactModes, profile: Option<ArtifactProfile> }
pub enum Layout { Flat, Nested }
pub struct SkillModes { default: SkillMode, listed: BTreeMap<SkillName, SkillMode> }   // one mode per name
pub enum SkillMode { Static, Dynamic, Hybrid }
pub struct ArtifactModes { default: ArtifactMode, listed: BTreeMap<ArtifactName, ArtifactMode> }
pub enum ArtifactMode { Static, Dynamic }                // hybrid applies to skills only
pub enum Catalog { Generate, Skip }                     // skills only

pub struct Statusline { source: StatuslineSource, padding: Option<u32>, refresh_interval: Option<u32>, hide_vim_mode: Option<bool> }   // settings the profile copies when set
pub enum StatuslineSource { Command(CommandLine), Script(String), File(PathBuf) }   // exactly one

pub struct HarnessProfile { name: ProfileName, directives: DirectiveFormat, builtin: Builtins, skill: Option<ArtifactProfile>, agent: AgentProfile, config_files: BTreeMap<FileId, ConfigFile> }
pub enum AgentProfile { Own(ArtifactProfile), SkillProfile, Unmapped }   // [command] is reserved: no command profile
pub struct ArtifactProfile { fields: NonEmpty<FieldName>, consume: Vec<FieldName>, controls: Controls, aliases: Vec<(FieldName, FieldName)>, computed: BTreeMap<FieldName, ProfileValue>, sidecars: BTreeMap<FileName, Sidecar>, preloads: PreloadSupport }
pub struct Sidecar { path: NamePattern, format: FileFormat, value: ProfileValue }   // skills/{name}/agents/openai.yaml; native.<id> feeds value
pub struct NamePattern(String);                          // RelPath with {name} placeholders
pub enum ProfileValue { Embedded(fn(&ComputeInput) -> Result<Option<Value>, String>), Expression(Template) }   // embedded profiles are typed Rust (AD-4); Err is require's message
pub enum PreloadSupport { Native, Projected }
pub enum FileId { Main, Named(FileName) }
pub struct ConfigFile { path: RelPath, root: ConfigRoot, schema: Option<SchemaUrl>, mode: FileMode, value: Option<ProfileValue>, arrays: Arrays, extend: Vec<DottedPath>, content: ConfigContent }
pub enum ConfigRoot { Harness, Project, Home }
pub enum ConfigContent {
    Whole { format: FileFormat },
    Merged { format: StructuredFormat, entries: BTreeMap<DottedPath, EntryIdentity> },   // entries need merge; text cannot merge
}
pub enum FileFormat { Json, Toml, Yaml, Text }
pub enum StructuredFormat { Json, Toml, Yaml }
pub enum Arrays { Replace, Concat }
pub enum EntryIdentity { ByShape, Keyed(FieldName) }      // A012: a list-of-maps path declares its identity field
```

"skill profiles require the nested layout", "hybrid applies to skills only", "catalog applies to skills only", "listed as both", "entries need merge" and "merge needs the json, toml or yaml format" are unrepresentable. The install mapping (design.md, Install mapping) derives each meros schema from `ConfigContent::Merged`: `Keyed(field)` maps to `meros::Keyed(field)`, and `ByShape` derives `Members`, `Set` or `Atomic` from the value as design.md Install mapping lists, a list of maps without a declared field staying `Atomic`. Unprofiled harnesses carrying `config` or `statusline` are henia-go's parse error "config and statusline need a profile with [config] files".

## Build (`build`)

```rust
pub enum RenderContext { Build, Install(InstallScope) }   // Build and Install(Project) render project and dependency packages; Install(Global) renders the global packages only (henia-go installGlobal)
pub enum InstallScope { Project { dir: PathBuf }, Global }
pub struct HarnessBuild { harness: HarnessName, files: BTreeMap<RelPath, OutputFile>, records: Vec<ResolutionRecord>, warnings: Vec<Warning>, failures: Vec<(ArtifactId, DocumentOutcome)> }   // a failed or stopped document is reported here; the rest of the harness still builds
pub struct OutputFile { content: OutputContent, mode: FileMode, origin: OutputOrigin }
pub enum OutputContent { Bytes(Vec<u8>), Copy { source: PathBuf }, Support { source: PathBuf, replacements: Vec<(String, String)> } }   // Copy: a skill resource, raw bytes and mode copied at publish through Host; Support: read at publish, then build::expand_support(path, bytes, &replacements, &HarnessConfig, &Library) (directives and references only in .md sources)
pub enum OutputOrigin { Main(ArtifactId), Resource(ArtifactId, RelPath), Sidecar(ArtifactId, FileId), Support, Config(FileId), Catalog }
pub enum DocumentOutcome { Rendered(Vec<(RelPath, OutputFile)>), Stopped(NonEmpty<Diagnostic>), Failed { error: BuildError, canonical: String } }
pub enum Served { Projected, ServedByShow }              // per skill and harness
```

`RenderContext` replaces henia-go's `Install{Scope: ""|"project"|"global"}`; config files with `ConfigRoot::Project` render only for `Build` and `Install(Project)`, `ConfigRoot::Home` only for `Build` and `Install(Global)`.

## Install (`install`)

Wire: `wire::Manifest` (`{target, files, revisions?}`), `wire::UnitsFile` (`{path: {unit: hash}}`), `wire::MerosRecords` (`<harness>.meros.json`), exactly as henia-go writes them (2-space indent, no trailing newline).

```rust
pub enum Location { Project { root: PathBuf }, Global { state: PathBuf } }
pub struct RecordSet { target: AbsDir, files: BTreeMap<RelPath, Sha256>, revisions: BTreeMap<SkillName, Revision12>, roots: RootRecords, units: Units }
pub struct RootRecords { project: Option<FileRecord>, home: Option<FileRecord> }
pub enum Units { None, Legacy(BTreeMap<AbsPath, BTreeMap<GoUnitId, Sha256>>), Meros(BTreeMap<AbsPath, meros::Record>) }
pub struct InstallRecord { harness: HarnessName, location: Location, active: Option<RecordSet>, parked: BTreeMap<TargetKey, RecordSet> }
pub struct TargetKey(Revision12);                        // hex(sha256(target)[:6]); parsed, and checked against its set's target

pub enum FileState { Absent, Ours, Identical, Conflicting(ConflictCause) }
pub enum ConflictCause { Unowned, Edited, Symlink, Directory }
pub enum ConfigTargetRead { Read(meros::Snapshot), Refused { file: AbsPath, cause: meros::ReadError } }   // AD-18
pub struct Report {
    files: BTreeMap<AbsPath, FileOutcome>,
    units: BTreeMap<AbsPath, BTreeMap<meros::UnitKey, meros::Outcome>>,
    migrated: BTreeMap<AbsPath, Migration>,
    refused: BTreeMap<AbsPath, meros::ReadError>,
    warnings: Vec<Diagnostic>,                            // Strictness::Warn schema findings
}
pub enum FileOutcome { Written, Unchanged, Removed, KeptEdited, Conflict(ConflictCause), Forced(ConflictCause) }
pub struct Migration { adopted: Vec<meros::UnitKey>, user_owned: Vec<GoUnitId> }
pub enum InstallOutcome { Installed(Report), Conflicts(Report), Uninstalled { removed: usize }, NothingToInstall(NothingReason) }
pub enum Trigger { Explicit, Sync }                       // Sync downgrades a failure to "henia: %s not installed" 
```

`Units` names the migration state (AD-6): `Legacy` before the first Rust install, `Meros` after. A set with both a `.units` file and a meros record is an interrupted migration: it parses as `Legacy`, and the rerun adopts over the existing meros record (AD-21). `Report` keeps meros's per-file outcomes as meros types; henia's text report renders from them.

## Lint (`lint`)

Wire: `wire::LintToml` (`[lint]`), module frontmatter, `wire::FindingJson` with henia-go's keys (AD-16).

```rust
pub enum Stage { Source, Expanded(Reach), Rendered(Reach), Config(Reach) }
pub enum Reach { EveryHarness, Harness(HarnessName) }   // a finding in every harness carries no harness
pub enum StageDecl { Declared(StageKind), Undeclared }   // Undeclared runs at Source and fails lint test
pub enum StageKind { Source, Expanded, Rendered }
pub use satz::lint::Severity;                           // Warning < Error
pub struct Finding { rule: RuleId, severity: Severity, stage: Stage, at: Location, message: String, evidence: Evidence, notes: Vec<Note> }
pub enum Location { Point { path: PathBuf, line: NonZeroU32, column: NonZeroU32 }, File(PathBuf), Nowhere }
pub enum Evidence { None, Related(Location), Similarity { score: f64, method: Method, shared: Vec<String>, related: Option<Location> } }
pub enum Method { Jaccard, Containment, Cosine { model: ModelName } }   // a model exactly when semantic
pub struct SemanticSettings { model: Option<ModelSource>, lint: SemanticLint }   // query uses model whatever lint says
pub enum SemanticLint { Disabled, Enabled }
pub enum ModelSource { Hub { repo: HfRepoId, revision: HubRevision }, Local(ModelDir) }
pub enum HubRevision { Main, Ref(String), Commit(CommitId) }
pub struct RuleSet { modules: Vec<Module>, inline: Vec<InlineRule>, config: BTreeMap<RuleId, RuleConfig>, disabled: BTreeSet<RuleId> }
pub enum LintOutcome { Clean, Findings(NonEmpty<Finding>) }
```

`ModelSource` makes "model and model_path are mutually exclusive" and "revision requires model" unrepresentable; "required when enabled" is the one cross-field parse rule. `FindingJson` omits `stage` for a rule whose `StageDecl` is `Undeclared`, as henia-go does (AD-16). `--strict` changes only the exit policy, so it is a CLI value, not a lint input.

## Query (`query`)

```rust
pub enum Corpus { Library { view: View, harness: Caller }, Paths(NonEmpty<PathBuf>) }   // --path replaces the library
pub enum View { Rendered, Canonical }
pub enum Output { Rows { text: NodeText }, Json, Count }
pub enum NodeText { FirstLine, Whole }
pub enum Limit { Unlimited, At(NonZeroUsize) }
pub struct QueryInput { query: satz::query::Query, model: Option<ModelDir>, output: Output, limit: Limit }   // --sort text is read by satz::query::Query::read, which owns its grammar, error and hint
pub struct Answer { outcome: QueryOutcome, problems: Vec<CorpusProblem> }   // problems print to stderr as henia: <problem>
pub enum CorpusProblem { Omitted { path: PathBuf, cause: OmitCause }, Unreadable { path: PathBuf, cause: String } }
pub enum OmitCause { TooLarge, Binary, NotUtf8 }
pub enum QueryOutcome { Rows(NonEmpty<satz::query::Row>), NoMatches, Count(usize), RunFailed(satz::query::RunError), ModelFailed(satz::similarity::LoadError) }   // a malformed query fails its parse
```

`model` is resolved by the CLI: `--model` (a directory, else a Hub id at revision `main`), else `SemanticSettings.model`; a semantic predicate without one is `RunFailed` with henia-go's text.

## Preload (`preload`)

Wire: `wire::PreloadToml` per layer, `wire::PolicyRequest`, `wire::PolicyResponse`.

```rust
pub struct Discovered { command: CommandLine, shape: Shape, span: Range<usize> }
pub enum Shape { Inline { placement: Placement, indent: Indent }, Block { indent: Indent } }
pub enum Placement { OwnLine, MidSentence }
pub enum Command { Own(OwnCommand), Foreign(CommandLine) }
pub enum OwnCommand { Slots { presentation: Presentation, slots: NonEmpty<SlotName> }, ShowToc(SkillRef), ShowHead(SkillRef), Context(SkillRef) }

pub struct Settings { timeout: PositiveDuration, policy_timeout: PositiveDuration, output: NonZeroUsize, refuse: Vec<RefuseRule>, user: UserOnly }
pub struct UserOnly { policy: Option<Policy>, unsandboxed: Unsandboxed }   // parsed only from the user layer
pub enum Unsandboxed { Skip, Run }
pub struct Policy { argv: NonEmpty<String> }
pub enum RefuseRule { Command { name: String, subcommands: Subcommands, reason: Option<String> }, Pattern { regex: Regex, reason: Option<String> } }
pub enum Subcommands { All, Only(NonEmpty<String>) }
pub enum Rule { Builtin(BuiltinRule), Config, Policy { name: String, rule: Option<String> }, NotAPreload }
pub enum BuiltinRule { Redirect, DynamicCommand, Privilege, Uninspectable, Unparseable, FileWrite, HttpMethod, Remote, ProcessControl, Daemon, Git, Package, Gh, Graphql, SkillPath }
pub struct Refusal { rule: Rule, reason: String }
pub enum Sandbox { Seatbelt, Landlock, Bwrap }
pub enum Outcome {
    Ran { output: Vec<u8>, notes: Vec<RunNote> },
    Refused(Refusal), RefusedAfterRewrite { refusal: Refusal, policy: String },
    PolicyFailed { policy: String, cause: PolicyFailure }, NoBash, Unsandboxable,
    MissingSkill(Miss), Undeclared { skill: SkillRef }, ConfigError(PreloadConfigError),
}
pub enum RunNote { Truncated(NonZeroUsize), TimedOut(Duration), Exit(NonZeroI32), Error(String) }
```

`UserOnly` makes `policy` and `unsandboxed = "run"` unrepresentable from a project layer. A `RefuseRule` needs exactly one of command and pattern by its shape.

## Runtime commands (`runtime`)

```rust
pub enum Caller { Neutral, Harness(HarnessName) }
pub enum Detection { Flag, Env, Ancestor, AiAgent, CodexThread, ClaudeCode, None }
pub enum ShowView { Full, Head, Toc }
pub enum Shown {
    Body { text: String, stale: Option<Stale>, preloads: PreloadsRun },
    OverBudget { of: BudgetScope, contents: SkillContents },
    Missing(Miss), Invalid(AddressError), NoSection { skill: SkillId, anchor: Anchor, contents: SkillContents },
    RenderStopped(NonEmpty<Diagnostic>), RenderFailed { cause: BuildError, canonical: String },
}
pub enum BudgetScope { Skill, Section(Anchor) }
pub enum PreloadsRun { Ran, NotRun(PreloadConfigError) }   // NotRun prefixes "henia: preloads not run: <err>"
pub struct InstalledRevisions(BTreeMap<SkillName, Revision12>);   // from the tier's manifest; drives stale
pub enum ContextShown { Related { skills: NonEmpty<RelatedSkill>, cut: Cut }, NoReferences(SkillRef), Missing(Miss), Invalid(AddressError) }
pub enum Cut { Complete, AtBudget }
```

`AI_AGENT` text that is not a `HarnessName` detects `Neutral`.

## Workflows

| Workflow | Signature |
|---|---|
| config | `config::merge(&[Layer], &Environment, &profile::Extensions) -> Result<Config, Vec<Problem>>`; `profile::Extensions::embedded()` until HRS-011 adds the layers; `config::runtime(RuntimeSources) -> RuntimeSettings` |
| library | `library::open(Vec<(Package, Vec<artifact::Source>)>) -> Library` (lenient); `library::lookup(&Library, &Address) -> Lookup` |
| artifact | `artifact::compile(&LibrarySkill, &HarnessConfig) -> Result<Skill, Vec<Problem>>`; `artifact::parse_document(Source, ArtifactKind) -> Result<Artifact, Vec<Problem>>` |
| template | `template::parse(TemplateName, String) -> Result<Template, Problem>`; `template::render(&Template, &Scope, Site) -> Rendered` |
| component | `component::expand(units: &[Unit], &Targets, &impl Includes) -> Vec<(DocId, Expansion)>` with `Unit { doc: DocId, document, declarations, scope }`, `DocId { Skill(SkillId), Resource(SkillId, RelPath), Agent(ArtifactId), Command(ArtifactId) }` (henia-go's include graph keys by package, name and resource, with agent and command nodes), `Targets { target: HarnessName, harnesses: BTreeMap<HarnessName, BTreeMap<VarName, String>> }`, `trait Includes { fn resolve(&self, from: &DocId, target: &DocAddress) -> Result<(DocId, Option<Anchor>), String> }` (the Library implementation lands with HRS-010); `Declaration::parse`, `Attribute::coerce`, `component::load(&impl Host, project, user)`, `component::check` |
| reference | `reference::resolve(&Reference, &Library, &HarnessConfig) -> Resolution` |
| profile | `profile::project(&Artifact, &HarnessConfig, RenderContext) -> DocumentOutcome` |
| show | `runtime::show(&Library, Result<Address, AddressError>, ShowView, &Caller, &InstalledRevisions, &RuntimeSettings) -> Shown` |
| context | `runtime::context(&Library, Result<SkillRef, AddressError>, &Caller) -> ContextShown` |
| slots | `slots::resolve(&Library, &Config, project_config: &Path) -> Resolution`; `slots::select(&Resolution, &[SlotName]) -> Vec<Row>`; problems name their slot as `SlotKey { Named(SlotName), Malformed(String), Table }`; renderers `line`, `explain`, `json` (`wire::ResolutionJson`), `markdown`, `inline` take `&Library` |
| publish | `build::publish(&impl Host, &Library, &Config, &ProfileLayers, &[HarnessBuild]) -> Result<Published, BuildError>`: staged write and swap into the build output through Host (rename, mode, set_mode); Copy keeps the source mode; Support goes through expand_support; Published { written, failures, write_errors } (a write error is recorded per file and the rest keeps publishing, as henia-go) |
| build | `build::build(&Library, &Config, &ProfileLayers, &[Declaration], RenderContext) -> Result<Vec<HarnessBuild>, BuildError>` (ProfileLayers loaded by the CLI through Host from user and project transform.toml) |
| lint | `lint::lint(&Library, &Config, &[LayerSource], &[Declaration], &[HarnessBuild], &RuleSet, &LintEnv) -> Result<LintOutcome, LintError>`; `LayerSource { origin: LayerOrigin, text: String }` (tomlpos key lines, in precedence order), `LintEnv { today: Date, model: Option<satz model>, profiles: ProfileLayers, documents: Vec<Source> }` (`documents`: the files the CLI collected as henia-go's lint `collect` does — an explicit path argument, artifact files, Markdown inside a skill directory; by default the packages' skills and harness file sources; empty means every library member; component checks run only on documents a package root owns, as henia-go's componentDiagnostics) (the CLI resolves the model through Host and similarity and loads the profile layers); lint's expanded and rendered views come from `build::Plan`, the per-harness plan build produces (units, pending documents with their package harness and scope, served set, targets: presets then dependency tables then configured variables), as henia-go's build and lint share internal/pipeline; `deprecated-reference` is a source-stage warning (AD-13); `RuleSet::new(Vec<Module>, &LintSettings)`, `Module::parse(path, text)`, `lint::test(&RuleSet) -> Result<Vec<ExampleFailure>, LintError>`, `wire::FindingJson: From<&Finding>` |
| query | `query::query(&impl Host, &QueryInput, &Corpus, &Library, &[Declaration]) -> Answer` (declarations type directive attributes; Corpus::Paths and model resolution read through Host) |
| install | pure: `install::config_targets(&HarnessConfig, &HarnessBuild, &RecordSet, &Roots) -> Result<Vec<meros::Target>, InstallError>` (a rendered config file that does not parse is an error, never an empty declaration); planning and reporting live inside the driver, which reads each target before it plans (AD-18); `InstallRecord::read(&impl Host, HarnessName, Location)` and `InstallRecord::write(&self, &impl Host)` (siblings, parked sets, design.md write order); driver `install::install(&impl Host, &Request) -> Result<InstallOutcome, InstallError>` (`Request<'a> { config: &HarnessConfig, build: &HarnessBuild, library: &Library, location, target: AbsDir, roots: Roots { project: Option<AbsDir>, home: AbsDir }, force, trigger, schemas: &profile::Schemas }`; a build with failures is `Err`; a unit conflict writes nothing; a refused file lets the rest install; `Strictness::Warn` adds `Report` warnings, `Fail` stops before apply) and `install::uninstall(&impl Host, &HarnessConfig, &Location)` for a disabled harness; `install::targets(&Config, &Environment, TargetScope, &BTreeSet<HarnessName>) -> Result<Vec<HarnessTarget>, InstallError>`: read record → `meros::read` per config target → plan → Strict validation over `Plan::documents()` with the harness's `Strictness` → `meros::apply` → `<harness>.meros.json` → manifest via temp file and rename. meros reads and applies config targets on the real filesystem, the one effect outside `Host` (its `Fs` is private); install tests run `host::System` over a per-test directory below `std::env::temp_dir()` |
| deps | pure: `deps::plan(&[Dependency], Operation, &StoreLayout, &CarriedResources) -> PhoraRun`, `deps::closure(manifest: &Path, top: &[Dependency], overrides: &[Dependency], &BTreeMap<PackageName, StoredManifest>)` (pure over the stored packages' parsed manifests, which sync reads through `Host` each pass), `deps::merge_lock`, manifest text `deps::add(&str, &Dependency, &Path) -> Result<String, DepsError>` (already declared is an error), `deps::remove(&str, &PackageName, &Path) -> Result<String, DepsError>`, `deps::read(&str, manifest_dir, home)`; driver `deps::sync(&impl Host, …)` reruns phora until the closure is stable, every effect through `Host` (`read`, `write`, `remove`, `phora`); phora lookup and pinned-release fetch in `host::phora` with its inputs passed as a value |
| preload | `preload::find(&str) -> Vec<Discovered>`; `preload::classify(&CommandLine) -> Command`; `preload::declares(&CommandLine, &CommandLine) -> bool`; `preload::check(&impl Host, &Command, &Settings, &SkillDir, project: &Path) -> Result<CommandLine, Refusal>` (reads GraphQL `@file`/`--input`/`< file` and canonicalises the skill path through `Host`); driver `preload::consult(&impl Host, …)`: check → `Host::policy` (argv, request JSON, timeout → response JSON) → re-check; `preload::outcome(...) -> Outcome` |
| fmt | `fmt::format(&Document, FmtMode) -> Formatted` |

The CLI owns the exit table (AD-12), per command:

| Command | 0 | 1 | 2 |
|---|---|---|---|
| `show`, `context` | every `Shown` and `ContextShown`, address parse failures included (henia-go: "always exits successfully so a skill preload never aborts") | — | clap usage errors |
| `preload` | every `Outcome` | refused, failed or blocked under `--exit-code` (AC-26) | clap usage errors |
| `query` | rows, `NoMatches`, `Count`, `RunFailed` | — | query parse and read errors (AD-12) |
| `lint` | `Clean`, or `Findings` with warnings only | `Findings` with an error, or any finding under `--strict` | parse failures, `Err` |
| `fmt --check`, `slots --check`, `lint test` | clean, examples pass | files to rewrite, slot problems, failing examples | parse failures, `Err` |
| every other command | success | — | parse failures, `Err` |

Errors print as henia-go prints them: `Error: <message>` on stderr, the cause chain joined by `: `; `query` prints its messages as `henia query: <message>` on stdout.

## Parse-boundary divergences

Strict parsing rejects inputs henia-go accepted. Each is an AD-9 divergence; a ported block it changes becomes a named migration in `tests/MIGRATIONS.md`.

| Input | henia-go | Rust henia |
|---|---|---|
| `preload.refuse` with an invalid `pattern` | refuses at check time | configuration error at load |
| `AI_AGENT` naming an unknown harness | used verbatim as the harness | detects `Neutral` unless it parses as `HarnessName` |
| Address with an empty package (`:git`) or empty anchor (`git#`) | parsed (vacuous checks) | parse error |
| A dependency named `project` | accepted, then collides with the project package | parse error in `Dependency::try_from` (`project` stays a valid `PackageName` for the project package) |
| Unknown `artifacts` value | ignored | parse error |
| Dependency `host` outside the forge list | accepted | `Forge::Other(ForgeHost)` |
| A preload that does not parse | `cannot parse the command: ` + mvdan's position text | the same prefix + brush-parser's message |
| Rendered TOML and YAML config files and rendered artifact frontmatter | go-toml single-quoted strings, yaml.v3 4-space indent and `  - ` sequence indent | the Rust encoders' formatting (meros writes install targets, AD-18); values and header lines (`$schema`, `#:schema`, yaml-language-server) match |
| Malformed frontmatter and config parse messages | yaml.v3, go-toml and jsonschema error text | serde_norway, toml and jsonschema-rs error text after henia's own prefix |
| Template and profile-expression errors | Go text/template and Expr messages | minijinja messages (AD-4) |
| A whole-number float in lint JSON (`similarity`) | `1` | `1.0` (serde_json) |
| The user config dir | always `$XDG_CONFIG_HOME/henia` | `HENIA_CONFIG_DIR`, default `$XDG_CONFIG_HOME/henia` (owner-approved addition, HRS-036) |
| Component attribute `required: true` with `default` | loads | parse error |
| `preload.refuse` rule with neither or both of `command` and `pattern` | each preload refused at check time | configuration error at load, delivered as `Outcome::ConfigError` |
| Slot `path` offer with `..` | resolved outside the skill | `Invalid` status |
| A user-edited config unit henia no longer declares | conflict | meros `Released`; the edited value stays |
| `install --force` over seeded defaults | refills the defaults | keeps the seeded values (meros `Seeded`) |
| A declared config value meros cannot represent (an integer beyond 2^53) | written | the target is refused, reported as a conflict |
| `henia lint` and `henia query` without `--config` | read `henia.toml` relative to the working directory, else no project layer | find the project config as every other command does (`Host::find_config`: up to the git root, `.henia/henia.toml` before `henia.toml`) |
