# Building

`henia build` compiles canonical skills into one tree per harness. It reads
the skills and the `henia.toml` beside them, and it never changes the input
files.

```sh
mkdir -p skills/release-notes/reference instructions .henia/components
cat > .henia/components/warning.md <<'EOF'
---
form: container
doc: A warning the harness renders.
render: keep
---
EOF
cat > skills/release-notes/SKILL.md <<'EOF'
---
name: release-notes
description: Draft release notes from the merged pull requests since the last tag.
henia:
  variables:
    audience: users
    sections: [Added, Fixed]
---

# Release notes

Write for {{ audience }}. Group the merged pull requests under these headings:

{% for section in sections %}- {{ section }}
{% endfor %}
:::warning
Leave out internal refactors.
:::

See the [style notes](reference/style.md).
EOF
printf '# Style\n\nOne line per change.\n' > skills/release-notes/reference/style.md
printf '# Agents\n\nSee [the notes](../skills/release-notes/SKILL.md).\n' > instructions/AGENTS.md
cat > henia.toml <<'EOF'
[build]
clean = true

[harness.claude]
directives = "xml"

[harness.claude.variables]
audience = "maintainers"

[harness.codex]

[harness.codex.files]
"AGENTS.md" = { source = "instructions/AGENTS.md", replace = { "](../" = "](" } }
EOF
```

```console
$ henia build
Built 2 artifact(s) in .henia/build
$ find .henia/build -type f | sort
.henia/build/claude/skills/release-notes/reference/style.md
.henia/build/claude/skills/release-notes/SKILL.md
.henia/build/codex/AGENTS.md
.henia/build/codex/skills/release-notes/reference/style.md
.henia/build/codex/skills/release-notes/SKILL.md
$ sed -n '/^# /,$p' .henia/build/claude/skills/release-notes/SKILL.md
# Release notes

Write for maintainers. Group the merged pull requests under these headings:

- Added
- Fixed

<warning>
Leave out internal refactors.
</warning>

See the [style notes](reference/style.md).
$ cat .henia/build/codex/AGENTS.md
# Agents

See [the notes](skills/release-notes/SKILL.md).
```

Claude gets its own audience and XML tags; Codex keeps the skill's defaults
and the directive as written, and gets an `AGENTS.md` with its links fixed up.
`warning` is a [component](components.md) that the harness renders.

## Values

