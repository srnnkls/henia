# Vendor profiles

A *profile* holds what Henia knows about one harness. It maps canonical skill
metadata onto the harness's frontmatter and extra files, and renders the
harness's own configuration files. Write the skill once, and each profile emits
the shape its harness expects.

```bash
mkdir -p skills/review
cat > skills/review/SKILL.md <<'EOF'
---
name: review
description: Review code changes when the user asks for a review.
tools: [Read, Grep]
henia:
  targets:
    claude:
      auto_invoke: false
      frontmatter:
        argument-hint: "[file or PR]"
    codex:
      auto_invoke: false
      openai:
        interface:
          display_name: Code review
          default_prompt: "Use $review to review these changes."
---

# Review

Check correctness first, then coverage.
EOF
cat > henia.toml <<'EOF'
[harness.claude]
profile = "claude"

[harness.codex]
profile = "codex"
EOF
```

```console
$ henia build .
Warning: skills/review (codex): unsupported frontmatter tools; omitted
Built 2 artifact(s) in .henia/build

$ cat .henia/build/claude/skills/review/SKILL.md
---
allowed-tools: Read Grep
argument-hint: '[file or PR]'
description: Review code changes when the user asks for a review.
disable-model-invocation: true
name: review
---

# Review

Check correctness first, then coverage.

$ cat .henia/build/codex/skills/review/agents/openai.yaml
interface:
  default_prompt: Use $review to review these changes.
  display_name: Code review
policy:
  allow_implicit_invocation: false
```

`auto_invoke: false` becomes `disable-model-invocation: true` for Claude Code and
`policy.allow_implicit_invocation: false` in Codex's `agents/openai.yaml`.
Codex skill frontmatter has no tool list, so the Codex profile drops `tools` and
says so. Add `strict = true` to the harness and the warning fails the build:

```console
$ henia build .
Error: …/skills/review: transform review for codex: …/skills/review/SKILL.md: unsupported skill metadata: unsupported frontmatter tools; omitted
```

## Canonical metadata

