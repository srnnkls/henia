# Command matrix: the henia.toml schema

Every table and key henia-go v0.1.0-alpha.37 (AD-17) reads from `henia.toml`,
with the package manifest and package-sourced harness files (HRS-037).
A file that sets each of them loads; a key outside them is a config error that
names its dotted path. `[shared]`, `[lint.config]` and a harness's `config`,
`default_config`, `statusline`, `variables`, `tools` and `references` are open
tables. Template strings are minijinja (AD-4); this schema sets none.

| Table | Keys |
|---|---|
| top level | `artifacts`, `install_henia_skill` |
| `[lint]` | `rules`, `config`, `disable`, `semantic` |
| `[[lint.rules]]` | `id`, `query`, `message`, `severity`, `at`, `related`, `params`, `data` |
| `[lint.semantic]` | `enabled`, `model`, `revision`, `model_path` |
| `[shared]` | any |
| `[build]` | `clean`, `output` |
| `[harness.<name>]` | `files`, `profile`, `strict`, `directives`, `layout`, `artifacts`, `frontmatter`, `variables`, `tools`, `references`, `skills`, `agents`, `commands`, `config`, `default_config`, `statusline` |
| `[harness.<name>.files."<path>"]` | `source`, `package`, `replace` |
| `[harness.<name>.frontmatter]`, `[harness.<name>.<kind>.frontmatter]` | `rename`, `values` |
| `[harness.<name>.<kind>]` for `skills`, `agents`, `commands` | `profile`, `layout`, `frontmatter`, `default`, `static`, `dynamic`, `hybrid`, `catalog` |
| `[preload]` | `timeout`, `policy`, `policy_timeout`, `output`, `unsandboxed`, `refuse` |
| `[[preload.refuse]]` | `command`, `subcommands`, `pattern`, `reason` |
| `[resources]` | `disclosure`, `link` |
| `[dependencies.<name>]` | `repo`, `host`, `git`, `path`, `branch`, `tag`, `rev`, `root`, `skills`, `link`, `transitive` |
| `[slots."<slot>"]`, or nested `[slots.<a>.<b>]` | `disable`, `provide` |
| `[install.<harness>]` | `path`, `enabled` |
| `[package]` | `artifacts`, `profiles`, `files`, `lint`, `requires` |
| `[package.slots."<slot>"]` | `provide` |

## Fixture

A project with two skills, one declaring two slots.

```scrut
$ T=$(pwd -P) && git init -q "$T/repo" && cd "$T/repo"
> henia() { env HENIA_HARNESS=none XDG_DATA_HOME="$T/data" XDG_CACHE_HOME="$T/cache" XDG_STATE_HOME="$T/state" XDG_CONFIG_HOME="$T/config" henia "$@"; }
> mkdir -p .henia/skills/tidy .henia/skills/spare
> printf -- '---\nname: tidy\ndescription: Tidy.\nhenia:\n  slots:\n    code.style:\n    review.criteria:\n---\n\n# Tidy\n' > .henia/skills/tidy/SKILL.md
> printf -- '---\nname: spare\ndescription: Spare.\n---\n\n# Spare\n' > .henia/skills/spare/SKILL.md
> echo staged
staged
```

## Every key

A `henia.toml` setting every key outside `[dependencies]` loads for `lint` and
`slots --check`; the files and profile its `[package]` offers exist.

