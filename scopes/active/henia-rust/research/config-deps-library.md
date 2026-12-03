# Henia Go v0.1.0-alpha.37: inventory of configuration and the package library

All paths are relative to `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/`. This is read-only research: I modified nothing. Items marked **unknown** are ones I could not settle from the code.

**Two-sentence summary:** the code splits domain and wire types in only a few places. Most values reach the domain as raw `map[string]any` or plain strings, and validation is spread across loading, rendering and CLI time.

---

## 1. henia.toml: files, discovery, layers

### 1.1 Files and where they are found
- **Project config** has two possible locations: `<dir>/henia.toml` or `<dir>/.henia/henia.toml`. Having both is an error: `"both %s and %s configure the project; keep one"`. With neither, it returns `<dir>/henia.toml` plus `os.ErrNotExist` (`internal/config/config.go:125-139`).
- **Local overlay:** `deps.Local(path)` inserts `.local` before the extension. `henia.toml` becomes `henia.local.toml`, and `henia.lock` becomes `henia.local.lock` (`internal/deps/deps.go:41-44`).
- **User config:** `$XDG_CONFIG_HOME/henia/henia.toml` plus its `henia.local.toml` (`config.go:256-263`; `library.ConfigDir` at `internal/library/library.go:76`).
- **Embedded defaults:** `internal/defaults/henia.toml`, embedded as `defaults.ConfigTOML` (`internal/defaults/defaults.go:10-11`).
- **`layerRoot`:** relative paths resolve against the directory holding the henia.toml. For a file inside `.henia/`, that is the parent directory (`config.go:295-304`).
- **CLI:** the global `--config` flag defaults to `"henia.toml"` (`internal/cli/root.go:25`). How build and lint fall back is in `internal/cli/build.go:114-140`.

### 1.2 Layer order and merging
- **`Load` / `LoadOptional`:** embedded defaults → (user + user.local) → (project + project.local). The local overlay is merged first, per file, by `withLocal` (`config.go:109-123, 229-253, 265-291, 538-540`). `Load` fails when the file is missing; `LoadOptional` treats a missing file as empty.
- **`LoadPackage(path, harnesses, home)`:** defaults → (package + package.local) → (user + user.local) → an override layer. The override layer holds the given harness tables, but only for harnesses the package itself declares (`config.go:189-227`). Build passes the project's harness tables with the mode keys `default/static/dynamic/hybrid` removed (`internal/cli/build.go:222, 328-353`).
- **`HarnessTables(path)` / `InstallTables(path)`:** only that file plus its `.local`. No defaults and no user layer (`config.go:143-183`).
- **Possible quirk:** `config.LoadOptional(<user henia.toml>)` at `internal/cli/install.go:55` passes the user file as the project path. `decodeFile` then loads the user layer again, so the user file seems to be applied as both the user and the project layer (`config.go:237-247`). Concatenated arrays would then appear twice. I inferred this from reading the code and did not run it.

**Generic merge, `profile.Merge`** (`internal/profile/profile.go:189-215`):
- Tables merge recursively.
- **Arrays concatenate.** This covers `lint.rules`, `lint.disable`, `preload.refuse`, `slots.*.provide/disable`, `harness.*.skills.static/dynamic/hybrid`, `default_config` arrays and `dependencies.*.skills`. Test: `internal/config/merge_test.go:12-39` (`len(h.Skills.Static)==2`).
- Scalars are replaced. An explicit `false` survives the merge.

**Exceptions applied by `mergeLayer`** (`config.go:407-451`):
- Top-level `artifacts` is replaced (`:409-411`).
- `[shared]` merges with `profile.Replace`, where later arrays replace earlier ones (`:412-415`; `profile.go:192`).
- `harness.<h>.artifacts` is replaced (`:433-435`).
- `harness.<h>.config` merges with `Replace` (`:436-445`). The exception is the paths named by the harness profile's `extend`: there, earlier items are kept and later items not already present are appended, deduplicated by `reflect.DeepEqual` (`extendArrays`, `:456-487`).
- `harness.<h>.statusline` is replaced whole (`:446-448`).

**`extend`** is not a henia.toml key. It is a profile key, `[config.files.<id>] extend = [dotted paths]` (`internal/profile/config.go:37`).
- `Extensions()` returns `<id>.<path>`, plus the bare `<path>` for id `main` (`profile/config.go:51-63`).
- The profile used is the harness's merged `profile`, or the preset's when the layers name none (`config.go:371-400`).
- Profile lookup order: bundled `profiles/<name>.toml`, then `<user>/harnesses/<name>/transform.toml`, then `<project>/.henia/harnesses/<name>/transform.toml`, merged in that order (`profile.go:93-129`).
- Example: claude has `extend = ["hooks"]` (`internal/profile/profiles/claude.toml:32`).

**Harness selection** (`config.go:557-584`):
- If any layer names any `[harness.X]`, only the named harnesses are kept, each seeded from its preset.
- If no layer names one, all 12 presets are active.
- `Config.Selected` is the sorted list of harness names explicitly named across layers (`:638`).

