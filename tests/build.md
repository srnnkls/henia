# Henia Build Tests

## Isolation

Every case runs against empty user directories, so the user's `config.toml` and
package store stay out of the builds.

```scrut
$ T=$(cd "$(mktemp -d)" && pwd -P)
> henia() { env HENIA_HARNESS=none XDG_DATA_HOME="$T/data" XDG_CACHE_HOME="$T/cache" XDG_STATE_HOME="$T/state" XDG_CONFIG_HOME="$T/config" henia "$@"; }
```

## Help

Changed from henia-go (AD-9): the help is clap's layout and text.

```scrut
$ henia --help
Build and lint portable AI skills

Usage: henia [OPTIONS] <COMMAND>

Commands:
  build       Compile local canonical artifacts for multiple harnesses
  lint        Check skill metadata, references, duplication and freshness
  slots       Resolve the providers of skill slots across the library
  ls          List the skills in the library
  show        Print a library skill or one of its sections, rendered for the caller
  context     Print a skill's runtime context
  preload     Run one skill preload under Henia's sandbox and refusal rules
  query       Query the library or Markdown files with a tq pattern [alias: q]
  add         Declare a skill package dependency and fetch it
  rm          Remove a skill package dependency and its files
  sync        Fetch the declared skill packages at their locked commits
  update      Move the declared skill packages to their latest commits
  install     Write the project build, or the global packages, into harness directories
  run         Launch a harness, apart from its global setup in an isolated project
  env         Print the variables that isolate a harness, for a shell to evaluate
  fmt         Rewrite directive fence lengths to their canonical nesting
  completion  Generate the autocompletion script for the specified shell
  help        Print this message or the help of the given subcommand(s)

Options:
      --config <FILE>  Config file path (default henia.toml)
  -v, --version        Print version
  -h, --help           Print help
```

## Build Help

Changed from henia-go (AD-9): the help is clap's layout and text.

```scrut
$ henia build --help
Compile local canonical artifacts for multiple harnesses

Usage: henia build [OPTIONS] [SOURCE]

Arguments:
  [SOURCE]  The source directory

Options:
      --clean           Replace the entire output tree after a successful build
      --config <FILE>   Config file path (default henia.toml)
  -o, --output <DIR>    Build output directory (default .henia/build; overrides [build].output)
      --harness <NAME>  Harnesses to build (comma-separated; default all configured)
  -h, --help            Print help
```

## Lint Help

Changed from henia-go (AD-9): the help is clap's layout and text.

```scrut
$ henia lint --help
Check skill metadata, references, duplication and freshness

Usage: henia lint [OPTIONS] [PATHS]...
       henia lint <COMMAND>

Commands:
  test  Run the Matches and Passes examples of every lint module
  help  Print this message or the help of the given subcommand(s)

Arguments:
  [PATHS]...  The paths to lint

Options:
      --config <FILE>    Config file path (default henia.toml)
      --format <FORMAT>  Diagnostic output [default: text] [possible values: text, json]
      --strict           Exit unsuccessfully on warnings as well as errors
      --disable <RULE>   Disable lint rules (comma-separated)
  -h, --help             Print help
```

## Build To Claude (Nested Structure)

Compile local fixtures without a source fetch or Git repository.

```scrut
$ rm -rf /tmp/henia-test-build && henia build "$TESTDIR/fixtures/simple-source" --config "$TESTDIR/fixtures/henia-claude.toml" --output /tmp/henia-test-build 2>&1
Built 3 artifact(s) in /tmp/henia-test-build
```

## Verify Claude Directory Structure

```scrut
$ ls -R /tmp/henia-test-build/claude | sed "1{/:$/d;}"
agents
commands
skills

/tmp/henia-test-build/claude/agents:
test-agent

/tmp/henia-test-build/claude/agents/test-agent:
AGENT.md

/tmp/henia-test-build/claude/commands:
test-command

/tmp/henia-test-build/claude/commands/test-command:
COMMAND.md

/tmp/henia-test-build/claude/skills:
test-skill

/tmp/henia-test-build/claude/skills/test-skill:
SKILL.md
reference

/tmp/henia-test-build/claude/skills/test-skill/reference:
guide.md
```

## Verify Claude Skill Content

Changed from henia-go (AD-13): the unresolved `:$code-review` renders as its label.

