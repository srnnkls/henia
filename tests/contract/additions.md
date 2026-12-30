# Command matrix: additions to henia-go

The matrix is henia-go v0.1.0-alpha.37's with four decided additions,
`fmt --references`, `preload --exit-code`, the `isolation` key and `run`, and
one stated addition from henia-go's fix/document-references,
`missing-reference` skipping plain documents (AD-17). henia-go fails each block that exercises one.

## Fixture

```scrut
$ T=$(pwd -P); P="$T/repo"
> henia() { env HENIA_HARNESS=none XDG_DATA_HOME="$T/data" XDG_CACHE_HOME="$T/cache" XDG_STATE_HOME="$T/state" XDG_CONFIG_HOME="$T/config" henia "$@"; }
> mk() { mkdir -p "$(dirname "$1")"; printf -- "$2" > "$1"; }
> mkdir -p "$P" && git -C "$P" init -q && cd "$P"
> echo staged
staged
```

## `fmt --references`

Decided addition (AD-13, AD-17): `fmt --references` rewrites a deprecated
backticked reference in a skill to its colon-sigil sugar (AC-19, AC-25).

```scrut
$ mk skills/git/SKILL.md '---\nname: git\ndescription: Git workflows.\n---\n\n# Git\n'
> mk skills/flow/SKILL.md '---\nname: flow\ndescription: Flow.\n---\n\n# Flow\n\nUse `$git` first.\n'
> henia fmt --references skills/flow/SKILL.md && sed -n '$p' skills/flow/SKILL.md
Use :$git first.
```

A plain document keeps its code spans, where a sigil quotes code (design.md,
References).

```scrut
$ mk docs/notes.md 'Filters take a `$param`.\n'
> henia fmt --references docs/notes.md && cat docs/notes.md
Filters take a `$param`.
```

## `preload --exit-code`

Decided addition (A011, AC-26): without `--exit-code` every delivered outcome
exits 0; with it, a refused, failed or blocked preload exits 1 and a run
exits 0. The outcome prints on stdout either way.

````scrut
$ mk .henia/skills/pre/SKILL.md '---\nname: pre\ndescription: Preloads.\n---\n\n# Pre\n\nHi: !`echo hi`\n\nNo: !`false`\n\nOpen: !`gh pr create --fill`\n'
> henia preload --skill missing -- date; echo "exit $?"
```text
$ date
henia: blocked by henia/not-a-preload: no skill named "missing" in the library; henia ls lists them
```
exit 0
````

````scrut
$ henia preload --skill missing --exit-code -- date 2> /dev/null; echo "exit $?"
```text
$ date
henia: blocked by henia/not-a-preload: no skill named "missing" in the library; henia ls lists them
```
exit 1
````

````scrut
$ henia preload --skill pre --exit-code -- 'gh pr create --fill' 2> /dev/null; echo "exit $?"
```text
$ gh pr create --fill
henia: blocked by henia/gh: gh pr create changes GitHub state
```
exit 1
````

````scrut
$ henia preload --skill pre --exit-code -- 'false' 2> /dev/null; echo "exit $?"
```text
$ false
henia: exit status 1
```
exit 1
````

````scrut
$ henia preload --skill pre --exit-code -- 'echo hi' 2> /dev/null; echo "exit $?"
```text
$ echo hi
hi
```
exit 0
````

## `missing-reference` skips plain documents

Stated addition (fix/document-references, AD-17): outside skills, commands and
agents a sigil quotes code, such as a tq `$param`, so `missing-reference`
reports the skill and not the document.

```scrut
$ mk "$T/lib/skills/one/SKILL.md" '---\nname: one\ndescription: First skill.\n---\n\nFilters take a `$param`.\n'
> mk "$T/lib/docs/notes.md" 'Filters take a `$param`.\n'
> cd "$T/lib" && henia lint skills docs/notes.md | grep -F '[missing-reference]'; cd "$P"
skills/one/SKILL.md:6:17: warning [missing-reference] skill reference "param" is absent from scanned artifacts
```

## `isolation`

Decided addition: a project's `isolation = true` leaves the global packages out
of its library, and a user config that sets it is a config error.

```scrut
$ mk "$T/data/henia/packages/global/house/skills/shared/SKILL.md" '---\nname: shared\ndescription: Shared.\n---\n\n# Shared\n'
> mk "$T/iso/.henia/skills/own/SKILL.md" '---\nname: own\ndescription: Own.\n---\n\n# Own\n'
> mk "$T/iso/henia.toml" '[harness.claude]\n'
> henia ls --project "$T/iso"
own	project	Own.
shared	global	Shared.
```

```scrut
$ mk "$T/iso/henia.toml" 'isolation = true\n[harness.claude]\n'
> henia ls --project "$T/iso"
own	project	Own.
```

```scrut {output_stream: combined}
$ mk "$T/config/henia/config.toml" 'isolation = true\n'
> henia install --global
Error: */config.toml: isolation: only a project's henia.toml or henia.local.toml sets it (glob)
[2]
```

## `run`

Decided addition: `run` launches a harness with the arguments after `--` and
ends with its status. It refuses one it cannot isolate in an isolated project,
unless the project opts that harness out.

```scrut
$ mk "$T/bin/cursor-agent" '#!/bin/sh\necho "cursor $*"\nexit 3\n' && chmod +x "$T/bin/cursor-agent" && cd "$T/iso"
> PATH="$T/bin:$PATH" henia run cursor -- --model x 2>&1
Error: henia cannot isolate cursor; `isolation = false` under [harness.cursor] launches it with its global setup
[2]
```

```scrut
$ mk "$T/iso/henia.toml" 'isolation = true\n[harness.cursor]\nisolation = false\n'
> PATH="$T/bin:$PATH" henia run cursor -- --model x
cursor --model x
[3]
```

`env` prints the variables of a harness that needs no more, and nothing when
the harness is not isolated.

```scrut
$ henia env cursor
> mk "$T/iso/henia.toml" 'isolation = true\n'
> henia env gemini | sed "s|$T||"
export HENIA_USER_GEMINI_CLI_HOME=''
export GEMINI_CLI_HOME='/state/henia/isolation/iso-*/gemini' (glob)
```

```scrut {output_stream: combined}
$ henia env codex
Error: variables alone do not isolate codex; start it with `henia run codex`
[2]
```