**Per-layer path resolution**, done before merging (`config.go:587-616`):
- `build.output`: a relative path is joined to the layer root.
- `lint.semantic.model_path`: `os.ExpandEnv`, then `~/` expansion, then a relative path is joined to the layer root (`layerFile`, `:351-363`).
- If a layer sets `semantic.model` or `semantic.model_path`, earlier layers' `model`, `revision` and `model_path` are deleted. The latest layer chooses the model source.
- `harness.*.statusline.file` is resolved against its layer root.
- `harness.*.files` that only the user layer declares get `File.Root = userRoot` for a home install (`home=true`). In any other build they are dropped (`userFileRoots`, `:326-348`).

**Strict decoding:**
- After merging, the result is re-marshalled and decoded with `DisallowUnknownFields`. The error is `"unknown henia.toml keys: %s"`, with dotted keys joined by `", "` (`config.go:627-637`).
- Retired keys such as `harness.*.exclude`, `artifact_mappings` and `[sources]` are rejected by this check (`internal/config/harness_test.go:12-14`).
- `config.Harnesses(data)` is a separate strict decoder that reads only `[harness]` from raw bytes. Runtime uses it on the raw package henia.toml: no layers, presets or local file (`harness.go:105-121`; `internal/cli/runtime.go:525-540`).

### 1.3 Top-level keys (`config.Config`, `internal/config/config.go:25-39`)

| Key | Go type | Default / absent | Notes |
|---|---|---|---|
| `lint` | `lint.Options` | zero | §1.4 |
| `artifacts` | `[]string` | `["skills"]` (embedded, `defaults/henia.toml:2`) | Values seen in code: `skills`, `commands`, `agents`, `config` (`build/build.go:163`; `pipeline/harness.go:69-75` strips the trailing `s`). **Not validated**: unknown values are ignored. A harness's `artifacts` falls back to this list when empty (`cli/build.go:159-164`). |
| `shared` | `map[string]any` | nil | Copied into every `Harness.Shared` (`config.go:650`). Feeds profile config rendering (`profile/harness.go:35`). |
| `build` | `{clean bool, output string}` | `output` = `.henia/build` when empty (`config.go:640-642`) | `--output` and `--clean` flags override (`cli/build.go:52-55, 71-72`). |
| `harness.<name>` | `henia.Harness` | 12 presets | §1.5 |
| `preload` | `preload.Settings` | §1.6 | The merged value is **unused**; runtime re-reads the raw files (`cli/runtime.go:303-334`). |
| `resources` | `{disclosure *bool, link bool}` | `disclosure` nil = true; `link` false | The merged value is unused. `disclosure` is read raw from the user and project files, the latter winning, with no `.local` (`runtime.go:325-327`). `link` is read only from the checkout's file and its `.local`, never the user file, by `LinksResources` (`config.go:79-102`). |
| `dependencies.<name>` | `deps.Dependency` | — | The merged `Config.Depends` is **never read**. Sync reads the manifest directly (§2). |
| `slots.<slot>` | `{disable []string, provide []string}` | — | §1.7 |
| `install.<harness>` | `{path string, enabled *bool}` | — | §1.8 |
| `install_henia_skill` | `*bool` | nil = true (`HeniaSkill()`, `config.go:46`) | |
| *(non-TOML)* | `Selected []string`, `Path string` | | |

### 1.4 `[lint]`, wire side (`internal/lint/lint.go:49-69`)
- `rules`: `[[lint.rules]]` of `InlineRule{id, query, message, severity?, at?, related?, params?, data?}` (`lint/module.go:24-33`). Each is compiled by `pattern.NewRule` (`module.go:130`). Ids must be unique: `"lint rule %s is defined in %s and %s; rule ids are unique, so disable one or rename it"` (`module.go:113`).
- `config`: `map[ruleID]map[key]any`.
  - An unknown rule id gives `"lint.config.%s: no lint rule %q; %s"` (`lint/compile.go:47`).
  - `severity` must be `warning` or `error`: `"%s.severity must be warning or error, not %v"` (`compile.go:111-112`).
  - Other keys must name a param or a data table of the rule.
- `disable`: `[]string`. An unknown id gives `"unknown lint rule %q; %s"` (`compile.go:54-57`).
- `semantic`: `{enabled bool, model string, revision string, model_path string}` (`lint/semantic.go:15-20`). Validated at config load (`config.go:657`):
  - `"semantic.model and semantic.model_path are mutually exclusive"`
  - `"semantic.revision requires semantic.model"`
  - `"semantic.model %q is not a Hugging Face repo id (org/name)"`, where a repo id matches `^[A-Za-z0-9][\w.-]*/[A-Za-z0-9][\w.-]*$` and has no `..` (`similarity/hub.go:13-20`)
  - `"semantic.model or semantic.model_path is required when semantic checks are enabled; ..."` (`semantic.go:22-35`)
  - At snapshot time, `revision` defaults to `main` and must not be absolute or contain `..` (`hub.go:48-53`).
- Fields with `toml:"-"` (Modules, Builtin, Packages, Slots, etc.) are runtime-only (`lint.go:52-66`).

### 1.5 `[harness.<name>]` (`config.go:44-67` at the repo root, package `henia`)