```scrut
$ cat /tmp/henia-test-build/claude/skills/test-skill/SKILL.md
---
allowed-tools: Bash Read
description: Test skill for integration tests
model: opus
name: test-skill
user-invocable: true
---

# Test Skill

This is a test skill for henia integration testing.

Use code-review after implementation.
Run `Bash` to execute tests.

## Workflow

1. Write code
2. Review with skill reference
3. Test with tool reference
```

## Verify Claude Skill References Copied

```scrut
$ cat /tmp/henia-test-build/claude/skills/test-skill/reference/guide.md
# Test Skill Guide

This is a reference guide for the test skill.

## Best Practices

- Always test your code
- Use proper naming conventions
- Write clear documentation
```

## Verify Claude Command Content

```scrut
$ cat /tmp/henia-test-build/claude/commands/test-command/COMMAND.md
---
description: Test command using haiku
name: test-command
---

# Test Command

Execute test command using `Bash` tool.
```

## Verify Claude Agent Content

```scrut
$ cat /tmp/henia-test-build/claude/agents/test-agent/AGENT.md
---
description: Test agent for validation
model: haiku
name: test-agent
---

# Test Agent

This agent validates test results.
```

## Build To A Custom Flat Harness

```scrut
$ rm -rf /tmp/henia-test-build/flat-agent && henia build "$TESTDIR/fixtures/simple-source" --config "$TESTDIR/fixtures/henia-flat.toml" --output /tmp/henia-test-build 2>&1
Built 3 artifact(s) in /tmp/henia-test-build
```

## Verify Flat Directory Structure

```scrut
$ ls -R /tmp/henia-test-build/flat-agent | sed "1{/:$/d;}"
agents
commands
skills

/tmp/henia-test-build/flat-agent/agents:
test-agent.md

/tmp/henia-test-build/flat-agent/commands:
test-command.md

/tmp/henia-test-build/flat-agent/skills:
test-skill
test-skill.md

/tmp/henia-test-build/flat-agent/skills/test-skill:
reference

/tmp/henia-test-build/flat-agent/skills/test-skill/reference:
guide.md
```

## Verify Frontmatter Rename (allowed_tools -> tools)

Changed from henia-go: the unresolved `:$code-review` renders as its label (AD-13), and the frontmatter sequence takes the Rust YAML encoder's indent (AD-9).

```scrut
$ cat /tmp/henia-test-build/flat-agent/skills/test-skill.md
---
description: Test skill for integration tests
model: anthropic/claude-sonnet-4-5
name: test-skill
tools:
- bash
- read
user-invocable: true
---

# Test Skill

This is a test skill for henia integration testing.

Use code-review after implementation.
Run `bash` to execute tests.

## Workflow

1. Write code
2. Review with skill reference
3. Test with tool reference
```

## Verify Flat Command

```scrut
$ cat /tmp/henia-test-build/flat-agent/commands/test-command.md
---
description: Test command using anthropic/claude-haiku-4-5
name: test-command
---

# Test Command

Execute test command using `bash` tool.
```

## Verify Flat Agent

```scrut
$ cat /tmp/henia-test-build/flat-agent/agents/test-agent.md
---
description: Test agent for validation
model: anthropic/claude-haiku-4-5
name: test-agent
---

# Test Agent

This agent validates test results.
```

## Rebuild Succeeds

```scrut
$ henia build "$TESTDIR/fixtures/simple-source" --config "$TESTDIR/fixtures/henia-flat.toml" --output /tmp/henia-test-build 2>&1
Built 3 artifact(s) in /tmp/henia-test-build
```

## Build Harness Config

```scrut
$ henia build "$TESTDIR/fixtures/simple-source" --config "$TESTDIR/fixtures/henia-config.toml" --output /tmp/henia-test-config --clean 2>/dev/null
Built 4 artifact(s) in /tmp/henia-test-config
```

Changed from henia-go (AD-9): the Rust TOML encoder's formatting.

```scrut
$ cat /tmp/henia-test-config/codex/config.toml
#:schema https://developers.openai.com/codex/config-schema.json

approval_policy = "on-request"

[mcp_servers.docs]
bearer_token_env_var = "DOCS_TOKEN"
url = "https://docs.example.com/mcp"

[mcp_servers.docs.http_headers]
X-Client = "henia"

[mcp_servers.github]
args = ["serve"]
command = "gh-mcp"
env_vars = ["GITHUB_TOKEN"]
```

