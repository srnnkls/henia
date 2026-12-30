# Henia

*ἡνία • rein, bridle*

> In Ancient Greek, ἡνία (*hēnía*) means "reins" or "bridle", used for
> driving horses or a chariot. Henia is the rein on an agent's harness.
>
> From Proto-Indo-European *h₂em- ("to grasp"); akin to Latin *ānsa* ("handle")
>
> Pronunciation: /hɛː.ní.a/ → /iˈni.a/

## About

Henia keeps agent skills in hand. You write a skill once, in Markdown, and
Henia compiles it for each harness that runs it: Claude Code, Codex, Gemini,
Cursor, GitHub Copilot, OpenCode and others. Templates fill in what
differs between them. Tool names, directive syntax, frontmatter keys and
sidecar files change with the target, and the skill does not.

A harness lists only a few skills before its prompt fills up, so Henia also
serves skills at runtime. A project declares skill packages as dependencies,
and an agent reads any skill in that library on demand with `henia show`,
rendered for the agent that asks. `henia query` searches every skill at once,
slots let a project plug its own conventions into shared skills, and
`henia lint` checks the whole library with rules written as queries.
[Phora](https://github.com/srnnkls/phora) does the fetching and pinning.

Reach for it when the same skills have to work in more than one harness, when
there are more skills than a harness will list, or when several projects share
skills but each needs its own house rules.

Henia is written in Rust on [satz](https://github.com/srnnkls/satz), which
provides the Markdown tree, the query language, similarity and the lint
engine, and [meros](https://github.com/srnnkls/meros), which owns the values
Henia writes into harness config files. Coming from the Go Henia? See
[Migrating from henia-go](docs/migrating-from-henia-go.md).

## Installation

### Prebuilt binaries

Download an archive from the [releases page](https://github.com/srnnkls/henia/releases).
There are builds for macOS and Linux on x86_64 and arm64, and a shell
installer for each release.

### Cargo

```sh
cargo install --locked --git https://github.com/srnnkls/henia henia-cli
```

This builds the `henia` binary with the toolchain the repository pins in
`rust-toolchain.toml`.

### From source

```sh
git clone https://github.com/srnnkls/henia && cd henia
cargo build --release
```

The binary lands in `target/release/henia`.

Henia fetches packages with Phora. It uses a `phora` on `PATH`, else downloads
the release it pins, once, and checks it against a checksum built into Henia.

## Getting started

Make a project and add [Loqui](https://github.com/srnnkls/loqui), a public
skill package of language guidelines, as a dependency:

```console
$ mkdir notes && cd notes && git init -q
$ henia add loqui --repo srnnkls/loqui
Synced 1 package(s) into …/henia/packages/lock-…: loqui
Installed 96 file(s) for agentskills into …/notes/.agents
…
```

`henia add` installs the library into every harness directory of the project
afterwards; `--no-sync` only records the dependency. `henia ls` lists the
skills. Read one section at a time:

```console
$ henia show 'loqui#explicit-over-implicit'
### Explicit over implicit

Dependencies, conversions and contracts are named where they are used; nothing important happens by convention alone.
…
```

Search all of them at once. Which languages have the most code examples?

```console
$ henia query '(code :lang ?l) @c (group ?l (count @c @n))' --sort '-@n' --limit 3
?l=elisp
@c  152 nodes
@n  152

?l=python
@c  92 nodes
@n  92

?l=rust
@c  75 nodes
@n  75
henia query: 3 of 14 rows shown
```

Every match carries an address that `henia show` reads:

```console
$ henia query '(skill :id "loqui" (code :lang "rust" :contains "thiserror") @c)'
@c  loqui/languages/rust/errors.md#expected-failures-and-context  L13-33  code  use std::{num::ParseIntError, path::{Path, PathBuf}};
$ henia show 'loqui/languages/rust/errors.md#expected-failures-and-context' | head -1
## Expected Failures and Context
```

### Your first skill

Write a skill in `skills/`, with a value, a reference to a tool and a
[component](docs/components.md), and name the harnesses it builds for:

```sh
mkdir -p skills/changelog .henia/components
cat > .henia/components/instruction.md <<'EOF'
---
form: container
attributes:
  priority:
    type: enum
    values: [normal, high]
render: keep
---
EOF
cat > skills/changelog/SKILL.md <<'EOF'
---
name: changelog
description: Write a changelog entry for the change on this branch.
henia:
  variables:
    tone: plain
---

# Changelog entry

Read the diff with :!read, then write one entry in a {{ tone }} voice.

:::instruction{priority=high}
Name what changed for the user, not how the code changed.
:::
EOF
cat >> henia.toml <<'EOF'

[harness.claude]
directives = "xml"

[harness.claude.tools]
read = "Read"

[harness.codex.tools]
read = "read_file"
EOF
```

Build for both harnesses. The library's skill builds with yours, two skills
twice:

```console
$ henia build
Built 4 artifact(s) in .henia/build
$ sed -n '/^# /,$p' .henia/build/claude/skills/changelog/SKILL.md
# Changelog entry

Read the diff with `Read`, then write one entry in a plain voice.

<instruction priority="high">
Name what changed for the user, not how the code changed.
</instruction>
$ sed -n '/^# /,$p' .henia/build/codex/skills/changelog/SKILL.md
# Changelog entry

Read the diff with `read_file`, then write one entry in a plain voice.

:::instruction{priority="high"}
Name what changed for the user, not how the code changed.
:::
```

`:!read` is a tool reference, and `:$loqui` would reference the Loqui skill,
in whatever syntax the harness invokes skills with; see
[References](docs/build.md#references). Lint catches what would break once
deployed:

```console
$ printf '\nFollow the [house rules](reference/house-rules.md).\n' >> skills/changelog/SKILL.md
$ henia lint skills
skills/changelog/SKILL.md:17:13: warning [broken-link] local reference does not exist: reference/house-rules.md
```

## Commands

| Command | Does |
| --- | --- |
| [`add`](docs/runtime.md#dependencies) | declare a skill package dependency and fetch it |
| [`rm`](docs/runtime.md#dependencies) | remove a dependency and its files |
| [`sync`](docs/runtime.md#dependencies) | fetch the declared packages at their locked commits |
| [`update`](docs/runtime.md#dependencies) | move the declared packages to their latest commits |
| [`install`](docs/runtime.md#installing) | write the project build, or the global packages, into harness directories |
| [`ls`](docs/runtime.md) | list the skills in the library |
| [`show`](docs/runtime.md) | print a skill, section or resource, rendered for the caller |
| [`query`](docs/query.md) | match patterns against every skill and its resources |
| [`context`](docs/runtime.md) | print a skill's runtime context for a preload |
| [`slots`](docs/slots.md) | resolve who provides each slot |
| [`preload`](docs/runtime.md#preloads) | run one of a skill's preloads under Henia's sandbox |
| [`lint`](docs/lint-rules.md) | check metadata, references, structure and duplication |
| [`build`](docs/build.md) | compile canonical skills for each harness |
| [`run`](docs/runtime.md#launching-a-harness) | launch a harness, without its global setup in an isolated project |
| [`env`](docs/runtime.md#launching-a-harness) | print the variables that isolate a harness, for a shell |
| [`fmt`](docs/components.md#formatting) | normalize directive fences; `--references` rewrites backticked references |
| `completion` | print the shell completion script |

`henia <command> --help` prints the details of any command. Commands exit 0
on success, 1 for findings and 2 for errors; see
[Exit codes](docs/runtime.md#exit-codes).

## Concepts

| Term | Meaning |
| --- | --- |
| *skill* | a directory with a `SKILL.md` and its resources, written once for every harness |
| *package* | a tree of `skills/` with the `henia.toml` that renders them |
| *library* | the project's own skills, its dependencies and the global packages |
| *harness* | an agent runtime such as Claude Code or Codex, with its own skill format |
| *profile* | how one harness's frontmatter, layout, sidecar and config files look |
| *mode* | per harness, whether a skill is compiled in whole (`static`), read on demand (`dynamic`) or both (`hybrid`) |
| *reference* | a directive naming a skill, command, agent, tool or file, rendered in each harness's syntax |
| *slot* | a named extension point a skill declares and other skills fill |
| *preload* | a command a skill runs when it loads, sandboxed by Henia |
| *lint module* | a Markdown file of lint rules written as queries, with examples that test them |

## Documentation

- [Skill runtime](docs/runtime.md): dependencies, the library, `show`,
  preloads, skill modes, installing into harnesses and exit codes.
- [Building](docs/build.md): values, directives, references, build output and
  configuration.
- [Components](docs/components.md): declaring, calling and expanding
  directives; `include`, `when` and `henia fmt`.
- [henia query](docs/query.md): the pattern language, also printed by
  `henia query --grammar`.
- [Lint rules](docs/lint-rules.md) and
  [paragraph similarity](docs/paragraph-similarity.md).
- [Slots](docs/slots.md): types, priorities and lineage.
- [Vendor profiles](docs/vendor-profiles.md) and the
  [vendor contracts](docs/vendor-research.md) behind them.
- [Phora integration](docs/phora.md): Henia as a Phora build hook.
- [Migrating from henia-go](docs/migrating-from-henia-go.md): templates,
  references, exit codes, the install migration and every changed behaviour.

## Development

```sh
mise run loqui:check        # format, Clippy, unit tests, cargo deny
mise run test:integration   # Scrut suites in tests/ against a fresh build
mise run test:acceptance    # runs of the installed harnesses, against live models or a stand-in
cargo test --workspace      # unit and CLI tests
```

The acceptance suites compose slots in real harnesses, see
[slots](docs/slots.md#acceptance-tests), and check with planted markers that an
isolated harness reads nothing global. `tests/MIGRATIONS.md` lists every
change the port made to henia-go's Scrut suites.

## License

MIT