**Wire keys:**
- `files.<outPath>`: `{source, replace = {old = new}}`. Non-wire field: `File.Root` (`config.go:6-13`).
- `profile`, `strict` (bool), `directives`, `layout`, `artifacts` (`[]string`).
- `frontmatter`: `{rename = {k = v}, values = {key = {from = to}}}` (`:15-18`).
- `variables`, `tools`, `references` (all `map[string]string`).
- `skills`, `agents`, `commands`: each an `Artifacts` table, below.
- `config`, `default_config`, `statusline` (all `map[string]any`).

**`Artifacts` table** (`:20-29`): `profile`, `layout`, `frontmatter`, `default`, `static[]`, `dynamic[]`, `hybrid[]`, `catalog *bool`.

**Non-wire fields:** `Shared`, `Install{Scope, Dir}` (Scope is `"project"`, `"global"` or `""`; `cli/install.go:132, 369`), `ProjectRoot`, `UserRoot`.

**Mode** is a sum type encoded as strings `static | dynamic | hybrid` (`config.go:31-35`). `Harness.Mode(dir, name)` resolves it in this order (`:81-96`):
1. listed in `static`, then `hybrid`, then `dynamic`;
2. else `default` if set;
3. else `dynamic` if any `static` or `hybrid` list is non-empty;
4. else `static`.

`Builds` means the mode is not dynamic (`:98`). `Catalog()` means `skills.catalog` is nil or true (`:100-102`).

**Validation** (`validateHarness`, `internal/config/harness.go:63-103`):
- `"harness %s: directives must be xml, markdown, md or keep, got %q"`. Empty is allowed and is filled from the profile.
- `"harness %s: %s.default must be static, dynamic or hybrid, got %q"`
- `"harness %s: %s %q is listed as both %s and %s"`
- `"harness %s: hybrid applies to skills only"`
- `"harness %s: catalog applies to skills only"`
- `"harness %s: %s must be flat or nested, got %q"`, for `layout` or `<kind>.layout`

**Profile resolution** (`harness.go:14-61`):
- The profile must load. Load errors include `"invalid profile name %q"` and `"unknown profile %q"` (`profile.go:94-95, 127-128`).
- Empty `directives` is filled from the profile.
- The config compiler and per-type compilers must build.
- `"harness %s: skill profiles require the nested layout"`, when the effective skill layout is `flat`.

**Profile-dependent validation:**
- `"config and statusline need a profile with [config] files"` (`profile/harness.go:17-18`).
- statusline keys seen: `file` (path, resolved per layer), `script`, `command`, `padding`. Claude requires exactly one of command, script or file (`profiles/claude.toml:34-36`).
- Supporting files (at build time, `build/build.go:414-460`): `"invalid supporting file output %q"`, `"invalid supporting file source %q"`, `"empty replacement in supporting file %s"`, `"multiple sources provide supporting file %s"`, `"supporting file %s not found"`.

**Presets** (`defaults/henia.toml`): claude, claude-upload, codex, chatgpt, opencode, gemini, github, cursor, agentskills, pi, omp.
- All use `layout = "nested"`. Claude-family uses `directives = "xml"`; the rest use `"keep"`.
- `references.skill` templates differ per harness, e.g. claude `"/{{.Name}}"`, codex `"${{.Name}}"`, pi and omp `"/skill:{{.Name}}"`.
- claude has `variables` `model_strong/normal/weak`. claude and pi have `tools` maps.

### 1.6 `[preload]` (`internal/preload/run.go:25-32`, validated in `NewRunner` at `:56-104`)
- `timeout` and `policy_timeout`: Go duration strings, default 10s each. Error: `"preload.%s %q is not a positive duration"`.
- `output`: int, default 8000. Error: `"preload.output must be positive, got %d"`.
- `unsandboxed`: `"" | "skip" | "run"`. `run` is allowed only in the user layer: `preload.unsandboxed = "run" is honoured only in the user henia.toml`. Other values: `preload.unsandboxed must be "skip" or "run", got %q`.
- `policy`: a shell command string, user layer only. Errors: `"preload.policy is honoured only in the user henia.toml"`, `"preload.policy %q is not a command"`.
- `refuse`: `[[preload.refuse]] {command, subcommands[], pattern, reason}` (`preload/policy.go:24-29`).
  - Exactly one of `command` or `pattern` is required: `"a preload.refuse rule needs either a command or a pattern"`.
  - A bad regex gives `"invalid preload.refuse pattern %q: %v"`. This is checked lazily at check time, not at load (`policy.go:51-61`).
  - User and project rules concatenate.
- Runtime layers are the user file and the project file read raw, **without `.local`** (`runtime.go:303-334`).