A skill body fills in the skill's values with
[minijinja](https://docs.rs/minijinja), a Jinja2 dialect: `{{ value }}`
interpolation, `{% if %}` and `{% for %}` blocks, and filters. The values come
from three layers, later ones winning:

1. the skill's frontmatter;
2. its `henia.variables`;
3. the harness's `[harness.<name>.variables]`, which take strings only.

```markdown
Ask the {{ team }} team.{% if oncall %} On call: {{ oncall }}.{% endif %}
```

A value another skill or harness sets but this one does not is absent: it
prints nothing, and `if` treats it as false. Any other name is undefined:
rendering it fails with `invalid-template`, and `henia lint` reports it even
inside a branch that never runs. Code spans and code blocks stay
literal. Strings nested in the frontmatter are templated too.

Values fill in text; shared structure comes from
[components](components.md), which a skill calls as directives.

## Directives

Every directive in a skill is a [component](components.md): declared in
`.henia/components/`, checked against its declaration, and expanded before the
skill renders. An undeclared directive fails the build. A component declared
`render: keep`, such as `warning` above, stays a directive, and `directives`
sets how a harness renders it, whatever its vendor:

| Value | Output |
| --- | --- |
| `keep` | the directive as written, with spacing and attributes normalized; the default |
| `xml` | an XML tag per directive; ordinary Markdown stays as it is |
| `markdown` or `md` | the directive's name and attributes in bold, then its content |

The harness's profile sets the default: `xml` for `claude` and
`claude-upload`, `keep` for the other bundled profiles. Any harness can take any
of the three. Directive syntax in code and escaped colons pass through
unchanged.

## References

A reference names a skill, command, agent, tool or file, and each harness
renders it in its own syntax. It is a builtin directive, written long or as
sugar, a colon followed by the kind's sigil:

| Kind | Directive | Sugar |
| --- | --- | --- |
| skill | `:skill[git]`, `:skill[git]{anchor="commits"}` | `:$git`, `:$git#commits`, `:$tropos:git` |
| command | `:command[plan]` | `:/plan` |
| agent | `:agent[reviewer]` | `:@reviewer` |
| tool | `:tool[bash]` | `:!bash` |
| file | `:file[reference/style.md]` | `:#reference/style.md` |

Both forms parse to the same directive. Sugar needs a word boundary before the
colon, so `ratio:$5` stays text, and code spans and code blocks stay literal.

```sh
mkdir -p skills/commit skills/ship
cat > skills/commit/SKILL.md <<'EOF'
---
name: commit
description: Write a commit message.
---

# Commit

One logical change per commit.
EOF
cat > skills/ship/SKILL.md <<'EOF'
---
name: ship
description: Ship the branch.
---

# Ship

Commit with :$commit, check the diff with :!bash, then follow :$deploy.
EOF
cat >> henia.toml <<'EOF'

[harness.codex.tools]
bash = "shell"
EOF
```

```console
$ henia build
Built 6 artifact(s) in .henia/build
$ tail -1 .henia/build/claude/skills/ship/SKILL.md
Commit with `/commit`, check the diff with `Bash`, then follow deploy.
$ tail -1 .henia/build/codex/skills/ship/SKILL.md
Commit with `$commit`, check the diff with `shell`, then follow deploy.
$ henia lint skills
skills/ship/SKILL.md:8:64: warning [missing-reference] claude: skill reference "deploy" is absent from scanned artifacts
skills/ship/SKILL.md:8:65: warning [missing-reference] codex: skill reference "deploy" is absent from scanned artifacts
```

`[harness.<name>.references]` sets the format of each kind, a minijinja
template over `name`, `anchor`, `kind` and `raw`, the reference as written:

```toml
[harness.pi.references]
skill = "/skill:{{ name }}"
```

A skill reference keeps the harness's format when the harness projects that
skill and lets the model invoke it; otherwise it renders as the
`henia show <skill>` command that reads it. A tool renders as the
harness's name for it from `[harness.<name>.tools]`. A reference that names
nothing renders as its label, here `deploy`, and `missing-reference` reports
it: the build succeeds and `henia lint --strict` fails.

Backticked sigils from earlier releases, such as `` `$git` `` and
`` `!bash` ``, still resolve. `henia lint` reports each one as
`deprecated-reference`, and `henia fmt --references` rewrites them as sugar, or
as the long form where sugar would read back differently; see
[Formatting](components.md#formatting).

## Harnesses

Without a `[harness]` table, a build writes all eleven bundled profiles.
Declaring harnesses selects only those, and `--harness claude,codex` narrows
the selection further. A harness named after a bundled profile inherits its
bundled settings, `profile` among them.

| Profile | Writes |
| --- | --- |
| `claude` | `claude/skills/<name>/SKILL.md` |
| `codex` | `codex/skills/<name>/SKILL.md`, plus `agents/openai.yaml` |
| `opencode` | `opencode/skills/<name>/SKILL.md` |
| `gemini` | `gemini/skills/<name>/SKILL.md` |
| `github` | `github/skills/<name>/SKILL.md` |
| `cursor` | `cursor/skills/<name>/SKILL.md` |
| `chatgpt` | `chatgpt/skills/<name>/SKILL.md` |
| `claude-upload` | `claude-upload/skills/<name>/SKILL.md` |
| `agentskills` | `agentskills/skills/<name>/SKILL.md` |
| `pi` | `pi/skills/<name>/SKILL.md` |
| `omp` | `omp/skills/<name>/SKILL.md` |

A profile maps frontmatter keys, values and types, drops what the vendor does
not support with a warning, and writes sidecar files. `strict = true` turns
those warnings into errors. Upload profiles only stage directories; Henia
uploads nothing and builds no ZIPs.
[Vendor profiles](vendor-profiles.md) covers custom profiles, and
[vendor contracts](vendor-research.md) the formats behind them.

Harnesses build skills. `artifacts = ["skills", "commands", "agents", "config"]`,
per harness or at the top level, selects the types; a later henia.toml layer
replaces the list. Each document type takes its own `layout` and `frontmatter`,
and skills and agents their own `profile`; commands render without one:

```toml
[harness.claude.agents]
profile = "claude-agent"
layout = "flat"
```

The `claude-agent` profile lives at `.henia/harnesses/claude-agent/transform.toml`.
`[harness.<name>.frontmatter]` renames keys with `rename` and maps values with
`values`, per harness or per artifact type.

`config` renders the harness's configuration files, such as Codex's
`config.toml` or Claude Code's `settings.json` and `.mcp.json`, from `[shared]`
and `[harness.<name>.config]`, with defaults the harness may change from
`[harness.<name>.default_config]`. The harness decides its config files and
built-in commands and agents: they come from its preset's profile, with the
user and project profile layers of that name, while `profile` picks only the
transform of its documents and the default `directives`. So `pi` and `omp`
sharing one profile still write `~/.pi/agent/settings.json` and
`~/.omp/agent/config.yml`. Unrelated to `[lint.config]`, which
configures lint rules. [Harness configuration](vendor-profiles.md#harness-configuration)
covers both tables.

## Extra files

`[harness.<name>.files]` copies support documents into a harness tree, as
with `AGENTS.md` above. The source resolves inside the input directory and the
destination inside the harness root. A source a package offers in its
`[package] files` is named with the package:

```toml
[harness.claude.files]
"CLAUDE.md" = { package = "tropos", source = "instructions/AGENTS.md" }
```

A project build sources a package's file only from the project's dependencies,
`henia install --global` only from the global packages. A file the package
does not offer fails the build, and so does an offered file whose real path,
through a symlink, leaves the offered file or directory or the package. The
files the user
config.toml lists belong to the user's harness homes: `henia install --global`
resolves a plain source in the user config directory, `$HENIA_CONFIG_DIR` or
else `~/.config/henia/`, and project builds never read them. Markdown sources render their references
in the harness's syntax and resolve their directives first; `replace` then
applies literal replacements, all at once. Other sources copy verbatim apart
from `replace`.

Nothing preloads a harness file at runtime, so its directives resolve when it
is built. A `:slot[…]` renders as in `henia show`: the list of providers, or
with `{.inline}` their content. `:contents[<skill>]` and `:related[<skill>]`
render the named skill's sections and its related skills. Providers resolve
over the library of whoever builds, as `henia slots` does, with the `[slots]`
of the project's `henia.toml`, or of the user `config.toml` for
`henia install --global`.
A slot without a provider renders nothing:

```md
Before repository work, orient:

:slot[code.orientation]{.inline}
```

## Output

Build writes `<output>/<harness>/...`. The output defaults to `.henia/build`:

```toml
[build]
output = "dist/skills"
```

A relative `output` in a config file resolves against that file;
`--output` resolves against the current directory and wins.

`henia install` writes the same trees into the project's harness directories;
see [Installing](runtime.md#installing).

With `clean = true`, or `--clean`, the output directory belongs to Henia. A
build writes everything into a temporary sibling and swaps it in only when
every write succeeds, so removed skills disappear and a failed build leaves the
last good tree. That holds when `--harness` narrows the build too: the other
harness trees go.

```console
$ henia build --harness codex --output out
Built 3 artifact(s) in out
$ find out -type f | sort
out/codex/AGENTS.md
out/codex/skills/commit/SKILL.md
out/codex/skills/release-notes/reference/style.md
out/codex/skills/release-notes/SKILL.md
out/codex/skills/ship/SKILL.md
```

Every transformation and every output path is checked before anything is
written. Two artifacts claiming one path, or a source sidecar and a generated
one, fail the build. Writes never follow a symlink out of the harness root.
Resources copy verbatim and keep their executable bit; a symlinked resource is
an error.

## Dependencies

A project with skill package dependencies builds them with its own skills,
every package under the project's harness tables: their skill modes,
`variables`, `tools`, `references`, `strict`, profiles and files. A
dependency's `[harness.*]`, `[slots]`, `[dependencies]`, `[shared]` and
`henia.local.toml` stay its own, read only when the package is itself the
project. Each package's documents expand with its own `.henia/components/` over
the user's [components](components.md#declaring), whether or not it has a
`henia.toml`; the project's components apply to its own documents only.

A skill, command or agent the project's harness table lists in `static`,
`hybrid` or `dynamic` takes that mode, whichever package it comes from; the
rest take the table's `default`. This table builds the dependency `impeccable`
static and every other skill dynamic:

```toml
[harness.claude.skills]
static = ["impeccable"]
```

### Package manifest

A package offers its consumers only what its `[package]` section declares:

```toml
[package]
artifacts = ["skills", "agents"]
profiles = ["pi-omp"]
files = ["instructions/AGENTS.md", "templates/"]
lint = true
requires = ["loqui"]
fills = ["review.lenses"]

[package.slots."implement.approach"]
provide = ["ponytail:ponytail"]
```

| Key | Offers |
|---|---|
| `artifacts` | the artifact directories consumers load; default `skills`, `commands` and `agents` |
| `profiles` | the `.henia/harnesses/` profiles consumers name `<package>:<profile>`; default none; a preset's name is not offerable |
| `files` | package-relative files consumers source as `{ package, source }`; a trailing `/` offers a directory; default none |
| `lint` | whether the `.henia/lint/` modules join consumers' lint, named after the package; default true |
| `requires` | the `[dependencies]` entries consumers sync with the package; a consumer's own declaration of a name wins |
| `fills` | the slots its skills fill that its consumers declare; `henia lint` takes them and their sub-slots as declared |
| `[package.slots."<slot>"]` | `provide` entries, as `[slots]` gives them for the project |

A missing `[package]` equals an empty one, so a package without a `henia.toml`
keeps offering its skills, commands, agents and lint modules.

A consumer names an offered profile `<package>:<profile>` in
`[harness.<name>]` and in its `skills`, `agents` and `commands` tables. An
unqualified name resolves through the bundled, user and project profiles
only, never a package's:

```toml
[harness.pi]
profile = "tropos:pi-omp"
```

In the package's own repository, `henia lint` checks the manifest: each
offered file and profile exists, each `requires` entry is a `[dependencies]`
entry, and no offered profile declares `[config]` or takes a preset's name.

## Configuration

Henia merges the bundled defaults with one config. A project workflow, such as
`build`, `install`, `lint` or `show`, reads the project's `henia.toml` and its
`henia.local.toml`; `henia install --global` reads the user
`~/.config/henia/config.toml` and its `.local`. The two never layer: user
harness tables, files and `config` reach only the user's harness homes, and
the project's only the project's directories. `HENIA_CONFIG_DIR` replaces
`~/.config/henia/` as the directory of the user config.toml, its `.local`,
components and profiles; user components and profiles serve project builds as
well, unless the project sets
[`isolation = true`](runtime.md#isolation). A dependency's `henia.toml` contributes only its `[package]`. Tables merge recursively, scalars override (`false` included), and arrays
concatenate, except under `artifacts`, `[shared]` and
`[harness.<name>.config]`, where a later array replaces an earlier one. The
native arrays a profile's config file lists in `extend`, such as each event
under Claude's `hooks`, keep the earlier items and add the later ones not
already present. Unknown keys are errors.

`henia build` without a source builds `.henia/` when it holds `skills`,
`commands` or `agents` and the current directory does not, else the current
directory. `henia build <source>` reads `<source>/henia.toml` when it exists,
else `./henia.toml`; a source named `.henia` reads its project's. `--config`
always wins. Relative paths in a project config resolve against its directory.
`--output`, `--clean` and `--harness` override the config.

To build from a [Phora](https://github.com/srnnkls/phora) hook and deploy the
result, see [Phora integration](phora.md).