```scrut
$ mkdir -p .henia/harnesses/mini docs && printf 'fields = ["name", "description"]\n' > .henia/harnesses/mini/transform.toml && printf '# Notes\n' > notes.md
> cat > henia.toml <<'TOML'
> artifacts = ["skills", "agents", "commands"]
> install_henia_skill = false
> 
> [lint]
> disable = ["unused-slot"]
> 
> [lint.config.large-skill]
> max-lines = 600
> 
> [lint.semantic]
> enabled = false
> model = "minishlab/potion-base-8M"
> revision = "main"
> 
> [[lint.rules]]
> id = "no-h6"
> query = "(heading :level 6) @h"
> message = "no sixth-level headings"
> severity = "warning"
> at = "@h"
> related = "@h"
> params = { level = 6 }
> data = { teams = ["docs"] }
> 
> [shared]
> owner = "docs"
> 
> [build]
> clean = true
> output = "out"
> 
> [preload]
> timeout = "5s"
> policy = "policy.rego"
> policy_timeout = "2s"
> output = 4000
> unsandboxed = "skip"
> 
> [[preload.refuse]]
> command = "gh"
> subcommands = ["pr", "create"]
> reason = "changes GitHub state"
> 
> [[preload.refuse]]
> pattern = "^curl "
> reason = "reaches the network"
> 
> [resources]
> disclosure = true
> link = false
> 
> [harness.claude]
> profile = "claude"
> strict = false
> directives = "xml"
> layout = "nested"
> artifacts = ["skills", "agents"]
> variables = { model_strong = "opus" }
> tools = { bash = "Bash" }
> references = { skill = "/skill" }
> config = { model = "opus" }
> default_config = { theme = "dark" }
> statusline = { command = "true" }
> 
> [harness.claude.files."CLAUDE.md"]
> source = "notes.md"
> replace = { "@team" = "docs" }
> 
> [harness.claude.frontmatter]
> rename = { description = "summary" }
> values = { model = { strong = "opus" } }
> 
> [harness.claude.skills]
> profile = "claude"
> layout = "nested"
> default = "static"
> static = ["tidy"]
> dynamic = ["other"]
> hybrid = ["routed"]
> catalog = true
> 
> [harness.claude.skills.frontmatter]
> rename = { name = "title" }
> 
> [harness.claude.agents]
> default = "dynamic"
> 
> [harness.claude.commands]
> layout = "flat"
> 
> [slots."code.style"]
> disable = ["project:spare"]
> provide = ["project:tidy"]
> 
> [slots.review.criteria]
> provide = ["project:tidy"]
> 
> [install.claude]
> path = ".claude"
> enabled = true
> 
> [package]
> artifacts = ["skills", "agents", "commands"]
> profiles = ["mini"]
> files = ["notes.md", "docs/"]
> lint = true
> requires = []
> 
> [package.slots."code.style"]
> provide = ["project:tidy"]
> TOML
> henia lint; echo "lint exit $?"; henia slots --check; echo "slots exit $?"
lint exit 0
slots exit 0
```

Dependency tables, and a harness file sourced from a dependency, load as well;
`lint` would fetch them, so `slots --check` reads them.

```scrut
$ cat >> henia.toml <<'TOML'
> [dependencies.forge]
> repo = "o/r"
> host = "github"
> branch = "main"
> root = "pkg"
> skills = ["tidy"]
> 
> [dependencies.url]
> git = "https://example.com/r.git"
> tag = "v1"
> 
> [dependencies.pinned]
> repo = "o/s"
> rev = "0123456789abcdef0123456789abcdef01234567"
> transitive = true
> 
> [dependencies.local]
> path = "../local"
> link = true
> 
> [harness.claude.files."AGENTS.md"]
> package = "local"
> source = "AGENTS.md"
> 
> TOML
> henia slots --check; echo "slots exit $?"
slots exit 0
```

## Unknown keys

A key outside the schema names its dotted path, in any table.

Changed from henia-go (AD-12): the config error exits 2.

```scrut
$ for table in '' '[lint]' '[lint.semantic]' '[[lint.rules]]\nid = "r"\nquery = "(heading) @h"\nmessage = "m"' '[build]' '[harness.claude]' '[harness.claude.files."a.md"]\nsource = "a.md"' '[harness.claude.frontmatter]' '[harness.claude.skills]' '[harness.claude.skills.frontmatter]' '[preload]' '[[preload.refuse]]\ncommand = "x"' '[resources]' '[dependencies.x]\npath = "p"' '[slots."a.b"]' '[install.claude]' '[package]' '[package.slots."a.b"]'; do printf -- "$table\nbogus = 1\n" > henia.toml; henia lint > /dev/null 2> "$T/err"; echo "exit $? $(grep -o 'unknown henia.toml keys: .*' "$T/err")"; done
exit 2 unknown henia.toml keys: bogus
exit 2 unknown henia.toml keys: lint.bogus
exit 2 unknown henia.toml keys: lint.semantic.bogus
exit 2 unknown henia.toml keys: lint.rules.bogus
exit 2 unknown henia.toml keys: build.bogus
exit 2 unknown henia.toml keys: harness.claude.bogus
exit 2 unknown henia.toml keys: harness.claude.files.a.md.bogus
exit 2 unknown henia.toml keys: harness.claude.frontmatter.bogus
exit 2 unknown henia.toml keys: harness.claude.skills.bogus
exit 2 unknown henia.toml keys: harness.claude.skills.frontmatter.bogus
exit 2 unknown henia.toml keys: preload.bogus
exit 2 unknown henia.toml keys: preload.refuse.bogus
exit 2 unknown henia.toml keys: resources.bogus
exit 2 unknown henia.toml keys: dependencies.x.bogus
exit 2 unknown henia.toml keys: slots.a.b.bogus
exit 2 unknown henia.toml keys: install.claude.bogus
exit 2 unknown henia.toml keys: package.bogus
exit 2 unknown henia.toml keys: package.slots.a.b.bogus
```

`[shared]` is open: any key loads.

```scrut
$ printf '[shared]\nanything = 1\n' > henia.toml && henia lint > /dev/null; echo "exit $?"
exit 0
```