```scrut
$ cat /tmp/henia-test-config/claude/.mcp.json /tmp/henia-test-config/claude/settings.json
{
  "mcpServers": {
    "docs": {
      "headers": {
        "Authorization": "Bearer ${DOCS_TOKEN}",
        "X-Client": "henia"
      },
      "type": "http",
      "url": "https://docs.example.com/mcp"
    },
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
{
  "$schema": "https://www.schemastore.org/claude-code-settings.json",
  "permissions": {
    "allow": [
      "Read"
    ]
  }
}
```

```scrut
$ rm -rf /tmp/henia-test-config
```

## Empty Config Schema

A profile layer's `schema = ""` means no schema: the config file has no
`$schema` key, and build and lint check it against nothing.

```scrut
$ E="$T/empty-schema"; mkdir -p "$E/skills/a" "$E/.henia/harnesses/claude"
> printf -- '---\nname: a\ndescription: A.\n---\n\n# A\n' > "$E/skills/a/SKILL.md"
> printf '[config.files.main]\nschema = ""\n' > "$E/.henia/harnesses/claude/transform.toml"
> printf '[harness.claude]\nprofile = "claude"\nartifacts = ["skills", "config"]\nstrict = true\n\n[harness.claude.config.permissions]\nallow = ["Read"]\n' > "$E/henia.toml"
> cd "$E" && henia build --output out 2>&1; henia lint 2>&1; echo "lint exit $?"; cat out/claude/settings.json; cd - > /dev/null
Built 2 artifact(s) in out
lint exit 0
{
  "permissions": {
    "allow": [
      "Read"
    ]
  }
}
```

## Reference Forms

Changed from henia-go (AD-13): the sugar and the long form are new, and each
renders as henia-go renders the backticked sigil it replaces.

```scrut
$ F="$T/forms"; mkdir -p "$F/skills/commit" "$F/skills/ship" "$F/commands" "$F/agents"
> printf -- '---\nname: commit\ndescription: Commit.\n---\n\n# Commit\n' > "$F/skills/commit/SKILL.md"
> printf -- '---\nname: ship\ndescription: Ship.\n---\n\n# Ship\n\nTicks: `$commit`, `/plan`, `@reviewer`, `!bash`, `#ref.md`.\n\nSugar: :$commit, :/plan, :@reviewer, :!bash, :#ref.md.\n\nLong: :skill[commit], :command[plan], :agent[reviewer], :tool[bash], :file[ref.md].\n' > "$F/skills/ship/SKILL.md"
> printf '# Ref\n' > "$F/skills/ship/ref.md"
> printf -- '---\ndescription: Plan.\n---\n\nPlan.\n' > "$F/commands/plan.md"
> printf -- '---\nname: reviewer\ndescription: Review.\n---\n\nReview.\n' > "$F/agents/reviewer.md"
> printf '[harness.claude]\nartifacts = ["skills", "commands", "agents"]\n\n[harness.codex]\nartifacts = ["skills", "commands", "agents"]\n' > "$F/henia.toml"
> henia build "$F" --output "$T/forms-build" > /dev/null 2>&1
> grep -h -e '^Ticks' -e '^Sugar' -e '^Long' "$T/forms-build/claude/skills/ship/SKILL.md" "$T/forms-build/codex/skills/ship/SKILL.md"
Ticks: `/commit`, `/plan`, `@reviewer`, `Bash`, `#ref.md`.
Sugar: `/commit`, `/plan`, `@reviewer`, `Bash`, `#ref.md`.
Long: `/commit`, `/plan`, `@reviewer`, `Bash`, `#ref.md`.
Ticks: `$commit`, `/plan`, `@reviewer`, `!bash`, `#ref.md`.
Sugar: `$commit`, `/plan`, `@reviewer`, `!bash`, `#ref.md`.
Long: `$commit`, `/plan`, `@reviewer`, `!bash`, `#ref.md`.
```

## Build Warnings

A warning names the artifact's source directory as the build path reaches it,
and the harness.

```scrut
$ W="$T/warn"; mkdir -p "$W/skills/a"
> printf -- '---\nname: a\ndescription: A.\nmodel: opus\n---\n\n# A\n' > "$W/skills/a/SKILL.md"
> (cd "$W" && henia build . --output "$T/warn-build" --harness codex 2>&1 > /dev/null)
Warning: skills/a (codex): unsupported frontmatter model; omitted
```

## Cleanup

```scrut
$ rm -rf /tmp/henia-test-build
```
