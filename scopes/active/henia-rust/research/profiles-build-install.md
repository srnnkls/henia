# henia v0.1.0-alpha.37: inventory of harnesses, rendering and install

I oriented with `gestalt map` and then read the code. Nothing was modified.

**Repo root:** `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37` (HEAD `114a348`, "release 0.1.0-alpha.37").

All citations are `file:line` relative to that root. Main files, as absolute paths:
- `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/config.go` (root package `henia`: Harness, Artifacts, File, Install)
- `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/internal/profile/{profile.go,config.go,harness.go,schema.go,skill.go,profiles/*.toml,schemas/*.json}`
- `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/internal/config/{config.go,harness.go}`, `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/internal/defaults/henia.toml`
- `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/internal/target/target.go`
- `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/internal/transform/transform.go`, `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/internal/pipeline/{harness.go,pipeline.go}`
- `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/internal/build/{build.go,config.go,catalog.go,head.go,publish.go}`
- `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/internal/units/units.go`
- `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/internal/cli/{build.go,install.go,config_install.go,runtime.go,packages.go}`
- `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/internal/library/library.go`, `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/internal/artifact/artifact.go`, `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/internal/canonical/canonical.go`, `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/internal/lint/components.go`

## 0. Requested concepts that do not exist in alpha.37
- **Separate "list paths":** none. A single `entries` key covers both map members and array elements (`internal/units/units.go:387-426`).
- **Identity fields for list-of-maps:** none. An array element is identified only by `sha256(json(value))` (`units.go:360-362`).
- **Install report categories "released", "conflicting", "forced", "user-owned":** no output text for any of them.
  - "Released" exists only as behaviour, plus the test name `TestUnitMovedToDefaultsIsReleased` (`internal/units/units_test.go:259`; code at `units.go:206`).
  - "User-owned" is implicit: keys henia never produced are never touched (`units.go:1-4`).
- **Stages source/expanded/rendered:** these are lint stage labels (`internal/lint/components.go:20-27`), not build output stages.
- **`Strict`:** `[harness.X] strict` exists (`config.go:47`); see §1.9.

---

## 1. Harness profiles (`internal/profile`)

### 1.1 Profile file layers
- **Wire:** TOML, three layers, merged in this order (`profile.go:93-129`):
  1. bundled `profiles/<name>.toml` (`//go:embed profiles/*.toml`, `profile.go:21-22`)
  2. user `<UserRoot>/harnesses/<name>/transform.toml`, where UserRoot = `$XDG_CONFIG_HOME/henia` (`library.go:76`). Skipped when user is `""` (`profile.go:101`).
  3. project `<ProjectRoot>/.henia/harnesses/<name>/transform.toml`
- **Merge:** `Merge` deep-merges tables, concatenates arrays and lets later scalars win (`profile.go:189-215`). The result is re-marshalled and decoded with `DisallowUnknownFields` (`profile.go:130-137`).
- **Bundled profiles:** agentskills, chatgpt, claude, claude-upload, codex, cursor, gemini, github, omp, opencode, pi.
- **Errors:**
  - `invalid profile name %q`: name must be a local base name and not `.` (`:94-96`)
  - `unknown profile %q`: no layer found (`:127-129`)
  - `%s: <toml err>` (`:120`)
  - `directives must be xml, markdown, md or keep, got %q` (`:138-142`)
  - `[command] is reserved; commands are not mapped through profiles` (`:143-145`)
- **Flat form:** top-level keys `fields, consume, controls, aliases, computed, files, preloads` are moved under `[skill]` per layer (`profile.go:53-54,151-171`). Error: `top-level %s next to [skill]; move them under [skill]` (`:162`).

### 1.2 `Harness` (profile wire struct, `profile.go:32-40`)
| key | type | meaning |
|---|---|---|
| `directives` | string enum `""\|xml\|markdown\|md\|keep` | default markup format; `""` means unset |
| `commands`, `agents` | []string | built-in names, used by lint |
| `skill`, `agent` | *Profile | nil means no section |
| `command` | map | reserved; must be empty |
| `config` | Config | `[config.files.<id>]` |

`Section(kind, perType)` (`profile.go:175-186`):
- `skill` returns `Skill`.
- `agent` returns `Agent`, or falls back to `Skill` when `Agent == nil && perType`. `perType` means `[harness.X.agents] profile` is set (`pipeline/harness.go:40`; `config/harness.go:30`).
- Any other kind returns nil.

### 1.3 `Profile`: artifact metadata mapping (`profile.go:43-51`)
- `fields []string`: allowlist of output frontmatter keys. Empty is rejected: `profile requires a nonempty fields list` (`:219-221`).
- `consume []string`: keys deleted after computed fields run (`:339-341`).
- `controls []string`: which of `auto_invoke`/`user_invocable` the harness maps. Unmapped ones warn `no mapping for <key>; omitted` (`:281-283`).
- `aliases map[canonical]harness`: renames, applied in sorted order. Error if both keys are present: `conflicting fields %s and %s` (`:312-323`).
- `computed map[field]expr` (Expr language):
  - key must be in fields: `computed field %q is not in profile fields` (`:223-225`)
  - compile/run errors: `computed %s: %w`
  - a nil result is skipped (`:330-338`)