Canonical metadata follows [Agent Skills](https://agentskills.io/specification):
`name`, `description`, `license`, `compatibility` and string-valued `metadata`.
Henia adds `model_tier`, `tools`, `tools_policy` and `enabled` for profiles to
map. Templates can still read any other author field. A profile omits each field
it cannot represent and prints a diagnostic. Type errors in canonical metadata
and malformed target metadata always fail the build.

Template-only data goes in `henia.variables`. Two keys state portable invocation
preferences:

- `henia.auto_invoke`: whether the model may invoke the skill on its own;
- `henia.user_invocable`: whether the user may invoke it.

A profile without the matching behavior prints a diagnostic. A value under
`henia.targets.<harness>` wins over the shared one. Setting it to YAML `null`
drops an inherited preference for that target.

A target's `frontmatter` and `openai` tables are native overrides:

- Native OpenAI policy values override the computed defaults.
- Native frontmatter applies last, and YAML `null` removes a field.

Neither leaks into another target's output. Sidecar files land next to the
skill's resources.

## Customizing profiles

Profiles merge from three places, later ones over earlier:

1. the bundled profile, built into Henia;
2. `harnesses/<profile>/transform.toml` in the user config directory,
   `$HENIA_CONFIG_DIR` or else `~/.config/henia/`;
3. `<project>/.henia/harnesses/<profile>/transform.toml`, where the project is
   the directory that holds the selected `henia.toml`.

A package's `.henia/harnesses/` never joins these layers. A profile the
package offers in its `[package] profiles` loads by itself as
`<package>:<profile>`, as `profile = "tropos:pi-omp"`; see
[the package manifest](build.md#package-manifest). An offered profile declares
no `[config]`: a harness's config files and built-in commands and agents come
from its preset's profile, with the user and project layers of that name,
whatever profile its table names.

Tables merge recursively. Arrays concatenate, and later scalars override, so a
layer can add to `fields` but never remove from it. A completely different
schema takes a new profile name:

```toml
# .henia/harnesses/my-agent/transform.toml
directives = "keep"

[skill]
fields = ["name", "description", "automatic"]
controls = ["auto_invoke"]

[skill.computed]
automatic = 'settings.auto_invoke'

[skill.files.manifest]
path = "manifests/{name}.json"
format = "json"
value = '{"name": input.name, "description": input.description}'
```

```toml
# henia.toml
[harness.my-agent]
profile = "my-agent"
```

With `henia.targets.my-agent.auto_invoke: false` in the skill:

```console
$ henia build . --clean
Warning: skills/review (my-agent): unsupported frontmatter tools; omitted
Built 1 artifact(s) in .henia/build

$ cat .henia/build/my-agent/manifests/review.json
{
  "description": "Review code changes when the user asks for a review.",
  "name": "review"
}

$ head -5 .henia/build/my-agent/skills/review/SKILL.md
---
automatic: false
description: Review code changes when the user asks for a review.
name: review
---
```

This needs no script and no Rust code. Profiles are TOML. The computed values
of the bundled profiles are built into Henia; those of user and project layers
are [minijinja](https://docs.rs/minijinja/latest/minijinja/syntax/index.html)
expressions, the expression half of the template language that skill bodies
use.

## Profile contract

A profile has harness-wide keys at the top level and one table per artifact
type.

| Key | Purpose |
|---|---|
| `directives` | default directive rendering (`xml`, `markdown`, `md` or `keep`); `[harness.<name>] directives` overrides it |
| `commands`, `agents` | the harness's built-in slash commands and subagents |
| `[skill]` | how skills render |
| `[agent]` | how agents render; without it, agents keep their canonical frontmatter |
| `[command]` | reserved; commands do not render through profiles, and a nonempty table fails |
| `[config]` | the harness's [configuration files](#harness-configuration) |

`[skill]` and `[agent]` take the same keys:

| Key | Purpose |
|---|---|
| `fields` | output frontmatter allowlist; must include the required skill metadata |
| `aliases` | input key renames; conflicting aliases fail |
| `computed` | output key → minijinja expression |
| `consume` | input keys that computations read; omitted from the output |
| `controls` | invocation preferences the profile represents |
| `files` | named files, each with `path`, `format` and `value` |
| `preloads` | the harness runs `` !`cmd` `` preloads natively; others get a run-first block |

The flat form, with the `[skill]` keys at the top level, still reads as `[skill]`.
Each layer converts on its own, so a flat user `transform.toml` merges over a
sectioned bundled profile. One file that mixes top-level skill keys with
`[skill]` fails.

`[harness.<name>.agents] profile = "..."` selects another profile's `[agent]`
table for agents. A per-type profile in the flat form serves agents through its
`[skill]` keys.

Computed expressions see four inputs:

- `input`: the templated canonical metadata;
- `settings`: the merged Henia preferences;
- `native`: the selected target's overrides;
- `ctx`: `name`, `profile`, `path`, `variables`, `tools` and `keys`.

`ctx.path` is the harness's build output directory and never an installation
destination.

Expressions use minijinja's operators, filters and tests (`~` joins strings,
`{"key": value}` builds a map, `| join(",")` and the rest apply as in a
template), with strict undefined: a name outside these inputs fails the
profile. Three helpers come with them:

- `toolNames(value, mapping)` maps a list of tool names and joins them with
  spaces. A scalar string passes through as one vendor expression, or maps as a
  single exact name, so list several canonical tools as a YAML list:
  `toolNames(input.tools, ctx.tools)`.
- `require(value, message)` fails with `message` when a needed value is none,
  undefined or an empty string: `require(input.owner, "review needs an owner")`.
- `required(name)` fails, naming the block `name` as required.

Every computation reads the same immutable canonical input; none sees another's
result. A `none` result adds no field. Existing field values stay unless a native
override removes them. Output types are preserved. The harness's
`[harness.<name>.frontmatter]` renames and value maps run before the profile, and
native overrides run after it.

A file's `value` produces data for `yaml` and `json`, or a string for `text`.
`none` or an empty map produces no file. Paths are relative to the harness's build
output root, and `{name}` expands to the skill's directory name. A path that
escapes the root or collides with a main file, a resource or another emitted file
fails before anything is written. Henia does not merge harness-level files across
skills; two skills writing one path is an error.

Command conversion, plugin publication and uploads are separate concerns.
OpenCode skill frontmatter, for one, is not where OpenCode agent permissions go.
The [research matrix](vendor-research.md) links each vendor's contract.

## Harness configuration

`[config.files.<id>]` declares the configuration files a harness reads: MCP
servers, models, permissions and the rest. A build renders them when the
harness's `artifacts` include `config`:

```toml
# henia.toml
artifacts = ["skills", "config"]

[shared.mcp.github]
command = "gh-mcp"
args = ["serve"]
env = { GITHUB_TOKEN = "$GITHUB_TOKEN" }

[harness.claude]
[harness.claude.config]
permissions = { allow = ["Read"] }

[harness.codex]
[harness.codex.config]
approval_policy = "on-request"
```

```console
$ henia build . --clean
Warning: skills/review (codex): unsupported frontmatter tools; omitted
Built 4 artifact(s) in .henia/build

$ cat .henia/build/codex/config.toml
#:schema https://developers.openai.com/codex/config-schema.json

approval_policy = "on-request"

[mcp_servers.github]
args = ["serve"]
command = "gh-mcp"
env_vars = ["GITHUB_TOKEN"]

$ cat .henia/build/claude/.mcp.json
{
  "mcpServers": {
    "github": {
      "args": [
        "serve"
      ],
      "command": "gh-mcp",
      "env": {
        "GITHUB_TOKEN": "${GITHUB_TOKEN}"
      }
    }
  }
}
```

Config files land in the harness's build tree next to its skills, and `henia
install` writes them with the rest of the harness. Claude Code and Codex rewrite
their own settings at runtime, so install owns only what Henia renders there:

- `settings.json`, `~/.claude.json` and Codex's `config.toml` are merged. Henia
  owns the top-level values it writes, each MCP server by name, and each
  permission rule by value; everything else in the file stays as it is.
- `.mcp.json` (at the project root) and `statusline.sh` belong to Henia whole.
- A project install writes `.mcp.json`; a global install writes MCP servers into
  `~/.claude.json` instead.

Install writes nothing into a config file when a value there is one Henia did
not write or that changed since its last install, and names each such value;
`--force` replaces them. Comments in a TOML or YAML file stay where they are.
A value Henia wrote that it no longer declares is released: Henia stops owning
it and leaves it in the file. With only `approval_policy = "on-request"` under
`[harness.codex.config]`, installed once:

```console
$ printf '# Approve everything.\napproval_policy = "never"\n' > .codex/config.toml
$ henia install --harness codex
Warning: …/skills/review (codex): unsupported frontmatter tools; omitted
Error: install codex: codex: not installed by henia or edited since: …/.codex/config.toml: approval_policy, mcp_servers.github not installed by henia or edited since; edit the Henia config to match, move the files away, or pass --force
$ henia install --harness codex --force
Warning: …/skills/review (codex): unsupported frontmatter tools; omitted
…/.codex/config.toml: approval_policy forced
…/.codex/config.toml: mcp_servers.github forced
Installed 2 file(s) for codex into …/.codex
Merged config for codex into …/.codex/config.toml
$ cat .codex/config.toml
# Approve everything.
approval_policy = "on-request"

[mcp_servers]

[mcp_servers.github]
args = ["serve"]
command = "gh-mcp"
env_vars = ["GITHUB_TOKEN"]
```

A YAML file with anchors, aliases, tags, duplicate keys or several documents is
one Henia cannot edit safely. Install reports it as a conflict, even under
`--force`, and installs every other file:

```console
$ printf 'base: &b {x: 1}\nother: *b\n' > .omp/config.yml
$ henia install --harness omp
Installed 1 file(s) for omp into …/.omp
Error: install omp: …/.omp/config.yml: cannot parse …/.omp/config.yml: unsupported YAML: Anchor
```

`[harness.<name>.default_config]` gives a merged file values the harness then
owns, such as the model and effort level that Claude Code's model and effort
commands save. Install writes each leaf value the destination lacks and records
it as seeded, so a later edit by the harness or by hand stays and never
conflicts, and `--force` keeps it too. Nested tables fill leaf by leaf: a
default for one model under `modelSettings` leaves the others alone. A value
`[harness.<name>.config]` owns wins over a default for the same key. Moving a
key from `config` to `default_config` hands it to the harness with its current
value. Its keys address config files as `config`'s do, and only merged files
take defaults.

### Input

`[shared]` holds free-form tables that every harness profile may read.
`[harness.<name>.config]` holds the harness's own config, taken as is, and
`[harness.<name>.default_config]` its defaults. A key
naming a config file id addresses that file; the remaining keys address the
file with id `main`. In henia.toml layers,
arrays under `artifacts`, `[shared]` and `[harness.<name>.config]` replace
earlier ones, except the native arrays the file contract's `extend` names: a
later layer adds its items not already present after the earlier ones. The
Claude profile extends `hooks`, so a package's hooks and the user's hooks for
one event both install, each entry once.

Secrets stay out of `[shared]`: `"$GITHUB_TOKEN"` names an environment
variable, and each profile maps the reference to its harness's spelling. Henia
never reads the variable.

The bundled profiles read `[shared.mcp.<server>]` with `command`, `args`, `env`,
`url` and `headers`. An `env` value starting with `$` references a variable;
any other value is literal. A `headers` value, for a `url` server, is a
literal, a whole variable reference such as `"$TEAM_ID"`, or `Bearer $NAME` on
`Authorization`:

```toml
[shared.mcp.docs]
url = "https://docs.example.com/mcp"
headers = { Authorization = "Bearer $DOCS_TOKEN", X-Team = "$TEAM_ID" }
```

| Harness | Files | Mapping |
|---|---|---|
| claude | `settings.json` (id `main`), `.mcp.json` (id `mcp`) | references become `${NAME}`; a `url` server gets `type = "http"` |
| codex | `config.toml` (id `main`) | references become `env_vars`, literals `env`; a reference must name its own variable. Header literals become `http_headers`, whole references `env_http_headers`, `Bearer $NAME` `bearer_token_env_var` |
| pi | `settings.json` (id `main`), `mcp.json` (id `mcp`) | references become `${NAME}` |
| omp | `config.yml` (id `main`), `mcp.json` (id `mcp`) | references become the bare variable name, which omp resolves; `Bearer $NAME` becomes `!printf 'Bearer %s' "$NAME"`; a `url` server gets `type = "http"`, others `stdio` |

pi and omp keep both files in the harness directory (`~/.pi/agent`, `.pi`,
`~/.omp/agent`, `.omp`). Both are merged on install, MCP servers by name.

### Claude Code status line

`[harness.claude.statusline]` sets Claude Code's `statusLine` from
exactly one of:

- `command`: a command line or path, used as is;
- `script`: an inline shell script;
- `file`: a script file.

A `script` or `file` deploys as the executable `statusline.sh` in the harness
tree, with a `#!/bin/sh` line when it has none. `statusLine.command` runs
`"${CLAUDE_CONFIG_DIR:-$HOME/.claude}/statusline.sh"`, and in a project install
the project's copy through `$CLAUDE_PROJECT_DIR`. A relative `file`
resolves against the directory of the henia.toml that sets it, `~/` against
the home directory; building config fails when it is missing. `padding`,
`refresh_interval` and `hide_vim_mode` map to `padding`, `refreshInterval` and
`hideVimModeIndicator`. A later layer's `statusline` replaces an earlier one
whole.

```toml
[harness.claude.statusline]
script = """
input=$(cat)
printf '%s' "$(echo "$input" | jq -r .model.display_name)"
"""
refresh_interval = 5
```

Config expressions read this table as `harness.statusline`. A harness whose
profile has no status line warns and omits it. Codex's status line is set
natively: `[harness.codex.config.tui] status_line = ["model-with-reasoning"]`.

### File contract

| Key | Purpose |
|---|---|
| `path` | output path relative to the harness root |
| `format` | `json`, `yaml`, `toml` or `text` |
| `value` | minijinja expression for the generated data; optional when `[harness.<name>.config]` fills the file |
| `schema` | JSON Schema URL the result is validated against |
| `arrays` | how native arrays combine with generated ones: `replace` (default) or `concat` |
| `mode` | octal file permissions, `0644` by default |
| `root` | where install writes the file: `harness` (default), `project` (project root, project installs) or `home` (home directory, global installs) |
| `merge` | install owns the file's values instead of the whole file; for `json`, `toml` and `yaml` |
| `entries` | dotted paths of tables or arrays whose members install owns one by one |
| `extend` | dotted native paths of arrays, or of tables of arrays, that later henia.toml layers extend instead of replace |

`value` sees `shared`, `harness` (the harness's typed config inputs, such as
`statusline`), `ctx` and the `require` helper, but no skill input.
`[harness.<name>.config]` merges over the generated value last. Undefined and
none table entries and array items drop out, and a file whose result is empty
is not written. Output keys are sorted. With a `schema`, `json` gains a
`"$schema"` key, `toml` a `#:schema` comment and `yaml` a
`yaml-language-server` comment.

Schema violations are warnings, and errors under `strict = true`. Henia fetches
each schema into the user cache directory (`henia/schemas`) and fetches it again
after 24 hours. When a fetch fails, the expired copy validates, and for the
bundled profiles a copy pinned in Henia; a schema it cannot load is a warning.
The bundled profiles use the SchemaStore entries for Claude Code settings and
Codex config.

A custom harness needs no Rust code:

```toml
# .henia/harnesses/my-agent/transform.toml
[config.files.main]
path = "agent.yml"
format = "yaml"
value = '{"providers": shared.providers, "models": shared.models}'
```

## Built-in commands and agents

A profile lists the slash commands and subagents its harness ships with:

```toml
commands = ["clear", "compact", "plan"]
agents = ["Explore", "Plan", "general-purpose"]
```

`henia lint` resolves command and agent references against these lists for
every configured harness, so a skill that names Claude Code's `compact` command
is not a broken reference.