### 1.7 `[slots]` (`config.go:48-71, 492-528`)
- **Wire forms:** `[slots."code.style"]` or nested `[slots.code.style]`. `flattenSlots` keys each table by its full dotted name. Array values are options; table values extend the name.
- **Errors:** `"slots.%s: want a slot table"` (a non-table at top level), `"slots.%s: configured twice; use one table per slot"` (both spellings in one layer). Across layers the arrays concatenate (`config_test.go:78-118`).
- **Options:** `disable` and `provide`, both `[]string`. Unknown options are rejected by strict decoding.
- **`provide` entries:** `<package>:<skill>` or `<package>:<skill>#<section>`. A ref that matches no skill gives `"slot %s: no skill %s to provide it"` as a slot problem, not an error (`internal/slots/resolve.go:57-91`).
- **`disable`:** applies to the slot and to every slot `Within` it (`resolve.go:324-331`).

### 1.8 `[install.<harness>]` and `install_henia_skill`
- `InstallTarget{path, enabled *bool}` (`config.go:41-44`). `enabled = false` disables the harness and uninstalls what henia wrote (`cli/install.go:239-250`).

**Project install** reads only the project file and its `.local` (`InstallTables`):
- `path` may be relative to the project root, absolute, or start with `~/`. An absolute path inside the root is made relative (`install.go:193-204`).
- Default directories: claude `.claude`, codex `.codex`, pi `.pi`, omp `.omp`, opencode `.opencode`, gemini `.gemini`, cursor `.cursor`, github `.github`, agentskills `.agents` (`install.go:181-191`).
- Errors: `"install.%s: the project build produces no %s harness"`, `"install.%s: henia knows no project directory for this harness; set its path"` (`:206-237`).

**Global install** uses the user config:
- Homes: claude `$CLAUDE_CONFIG_DIR` or `~/.claude`; codex `$CODEX_HOME` or `~/.codex`; pi `$PI_CODING_AGENT_DIR` or `~/.pi/agent`; omp `~/.omp/agent` (`install.go:257-274`).
- Error: `"install.%s: henia knows no home for this harness; set its path"` (`:276-305`).
- A harness that is not listed installs only if its home exists.

**`install_henia_skill`:** when nil or true, global installs force `skills.catalog = false` on owner packages and add the embedded `henia` skill (`install.go:365-388`; `defaults/henia/SKILL.md`).

**Install records:** project installs use `.henia/state/install/<harness>.json` (`install.go:513-517`); global installs use `$XDG_STATE_HOME/henia/install/<harness>.json` (`library.go:159-161`).

---

## 2. Dependencies

### 2.1 Wire: `[dependencies.<name>]` (`internal/deps/deps.go:27-39`)
- Keys: `repo`, `host`, `git`, `path`, `branch`, `tag`, `rev`, `root`, `skills = [..]`, `link` (bool), `transitive` (bool).
- **There is no `global` key.** "Global" is a scope: the dependency is declared in the user henia.toml (§2.4).

**Validation** (`validate`, `deps.go:67-108`; run on `Read` and `Add`):
- Name matches `^[a-z0-9][a-z0-9._-]*$`: `"dependency %q: names are lowercase letters, digits, dots, underscores and hyphens"` (`:63, 68-70`).
- Name is not a reserved address kind (`skill`, `agent`, `command`): `"dependency %q: %s is an address kind, not a package name"` (`:71-73`; `reference/address.go:14-16`). `project` and `global` are **not** reserved. Whether a dependency named `project` collides with the project package is unknown.
- Exactly one source: `"dependency %s needs exactly one of repo, git and path"`.
- `host` needs `repo`: `"dependency %s: host names the forge of a repo; it needs repo"`.
- `repo` matches `^[^/:@\s]+(/[^/:@\s]+)+$`: `"dependency %s: repo %q is not <owner>/<repo> on a forge; give a URL as git"` (`:65, 86-88`).
- At most one ref: `"dependency %s takes at most one of branch, tag and rev"`.
- No ref for path: `"dependency %s: a path dependency has no branch, tag or rev"`.
- `link` needs `path`: `"dependency %s: link deploys a path dependency live; it needs path"`.
- `transitive` excludes `root` and `skills`: `"dependency %s: a transitive package ships what its phora.toml publishes; it takes no root or skills"`.
- `host` values are **not validated** against the forge list.

**Normalisation on `Read`:** `path` gets `~/` expanded, and a relative path is joined to `filepath.Dir(manifest)` (`deps.go:131-138`). For `.henia/henia.toml` that directory is `.henia/`, not the project root as `layerRoot` would give. A missing manifest reads as an empty map.

**States encoded implicitly:**
- **Source** is a sum `Repo{host?, repo} | Git{url} | Path{dir, link}`, encoded as three empty-or-not strings.
- **Ref** is `Default | Branch | Tag | Rev`, as three strings.
- **Selection** is `All` (empty `skills`) | `Only(skills)` | `Transitive`.

### 2.2 CLI grammar (`internal/cli/packages.go`)
- `henia add <name> (--repo|--git|--path) [--host] [--branch|--tag|--rev] [--root] [--skill S]... [--transitive] [--global] [--no-sync]` (`:98-157`). There is no `--link` flag; `link` is set by hand, typically in henia.local.toml.
- **`--repo` shorthand** via `deps.Forge` (`manifest.go:84-114`):
  - Accepts `owner/repo`, `<host>:<owner>/<repo>`, or `<domain>/<owner>/<repo>`.
  - Domain map: github.com→github, gitlab.com→gitlab, codeberg.org→codeberg, git.sr.ht→sr.ht, bitbucket.org→bitbucket.
  - Segments past owner/repo become `root`.
  - Errors: `"%s is a URL, not a forge shorthand; pass it as git"` (contains `://` or `@`), `"%s names no forge before the colon"`, `"%s is not <owner>/<repo>, <host>:<owner>/<repo> or <domain>/<owner>/<repo>"`.
  - CLI conflicts: `"--repo %s names the forge %s, not %s"`, `"--repo %s names the root %s; drop --root"`. Host defaults to `github` (`packages.go:115-127`).