- `files map[id]File`, sidecar files (`profile.go:24-28`):
  - `path` is relative to the harness root; `{name}` expands to the artifact FullName.
  - `format` is `yaml|json|text`; otherwise `file %s: format must be yaml, json or text` (`:233-235`).
  - `value` is an Expr.
- `preloads bool`: harness natively runs `!` preloads. Only claude sets it (`profiles/claude.toml:11`). Read in `build.go:375-381`.

**Skill expression environment** (`profile.go:56-75`):
- `input` (canonical map), `settings` (`henia:` table), `native` (`henia.targets.<profile>`)
- `ctx{name, profile, path, variables, tools, keys, install, install_dir}`
- functions `toolNames`, `merge`, `require`
- `require(nil|"" , msg)` returns error `msg` (`:324-329`)

Limits: an expression is at most 16384 bytes (`expression exceeds 16384 bytes`), MaxNodes 2048, `now` builtin disabled, VM memory budget 100000 (`internal/expression/expression.go:11-25`).

### 1.4 Profile compile steps and validation (`Compiler.Compile`, `profile.go:255-431`)
Steps, in order:
1. `henia`, `henia.variables`, `henia.targets` and `henia.targets.<profile>` must be mappings: `%s must be a mapping` (`skill.go:14-23`).
2. `auto_invoke` / `user_invocable`: the native value overrides; must be bool: `%s must be a boolean` (`:273-285`).
3. `henia.resources` keys: only `disclosure` (bool) and `package`. Otherwise `henia.resources accepts only disclosure, a boolean, and package` (`:290-294`). Then `PackageResources()` validation (`artifact/package.go:22-60`).
4. Allowed `henia` keys: `auto_invoke, user_invocable, variables, targets, resources, lint, slots, provides, layout`. Otherwise `unknown henia field %q` (`:298-302`).
5. Native keys other than `frontmatter`/`auto_invoke`/`user_invocable` must name a profile file id: `unknown target option %q` (`:303-309`).
6. Pipeline order: drop `henia` → aliases → computed → consume → `native.frontmatter` overrides (a nil value deletes the key, `:342-352`) → filter to `fields` (else warning `unsupported frontmatter <k>; omitted`, `:353-359`).
7. `allowed-tools` / `disallowed-tools` are normalized to a space-joined string (`:362-370`; `toolList` in `skill.go:25-51`).
8. `validate` (`skill.go:53-100`), applied to agents too:
   - name: `^[a-z0-9]+(-[a-z0-9]+)*$`, at most 64 characters, equal to the directory (FullName). Error: `skill name must match directory %q and contain 1–64 lowercase letters, digits or single hyphens`. A namespaced FullName `ns.name` cannot pass the regex (observed, not tested).
   - description: `skill description must be a nonempty string of at most 1024 characters`
   - string keys (license, compatibility, model, context, agent, effort, argument-hint, when_to_use, shell, icon, color): `%s must be a string`; also `compatibility exceeds 500 characters`
   - bool keys (disable-model-invocation, user-invocable, background): `%s must be a boolean`
   - `metadata.%s must be a string`
   - list-or-string keys (paths, arguments, allowed/disallowed-tools)
   - `hooks` must be a mapping
