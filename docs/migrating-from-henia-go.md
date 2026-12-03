# Migrating from henia-go

The Rust Henia replaces the Go Henia (henia-go, last released as
v0.1.0-alpha.37). The binary is still `henia`, with the same commands, flags,
defaults and output, so installed preloads and scripts keep working. This
guide lists what a package, a project or a script has to change, and every
behaviour that differs.

In short:

1. Rewrite Go templates and Expr expressions in minijinja.
2. Run `henia fmt --references` over your skills.
3. Check scripts that read Henia's exit code.
4. Run `henia install` once; it adopts what henia-go installed.

macOS and Linux, on x86_64 and arm64, are supported. Windows is not: there
are no Windows builds, the config writer is Unix only, and preloads have no
Windows sandbox.

## Templates

Every template site renders with [minijinja](https://docs.rs/minijinja)
instead of Go `text/template`: skill bodies and frontmatter values, component
bodies, reference formats, the catalog skill and the expressions of profile
layers. Undefined names are strict, as `missingkey=error` was: a name the
package knows but this skill does not set prints nothing, and any other name
fails with `invalid-template`.

| henia-go | Rust Henia |
| --- | --- |
| `{{.name}}` | `{{ name }}` |
| `{{if .ordered}}…{{end}}` | `{% if ordered %}…{% endif %}` |
| `{{if .a}}…{{else}}…{{end}}` | `{% if a %}…{% else %}…{% endif %}` |
| `{{with .oncall}}On call: {{.}}{{end}}` | `{% if oncall %}On call: {{ oncall }}{% endif %}` |
| `{{range .sections}}- {{.}}{{end}}` | `{% for section in sections %}- {{ section }}{% endfor %}` |
| `{{template "head" .}}` | `::head`, a [component](components.md) call |
| reference format `"/{{.Name}}"` | `"/{{ name }}"` |

Reference formats in `[harness.<name>.references]` read `name`, `anchor`,
`kind` and `raw`, in lower case:

```toml
[harness.pi.references]
skill = "/skill:{{ name }}"
```

`henia lint` checks a template's names across all of it, branches that never
run included, and reports minijinja's parse errors, such as
`syntax error: unexpected end of input, expected expression`, where henia-go
reported Go's.

## Profile expressions

Bundled profiles are built into Henia. The `computed` values and config
`value` expressions of profile layers in `.henia/harnesses/<name>/transform.toml`
and `~/.config/henia/harnesses/` are minijinja expressions instead of
[Expr](https://expr-lang.org). The helpers are `toolNames`, `require` and
`required`.

| Expr | minijinja |
| --- | --- |
| `a ? b : c` | `b if a else c` |
| `x == nil`, `x != nil` | `x is not defined`, `x is defined`; `x is none` for an explicit null |
| `a ?? b` | `a \| default(b)` |
| `a && !b`, `a \|\| b` | `a and not b`, `a or b` |
| `len(x)` | `x \| length` |
| `"a" + name` | `"a" ~ name` |
| `{name: input.name}` | `{"name": input.name}` |

A key a skill does not set is undefined, and strict: test it with
`is defined` or give it a `default` before `or`, `if` or a helper reads it.
The `pi-omp` layer that Tropos ships reads:

```toml
[computed]
"allowed-tools" = '(input.tools ?? input["allowed-tools"]) == nil ? nil : toolNames(input.tools ?? input["allowed-tools"], ctx.tools)'
"disable-model-invocation" = 'settings.auto_invoke == nil ? nil : not settings.auto_invoke'
```

In minijinja:

```sh
mkdir -p skills/review .henia/harnesses/pi-omp
cat > skills/review/SKILL.md <<'EOF'
---
name: review
description: Review a change.
allowed-tools: [bash, read]
henia:
  auto_invoke: false
---

# Review

Read the diff.
EOF
cat > .henia/harnesses/pi-omp/transform.toml <<'EOF'
fields = ["name", "description", "allowed-tools", "disable-model-invocation"]
controls = ["auto_invoke"]
consume = ["tools"]

[computed]
"allowed-tools" = 'toolNames(input.tools | default(input["allowed-tools"]), ctx.tools) if input.tools is defined or input["allowed-tools"] is defined else none'
"disable-model-invocation" = 'not settings.auto_invoke if settings.auto_invoke is defined else none'
EOF
cat > henia.toml <<'EOF'
[harness.omp]
profile = "pi-omp"

[harness.omp.tools]
bash = "bash"
read = "read"
EOF
```

```console
$ henia build
Built 1 artifact(s) in .henia/build
$ sed -n '2,5p' .henia/build/omp/skills/review/SKILL.md
allowed-tools: bash read
description: Review a change.
disable-model-invocation: true
name: review
```

## References

References are directives now. Each kind has a long form and a sugar, a colon
before the sigil henia-go wrapped in backticks; see
[References](build.md#references):

| henia-go | Rust Henia |
| --- | --- |
| `` `$git` `` | `:$git` or `:skill[git]` |
| `` `/plan` `` | `:/plan` or `:command[plan]` |
| `` `@reviewer` `` | `:@reviewer` or `:agent[reviewer]` |
| `` `!bash` `` | `:!bash` or `:tool[bash]` |

Backticked references still resolve in this release, and `henia lint` reports
each one as `deprecated-reference`. `henia fmt --references` rewrites them:

```sh
mkdir -p skills/triage
cat > skills/triage/SKILL.md <<'EOF'
---
name: triage
description: Triage an issue.
---

# Triage

Label it as `$review` says, then run `!bash`. Keep `$ARGUMENTS`.
EOF
```

```console
$ henia fmt --references --check skills
skills/triage/SKILL.md
Error: 1 file(s) would change
$ henia fmt --references skills
$ tail -1 skills/triage/SKILL.md
Label it as :$review says, then run :!bash. Keep `$ARGUMENTS`.
```

A code span that names no artifact, such as Claude Code's `$ARGUMENTS`, stays
as written. Where sugar would read back as another reference, `fmt` writes the
long form. A later release stops reading backticked references.

Two further changes come with references: `missing-reference` no longer checks
plain documents, files with `kind: document`, and an unresolved reference
renders as its label while `missing-reference` reports it.

## Exit codes

henia-go exited 1 on every error and 0 on a failed query. The Rust Henia tells
findings from failures:

| Command | 0 | 1 | 2 |
| --- | --- | --- | --- |
| every command | success | — | usage error, config error, unreadable input |
| `lint`, `lint test` | no findings, examples pass | findings, failing examples | as above |
| `fmt --check`, `slots --check` | clean | files to rewrite, unresolved slots | as above |
| `query` | rows or no rows | — | malformed query, unreadable path |
| `preload` | every delivered outcome: run, refused, failed, blocked, missing skill | refused, failed or blocked, only with `--exit-code` | usage errors only |

A script that tests for `1` to detect a broken run now tests for `2`; a script
that runs `henia query` to validate a pattern now sees `2` for a malformed one.
`henia preload --exit-code` and `henia fmt --references` are new.

## Install migration

Henia records the config values it owns through meros. The first
`henia install`, or the install after `sync`, `update`, `add` or `rm`, that
finds a henia-go units record migrates it:

- every unit whose value in the file is still exactly what henia-go wrote
  becomes Henia's, and later installs update it;
- every unit edited since, and every default henia-go filled in without
  recording it, stays the user's;
- the units go to `<harness>.meros.json` beside the install record, and the
  old `<harness>.units.json` is renamed to `<harness>.units.json.migrated`.

This covers project records in `.henia/state/install/`, global records in
`$XDG_STATE_HOME/henia/install/` and parked record sets. A migration that stops
halfway is safe to rerun. The rest of the record, the manifest of installed
files and its `.project` and `.home` siblings, keeps henia-go's format, so
stale files are still removed and edited files still reported. Unset `XDG_*`
variables fall back to the directories henia-go used, `~/Library/Application Support`
on macOS among them.

Config files install differently:

| Case | henia-go | Rust Henia |
| --- | --- | --- |
| Comments in a TOML or YAML file | a conflict | kept, and the file edited around them |
| A YAML file with anchors, aliases, tags, duplicate keys or several documents | overwritten under `--force` | a conflict even under `--force`; the other files install |
| A value the user edited that Henia no longer declares | a conflict | released: the edited value stays |
| Defaults | filled, unrecorded; `--force` refills them | recorded as seeded; `--force` keeps them |
| A list of maps under an entry path | compared by value | matched by the identity field the profile declares |
| A value meros cannot represent, such as an integer beyond 2^53 | written | the file is refused as a conflict |
| Rendered TOML and YAML formatting | go-toml and yaml.v3 style | the Rust encoders' style; values and schema header lines match |

## Other changes

Parsing is stricter at the edges. Each of these was accepted by henia-go:

| Input | henia-go | Rust Henia |
| --- | --- | --- |
| `preload.refuse` with an invalid `pattern`, or with neither or both of `command` and `pattern` | refused each preload at check time | a configuration error at load |
| `AI_AGENT` naming an unknown harness | used as the harness | ignored; the caller is detected as neutral |
| An address with an empty package (`:git`) or empty anchor (`git#`) | parsed | a parse error |
| A dependency named `project` | accepted, then collided with the project package | a parse error |
| An unknown `artifacts` value | ignored | a parse error |
| A dependency `host` outside the forge list | accepted | accepted as another forge |
| A component attribute with `required: true` and a `default` | loaded | a parse error |
| A slot `path` offer with `..` | resolved outside the skill | an invalid offer |
| `henia lint` and `henia query` without `--config` | read `./henia.toml`, else no project config | find the project config as every other command does |

`HENIA_CONFIG_DIR` sets the user config directory, which holds the user
`config.toml`, its `.local`, `henia.lock`, `components/`, `harnesses/` and
`lint/`. henia-go always read `$XDG_CONFIG_HOME/henia` and named the user
file `henia.toml`; Henia does not read it.

Output differs where the engines differ:

- Markdown parses as CommonMark, without goldmark's quirks, and positions are
  satz's.
- JSON output does not escape `<`, `>` and `&`.
- An unparseable preload reports brush-parser's message after
  `cannot parse the command:`.
- Semantic similarity loads Model2Vec models through model2vec-rs.
- Lint rules come from two layers: satz's `std` and Henia's own `henia`
  layer; rule ids are unchanged. See [Lint rules](lint-rules.md).
- `henia query` follows satz's query language; `hq` fences still read. See
  [henia query](query.md).