- **`Add`** appends a `[dependencies.<key>]` block in the order host, repo, git, path, branch, tag, rev, root, skills, transitive. It never writes `link` (`manifest.go:12-52`). Error: `"dependency %s is already declared in %s"`.
- **`henia rm <name> [--global] [--no-install]`** removes the header block by regex (`manifest.go:54-82`). Errors: `"dependency %s is declared inline in %s; remove it there"`, `"no dependency %s in %s"`.
- **`henia sync` / `henia update [--global] [--no-install]`** (`packages.go:181-217`). Afterwards they install unless `--no-install` is given (`:65-73`).

### 2.3 phora interaction (`deps.go:144-206, 287-372, 463-571`; `phora.go`)
- **Generated files** in the state dir: `phora.toml` and `phora.local.toml` (overrides only). Header: `# Generated by henia from its [dependencies]; edits are overwritten.`
- **`[sources.<key>]`** carries `host`/`repo`, `git` or `path`, then `branch`, `tag`, `rev`, `root`, `deploy = "link"` (if `link`) and `transitive = true`. With a `skills` filter, `include = ["henia.toml", ".henia/", "skills/<s>/"..., <package-resource sources>]`.
- **`[targets.<key>]`** has `path = "<rel(state→store)>/<key>"`. Its sources are either `sources = ["<key>"]`, or `[targets.<key>.sources] <key> = { take = ["**", {"<src>" = "<dest>"}...] [, collapse = false] }` when package resources exist.
- **Locks:**
  - `henia.lock` (next to the manifest) is copied to `<state>/phora.lock`, and `henia.local.lock` to `phora.local.lock`.
  - After sync: if no dependencies remain, `henia.lock` is deleted. If there are no overrides, `henia.lock` is copied back. Otherwise `mergeLock` keeps the tracked entries for overridden names.
  - Lock shape: `{version int, sources [{name, ...}]}`, sorted by name (`:463-506`).
- **Overrides:** `henia.local.toml` `[dependencies]` entries replace declared ones by name (`:296-299, 354-356`).
- **Transitive closure across henia manifests** (separate from phora `transitive`): reads `<store>/<key>/henia.toml` and `<store>/<key>/.henia/henia.toml`, repeating until no new names appear. Conflict: `"dependency %s is declared differently by %s and %s"` (`:376-405`). Sync loops until the closure and the generated manifests are stable (`:325-353`).
- **Running phora:** `phora <sync|update> -C <state> --prune [--json --no-progress]` (the JSON flags on sync only). It reads JSON event lines: `type: summary {deployed, removed, failures}`, and `error | failure | failed {message}`. Error: `"phora %s failed: %s"` (`:537-571`).
- **Finding phora** (`phora.go:58-97`):
  1. `$HENIA_PHORA`;
  2. `phora` on PATH whose `--version` prints `phora X.Y.Z` ≥ 0.5.0;
  3. `<XDG_CACHE>/henia/tools/phora/<pinned>/phora` (pinned version in `phora.version` is `0.5.0`);
  4. otherwise download `https://github.com/srnnkls/phora/releases/download/v<ver>/phora-<target>.tar.xz`, checked against SHA-256 from `phora.sum`, limited to 256 MiB. Targets exist for darwin/linux on arm64 and amd64.
  - `ErrNoPhora` (`deps.go:61`) when none of these works.

### 2.4 Scopes and stores
- **`deps.Scope{Manifest, Lock, State, Store, Tools, Log}`** (`deps.go:46-53`).
- **Global scope:** manifest is the user henia.toml; lock is `$XDG_CONFIG_HOME/henia/henia.lock`; state is `StateDir("global")`; store is `PackagesDir("global")` (`packages.go:20-24`).
- **Project scope:** manifest from `config.Find` (or `<project>/henia.toml`); lock is `henia.lock` next to the manifest; state and store are keyed by `StoreKey` (`packages.go:30-40`).
- **Store key** (`library.go:167-231`):
  - `ProjectKey = basename(realpath) + "-" + sha256(abs realpath)[:12 hex]`.
  - `StoreKey = "lock-" + sha256(...)[:16 hex]`. The hash covers each declared dependency of the manifest and its `.local`, formatted with Go `%+v` (a wire-compatibility hazard), plus the length and bytes of both lock files.
  - It falls back to `ProjectKey` on any read error, when nothing is declared, or when any dependency is a `path`.