9. `canonical.Parse(output)` (`output: %w`) and a JSON-serializability check (`:374-379`).
10. Files are evaluated in sorted order:
    - nil or empty map is skipped (`:385-390`)
    - a path ending `/agents/openai.yaml` is validated by `validateOpenAI` (`skill.go:102-165`): allowed keys `interface{display_name, short_description, icon_small, icon_large, brand_color, default_prompt}`, `policy{allow_implicit_invocation bool}`, `dependencies{tools:[{type*, value*, description, transport, url}]}`
    - encoding: yaml uses `yaml.Marshal`; json uses `MarshalIndent "  "` plus `\n`; text must be a string (`text file %s must evaluate to string`)
    - duplicates: `duplicate emitted file %s`
    - path check: `invalid emitted file path %q`, meaning local, clean, not `.`, no `\` (`:248-253`)

**Result** (`profile.go:83-89`): `{Frontmatter, Files map[path][]byte, Modes, Warnings, Omitted}`.

**Canonical frontmatter** (`canonical.go:9-17`):
- `Name` (required non-empty)
- `Description *string`, `ModelTier *string` (`model_tier`), `Enabled *bool`
- `Tools []string`, `ToolsPolicy map`, `Extra`

nil pointer means absent. Errors: `canonical name is required and must be a string`, `canonical %s must be a string|boolean`, `canonical tools must be a list of strings`, `canonical tools must contain only strings`, `canonical tools_policy must be a mapping`.

### 1.5 Config file targets (`[config.files.<id>]`, `profile/config.go:23-38`)
| key | values and default | rule |
|---|---|---|
| `path` | relative to the harness root | `validPath`; error `config file %s: %w` |
| `format` | `yaml\|json\|toml\|text` | `config file %s: format must be yaml, json, toml or text` (`:110-114`) |
| `value` | Expr; `""` means only native data fills the file | compiled when non-empty (`:146-153`) |
| `schema` | JSON Schema URL; `""` means none | validation failures are warnings (`:200-204`) |
| `arrays` | `""` / `replace` (default) / `concat` | `config file %s: arrays must be replace or concat` |
| `mode` | octal string; `""` means 0644 | `mode must be octal permissions such as 0755, got %q` (≤0o777, `:220-229`) |
| `root` | `""` / `harness` (default) / `project` / `home` | `config file %s: root must be harness, project or home` |
| `merge` | bool: install owns units, not the whole file | text is rejected: `config file %s: merge needs the json, toml or yaml format` |
| `entries` | dotted paths whose members/elements are units | needs merge: `config file %s: entries need merge` |
| `extend` | dotted paths of native arrays (or tables of arrays) that later henia.toml layers extend | `config file %s: extend path %q is not a dotted path` |

- **Uniqueness:** `config files %s and %s both write %s` (`:142-145`).
- **`MainFile = "main"`** (`:21`): receives native keys that name no other file.
- **`natives()`** (`:243-268`): a native key naming a non-main file id addresses that file. It must be a table (`config.%s must be a table`). A `main` key's table is merged into the rest. Leftovers with no main file give `config keys %v name no config file`.
- **`Extensions()`** (`:51-63`): yields `<id>.<path>`, plus bare `<path>` for main.
- **`Placements()`** (`:66-72`): `map[path]Placement{Root (defaults to "harness"), Merge, Format, Schema, Entries, Defaults}`.
- **Config expression env** (`:92-98`): `shared` (henia.toml `[shared]`), `harness` (status-line inputs), `ctx`, `merge`, `require`.

`Render` (`:160-218`):
- Skips a file when `root=project` and `ctx.install=="global"`, or when `root=home` and `ctx.install=="project"` (`:169`). When install is `""` (plain build) both kinds render.
- `pruned` drops nil entries, empty tables and nil array items (`:279-312`).
- Text files take no native data: `config file %s: text files take no native data`.
- Native data needs a table value: `config file %s: value must be a table to take native data`.
- `concat` uses Merge; otherwise Replace (arrays replace).
- A nil, `""` or empty-map value is not emitted.
- `encode` (`:314-361`):
  - json: injects `$schema` when the schema is set and the key is absent; 2-space indent; no HTML escaping.
  - yaml: header `# yaml-language-server: $schema=<url>\n`.
  - toml: header `#:schema <url>\n\n`; must be a table (`toml must evaluate to a table`).
  - text: `text must evaluate to a string`.
- Mode is recorded only when it is not 0644 (`:210-215`).
- `Defaults(native)` splits `default_config` by file. Only merged files are accepted: `default_config.%s: %s is not a merged config file` and `default_config: %w` (`:76-90`).

### 1.6 `RenderHarness`, status line (`profile/harness.go:15-68`)
- No profile but config or statusline set: `config and statusline need a profile with [config] files`.
- statusline `script`/`file` become `content`. A missing shebang is prefixed with `#!/bin/sh\n`. File read error: `statusline.file: %w`.
- The ctx carries `Install: h.Install.Scope, InstallDir: h.Install.Dir` (`:34`).
- `Omitted=["statusline"]` when no file `value` contains the substring `harness` (`ReadsHarness`, `config.go:232-239`). The build then warns `profile <p> has no status line; config.statusline omitted` (`build/config.go:17-19`).
- claude statusline expression: requires exactly one of `command`/`script`/`file`, else `statusline takes exactly one of command, script or file`. Command path depends on `ctx.install` (`profiles/claude.toml:33-44`).

### 1.7 Bundled config targets
| profile | id | path, format | root | merge | entries | extend | schema |
|---|---|---|---|---|---|---|---|
| claude | main | settings.json json | harness | ✓ | permissions.allow/deny/ask | hooks | schemastore claude-code-settings |
| claude | statusline | statusline.sh text, mode 0755 | harness | | | | |
| claude | mcp | .mcp.json json | project | | | | |
| claude | user | .claude.json json | home | ✓ | mcpServers | | |
| codex | main | config.toml toml | harness | ✓ | mcp_servers | | openai codex config-schema |
| omp | main | config.yml yaml | harness | ✓ | | | |
| omp | mcp | mcp.json json | harness | ✓ | mcpServers | | oh-my-pi mcp-schema |
| pi | main | settings.json json | harness | ✓ | | | pi.dev settings |
| pi | mcp | mcp.json json | harness | ✓ | mcpServers | | |

Sources: `profiles/claude.toml:26-82`, `codex.toml:22-39`, `omp.toml:18-38`, `pi.toml:21-40`.
- MCP input shape: `shared.mcp.<name>{command, args, url, env, headers}`. `$NAME` references are rewritten per vendor.
- codex error: `codex forwards environment variables by name only; write each reference as "$NAME" of its own name` (`codex.toml:34`).
- chatgpt and codex have the sidecar `skills/{name}/agents/openai.yaml` (`chatgpt.toml:17-20`).

### 1.8 JSON schemas (`profile/schema.go`)
- Four pinned schemas are embedded (`schemas/*.json`, `:20-21`).
- Cache: `os.UserCacheDir()/henia/schemas`, TTL 24h (`:23,33-39`).
- Cache name: URL without scheme, `/` replaced by `_`, `.json` trimmed, then `-<hex(sha256(url)[:4])>.json` (`:119-125`).
- Load order: fresh cache → fetch (http/https only, 15s timeout, 16 MiB cap) → stale cache → pinned (`:84-117`).
- Errors: `schema %s unavailable: %w`, `not pinned and fetching is disabled`, `unsupported schema location`, `fetch: %s`.

