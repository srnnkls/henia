# Slots

A *slot* is a named extension point in a skill. One skill declares it, other
skills fill it, and Henia resolves the providers whenever the skill is read, so
a project can extend skills it never wrote.

A `code` skill declares `code.style` and `code.validation`, and
[Loqui](https://github.com/srnnkls/loqui) provides them for each language:

```bash
git init -q shop && cd shop
henia add loqui --repo srnnkls/loqui > /dev/null
mkdir -p .henia/skills/code
cat > .henia/skills/code/SKILL.md <<'EOF'
---
name: code
description: Write code that follows the project's conventions.
henia:
  slots:
    code.style: keyed(list(path))
    code.validation: keyed(list(command))
    code.approach: unique
---

# Code

Language guidance and checks:

:slot[code.style code.validation]
EOF
```

```console
$ henia slots code.style code.validation
code.style.bash	dependency	henia show loqui:loqui	…/loqui/skills/loqui/languages/bash/README.md
code.style.elisp	dependency	henia show loqui:loqui	…/loqui/skills/loqui/languages/elisp/README.md
code.style.go	dependency	henia show loqui:loqui	…/loqui/skills/loqui/languages/go/README.md
code.style.python	dependency	henia show loqui:loqui	…/loqui/skills/loqui/languages/python/README.md
code.style.rust	dependency	henia show loqui:loqui	…/loqui/skills/loqui/languages/rust/README.md
code.style.zig	dependency	henia show loqui:loqui	…/loqui/skills/loqui/languages/zig/README.md
code.validation.go	dependency	henia show loqui:loqui	go vet ./... && go build ./...
code.validation.rust	dependency	henia show loqui:loqui	cargo clippy --all-targets -- -D warnings && cargo build
```

Each row names a slot, the tier its provider comes from, and the command that
reads it. A value-typed slot adds the value: the file of a `path` slot such as
`code.style`, the command of a `command` slot such as `code.validation`.

To use your own Go conventions, add a project skill that provides them:

```bash
mkdir -p .henia/skills/house-go
cat > .henia/skills/house-go/SKILL.md <<'EOF'
---
name: house-go
description: Go conventions for this repository.
henia:
  provides:
    code.style.go: {path: style.md}
    code.validation.go: {command: go test ./...}
---

# House Go

Go code in this repository follows [the style notes](style.md).
EOF
cat > .henia/skills/house-go/style.md <<'EOF'
# Go style

Wrap errors with `%w`. Table tests only.
EOF
```

```console
$ henia slots code.style.go code.validation.go
code.style.go	project	henia show project:house-go	…/.henia/skills/house-go/style.md
code.validation.go	project	henia show project:house-go	go test ./...
```

The project's skill shadows Loqui for Go. Every other language still reads
Loqui.

## Declaring

`henia.slots` in a skill's frontmatter maps each slot to its type:

```yaml
henia:
  slots:
    code.review:                           # keyed(list)
    code.style: keyed(list(path))
    code.validation: keyed(list(command))
```

The type decides how the providers that survive [priorities](#providing)
combine:

| Type | Keeps | Nix |
|---|---|---|
| `list` | every provider | `types.listOf` |
| `unique` | one, the most specific; several produce a `conflict` row | `types.uniq` |
| `keyed(list)` | every provider of each dotted sub-slot, such as `code.style.python` | `types.attrsOf (types.listOf …)` |
| `keyed(unique)` | one provider per sub-slot, the most specific | `types.attrsOf (types.uniq …)` |
| `list(command)`, … | values in place of skills | `types.listOf types.str`, … |

An untyped slot is `keyed(list)`. A type can also name what providers contribute:
`list(command)`, `unique(text)` or `keyed(list(path))`. Without that, providers
contribute skills, which the consumer reads with `henia show`. A `command` runs
as written, a `text` is used verbatim, and a `path` resolves against the
providing skill's directory and must exist.

A `unique` type keeps the most specific provider. When a request lies within a
sub-slot that has a provider, that provider answers it and the providers of
enclosing slots drop out. With `test.approach: keyed(unique)` provided at
`test.approach` and at `test.approach.frontend`, a request for
`test.approach.frontend` resolves to the frontend provider alone, one for
`test.approach.backend` to the `test.approach` provider, and one for
`test.approach` itself lists both. A `list` type keeps the enclosing providers
beside the specific ones.

A sub-slot of a slot that is not keyed is unknown. Two declarations of one slot
with different types conflict.

## Providing

`henia.provides` maps each slot a skill fills to an offer. The offer may be
empty, offering the whole skill:

```yaml
henia:
  provides:
    code.review:
    code.review.go: {section: go}
    code.style.go: {path: style.md}
    code.validation.go: {command: go vet ./... && go build ./...}
```

| Key | Meaning |
|---|---|
| `section` | offer one section, read as `henia show '<package>:<skill>#<section>'` |
| `command`, `text`, `path` | the value for a slot of that value type |
| `priority` | `force`, `normal` or `fallback`, overriding the one the tier implies |

A provider of a sub-slot covers only that part. A provider of a slot also covers
its sub-slots. The provider is `invalid` when its offer misses the value a
value-typed slot needs, gives a value to a skill slot, or names a path that does
not exist.

Priorities filter providers before the type combines them. Each tier implies
one:

| Priority | Rank | Implied for | Nix |
|---|---|---|---|
| `force` | 50 | none | `lib.mkForce` |
| `normal` | 100 | the project's skills | a plain definition |
| `dependency` | 500 | the project's skill packages | |
| `fallback` | 1000 | global packages | `lib.mkDefault` |

A provider shadows every worse-ranked provider of its slot and of the slot's
sub-slots. Providers of equal rank combine by the slot's type. So the project
beats its packages, and its packages beat the global ones. A project provider at
`fallback` sits beside the global fallbacks and replaces none of them.

## Applying

A skill uses its slots with a `:slot[…]` directive in its body:

```md
Language guidance and checks:

:slot[code.style code.validation]
```

When the skill renders, the directive becomes a preload of
`henia slots --markdown code.style code.validation`. `henia show` resolves it
in-process and lists each provider as the pointer it offers. A skill or section
renders as the command that reads it, a path as the address of its file, and a
command or text as itself:

```console
$ henia show code
# Code

Language guidance and checks:

- `code.style.go`: `henia show project:house-go.style`
- `code.style.bash`: `henia show loqui:loqui.languages.bash.README`
- `code.style.elisp`: `henia show loqui:loqui.languages.elisp.README`
- `code.style.python`: `henia show loqui:loqui.languages.python.README`
- `code.style.rust`: `henia show loqui:loqui.languages.rust.README`
- `code.style.zig`: `henia show loqui:loqui.languages.zig.README`
- `code.validation.go`: `go test ./...`
- `code.validation.rust`: `cargo clippy --all-targets -- -D warnings && cargo build`
```

A pointer costs one line however large the provider is. A slot whose content
the skill always needs opts into it with `{.inline}`:

```md
Commit messages follow :slot[git.style]{.inline}.

:slot[git.commits]{.inline}
```

An inlined slot renders each provider's content: a skill or section body, a
command block, a text or a file. A one-line result inside a sentence stays in
the sentence. A slot without a provider renders nothing, and a problem renders
as a `henia:` line.

`henia build` projects the directive into the harness's preload syntax. A
built skill therefore resolves its providers in whichever project it runs. A
[harness file](build.md#extra-files) has no preloads, so its directives
resolve when it is built.

## Configuring

A project `henia.toml` or the user `config.toml` turns providers off for a slot and its
sub-slots. Each entry is a `<package>:<skill>` reference:

```sh
cat >> henia.toml <<'EOF'

[slots."code.style.python"]
disable = ["loqui:loqui"]
EOF
```

```console
$ henia slots code.style.python
code.style.python	none	-
```

`provide` makes a library skill provide a slot, such as a third-party skill
without `henia.provides`. Each entry is a `<package>:<skill>` or
`<package>:<skill>#<section>` reference, and the provider takes the priority
its skill's tier implies:

```sh
cat >> henia.toml <<'EOF'

[slots."code.approach"]
provide = ["loqui:loqui#principles"]
EOF
```

```console
$ henia slots code.approach
code.approach	dependency	henia show 'loqui:loqui#principles'
```

A slot table may also nest by segment: `[slots.code.approach]` names the
same slot as `[slots."code.approach"]`. One file configures each slot
once, in either spelling.

A reference that names no skill in the library is an `invalid` row whose path
is the configuration file. The user `config.toml` and project `henia.toml` concatenate their
`provide` lists; a reference both name provides once.

## Resolving

```
henia slots [--project ROOT] [--package DIR]... [--harness NAME] <slot>...
henia slots --check
henia slots --explain [<slot>...]
henia slots --json [<slot>...]
henia slots --markdown | --inline <slot>...
henia slots [--markdown | --inline] --skill SKILL... [--key KEY]... [<slot>...]
```

Henia prints one row, `<slot>\t<tier>\thenia show <package>:<skill>`, for each
provider of a requested slot, of its sub-slots or of an enclosing slot that a
more specific `unique` provider does not supersede. Project
providers come first, and value-typed slots add a fourth `\t<value>` column.
Problem rows follow:

| Tier | Meaning | Path |
|---|---|---|
| `none` | a requested slot that is declared but has no providers | `-` |
| `invalid` | a malformed declaration or offer | the declaring or providing skill |
| `invalid` | a configured `provide` naming no skill | the configuration file |
| `unknown` | a provided slot no declaration covers | the providing skill |
| `undeclared` | a requested slot without an owner | `-` |
| `undeclared` | an applied slot without an owner | the applying skill |
| `conflict` | a slot declared with different types | each declaring skill |
| `conflict` | a `unique` slot or key with several providers | `-` |

A `none` row is informational. If no skill declares any slot, every slot is
known. `--check` prints the problem rows of every provider and exits 1 when
there are any. Lookups exit 0, problem rows included; a usage error, such as
`--check` with a slot, exits 2.

`--skill` requests every slot a skill applies, and `--key` narrows each of
them to a sub-slot, so a skill's preload reads only the providers for the
task's languages:

````console
$ henia slots --inline --skill code --key go
# Go style

Wrap errors with `%w`. Table tests only.

```bash
go test ./...
```
````

`--explain` shows where each provider and each override comes from:

```console
$ henia slots --explain code.style.go
code.style.go
  code.style (keyed(list(path)), declared by …/.henia/skills/code/SKILL.md)
    applied by code
    no providers
  code.style.go (keyed(list(path)) of code.style, declared by …/.henia/skills/code/SKILL.md)
    selected house-go [project, normal from tier] …/.henia/skills/house-go/SKILL.md
      = …/.henia/skills/house-go/style.md
    shadowed loqui [dependency, dependency from tier] …/loqui/skills/loqui/SKILL.md
      = …/loqui/skills/loqui/languages/go/README.md
      by house-go [project, normal from tier] for code.style.go, …/.henia/skills/house-go/SKILL.md
```

Each provider line shows the provider's status, then its tier and priority, and
whether that priority comes from the tier or from the offer; a value-typed
provider adds its value on a `=` line. The status is one of
`selected`, `shadowed`, `disabled`, `unknown` or `invalid`. A shadowed provider
names the provider that shadows it and the slot that provider fills. A
`unique` provider superseded for the request by a more specific one is shadowed
by it, marked `more specific`. Each slot
names the declaration that types it and the skills that apply it. With no slots
given, `--explain` covers every slot.

`--json` emits the same data, with a superseded provider `shadowed` and its
`shadowed_by` the more specific provider. That covers `declarations`, `providers` (with
`ref`, `status`, `priority`, `explicit` and `shadowed_by`), `consumers` and
`problems`.

`--markdown` and `--inline` print what a `:slot[…]` directive renders: pointer
items, or the providers' content.

`henia lint` warns `unused-slot` on a declared slot that no scanned skill
applies, directly, through a sub-slot or through an enclosing slot. It reports
`unprovided-slot` on a declared slot for which resolution
selects no provider of the slot, a sub-slot or an enclosing slot: the scanned
skills, skill packages, global packages and `[slots]` tables count, and a
disabled provider does not.

## Lineage

Slots follow the [Nix module system](https://nixos.org/manual/nixos/stable/#sec-writing-modules).
In Nix terms, a declaration is an option and a provider is a definition. The type
carries the merge, and
[priorities](https://nixos.org/manual/nixos/stable/#sec-option-definitions-setting-priorities)
filter definitions before they merge. The ranks are Nix's override priorities.
`fallback` is Nix's `mkDefault`, renamed because here it reads as the implied
priority.

Slots differ from Nix in three ways:

- A definition is a skill reference where Nix has a value.
- A definition of a slot also competes for its dotted sub-slots.
- Resolution runs over the library each time a skill is read.

## Linting

`invalid-slot` reports malformed declarations, offers and directives, and
conflicting declarations. `unknown-slot` reports a provided or applied slot that
nothing declares, neither a scanned skill nor one of the project's skill
packages. A slot that `henia.toml` provides counts as an offer of
the skill it names.

A package whose skills fill the slots of a package that depends on it cannot
see their declarations. It names those slots in its `henia.toml`:

```toml
[package]
fills = ["code.style", "code.validation"]
```

`henia lint` then accepts an offer of `code.style`, `code.validation` or a
sub-slot of either. It cannot check the offer's value against the slot's type,
but still reports a `path` offer whose file does not exist.

## Acceptance tests

`mise run test:acceptance` uses Phora to stage the fixture in
`tests/acceptance/slots`:

- a pinned Tropos, built by the Henia under test;
- an isolated library holding Tropos and a third-party global package;
- a project with its own providers.

Claude Code and Codex then run Tropos's `code` skill in isolated homes. Each
reports the canaries of the providers it read. To use a local Tropos working
tree in place of the pin, set `TROPOS=<checkout>`. The Claude Code document
needs `CLAUDE_CODE_OAUTH_TOKEN` or `ANTHROPIC_API_KEY`. A document is skipped
when its harness or credentials are missing.