- **Update** stages into `update-<ProjectKey>`, which is removed afterwards. If the store moved, it re-syncs into the new key (`packages.go:226-264`).
- **Touch and prune:** `Touch` updates the mtime; `PruneStores` removes stores unused for 30 days, keeping the current key and `global` (`library.go:235-268`; `packages.go:220`).
- **`ensurePackages`:** build and lint sync first if any declared package directory is missing (`packages.go:42-63`).

---

## 3. Library: packages, discovery, catalog

### 3.1 Paths (`internal/library/library.go:23-31, 67-76, 155-165`)
- **Constants:** `ProjectDir=".henia"`, `ConfigFile="henia.toml"`, `SkillsDir="skills"`, `LockFile="henia.lock"`. Tier strings: `"project"`, `"dependency"`, `"global"`.
- **Directories** come from `adrg/xdg`, with `xdg.Reload()` called on every access:
  - Config: `ConfigHome/henia`
  - Cache: `CacheHome/henia` (render cache at `render/<k[:2]>/<k>`, `runtime.go:597`; tools at `tools/`)
  - Packages: `DataHome/henia/packages/<scope>`
  - Legacy: `DataHome/henia/sources`
  - State: `StateHome/henia/packages/<scope>`; install records at `StateHome/henia/install/<h>.json`
- **macOS fallback:** none in henia's own code. It is adrg/xdg's platform default when `XDG_*` is unset; the docs say `~/Library/Application Support` (`docs/runtime.md:195-197`). The macOS cache dir is unknown from the code; adrg's default is likely `~/Library/Caches`.
- **`.henia/.gitignore`**, written only if missing (`library.go:380-388`): `/*` then `!/.gitignore !/henia.toml !/henia.lock !/skills/ !/harnesses/ !/lint/ !/components/`.

### 3.2 `Package` and the three kinds
- **`Package{Name, Tier, Root, Config}`**, with JSON tags `name`, `tier`, `root`, `config,omitempty` (`library.go:85-90`). `Config` is the found henia.toml path, `""` if none. `ProjectRoot()` strips a trailing `.henia` (`:78-83`).
- **Discovery** (`Open(project, extra)`, `:113-142`). Order is precedence:
  1. **project:** `Name="project"`, `Root=<project>/.henia`. Config is `.henia/henia.toml`, else `<project>/henia.toml`. The library reads only `<project>/.henia/skills`; build may instead use `<project>` as its source (`cli/build.go:79-84`).
  2. **dependency:** each directory or symlink in `PackagesDir(StoreKey or ProjectKey)`. `Name` is the directory basename, i.e. the dependency key (`:179-195`).
  3. **extra:** `--package DIR` (repeatable), added as **tier global**, unconditionally (`:127-129`; `cli/runtime.go:43`).
  4. **global:** `PackagesDir("global")`, then the legacy dir. Skipped if a package of the same name is already present, so dependencies shadow globals (`:130-140`).
- **`readPackage`** finds config at `<root>/henia.toml`, else `<root>/.henia/henia.toml` (`:144-153`).
- **Only packages with ≥1 parseable skill are kept** (`add`, `:274-289`). A package that only configures harnesses is not in `Library.Packages`.
- **`Scan(dir)`** looks at `<dir>/<entry>/SKILL.md`. It follows symlinks, requires a regular file, and silently skips frontmatter parse errors (`:39-65`). The library holds directory-form skills only.

### 3.3 Catalog entry, the `ls` wire format
- **`Entry`** (`library.go:94-106`) with JSON keys `id`, `name`, `package`, `tier`, `path`, `description`, `digest`, `sections` (`markup.Section {anchor, title, level, start, end}`, `internal/markup/sections.go:9-15`).
  - `ID = "<package>:<name>"`. `Name` is the directory name; frontmatter `name` is ignored for identity.
  - `Description` is the trimmed frontmatter `description`.
  - `Digest` is sha256 over the sorted `relpath\0data\0` of the skill's real directory (`:356-378`).
  - `Sections` are goldmark auto heading IDs (`markup/parsers.go:16`).
  - `Digest` and `Sections` are filled only by `Index()`.
- **`henia ls`:** text lines `<ref>\t<tier>\t<description>`; `--json` emits indented JSON of `[]Entry` (`cli/runtime.go:54-77`).
- **`Resolve(ref)`** (`library.go:299-326`): bare `name` or `pkg:name`. With several matches, a unique match in tier project wins, then dependency. Errors: `"no skill named %q in the library; henia ls lists them"`, `"%q is ambiguous; name one of %s"`. `Reference(e)` prints the bare name if it resolves back to `e`, else the ID (`:328-333`).

