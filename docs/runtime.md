# Skill runtime

A harness lists a few entry skills, compiled for it. Henia serves every other
skill from a library when an agent asks for it, rendered for that agent.

In the project from [Getting started](../README.md#getting-started), which
added Loqui:

```console
$ henia ls | cut -f1,2
loqui	dependency

$ henia show loqui.languages

## Resources

Read one with `henia show <address>`:

- `loqui.languages.bash` (3 files): Bash Guide
- `loqui.languages.elisp` (12 files): Emacs Lisp Style Guide
- `loqui.languages.go` (10 files): Go Style Guide
- `loqui.languages.python` (10 files): Python Style Guide
- `loqui.languages.rust` (14 files): Rust Style Guide
- `loqui.languages.zig` (8 files): Zig Style Guide
```

| Term | Meaning |
|---|---|
| *library* | the installed skill packages, as authored |
| *skill package* | one tree of `skills/` plus the `henia.toml` that renders them |
| *static skill* | compiled by `henia build` into one harness's skill tree |
| *dynamic skill* | not built for that harness; read with `henia show` |
| *hybrid skill* | a short head in the harness, the rest read with `henia show` |

A package's `henia.toml` decides per harness which skills are static, dynamic
or hybrid. The skill itself never does.

## Library

A project keeps its own package in `.henia/`. The `changelog` skill above is
one file:

```bash
mkdir -p .henia/skills/changelog
cat > .henia/skills/changelog/SKILL.md <<'EOF'
---
name: changelog
description: Draft release notes from the commits since the last tag.
---

# Changelog

Last tag: !`git describe --tags --abbrev=0`

Group the commits by type, and quote code as :$loqui asks.
EOF
```

````console
$ git add .henia && git commit -qm 'Add changelog skill' && git tag v0.3.0
$ henia show changelog
# Changelog

Last tag:
```text
$ git describe --tags --abbrev=0
v0.3.0
```

Group the commits by type, and quote code as `henia show loqui` asks.
````

The full layout:

```
.henia/
  .gitignore     # written by Henia; tracks only the entries below
  henia.toml     # or henia.toml at the repository root, not both
  henia.lock
  skills/
  harnesses/
  lint/
  components/
  build/  cache/  state/    # ignored
```

A skill package is a project used as a dependency: a folder holding `skills/`,
its own `henia.toml` and, optionally, lint modules in `.henia/lint/`.

A skill's full name is `<package>:<name>`, and the project's own package is
`project`. A bare name resolves to the project's skill, else a dependency's,
else a global one. Two packages of the same rank that define one name make it
ambiguous, and Henia asks for the qualified name. Same-named skills never
replace each other silently. `<skill>#<section>` addresses a heading anchor,
as in `henia show 'loqui:loqui#principles'`. Quote it in a shell: zsh treats `#` as
a glob operator. Every address Henia prints comes quoted when it needs it.

An address names its kind explicitly or by the sigil a reference uses:

| Explicit | Sugar |
|---|---|
| `skill:[package:]name[/path \| .module][#anchor]` | `name…`, `$name…` |
| `agent:[package:]name[#anchor]` | `@name…` |
| `command:[package:]name[#anchor]` | `/name…` |

`skill`, `agent` and `command` are reserved, so no package takes those names.
`henia show` serves skills; `::include` reaches every kind.

A dependency hides a global package of the same name, so a project that pins
its own Loqui reads only that one.

`henia build` compiles the project's skills, from `.henia/skills/`, together
with its dependencies', every package under the project's harness tables; see
[Building](build.md#dependencies). `henia show` renders every package's skills
through the project's table for the caller, never the package's own.
`henia lint` lints the project's own files and resolves references against its
dependencies, whose `.henia/lint/` modules join the rule set unless their
`[package] lint` is false.

Runtime commands take `--project DIR` to read another project's library, and
`--package DIR` to add a package for one command.

### Isolation

A project that must read the same for everyone sets `isolation` above every
table of its `henia.toml`:

```toml
isolation = true
```

Every command that reads the project then leaves out what the user installed
or configured:

| Left out | Kept |
|---|---|
| the global packages, their skills, slots and profiles | the project's own package and its dependencies |
| `components/`, `harnesses/` and `lint/` in the user config directory | the project's `.henia/` |
| `[resources]` in the user `config.toml` | `[preload]` there: no project lifts the user's limits on what runs |

A skill the project took from a global package becomes a missing reference.
Declare its package under `[dependencies]`.

`henia.local.toml` overrides the setting on one machine, and a user
`config.toml` that sets it is an error. A dependency's setting has no effect.
`--package DIR` still adds its package, and `--global` commands read the global
packages as before.

### Launching a harness

A harness loads its own global directory, such as `~/.claude`, whatever the
project's files say. In an isolated project, start it through Henia:

```console
$ henia run claude -- --model opus
```

What follows `--` goes to the harness, which takes over the terminal and the
exit status. Henia isolates `claude`, `codex`, `pi`, `omp`, `opencode`,
`gemini` and `github` (Copilot CLI), and refuses `cursor` in an isolated
project. A project that is not isolated launches any of them unchanged, and so
does an isolated one for a harness it opts out:

```toml
isolation = true

[harness.cursor]
isolation = false
```

An isolated harness gives up the user's settings, permission rules, hooks,
plugins, extensions, skills, agents, commands and MCP servers, and the
instructions in the directories above the project. Settings an administrator
manages still apply.

Claude keeps its directory, and with it the login and the session history.
Every other harness gets a directory of its own for the project, below
`$XDG_STATE_HOME/henia/isolation/`. It lasts, so preferences and sessions made
there stay, but the harness asks once more whether to trust the project.

| Harness | Login | Note |
|---|---|---|
| `claude` | kept | an `apiKeyHelper` or `env` in the user's settings goes; set the variables in the shell. The claude.ai connectors and the `.mcp.json` servers above the project go too. |
| `codex` | shared through `auth.json` | a login in the system keyring has to be repeated |
| `pi` | shared through `auth.json` | with instructions above the project, Pi gets the project's from Henia, as they are at launch |
| `omp` | shared through `agent.db` | of the project's `.agents/`, only the skills load |
| `opencode` | kept | |
| `gemini` | shared through its login files and `~/.gemini/.env` | a `.env` above the project still loads |
| `github` | has to be repeated, unless the system keyring holds it | |

A login made inside an isolated project, where none was shared, stays there.

- Your global hooks, guards among them, do not run. Henia names those it finds
  on stderr before the launch; `HENIA_NO_HOOKS_WARNING=1` hides the warning.
- Henia passes Claude its own `--settings` and merges one after `--` into it.
  `--setting-sources` for Claude and `--profile` for Oh My Pi are errors after
  `--`, since they would undo the isolation.
- A harness started without `henia run`, also by an agent, is not isolated.

An editor, a script or direnv may have to start the harness itself. Variables
alone isolate `omp`, `opencode`, `gemini` and `github`, and `henia env` prints
them:

```console
$ eval "$(henia env gemini)"
```

It fails for `claude`, `codex` and `pi`, which need arguments too, and prints
nothing for a project that is not isolated. The variables belong to one project
as it is at that moment, so evaluate them in a subshell or a project's
`.envrc`. Those of `omp` also move `pi`, which reads the same one.

## Dependencies

```
henia add <name> (--repo OWNER/REPO [--host HOST] | --git URL | --path DIR) [--branch B | --tag T | --rev R] [--root DIR] [--skill S]... [--transitive] [--global] [--no-sync]
henia rm <name> [--global] [--no-install]
henia sync [--global] [--no-install]
henia update [--global] [--no-install]
```

`henia add` records the package in `henia.toml` and fetches it. `--no-sync`
only records it.

```toml
[dependencies.gestalt]
host = "github"        # optional; github when omitted
repo = "srnnkls/gestalt"
branch = "main"
skills = ["gestalt"]   # optional; every skill when omitted
```

A package comes from exactly one of `repo`, `git` and `path`. `repo` names it
on a forge, `host` picks the forge (`github`, `gitlab`, `codeberg`, `sr.ht`
or `bitbucket`), and Phora resolves the remote. `git` takes any Git URL, and
`path` a local directory. `--repo` reads the shorthands `phora add` does:
`srnnkls/gestalt`, `gitlab:group/repo` or `codeberg.org/me/skills`. Segments
past owner/repo name the package `root`. It records `host` and `repo`, never
an expanded URL. Switching a package between `git` and `repo` for the same
repository keeps its locked commit.

`transitive = true` (`--transitive`) hands Phora a package that is itself a
Phora project: Phora deploys what that package's `phora.toml` publishes, its
own Phora dependencies included. Such a package takes no `root` or `skills`.

`sync` fetches the declared packages at their locked commits, along with the
packages they declare, and places the [package resources](#package-resources)
their skills declare. `update` moves them to the latest commits. `build` and
`lint` sync first when a declared package is missing.

[Phora](https://github.com/srnnkls/phora) does the fetching, from a
`phora.toml` that Henia generates under `$XDG_STATE_HOME/henia/packages/<store>/`.
Henia runs `HENIA_PHORA` when it is set, else a `phora` 0.5.0 or newer on PATH,
else the Phora release it pins. That release downloads once into
`$XDG_CACHE_HOME/henia/tools/` and is checked against a SHA-256 built into
Henia, for macOS and Linux. Phora's lock is `henia.lock`, next to
`henia.toml`; commit it.

`henia.local.toml` sits next to `henia.toml`, stays out of version control, and
layers local settings over it. Its `[dependencies]` entries replace the
declared ones by name. `link = true` deploys a `path` dependency live, so edits
to the checkout show without another sync:

```toml
# henia.local.toml
[dependencies.loqui]
path = "~/projects/loqui"
link = true
```

While a local entry is active, its lock goes to `henia.local.lock` and
`henia.lock` keeps the declared revision for everyone else. Ignore both local
files in Git.

Packages live in a store under `$XDG_DATA_HOME/henia/packages/<store>/<name>/`.
`<store>` is `lock-<digest>`, a hash of the declared dependencies and both
locks, so every checkout on one lock shares a store, and a checkout that
switches locks syncs into another store instead of rewriting the shared one.
An `update` resolves the new lock in a store of its own, discarded afterwards.
A project without dependencies, or with a `path` dependency, keeps a store of
its own named after the project directory plus a hash of its path. Henia
removes the stores nothing has read or synced for 30 days. `--global` uses the user
`config.toml` and writes its `henia.lock` in the user config directory, and
installs into `$XDG_DATA_HOME/henia/packages/global/`, which every project
reads. The user config directory is `$HENIA_CONFIG_DIR`, else
`$XDG_CONFIG_HOME/henia/`. Unset `XDG_*` variables fall back to the platform's
directories: `~/.config`, `~/.local/share` and `~/.local/state` on Linux,
`~/Library/Application Support` on macOS.

## Installing

`henia install` writes the project build into the harness directories under the
project root. It installs what `henia build` produces for the project, its own
skills and its dependencies', static skills, hybrid heads, agents, catalog
skills and harness files, each harness into its project directory:

| Harness | Directory |
|---|---|
| `claude` | `.claude` |
| `codex` | `.codex` |
| `pi` | `.pi` |
| `omp` | `.omp` |
| `opencode` | `.opencode` |
| `gemini` | `.gemini` |
| `cursor` | `.cursor` |
| `github` | `.github` |
| `agentskills` | `.agents` |

A harness without a directory there, such as `chatgpt`, installs only where the
project `henia.toml` names a path. `[install.<harness>]` there moves a
directory, relative to the project root, or turns a harness off, which removes
what Henia installed for it. A path that is absolute, starts with `~/`, or
leaves the project through `..` or a symlink fails the install, naming the
harness and the path:

```toml
[install.codex]
path = ".henia/codex"

[install.gemini]
enabled = false
```

Henia records what it wrote in `.henia/state/install/<harness>.json`, and the
config values it owns in `<harness>.meros.json` beside it, so every worktree
keeps its own record. Outside a project, `henia install` fails;
`--global` installs the global packages instead:

```console
$ henia add loqui --global --repo srnnkls/loqui
Synced 1 package(s) into ~/.local/share/henia/packages/global: loqui
Installed 96 file(s) for claude into ~/.claude
```

There each harness gets its static skills, hybrid heads, agents and harness
files, every global package rendered under the user `config.toml`'s harness
table; a package's own `[harness.*]` never reaches it. Harness files source
`{ package, source }` from the global packages, and their directives render
under the same table, variables and `[slots]`. Henia installs the
harnesses the user `config.toml` names, else the presets, whose home exists on
this machine:

| Harness | Home |
|---|---|
| `claude` | `$CLAUDE_CONFIG_DIR`, else `~/.claude` |
| `codex` | `$CODEX_HOME`, else `~/.codex` |
| `pi` | `~/.pi/agent` |
| `omp` | `~/.omp/agent` |

The user `config.toml` moves a home, adds a harness Henia knows no home for, or
turns one off, with the same `[install.<harness>]` keys:

```toml
[install.codex]
path = "~/work/codex"

[install.omp]
enabled = false
```

Every global harness also gets Henia's own `henia` skill. It explains how to
read the library through `henia show`, `ls` and `query`, then lists the dynamic
skills of all installed packages, and it takes the place of the packages'
catalog skills. To keep each package's catalog:

```toml
install_henia_skill = false
```

Henia records a global install in `$XDG_STATE_HOME/henia/install/<harness>.json`.

`--harness claude,codex` narrows either install. `henia sync`, `update`, `add`
and `rm` install afterwards, the project or, with `--global`, the global
packages, so a harness copy and the library it reads come from the same
`henia.lock`; `--no-install` skips it. In a project without `[install]` tables,
a harness that fails to install afterwards is reported without failing the
sync.

Henia removes files a previous install wrote that the build no longer produces.
It never writes through a symlink, neither a file nor a directory, and it
leaves alone any file it did not write or that was edited since:

```console
$ echo '# mine' >> ~/.claude/skills/loqui/SKILL.md
$ henia install --global
Error: install claude: claude: not installed by henia or edited since: ~/.claude/skills/loqui/SKILL.md; edit the Henia config to match, move the files away, or pass --force
```

## Reading skills

```
henia ls [--json]
henia show <skill>[.<module>…][#section] [--head | --toc] [--harness NAME]
henia query '<pattern>...' [--path P]... [--text | --json | --count] [--sort KEY] [--limit N] [--canonical] [--model M]
henia context <skill>
henia preload --skill <skill> [--exit-code] -- <command>
```

`ls` prints the catalog: name, tier and description. `--json` adds each
skill's package, path, digest and sections.

`show` prints a skill or one section, rendered for the caller through its
package's `henia.toml`, so the same skill reads differently in two harnesses.
A reference to a skill the harness projects and lets the model invoke keeps
that harness's syntax, the format its `[harness.<name>.references]` sets, such
as `/{{ name }}` for Claude Code. Every other reference renders as `henia show <skill>`, including projected skills
with `auto_invoke: false`:

```console
$ henia show changelog --harness none | tail -1
Group the commits by type, and quote code as `henia show loqui` asks.
```

The caller is, in order:

1. `--harness`;
2. `HENIA_HARNESS`, where `none` renders neutrally;
3. the nearest agent among Henia's ancestor processes;
4. the `AI_AGENT` prefix (`claude-code` is `claude`), then `CODEX_THREAD_ID` or
   `CLAUDECODE`.

Environment markers come last because outer agents leak them into nested ones,
and Codex does not set `AI_AGENT`. Without a caller, rendering is neutral.
Output over the budget prints the sections instead, each readable on its own.

`query` matches S-expression patterns against every skill and its resources,
and prints each capture with an address `show` reads. See
[henia query](query.md).

`context` prints a skill's runtime context for a preload: the providers of the
[slots](slots.md) it applies and the sections of the library skills it
references. It never repeats the skill's own text:

```console
$ henia context changelog | head -4
Skill loqui: Access language-specific coding guidelines from loqui. Use when implementing code and needing patterns, style guidance, or best practices for Python, Go, Rust, Zig, Bash, or Emacs Lisp.
- Loqui: `henia show 'loqui#loqui'`
  - Location: `henia show 'loqui#location'`
  - Languages: `henia show 'loqui#languages'`
```

Renders are cached by content under `$XDG_CACHE_HOME/henia/render`; preload
output never is. `show` and `context` print problems as text and exit 0, so
a preload never aborts; [Exit codes](#exit-codes) lists the other commands.

## Resources

Files next to a skill's `SKILL.md` are its resources, addressed like modules in
a programming language. The skill is the root, directories are namespaces, and
Markdown files are modules without the extension:

| Address | Reads |
|---|---|
| `loqui` | the skill |
| `loqui.languages.rust` | the list of `languages/rust/` |
| `loqui.languages.rust.errors` | `languages/rust/errors.md`, without frontmatter |
| `loqui.languages.rust.errors#expected-failures-and-context` | one section of it |
| `loqui:loqui.languages.rust.errors` | the same, from the `loqui` package |

A Markdown resource may carry frontmatter with a `description`; otherwise its
first heading describes it. `henia show <skill>` ends with the skill's
resources and their descriptions. Large skills list directories with file
counts, each readable the same way.

A name that is both a file and a directory, such as `reference.md` beside
`reference/`, is ambiguous and reported. Files that are not modules, such as
scripts or names with dots, are read by path, which reads any file:
`henia show loqui/languages/rust/README.md`.

To turn the list off, set `resources.disclosure = false` under `[resources]` in
the user `config.toml`, a project `henia.toml`, or under `henia:` in one skill's frontmatter.

### Package resources

A skill can take resources from elsewhere in its package, the directory that
holds `skills/`. `henia.resources.package` maps a path inside the skill to a
path in the package; a trailing slash marks a directory, on both sides or
neither:

```yaml
---
name: loqui
henia:
  resources:
    package:
      languages/: languages/
      principles.md: shared/principles.md
---
```

Each one is a resource of the skill wherever the skill is deployed. `sync`
places `languages/` of the package at `skills/loqui/languages/` in the store,
even under a `skills` list, and nowhere else. `build` copies it into static
output, and `henia show loqui.languages.python.README`, slot `path` offers and
links from `SKILL.md` such as `languages/python/README.md` resolve against that
layout. In the package's own checkout those links point at files that are not
there; `lint` checks them against the package path they deploy from.

To work on the package with the deployed layout in place, set this in its
committed `henia.toml`, or in that checkout's `henia.local.toml` to flip it on
one machine; the user `config.toml` does not set it:

```toml
[resources]
link = true
```

`henia sync` in that checkout then links each declared resource into its skill,
`skills/loqui/languages -> ../../languages`, and lists the links in the
repository's `.git/info/exclude`. Without the setting, or once it is removed,
sync removes the links it made. A resource read through such a link stays
inside the skill; any other link out of a skill is still refused.

## Preloads

A skill embeds commands with Claude Code's preload syntax: `` !`cmd` `` inline,
or a fenced block whose info string is `!`:

````markdown
Branch: !`git --no-optional-locks branch --show-current`

```!
gh pr list --limit 5
```
````

`henia show` runs each preload in the project directory and prints the command
above its output, as for `changelog` [above](#library). Code spans and blocks
that only show the syntax never run. An inline preload's `!` must start a line
or follow whitespace, as in Claude Code.

A preload can run a script the skill ships. When its first word is a relative
path to a file in the skill's directory, Henia runs that file, still in the
project directory, so the same preload works in every harness:

```markdown
!`scripts/pr-context $ARGUMENTS`
```

A path that leaves the skill's directory, through `..` or a symlink, is
refused. A path that names no file there runs as written, relative to the
project.

Preloads have no side effects, and Henia enforces that itself:

- A sandbox denies file writes: `sandbox-exec` on macOS, Landlock or else
  `bwrap` on Linux. Reads and network stay open. Without a working sandbox,
  preloads do not run, unless the user's own `config.toml` sets
  `unsandboxed = "run"`.
- Every preload has a timeout.
- Commands that change state the sandbox cannot see are refused before they
  run: `git push`, `gh pr merge`, non-GET/POST HTTP methods in `curl`, `wget`
  and `gh api`, GraphQL mutations, package installs, `ssh`, `kill`, `docker`,
  redirection into files, and more. So are commands Henia cannot inspect, such
  as a shell fed by a pipe or a non-literal command name.

A refusal prints in place of the output. Given a skill that tries both:

```bash
mkdir -p .henia/skills/ship
cat > .henia/skills/ship/SKILL.md <<'EOF'
---
name: ship
description: Merge the release PR.
---

# Ship

!`gh pr merge 12`

!`echo hi > notes.txt`
EOF
```

````console
$ henia show ship
# Ship

```text
$ gh pr merge 12
henia: blocked by henia/gh: gh pr merge changes GitHub state
```

```text
$ echo hi > notes.txt
henia: blocked by henia/redirect: redirects output into notes.txt
```
````

Use read-only forms of commands that write as a side effect, such as
`git --no-optional-locks status`.

The user `config.toml` or a project `henia.toml` tunes the limits and adds refusals. Nothing
removes a built-in one:

```toml
[preload]
timeout = "10s"      # per preload
output = 8000

[[preload.refuse]]
command = "kubectl"
subcommands = ["apply", "delete"]

[[preload.refuse]]
pattern = "api\\.example\\.com/admin"
reason = "admin endpoints change state"
```

Projected skills keep the same guarantees. `henia build` rewrites each preload
to `henia preload --skill <skill> -- '<command>'`, which runs only commands that
skill declares:

````console
$ henia preload --skill changelog -- 'git push'
```text
$ git push
henia: blocked by henia/not-a-preload: changelog declares no such preload
```
````

`henia preload` prints the outcome and exits 0 whatever it is, so a refused
preload never aborts the skill; `--exit-code` exits 1 when the preload is
refused, fails or is blocked.

Henia's own read commands stay as they are, with no wrapper:
`henia slots --markdown|--inline …`, `henia show <skill> --head|--toc` and
`henia context <skill>`. They are what `:slot[…]`, `:contents[]`, `:related[]`
and a hybrid head render to.

Claude runs preloads natively in `!` syntax, and the build adds the matching
`Bash(henia preload *)`, `Bash(henia slots *)`, `Bash(henia show *)` or
`Bash(henia context *)` to a declared `allowed-tools`. Harnesses without native
preloads get a run-first line instead, or "the output of" a command that sits
inside a sentence. `henia show` resolves all three cases itself.

macOS cannot nest one sandbox inside another, so Henia's sandbox cannot start
inside Codex's. Let Codex run Henia's commands outside its sandbox, and Henia
sandboxes each preload itself:

```
# ~/.codex/rules/henia.rules
prefix_rule(pattern=["henia", "show"], decision="allow")
prefix_rule(pattern=["henia", "slots"], decision="allow")
prefix_rule(pattern=["henia", "context"], decision="allow")
prefix_rule(pattern=["henia", "preload"], decision="allow")
```

The user `config.toml` can name a policy command that Henia asks after its own
check, so your own rules refuse more:

```toml
[preload]
policy = "gate check --caller henia"
policy_timeout = "10s"
```

The command is split into words like a shell would, without running a shell,
and reads `{command, skill, package, tier, caller, cwd}` as JSON on stdin. It
answers `{"decision": "allow" | "deny", "command", "rule", "reason"}`; a deny
prints as `blocked by gate/<rule>: <reason>`, and a rewritten command passes
Henia's check again. A policy that fails, times out or answers anything else
blocks the preload. Without `policy`, Henia asks no one. A project `henia.toml`
cannot set one.

## Skill modes

Each skill has a mode per harness:

| Mode | In the harness | In the library |
|---|---|---|
| `static` | the whole compiled skill | the whole skill |
| `dynamic` | nothing; the catalog skill lists it | the whole skill |
| `hybrid` | a head: frontmatter and its `:::head` blocks | the whole skill |

The package's `henia.toml` sets them:

```toml
[harness.claude.skills]
default = "dynamic"                 # static, dynamic or hybrid
hybrid = ["code", "implement"]
static = ["peer"]
dynamic = []
```

A skill is listed in at most one mode. Without `default`, listing `static` or
`hybrid` skills makes the rest dynamic, and listing none builds every skill
static. References to dynamic skills render as `henia show` commands.

### Hybrid skills

`:::head` blocks mark what a hybrid head carries upfront: routes, hard rules,
the context it preloads. Everything else stays in the library, and a skill read
in full keeps the blocks' content without the markers. A project `head`
[component](components.md#head) can render the blocks.

```bash
mkdir -p .henia/skills/release
cat > .henia/skills/release/SKILL.md <<'EOF'
---
name: release
description: Cut a release. Use when tagging a version or publishing notes.
---

# Release

:::head
## Routes

| Argument | Action |
|---|---|
| `notes` | Draft notes with :$changelog |
| `tag <version>` | Tag after the checks in [Checklist](#checklist) pass |
:::

## Checklist

1. CI is green on `main`.
2. The changelog entry is merged.
EOF
cat >> henia.toml <<'EOF'

[harness.claude.skills]
hybrid = ["release"]

[harness.codex.skills]
hybrid = ["release"]
EOF
henia build .henia --output build
```

The head renders from the library each time the skill is used, so it never
drifts from it. Claude Code runs commands when a skill loads, so its head is a
single preload:

```console
$ sed -n '/^---$/,$p' build/claude/skills/release/SKILL.md
---
allowed-tools: Bash(henia show *)
description: Cut a release. Use when tagging a version or publishing notes.
name: release
---

!`henia show release --head`
```

Elsewhere the head holds the rendered `:::head` blocks, then run-first lines
for `henia show <skill> --toc` and `henia context <skill>` unless the blocks
place them:

```console
$ sed -n '/^## Routes/,$p' build/codex/skills/release/SKILL.md
## Routes

| Argument | Action |
|---|---|
| `notes` | Draft notes with `henia show changelog` |
| `tag <version>` | Tag after the checks in Checklist (`henia show 'release#checklist'`) pass |

run first: `henia show release --toc`

run first: `henia context release`
```

`henia show <skill> --head` prints the `:::head` blocks, the skill's contents
as `henia show '<skill>#<section>'` commands, its resources and the contents of
the skills it references. `--toc` prints only the contents:

```console
$ henia show release --toc
Read the sections of release as the task needs them:

- Release: `henia show 'release#release'`
  - Routes: `henia show 'release#routes'`
  - Checklist: `henia show 'release#checklist'`
```

A skill places these lists itself with the `:contents[]` and `:related[]`
directives, and `--head` then appends neither. A skill name in the brackets,
as in `:contents[loqui:loqui]`, lists that skill instead:

```md
:::head
## Routes

…

Sections:

:contents[]
:::
```

Both report a harness copy that `henia install --global` wrote from an older
revision of the skill. A hybrid skill without `:::head` blocks is a launcher:
its head is the contents and related contents alone.

Relative links to a skill's resources and to other skills render as the
`henia show` commands that read them, wherever the files are not beside the
text: in heads, in `henia show` output, and in static skills that link into a
skill this harness serves dynamically. The `[Checklist](#checklist)` link above
became `henia show 'release#checklist'`. In the same way,
`[review](reference/review.md)` in `scope` becomes
``review (`henia show scope/reference/review.md`)``, and `../git/SKILL.md#slots`
becomes `henia show 'git#slots'`.

### Catalog

When a harness has dynamic skills, the build adds the `henia` catalog skill:
Henia's own skill, from `crates/henia/defaults/henia/SKILL.md`,
followed by each dynamic skill with its description. Set `catalog = false` in
`[harness.<name>.skills]` when the package's own instructions already describe
the runtime.

Harnesses truncate skill listings early, so keep about ten skills static or
hybrid per harness.

## Exit codes

Every command exits 0 on success and 2 on a usage error, a configuration
error or input it cannot read. Commands that report findings exit 1 for them:

| Command | 0 | 1 | 2 |
|---|---|---|---|
| every command | success | — | usage error, config error, unreadable input |
| `lint`, `lint test` | no findings, examples pass | findings, failing examples | as above |
| `fmt --check`, `slots --check` | clean | files to rewrite, unresolved slots | as above |
| `query` | rows or no rows | — | malformed query, unreadable path |
| `env` | the variables, none when not isolated | — | also a harness that variables do not isolate |
| `run` | the harness's own status | the harness's own status | also a harness it cannot isolate or start |
| `show`, `context` | every outcome, unknown skills included | — | usage errors only |
| `preload` | every outcome: run, refused, failed or blocked | refused, failed or blocked, only with `--exit-code` | usage errors only |

`lint` exits 1 for a finding of severity error, or for any finding under
`--strict`; warnings alone exit 0.