### 1.9 Strict
- `henia.Harness.Strict bool` (`config.go:47`); `false` means warn.
- Profile warnings become `unsupported skill metadata: <w; …>` (`transform.go:186-188`).
- Config warnings become `invalid config: <…>` (`build/config.go:20-22`).
- Merged-unit schema validation becomes a hard error (`units.go:103-108`; `units.File.Strict` is set from the harness, `cli/config_install.go:157,178`).
- Dependencies use `pipeline.Dependency.Strict *bool` (nil means keep the harness's own). `Project bool` makes the project's own package keep the project's strictness (`pipeline.go:26-45`). Global install passes the user config's `Strict` (`cli/install.go:374`).
- Unrelated: `henia lint --strict` (`cli/lint.go:92`).

---

## 2. Harness configuration in henia.toml

### 2.1 `[harness.<name>]` (`config.go:44-67`)
TOML keys:
- `files`, `profile`, `strict`, `directives`, `layout`, `artifacts`
- `frontmatter{rename, values}`, `variables`, `tools`, `references`
- `skills`/`agents`/`commands` (Artifacts), `config`, `default_config`, `statusline`

Non-wire (`toml:"-"`) fields: `Shared` (copy of `[shared]`), `Install{Scope "project"|"global"|"" , Dir}` (`config.go:37-42`), `ProjectRoot`, `UserRoot`.

`Artifacts` table (`config.go:20-29`):
- `profile`, `layout`, `frontmatter`
- `default` (`""|static|dynamic|hybrid`), `static[]`, `dynamic[]`, `hybrid[]`
- `catalog *bool` (nil means true, `config.go:100-102`)

`Mode(dir, name)` precedence (`config.go:81-96`): listed static, then hybrid, then dynamic, then `default`, then dynamic if any static/hybrid list is non-empty, else static. `Builds` means mode is not dynamic (`:98`).

Validation (`config/harness.go:63-103`):
- `harness %s: directives must be xml, markdown, md or keep, got %q`
- `harness %s: %s.default must be static, dynamic or hybrid, got %q`
- `harness %s: %s %q is listed as both %s and %s`
- `harness %s: hybrid applies to skills only`
- `harness %s: catalog applies to skills only`
- `harness %s: %s must be flat or nested, got %q`

`resolveProfiles` (`config/harness.go:14-61`):
- compiles every named profile and its per-type profiles
- fills `Directives` from the profile when unset
- error prefixes: `harness %s: %w` and `harness %s: profile %s: %w`
- `harness %s: skill profiles require the nested layout`

Built-in presets (`internal/defaults/henia.toml`):
- `artifacts=["skills"]`
- one preset per bundled profile, each with `layout="nested"`, its directives, and references (e.g. claude `skill="/{{.Name}}"`, codex `"${{.Name}}"`, pi/omp `"/skill:{{.Name}}"`)
- claude variables `model_strong/normal/weak` and tool maps; pi tool maps

### 2.2 Layers and merge (`config/config.go`)
- **Order:** bundled defaults → user `$XDG_CONFIG_HOME/henia/henia.toml` (+ its `henia.local.toml`) → project `henia.toml` (+ local) (`:229-263,538-540`).
- **Package install order:** package → user → project overrides (`:189-227`).
- **Find:** `henia.toml` or `.henia/henia.toml`. Both present: `both %s and %s configure the project; keep one` (`:125-139`).
- **Explicit selection:** if any layer declares a harness, only those presets survive (`:557-584`). `cfg.Selected` lists the names.
- **`mergeLayer`** (`:407-451`):
  - `profile.Merge` (arrays concat), except top-level `artifacts` and `harness.X.artifacts` are replaced
  - `[shared]` is Replace-merged
  - `harness.X.config` is Replace-merged, except `extend` paths, which keep the left items and add right items not DeepEqual-present (`extendArrays :456-487`)
  - `statusline` is replaced whole
- **Unknown keys:** `unknown henia.toml keys: a.b, …` (`:627-635`).
- **`build.output`:** resolved against the declaring layer's root; default `.henia/build` (`:590-592,640-642`).
- **`statusline.file`:** resolved per layer; error `harness.%s.statusline.file: %w` (`:308-321`).

### 2.3 Harness support files `[harness.X.files."<out-path>"]`
- **Wire:** `henia.File{source, replace map[old]new}`. Non-wire `Root` is set for user-layer-only files in home installs. Such files are dropped from non-home builds (`config.go:5-13`; `config/config.go:326-348`).
- **Build** (`build.go:414-460`):
  - the key is the output path relative to the harness root
  - the source is looked up in every source root (or `Root`)
  - `.md` files get references rendered, plus the preload resolver (`transform.ExpandFile`)
  - replacements apply in sorted key order
- **Errors:** `invalid supporting file output %q`, `invalid supporting file source %q`, `multiple sources provide supporting file %s`, `empty replacement in supporting file %s`, `supporting file %s not found`.
- Emitted as one artifact `{Name:"support files", Type: TypeUnknown, Files}`, which is not counted in Built (`build.go:160-162,317`).

### 2.4 `[install.<harness>]`, `install_henia_skill`
- `InstallTarget{path, enabled *bool}`: nil means enabled; `false` uninstalls (`config/config.go:41-44`).
- `install_henia_skill *bool`: nil means true (`:36,46`).
- Project install reads only the project file and its local layer (`InstallTables :168-183`). Global install reads the user henia.toml.

---

## 3. Rendering

### 3.1 Artifact (`internal/artifact/artifact.go:14-38`)
- `Type` string enum: `skill|command|agent|config|""` (TypeUnknown). `Document()` is true for skill, command and agent.
- Fields: `Name, Namespace` (FullName = `ns.name` or `name`), `SourcePath`, `IsDirectory`, `Frontmatter`, `Body`, `Resources` (sibling entries of the main file), `Files` (generated, relative to the harness root), `Modes` (0644 when absent), `Warnings`.
- Main files: SKILL.md, COMMAND.md, AGENT.md. Type dirs: skills, commands, agents (`:102-126`).
- `Render()` (`:236-258`): no frontmatter gives the body only; otherwise `---\n<yaml, sorted keys, indent 2>---\n\n<body>`.

### 3.2 Transformer selection (`pipeline/harness.go:16-57`)
- Loads the harness profile. Harness `directives` overrides the profile's.
- `[harness.X.<type>] profile` switches profile for that type; layout and frontmatter rename/values are merged per type.
- No section, and not (command with a per-type profile), means `h.Profile = ""`, i.e. no profile mapping.
- Directive format: `keep`→`directives`, `md`→`markdown`, xml/markdown as-is, `""` stays `""` (`:124-132`).
- Markup accepts only `"" | directives | xml | markdown`; otherwise `unsupported markup format %q` (`markup/markup.go:296-298`). `""` and `directives` emit directive syntax (`markup.go:369-410`).
- `Projected`: `harness.artifacts`, defaulting to skills/commands/agents, with the trailing `s` stripped, filtered by `Builds` (`:68-84`).
- `Served`: skills not projected, or not invocable (`henia.auto_invoke == false`), are served via `henia show` (`:86-99`).

### 3.3 Transformation steps per document (`pipeline.Unit`, `transform.Prepare/RenderDocument`)
1. **Prepare** (`transform.go:142-191`):
   - frontmatter values are templated with Go `text/template` over frontmatter, `henia.variables` and harness variables
   - then `ApplyMappings` (rename keys), then `ApplyValueMappings` (`frontmatter.values[key][from]=to`)
   - for skills and agents with a profile: `canonical.Parse`, `Compiler.Compile(FullName, ToMap, ctx)`. Missing compiler: `profile %s was not compiled`.
2. **Body template:** `components.TemplateBody`; errors become an `InvalidTemplate` diagnostic. Then `markup.Parse` (`pipeline.go:319-342`).
3. **Expand:** components and includes (`pipeline.Expand`, `pipeline.go:140-190`). The `Finish` hook calls `Target.Expanded`, then `transform.Listings`, which turns `:contents[]` into ``!`henia show X --toc` ``, `:related[]` into ``!`henia context X` ``, and fenced `:::related` into a `## Related` heading (`transform.go:389-461`).
4. **Unit states** (`pipeline.go:352-365`): `err != nil` (prepare failure), `failed` diagnostics (`Diagnostics` error formatted `path:line:col: level [id] msg\n  note: …`, `:376-396`), or rendered. Include chains add notes `included from %s:%d:%d` (`:303`).
5. **RenderDocument** (`transform.go:197-209`):
   - head unwrap when `Head`
   - for skills, library links become `` `henia show …` `` (`renderLinks/libraryTarget :329-387`)
   - directive rendering
   - `renderReferences`: tool refs map to `tools`; served skills become `henia show X`; otherwise the `references[type]` template (`{{.Name}} {{.Type}} {{.Raw}}`), wrapped in backticks unless it contains `*[]` (`:248-293`)
6. **Post-processing** (`build.go:217-222`):
   - hybrid skills: `hybridHead`. A native-preload profile makes the body ``!`henia show <n> --head` ``; otherwise it appends ``!`henia show <n> --toc` `` and ``!`henia context <n>` ``. Resources are cleared (`head.go:27-39`).
   - `projectPreloads`: foreign commands become `henia preload --skill <s> -- '<cmd>'`. Native harnesses add `Bash(henia …)` tools to `allowed-tools` (`build.go:383-406`; `preload/project.go`).
- A legacy linear `Transformer.Transform` also exists (`transform.go:111-140`).

### 3.4 Lint stages (the only "stages")
- `StageSource="source"`, `StageExpanded="expanded"`, `StageRendered="rendered"`, `StageConfig="config"` (`lint/components.go:20-27`).
- `Diagnostic.Stage` JSON key `stage,omitempty` (`lint/lint.go:33`).
- A rule's frontmatter `stage` is a string or a per-rule table. Error: `stage of rule %s must be source, expanded, rendered, not %v` (`lint/module.go:247-267`).
- Config lint rules: `mcp-transport`, `mcp-header`, `config-invalid`, `config-schema`, `config-unused` (`lint/config.go:14-18`).

### 3.5 Output file and target layout (`internal/target/target.go`)
- `layout` is `"flat"` or `"nested"` (default; `""` means nested).
  - nested: `<out>/<typeDir>/<FullName>/<MAIN>`
  - flat: `<out>/<typeDir>/<FullName>.md`, with resources in `<typeDir>/<FullName>/` (`:42-49,118-121`)
- An output file is `(path relative to harness root, bytes, mode)`. Three kinds, in this order:
  1. main document (document types only, mode 0644)
  2. resources (copied with source perms; symlinks followed; regular files only, else `resource is not a regular file: %s`)
  3. generated `Files` (mode from `Modes`, default 0644)
- Package resources come from `henia.resources.package`. Missing: `%s declares the package resource %s, which its package does not hold` (`:155-214`).
- Errors: `invalid generated file path %q`, `output collision at %s (main file, resource or generated sidecar)` (`:57-89`).
- Writes go through `os.OpenRoot` (`:98`).
- Config artifact: `{Name:"config", Type: TypeConfig, Files, Modes, Warnings}`. Built only when `harness.artifacts` contains `"config"`. Counted in Built (`build.go:163-172`; `build/config.go:12-27`).
- Catalog skill `henia`:
  - generated when `skills.catalog` is not false, the harness builds skills, and some skills are dynamic
  - `allowed-tools: "Bash(henia ls *), Bash(henia show *), Bash(henia query *)"` if the profile allows that field
  - collision error: `skill %q collides with the generated catalog skill; rename it or set catalog = false in [harness.<name>.skills]` (`build/catalog.go:16-79`)

### 3.6 Build command, layout, `--clean`, `-o`
- **CLI** (`cli/build.go:22-75`):
  - `henia build [source-directory]`
  - `--output/-o` (default `.henia/build`; overrides `[build].output` only when the flag was given)
  - `--clean` (OR with `[build].clean`)
  - `--harness` (comma list)
  - output: `Built %d artifact(s) in %s\n`
  - writes `.henia/.gitignore` in the nearest `.henia` ancestor of the destination (`library.go:380-388`; content `/*` plus re-includes of `.gitignore, henia.toml, henia.lock, skills/, harnesses/, lint/, components/`)
- **Layout:** `<output>/<harness>/…` per harness (`build.go:141`).
- **Source:** `.henia/` when it holds skills/commands/agents and the project dir does not (`cli/build.go:79-84`).
- **Errors:**
  - `source must be a directory containing skills, commands or agents`
  - `no harnesses configured`, `unknown harness %q`, `no artifacts found for selected harnesses`
  - `build output directory is required`, `at least one source directory is required`, `invalid harness name %q`
  - `output would overwrite canonical source %s`, `output %s is inside canonical skill directory %s`, `output collision at %s between %s and %s`, `output %s escapes build output %s`, `output %s would overwrite canonical source %s`, `output file/directory collision between %s and %s` (`build.go:80-301`)
- **Error policy** (`build.go:302-305`): a failed document stops only itself. Output-safety errors, or any error in a clean build, stop all writes.
- **Clean** (`build/publish.go`):
  - `clean output %s contains canonical source %s`, `clean output must be a real directory: %s`
  - the whole tree is staged in a sibling `.henia-build-*`, the old output is renamed to `.henia-previous-*`, then swapped, with rollback on failure
  - it replaces the entire output dir, not per harness
- **Dependency harnesses:** when a dependency configures a harness, build renders it per owner package and copies the trees (`cli/build.go:239-317`).
- **Dependency layering:** a dependency's harness variables, tools and references sit under the project's, and the project wins (`pipeline.go:34-61`).

---

## 4. Install

### 4.1 CLI and flow
- **`henia install`** flags (`cli/install.go:26-52`):
  - `--harness` (slice)
  - `--force` ("Replace files henia did not install")
  - `--global` ("Install the global packages into the user's harness homes")
- `henia sync` calls install with `explicit=false` (`cli/packages.go:65-73`).

**Project install** (`install.go:102-178`):
1. Missing config: `no henia.toml in %s or %s; pass --global to install the global packages` (only when explicit).
2. Sets `Install{Scope:"project", Dir}` per harness.
3. Builds into a temp `henia-install-*`, not `.henia/build`.
4. Targets come from the produced harness dirs plus `[install]` tables.
5. Built-in project dirs: claude `.claude`, codex `.codex`, pi `.pi`, omp `.omp`, opencode `.opencode`, gemini `.gemini`, cursor `.cursor`, github `.github`, agentskills `.agents` (`:181-191`).
6. Errors: `install.%s: the project build produces no %s harness`, `install.%s: henia knows no project directory for this harness; set its path` (`:206-237`).
7. `strict = explicit || len(tables)>0`. Strict failures return `install %s: %w`; otherwise stderr `henia: %s not installed: %v`.

**Global install** (`install.go:54-97,349-406`):
1. Global-tier packages' henia.toml give the configured harnesses.
2. Homes (`:257-274`): claude `$CLAUDE_CONFIG_DIR` or `~/.claude`; codex `$CODEX_HOME` or `~/.codex`; pi `$PI_CODING_AGENT_DIR` or `~/.pi/agent`; omp `~/.omp/agent`. An unlisted home is used only if it exists.
3. Error: `install.%s: henia knows no home for this harness; set its path`.
4. `Install{Scope:"global"}`. The henia catalog skill is built separately. Error: `harness %s has no profile for the henia skill; configure [harness.%s] in the user henia.toml or set install_henia_skill = false` (`:477-510`).
5. Tree merge error: `%s is written by both %s and %s` (`:428-440`).

Nothing-to-install texts:
- `Nothing to install: no installed package configures a harness found on this machine`
- `Nothing to install: the project build produces no harness with a project directory`

`enabled=false` uninstalls: `Removed %d file(s) henia installed for %s` (`:239-250`). `uninstall` removes the whole set (whole files, `.project`/`.home` siblings, then units) and deletes the manifest (`:307-333`).

### 4.2 Install record files (wire)
- **Locations:**
  - project: `<root>/.henia/state/install/<harness>.json` (`install.go:513-517`)
  - global: `$XDG_STATE_HOME/henia/install/<harness>.json` (`library.go:159-161`)
- **Record set** (`config_install.go:57-64`):
  - manifest
  - `<harness>.units.json`
  - `<harness>.project.json`
  - `<harness>.home.json`
  - the sibling name is `strings.TrimSuffix(manifest,".json")+"."+suffix+".json"`
- **Manifest, `.project.json` and `.home.json` shape** (`installRecord`, `install.go:542-546`):
  ```json
  {"target": "<abs dir>", "files": {"<rel path>": "<sha256 hex of bytes>"}, "revisions": {"<skill>": "<12 hex>"}}
  ```
  - `revisions` is omitempty and set only on the main manifest
  - whole-file hash: `hex(sha256(bytes))` (`:548-551`)
  - revision: `build.Digest` = first 12 hex chars of sha256 of the canonical library SKILL.md (`build/head.go:15-18`), recorded per installed `skills/<n>/SKILL.md` (`install.go:521-534`)
  - read by `stale()` for `henia show` (`cli/runtime.go:410-436`)
  - written with `MarshalIndent "  "`, mode 0644, no trailing newline (`install.go:658-665`)
- **`.units.json` shape** (`units.Record`, `units.go:39`): `{"<abs dest path>": {"<unit id>": "<unit hash>"}}`, `MarshalIndent`. The file is removed when the record is empty (`config_install.go:273-286`).
- **Parked set:** `<manifest sans .json>@<hex(sha256(target))[:6]>.json`, which is 12 hex chars (`config_install.go:66-71`). `switchRecords` (`:94-119`) runs before every install:
  - no manifest: restore the parked set for this target if present
  - manifest `target` is empty or equals this target: nothing
  - otherwise move the whole set (all four files) to `parked(record.Target)` and restore `parked(target)` if present
  - `moveRecords` removes destination files that the source set lacks (`:75-87`)

### 4.3 Whole-file install (`fileConflicts`, `apply`; `install.go:555-666`)
Per-file states in the target:
- absent: OK
- a parent directory is a symlink: error `%s in %s is a symlink; henia does not write through it`
- destination is a symlink or directory: conflict
- recorded and `hash(current)==recorded`: ours, OK
- `current == staged` bytes: OK, adopted
- anything else: conflict (unowned or edited)

A previous record with a different non-empty target is ignored (`:562-564`).

Behaviour:
- **Conflict error** (when not forced): `%d file(s) in %s were not installed by henia or were edited since, among them %s; move them away or pass --force`, showing at most 5 files (`:600-603`).
- **Write:** atomic temp `.henia-install-*` with the staged file's perms, then rename.
- **Stale removal:** a previously recorded file not in this install is removed only if `hash(current)==recorded`. Otherwise it is kept silently (unreadable files likewise). Empty parent dirs are pruned up to the target (`:639-657`).
- **Output:** `Installed %d file(s) for %s into %s` + optional `, removed %d` + newline (`:408-419`).

### 4.4 Placement routing (`installTree`, `config_install.go:124-198`)
- A file not in placements, or with `root=harness` and `!merge`: whole file into the target (main manifest).
- A root missing in this install (global install has no project root): `Warning: %s: %s belongs to the %s root, which this install has none of; skipped`.
- `merge`: becomes a `units.File`. The destination dir is the target, or the project/home root. The staged file is decoded as the unit value, and schema validation is attached.
- Non-merge with `root=project|home`: whole-file install into that root, recorded in `.project.json` / `.home.json`. These print an `Installed …` line too.
- `default_config` for files not staged: a `units.File{Value:nil, Defaults}` (`:166-179`).
- `placements()` merges the Placements of every named profile and merges `Defaults` across harness configs (`:23-55`).
- **Pre-check** (skipped with `--force`): `installConflicts` checks all destinations first. Error: `%s: not installed by henia or edited since: <abs paths and unit-conflict text joined "; ">; edit the Henia config to match, move the files away, or pass --force` (`:202-230`).
- **Order:** whole files, then project/home roots, then units.
- **Units output:**
  - success: `Merged config for %s into %s` (sorted dest paths)
  - warnings: `Warning: %s: %s`
  - failure: `%w; edit the Henia config to match, or pass --force to replace them` (`:258-291`)

### 4.5 Config units (`internal/units/units.go`)
**`File`** (`:28-36`):
- `Path` (absolute destination)
- `Format` (json/toml/yaml)
- `Entries`
- `Value`: nil means remove every recorded unit
- `Defaults`
- `Validate`
- `Strict`

**Unit kinds** (`flatten`, `:387-426`):
- top-level value: each key of the root table, at any depth not under a declared entry or prefix
- entry-path member: a table at a declared path gives one unit per member (`path+member`)
- list-path element: an array at a declared path gives one `elem` unit per item
- a table at a prefix of a declared path is walked into
- anything else, including a scalar at a declared path, is a whole unit

**Unit id** (`:355-364`):
- the JSON of `{"path":[…]}`, or `{"path":[…],"elem":true}#<hash(value)>`
- `parseID` strips the `#…` (`:375-385`)

**Display name** (`:366-373`): dotted path; elements use `path[<json value>]`. The pseudo-unit name is `comments`.

**`hash(value)`** (`:451-455`):
- `hex(sha256(json.Marshal(value)))`, using Go's encoding/json: sorted map keys, HTML escaping on, compact
- JSON input is decoded with `UseNumber`, so numbers hash as their literal text
- the marshal error is ignored

**`merge` rules** (`:152-257`):
- **Comment-as-conflict:**
  - format is not json, the original has any line whose trimmed text starts with `#`, and `Value != nil`: conflict unit `comments` (`:161-163,268-276`)
  - also when defaults filled something into a value-less file with comments (`:240-242`)
  - under force the file is re-encoded and comments are lost
- **Owned unit:**
  - absent, or `hash(current)==previous[id]`: set. Set fails when a parent is not a table (`%s is not a table`, `:495`), which is a conflict.
  - `hash(current)==hash(value)`: no-op
  - else: conflict; force overwrites
- **Element unit:** if the path exists but is not an array: conflict (force replaces it with `[value]`). Otherwise append when no item has the same hash.
- **Dropped unit** (recorded, not wanted):
  - path overlaps a defaults leaf: released, i.e. left untouched and not recorded (`:206-208`)
  - element: remove items with the recorded hash
  - else absent: nothing; hash matches or force: delete; otherwise conflict
- **Defaults:**
  - `leaves(Defaults)` are the non-table values and empty tables (`:430-441`)
  - a leaf is skipped if it overlaps an owned path (`overlaps` = prefix either way, `:444-449`)
  - it fills only missing leaves; under force it overwrites every leaf
  - defaults are never recorded
- **Result states:**
  - `Conflict{Path, Units}`; `Error()` = `"<path>: <u1, u2> not installed by henia or edited since"` (`:42-49`). Conflicts across files are `errors.Join`ed (newline-separated, `:112-114`).
  - nothing to write (`Value==nil && !filled && original empty`)
  - unchanged (JSON-canonical equality, so formatting is preserved, `:253-255`)
  - new bytes
- **Validate:** runs on the merged doc. Strict makes it an error, else a warning `<path>: <err>` (`:98-109`).
- **Recorded files absent from this install** get `File{Path, Format: formatOf(ext)}` (`.toml`→toml, `.yml/.yaml`→yaml, else json) and so are stripped (`:70-74,133-141`).
- **`Check`** is the same run without committing (`:60-63`).
- **`write`:** atomic temp `.henia-install-*`, keeps the existing perms (default 0644). Race error: `%s changed while installing; run the install again` (`:316-347`).
- **Encoding:** json uses 2-space indent and no HTML escape. toml and yaml use library defaults with no schema header (`:300-313`).

### 4.6 `--force` and `--global` summary
- **`--force`:**
  - skips `installConflicts`
  - `apply` overwrites conflicting whole files
  - units overwrite conflicting values, delete edited dropped units, replace non-array element paths, overwrite all default leaves, and drop comments
- **`--global`:** selects `installGlobal`, which uses global packages, user homes, the global manifest dir and `Install.Scope="global"`. Render then skips `root=project` files, and installTree has no project root.

---

## 5. Relations
- The henia.toml `Harness.Profile` names a profile, which provides `Skill`/`Agent` mapping profiles used by the transformer, and `Config` files whose `Placements` drive install routing and units.
- `Harness.Config` (native data) and `DefaultConfig` are split by file id via `natives()`. Native data merges into rendered config; defaults go to `units.File.Defaults`.
- `Harness.Install.Scope/Dir` reach `ctx.install/install_dir` for config expressions (`profile/harness.go:34`). They are not set for the artifact transformer ctx (`pipeline/harness.go:54`).
- Build output trees are the staging input of install: `harnessTree.files` maps rel path to staged abs path. Install records track staged rel paths, and revisions link to library skills for staleness.
- Lint consumes the same pipeline: stages map to before Expand, after Expand (the `Expanded` hook) and after Render.

## Unknown / not determined
- Whether namespaced artifacts (FullName containing `.`) ever reach `validate` in practice. The regex would reject them.
- The semantic intent of the empty directives format beyond "emits directive syntax".
- The ordering and hash-stability guarantees of YAML/TOML-decoded numeric types against JSON-decoded `json.Number` in unit hashes across formats. Hashes are compared only within one file's format in practice.