### 3.4 Artifacts (`internal/artifact/artifact.go`)
- **`Type`** is a string-encoded sum: `skill | command | agent | config | ""` (unknown) (`:14-22`). `Document()` is true for skill, command and agent.
- **Main file names:** `SKILL.md`, `COMMAND.md`, `AGENT.md`. Directories: `skills`, `commands`, `agents` (`:102-126`).
- **`Discover`:** a directory entry with its main file (skipped silently if the main file is missing), or a file `<name>.md` (`:128-234`). `IsDirectory` distinguishes the two. `Resources` lists top-level entries other than the main file.
- **`Artifact`** fields: `Name`, `Namespace` (`FullName = ns.name`), `Type`, `SourcePath`, `IsDirectory`, `Frontmatter map[string]any`, `Body`, `Resources`, `Files`, `Modes`, `Warnings` (`:26-45`).
- **Frontmatter wire:** YAML between a first line `---` and a closing `---` (CRLF tolerated). Errors: `"unclosed YAML frontmatter"`, `"parse frontmatter: %w"`. No leading `---` means no frontmatter (`:47-81`).
- **Walk** (`walk.go`): skips `.git`, `node_modules` and `vendor` (`:19-21`), respects git-ignored paths via `git ls-files -z --others --ignored --exclude-standard --directory` (`:62-84`), and follows symlinks. Error: `"symlink cycle at %s"` (`:104-106`).

### 3.5 Canonical frontmatter (`internal/canonical/canonical.go`)
- **Fields:** `name` (required, non-empty string), `description *string`, `model_tier *string`, `tools []string`, `tools_policy map`, `enabled *bool`, and `Extra` for everything else. Absent and present are distinguished by nil pointers.
- **Errors:** `"canonical name is required and must be a string"`, `"canonical %s must be a string"`, `"canonical %s must be a boolean"`, `"canonical tools must be a list of strings"`, `"canonical tools must contain only strings"`, `"canonical tools_policy must be a mapping"`.
- **Applied only** when a profile compiles skills or agents (`transform/transform.go:173-176`; `profile/profile.go:374`).
- **The `henia:` frontmatter table** accepts only `auto_invoke`, `user_invocable`, `variables`, `targets`, `resources`, `lint`, `slots`, `provides`, `layout`. Error: `"unknown henia field %q"`. `auto_invoke` and `user_invocable` must be booleans. Checked at profile compile time (`profile.go:254-303`).

### 3.6 Skill addresses (`internal/reference/address.go`, `internal/library/address.go`)
- **Grammar:** `[kind:| sigil][package:]name[resource][#anchor]`. `resource` is either `.mod.mod…` (module) or `/path` (path); it applies to skills only.
- **Kind sigils:** `$`→skill, `/`→command, `@`→agent, `#`→file, `!`→tool (`:12`). Explicit prefixes `skill:`, `agent:` and `command:` are reserved (`:14-16, 41-43`).
- **Parsing** (`ParseAddress`, `:32-57`):
  - The anchor is cut at the first `#`. The default kind is skill.
  - A file or tool sigil is rejected: `"%s names a %s, which has no document"`.
  - The package is cut at the first `:`.
  - For skills, the resource starts at the first `/` or `.`. Skill names therefore cannot contain dots in addresses. Agent and command names may contain dots, but not `/` (test `"@reviewer/x.md"` is rejected).
  - The name must match `^[a-z0-9][a-z0-9._-]*$` (`reference.go:39`): `"%s is not an address"`. The `Package` is not validated; its `:` check is vacuous because of the first-colon cut.
  - `String()` is canonical: `kind:[pkg:]name+resource[#anchor]` (`:59-69`).
- **Accessors:** `Modules()`, `Path()`, `Ref()` (`:71-90`).
- **`SplitAddress`:** skills only, `"%s: the library serves skills, not %ss"` (`library/address.go:14-23`). `show` cuts `#` itself first (`cli/runtime.go:130`).
- **Module segments** match `^[A-Za-z0-9_-]+$` (`library/address.go:12`). `ModulePath` maps `a.b` to `a/b.md` (file) or `a/b/` (directory) (`:25-45`).
  - Errors: `"%q is not a module name; address the file by path instead"`, `"%s names both %s and %s/; address one by path"`, `"no module %s; henia show the skill to list its resources"`.
- **`Address(skill, path)`** reverses this. It produces the dotted module form when every segment matches and the file is `.md`, else `skill/path` (`:61-76`).
- **`ShowCommand`:** `henia show X`, single-quoted unless X matches `^[A-Za-z0-9._:/-]+$` (`:78-85`).
- **`AddressedResource`:** a resource with a leading `/` is a path; otherwise a module, where a directory is an error: `"%s is a directory; address a file in it"` (`:87-100`).
- **References in prose** (`reference.go`):
  - Single-backtick code spans matching `^([$/@#!])([a-zA-Z0-9._/-]+)$`. For `$`, `/` and `@` the name must match the artifact-name regex. `#` requires `.` or `/` in the name (`:37-87`).
  - Here a skill ref keeps its module suffix in `Name`; it is not split.
  - `henia show '?X'?` inside backticks is parsed via `ParseAddress` (`:89-114`).
  - `Recognize` uses the std lint module `references.md` query (`recognize.go`); its exact rules are unknown, they live in the lint std module.

### 3.7 Modules, resources, sections
- **Resources** are every file under the skill directory except the root `SKILL.md` and dot-prefixed entries. Symlinks are followed, with a guard against revisiting (`library/resources.go:22-49`).
- **`Resources(skillDir, sub)`** returns `Resource{Path, Description, Files}` (`:16-20, 51-86`).
  - With ≤30 files (`flatResources`) it lists files flat.
  - Otherwise it lists top-level files plus directories with file counts and a trailing `/`. A lone directory is collapsed into.
  - Description: the frontmatter `description` (whitespace-collapsed), else the first `# ` heading. Directories use `README.md`, else `index.md`.
- **`ResourcePath`** confines access to the skill directory, the real directory of `SKILL.md`, or a declared package-resource source. Error: `"resource paths stay inside the skill directory"` (`:120-153`).
- **`ReadResource`** strips frontmatter from `.md` files (`:180-191`).
- **Disclosure:** `resources.disclosure` in config (default true) or `henia.resources.disclosure` (bool) in skill frontmatter, the frontmatter winning (`cli/runtime.go:338-347`).
- **Sections** are heading anchors. `Section(body, anchor)` (`library.go:343-354`) finds them; `show` prints sections instead when output exceeds the 28000-byte budget (`runtime.go:33`).

### 3.8 Package resources and links
- **Wire** (`artifact/package.go:15-60`): skill frontmatter `henia.resources.package = { "<path in skill>" = "<path in package>" }`. A trailing `/` marks a directory.
- **Errors:**
  - `"henia.resources.package maps paths in the skill to paths in the package"`
  - `"henia.resources.package.%s: the package path is a string"`
  - `"...: %s and %s are not both directories; end both with / or neither"`
  - `"...: %q is not a relative path inside the package"` (also covers `.`, uncleaned paths and `\`)
  - `"...: %s cannot hold a resource"` (first segment starting with `.`, or `SKILL.md`)
  - `"...: %s lies inside %s"` (nested under a directory entry)
- **Profile-side check:** `henia.resources` accepts only `disclosure` (bool) and `package`: `"henia.resources accepts only disclosure, a boolean, and package"` (`profile.go:290-294`).
- **`PackageSource` / `PackageFile`** map a missing skill path to its package source (`package.go:76-88`; `resources.go:157-173`).
- **Links** (`library/link.go`): with `[resources] link = true`, `LinkResources` creates relative symlinks inside skills and records them in git `info/exclude`, between `# henia: package resources linked into skills` and `# henia: end`. Links are removed when `link` is turned off.
  - Error: `"%s exists, so the package resource declared there cannot be linked"`.
  - Outside a git repository, nothing is recorded.

### 3.9 Corpus (`internal/library/corpus.go`)
- **The corpus is a `markup.Element` tree.** Node types and attributes:
  - `corpus`
  - `skill` {`id`, `name`, `package`, `ref`, `dir`}
  - `file` {`path`, `main`, `kind` ∈ skill|resource|command|agent|document, `file`, `name`, `artifact = kind:name`, `dependency`, `dynamic`}
  - `frontmatter` with `entry` children {`key`, `value`, `tag`, `index`}
  - `problem` {`kind` frontmatter|markup, `message`}
  - `link` {`ref` ∈ skill|command|agent|file|show|slot, `target`, `dest`, `path`, `anchor`, `exists`, `anchored`, `problem`, `valid`, `alternate`, `slot`, `url`, `name`, `artifact`}
  - `section` (dependency stubs only) {`id`, `title`, `level`}
- **Limits:** files over 1 MiB, invalid UTF-8 or containing NUL are omitted. `ErrLimits` = `"over 1 MiB, invalid UTF-8 or contains NUL"`, recorded as `Omission{Path, Cause}` (`:25, 39-46, 248-251`).
- **Constructors:** `Library.Corpus(rendering)` builds from catalog entries (`:82-112`). `Documents([]Document{Path, Kind, ID, Name, Dependency, Render})` builds from ad-hoc docs, as used by lint and `query --path` (`:69-178`).
- **Link resolution:** relative links that escape via `../<skill>/...` retarget to that skill (`:552-593`). Slot preloads are matched by ``"`henia slots --(?:markdown|inline)((?: [A-Za-z0-9_.-]+)+)`"`` (`:67`).

### 3.10 Caller, the runtime harness (`internal/caller/caller.go`)
- **Resolution order:**
  1. `--harness`;
  2. `$HENIA_HARNESS`;
  3. the first ancestor process (via `ps`, depth 64) whose first two argv basenames match the agents map;
  4. the `$AI_AGENT` prefix before `_`, mapped through the agents map or used raw;
  5. `$CODEX_THREAD_ID` → codex; `$CLAUDECODE` → claude;
  6. otherwise `""`.
- **Agents map:** claude, claude-code→claude, codex, pi, omp, opencode (`:12`).
- **Neutral:** `"none"` (from the flag or env) maps to `""`, which renders neutrally (`:41-46`). The caller is an unvalidated string, so in effect `Option<HarnessName>`.

### 3.11 Relations
- Config → Harness → profile (`extend` drives the merge); Config → slots and lint.
- Dependency → phora sources and targets → store directory → `Package{tier=dependency}` → `Entry` → `Address` / `Resolve`.
- Package resources link artifact frontmatter, deps (phora `include`/`take`), library `ResourcePath` and `LinkResources`.
- Runtime rendering uses raw package `[harness]` tables through `config.Harnesses`, not the layered `Config`.
- `StoreKey` ties the manifest, its `.local` and the lock bytes to the package-store identity.

