# Lint Parity Fixtures

One fixture per rule family of the lint rule inventory (docs/port/lint-rules.md).
Each block prints `henia lint --format json` over one family's project and its
exit status. The expected output is henia-go v0.1.0-alpha.37's (114a348), except
where a block names its change; tests/MIGRATIONS.md lists each by cause.

## Fixture

`lint` copies a family's project into a fresh Git repository and lints it there,
with the project path stripped from the output. The unreachable proxy keeps
config schemas at henia's pinned copies.

```scrut
$ T=$(cd "$(mktemp -d)" && pwd -P); F="$TESTDIR"
> henia() { env HENIA_HARNESS=none HOME="$T/home" HTTPS_PROXY=http://127.0.0.1:9 HTTP_PROXY=http://127.0.0.1:9 XDG_DATA_HOME="$T/data" XDG_CACHE_HOME="$T/cache" XDG_STATE_HOME="$T/state" XDG_CONFIG_HOME="$T/config" henia "$@"; }
> lint() { P="$T/$1"; shift; [ -d "$P" ] || { cp -R "$F/$(basename "$P")" "$P" && git -C "$P" init -q; }; (cd "$P" && henia lint "$@" 2>/dev/null; echo "exit $?") | sed "s|$P/||g"; }
> echo staged
staged
```

## duplicates

`duplicate-skill` and `duplicate-content`.

```scrut
$ lint duplicates --format json
[
  {
    "path": "skills/deploy/SKILL.md",
    "line": 1,
    "column": 1,
    "severity": "warning",
    "rule": "duplicate-skill",
    "message": "duplicate skill name \"deploy\"; first defined in .henia/skills/deploy/SKILL.md",
    "related": [
      {
        "path": ".henia/skills/deploy/SKILL.md",
        "line": 1,
        "column": 1
      }
    ],
    "stage": "source"
  },
  {
    "path": "skills/release/SKILL.md",
    "line": 8,
    "column": 1,
    "severity": "warning",
    "rule": "duplicate-content",
    "message": "paragraph duplicates skills/deploy/SKILL.md:8",
    "related": [
      {
        "path": "skills/deploy/SKILL.md",
        "line": 8,
        "column": 1
      }
    ],
    "stage": "source"
  }
]
exit 0
```

## metadata

`metadata`, `stale-review` and `invalid-markup`; an unclosed directive in a
skill reports as the component check's `unclosed-directive` instead.

Changed from henia-go (AD-9): the malformed-frontmatter message is the Rust YAML
parser's.

```scrut
$ lint metadata --format json
[
  {
    "path": "skills/malformed/SKILL.md",
    "line": 1,
    "column": 1,
    "severity": "error",
    "rule": "metadata",
    "message": "parse frontmatter: yaml: line 2: illegal placement of ':' indicator",
    "stage": "source"
  },
  {
    "path": "skills/misdated/SKILL.md",
    "line": 1,
    "column": 1,
    "severity": "warning",
    "rule": "metadata",
    "message": "last_verified must be a YYYY-MM-DD date",
    "stage": "source"
  },
  {
    "path": "skills/nameless/SKILL.md",
    "line": 1,
    "column": 1,
    "severity": "warning",
    "rule": "metadata",
    "message": "frontmatter requires a nonempty string name",
    "stage": "source"
  },
  {
    "path": "skills/stale/SKILL.md",
    "line": 1,
    "column": 1,
    "severity": "warning",
    "rule": "stale-review",
    "message": "last verified 2001-01-01; review references older than 180 days",
    "stage": "source"
  },
  {
    "path": "skills/stale/SKILL.md",
    "line": 9,
    "column": 6,
    "severity": "warning",
    "rule": "relative-skill-link",
    "message": "link notes.md names a Markdown file; write `henia show '<skill>[.<path>][#<section>]'`",
    "stage": "source"
  },
  {
    "path": "skills/stale/notes.md",
    "line": 3,
    "column": 1,
    "severity": "error",
    "rule": "invalid-markup",
    "message": "3:1: unclosed-directive: directive note is not closed",
    "stage": "source"
  },
  {
    "path": "skills/unclosed/SKILL.md",
    "line": 8,
    "column": 1,
    "severity": "error",
    "rule": "unclosed-directive",
    "message": "directive note is not closed",
    "stage": "source"
  },
  {
    "path": "skills/unclosed/SKILL.md",
    "line": 8,
    "column": 1,
    "severity": "error",
    "rule": "unknown-component",
    "message": "unknown component note",
    "stage": "source"
  },
  {
    "path": "skills/undescribed/SKILL.md",
    "line": 1,
    "column": 1,
    "severity": "warning",
    "rule": "metadata",
    "message": "frontmatter requires a nonempty string description",
    "stage": "source"
  }
]
exit 1
```

## references

`broken-link`, `missing-reference` and `outdated-reference`.

Changed from henia-go (AD-13): each backticked sigil also lints as a
`deprecated-reference` warning.

```scrut
$ lint references --format json
[
  {
    "path": "skills/guide/SKILL.md",
    "line": 8,
    "column": 6,
    "severity": "warning",
    "rule": "broken-link",
    "message": "local reference does not exist: missing.md",
    "stage": "rendered"
  },
  {
    "path": "skills/guide/SKILL.md",
    "line": 8,
    "column": 6,
    "severity": "warning",
    "rule": "relative-skill-link",
    "message": "link missing.md names a Markdown file; write `henia show '<skill>[.<path>][#<section>]'`",
    "stage": "source"
  },
  {
    "path": "skills/guide/SKILL.md",
    "line": 8,
    "column": 35,
    "severity": "warning",
    "rule": "broken-link",
    "message": "Markdown heading anchor does not exist: #nowhere",
    "stage": "rendered"
  },
  {
    "path": "skills/guide/SKILL.md",
    "line": 10,
    "column": 5,
    "severity": "warning",
    "rule": "deprecated-reference",
    "message": "backticked reference `$helper` is deprecated; write :$helper",
    "stage": "source"
  },
  {
    "path": "skills/guide/SKILL.md",
    "line": 10,
    "column": 27,
    "severity": "warning",
    "rule": "deprecated-reference",
    "message": "backticked reference `$absent` is deprecated; write :$absent",
    "stage": "source"
  },
  {
    "path": "skills/guide/SKILL.md",
    "line": 10,
    "column": 28,
    "severity": "warning",
    "rule": "missing-reference",
    "message": "skill reference \"absent\" is absent from scanned artifacts",
    "stage": "rendered"
  },
  {
    "path": "skills/guide/SKILL.md",
    "line": 10,
    "column": 38,
    "severity": "warning",
    "rule": "deprecated-reference",
    "message": "backticked reference `/vanished` is deprecated; write :/vanished",
    "stage": "source"
  },
  {
    "path": "skills/guide/SKILL.md",
    "line": 10,
    "column": 39,
    "severity": "warning",
    "rule": "missing-reference",
    "message": "skill reference \"vanished\" is absent from scanned artifacts",
    "stage": "rendered"
  },
  {
    "path": "skills/guide/SKILL.md",
    "line": 10,
    "column": 54,
    "severity": "warning",
    "rule": "deprecated-reference",
    "message": "backticked reference `@ghost` is deprecated; write :@ghost",
    "stage": "source"
  },
  {
    "path": "skills/guide/SKILL.md",
    "line": 10,
    "column": 55,
    "severity": "warning",
    "rule": "missing-reference",
    "message": "agent reference \"ghost\" is absent from scanned artifacts",
    "stage": "rendered"
  },
  {
    "path": "skills/guide/SKILL.md",
    "line": 12,
    "column": 5,
    "severity": "warning",
    "rule": "outdated-reference",
    "message": "\"legacy-model\" is marked outdated; use \"current-model\"",
    "stage": "rendered"
  }
]
exit 0
```

A link to a file that exists resolves, whether or not the file is linted or in
the library.

```scrut
$ mkdir -p "$T/links/docs" && git -C "$T/links" init -q
> printf '# Readme\n\nSee [build](docs/build.md) and [gone](docs/gone.md).\n' > "$T/links/README.md"
> printf '# Build\n\nText.\n' > "$T/links/docs/build.md"
> lint links README.md --format json
[
  {
    "path": "README.md",
    "line": 3,
    "column": 33,
    "severity": "warning",
    "rule": "broken-link",
    "message": "local reference does not exist: docs/gone.md",
    "stage": "rendered"
  }
]
exit 0
```

A rendered-stage finding takes its column in each harness's rendering, so
harnesses that render an earlier reference at different lengths report it
apart: claude's `Bash` is one character shorter than `` `!bash` ``, codex's
`shell` is as long.

```scrut
$ mkdir -p "$T/columns/skills/commit" "$T/columns/skills/ship" && git -C "$T/columns" init -q
> printf -- '---\nname: commit\ndescription: Commit.\n---\n\n# Commit\n' > "$T/columns/skills/commit/SKILL.md"
> printf -- '---\nname: ship\ndescription: Ship.\n---\n\n# Ship\n\nCommit with `$commit`, check the diff with `!bash`, then follow `$deploy`.\n' > "$T/columns/skills/ship/SKILL.md"
> printf '[harness.claude]\nartifacts = ["skills"]\n\n[harness.codex]\nartifacts = ["skills"]\n\n[harness.codex.tools]\nbash = "shell"\n' > "$T/columns/henia.toml"
> (cd "$T/columns" && henia lint --format json 2>/dev/null) | jq -c '.[] | select(.rule == "missing-reference") | [.line, .column, .harness]'
[8,65,"claude"]
[8,66,"codex"]
```

## similarity

`similar-content` by word-shingle Jaccard and by containment.

Changed from henia-go (AD-9): a whole-number `similarity` prints as serde_json's
`1.0`.

```scrut
$ lint similarity --format json
[
  {
    "path": "skills/three/SKILL.md",
    "line": 8,
    "column": 1,
    "severity": "warning",
    "rule": "similar-content",
    "message": "paragraph has 100.0% word-shingle containment with skills/four/SKILL.md:8; shared phrases: heat until done; low heat until; over low heat; simmer the vegetable; slowly over low",
    "related": [
      {
        "path": "skills/four/SKILL.md",
        "line": 8,
        "column": 1
      }
    ],
    "similarity": 1.0,
    "method": "containment",
    "shared_phrases": [
      "heat until done",
      "low heat until",
      "over low heat",
      "simmer the vegetable",
      "slowly over low"
    ],
    "stage": "source"
  },
  {
    "path": "skills/two/SKILL.md",
    "line": 8,
    "column": 1,
    "severity": "warning",
    "rule": "similar-content",
    "message": "paragraph has 71.4% word-shingle jaccard with skills/one/SKILL.md:8; shared phrases: and review the; broken program and; program and review; repair the broken; the broken program",
    "related": [
      {
        "path": "skills/one/SKILL.md",
        "line": 8,
        "column": 1
      }
    ],
    "similarity": 0.7142857142857143,
    "method": "jaccard",
    "shared_phrases": [
      "and review the",
      "broken program and",
      "program and review",
      "repair the broken",
      "the broken program"
    ],
    "stage": "source"
  }
]
exit 0
```

## semantic

`semantic-content` under the synthetic Model2Vec model in `model/`.

Changed from henia-go (AD-9): a whole-number `similarity` prints as serde_json's
`1.0`.

```scrut
$ lint semantic --format json
[
  {
    "path": "skills/repair/SKILL.md",
    "line": 8,
    "column": 1,
    "severity": "warning",
    "rule": "semantic-content",
    "message": "paragraph may express similar instructions to skills/fix/SKILL.md:8 (cosine 1.000); review meaning and constraints",
    "related": [
      {
        "path": "skills/fix/SKILL.md",
        "line": 8,
        "column": 1
      }
    ],
    "similarity": 1.0,
    "method": "cosine",
    "model": "model",
    "stage": "source"
  }
]
exit 0
```

## slots

`invalid-slot`, `unused-slot`, `unprovided-slot`, `unknown-slot` and
`missing-section`.

```scrut
$ lint slots --format json
[
  {
    "path": "skills/core/SKILL.md",
    "line": 6,
    "column": 5,
    "severity": "error",
    "rule": "invalid-slot",
    "message": "slot code.style: unclosed type \"bogus(\"",
    "stage": "source"
  },
  {
    "path": "skills/core/SKILL.md",
    "line": 6,
    "column": 5,
    "severity": "warning",
    "rule": "unprovided-slot",
    "message": "slot code.style is declared but no provider is selected for it",
    "stage": "rendered"
  },
  {
    "path": "skills/core/SKILL.md",
    "line": 6,
    "column": 5,
    "severity": "warning",
    "rule": "unused-slot",
    "message": "slot code.style is declared but no scanned skill applies it",
    "stage": "rendered"
  },
  {
    "path": "skills/core/SKILL.md",
    "line": 7,
    "column": 5,
    "severity": "warning",
    "rule": "unprovided-slot",
    "message": "slot review.lenses is declared but no provider is selected for it",
    "stage": "rendered"
  },
  {
    "path": "skills/core/SKILL.md",
    "line": 7,
    "column": 5,
    "severity": "warning",
    "rule": "unused-slot",
    "message": "slot review.lenses is declared but no scanned skill applies it",
    "stage": "rendered"
  },
  {
    "path": "skills/core/SKILL.md",
    "line": 8,
    "column": 5,
    "severity": "error",
    "rule": "invalid-slot",
    "message": "slot git.commits is declared with conflicting types keyed(list), unique",
    "stage": "source"
  },
  {
    "path": "skills/core/SKILL.md",
    "line": 10,
    "column": 28,
    "severity": "error",
    "rule": "missing-section",
    "message": "slot git.commits offers section #commits, which the skill does not render",
    "stage": "rendered"
  },
  {
    "path": "skills/core/SKILL.md",
    "line": 17,
    "column": 1,
    "severity": "error",
    "rule": "unknown-slot",
    "message": "\"deploy.targets\" is not declared by any scanned document",
    "stage": "rendered"
  },
  {
    "path": "skills/other/SKILL.md",
    "line": 6,
    "column": 5,
    "severity": "error",
    "rule": "invalid-slot",
    "message": "slot git.commits is declared with conflicting types keyed(list), unique",
    "stage": "source"
  }
]
exit 1
```

## structure

`large-skill`, `large-head` and `duplicate-heading`.

```scrut
$ lint structure --format json
[
  {
    "path": "skills/big/SKILL.md",
    "line": 6,
    "column": 1,
    "severity": "warning",
    "rule": "large-head",
    "message": "5 lines of :::head exceeds 2; leave reference material outside it",
    "stage": "rendered"
  },
  {
    "path": "skills/big/SKILL.md",
    "line": 6,
    "column": 1,
    "severity": "warning",
    "rule": "large-skill",
    "message": "17 lines exceeds 12; consider moving reference material into resources",
    "stage": "source"
  },
  {
    "path": "skills/big/SKILL.md",
    "line": 20,
    "column": 4,
    "severity": "warning",
    "rule": "duplicate-heading",
    "message": "heading repeated; first occurrence on line 16",
    "related": [
      {
        "path": "skills/big/SKILL.md",
        "line": 16,
        "column": 4
      }
    ],
    "stage": "rendered"
  }
]
exit 0
```

## components

The component checks at the source and expanded stages.

Changed from henia-go (AD-4): the `invalid-template` messages are minijinja's.

Changed from henia-go (AD-9): the `invalid-component` message for malformed
YAML is the Rust YAML parser's.

```scrut
$ lint components --format json
[
  {
    "path": ".henia/components/broken.md",
    "line": 0,
    "column": 0,
    "severity": "error",
    "rule": "invalid-component",
    "message": "schema: yaml: line 2: while parsing a flow sequence, expected ',' or ']'",
    "stage": "source"
  },
  {
    "path": ".henia/components/garbled.md",
    "line": 6,
    "column": 1,
    "severity": "error",
    "rule": "invalid-template",
    "message": "syntax error: unexpected end of input, expected end of variable block (in garbled:1)",
    "stage": "source"
  },
  {
    "path": ".henia/components/stale.md",
    "line": 0,
    "column": 0,
    "severity": "warning",
    "rule": "unused-component",
    "message": "component stale is never called",
    "stage": "source"
  },
  {
    "path": ".henia/templates",
    "line": 0,
    "column": 0,
    "severity": "error",
    "rule": "removed-composition",
    "message": "shared templates are removed; declare components in .henia/components",
    "stage": "source"
  },
  {
    "path": "skills/attributes/SKILL.md",
    "line": 8,
    "column": 1,
    "severity": "error",
    "rule": "missing-attribute",
    "message": "badge requires attribute label",
    "stage": "source"
  },
  {
    "path": "skills/attributes/SKILL.md",
    "line": 10,
    "column": 1,
    "severity": "error",
    "rule": "unknown-attribute",
    "message": "badge does not declare attribute shape",
    "stage": "source"
  },
  {
    "path": "skills/attributes/SKILL.md",
    "line": 12,
    "column": 1,
    "severity": "error",
    "rule": "invalid-attribute",
    "message": "badge attribute size: \"huge\" is not one of small, large",
    "stage": "source"
  },
  {
    "path": "skills/attributes/SKILL.md",
    "line": 14,
    "column": 19,
    "severity": "error",
    "rule": "duplicate-attribute",
    "message": "attribute \"label\" is repeated",
    "stage": "source"
  },
  {
    "path": "skills/calls/SKILL.md",
    "line": 12,
    "column": 1,
    "severity": "error",
    "rule": "invalid-template",
    "message": "component garbled: syntax error: unexpected end of input, expected end of variable block (in garbled:1)",
    "stage": "expanded"
  },
  {
    "path": "skills/calls/SKILL.md",
    "line": 14,
    "column": 1,
    "severity": "error",
    "rule": "component-cycle",
    "message": "component loop reaches its own call again",
    "stage": "expanded",
    "notes": [
      "expanded from component .henia/components/loop.md:6"
    ]
  },
  {
    "path": "skills/conditions/SKILL.md",
    "line": 8,
    "column": 1,
    "severity": "error",
    "rule": "unknown-target",
    "message": "unknown target clod; want one of agentskills, chatgpt, claude, claude-upload, codex, cursor, gemini, github, omp, opencode, pi",
    "stage": "expanded"
  },
  {
    "path": "skills/conditions/SKILL.md",
    "line": 12,
    "column": 1,
    "severity": "error",
    "rule": "unknown-variable",
    "message": "no harness declares variable nope",
    "stage": "expanded"
  },
  {
    "path": "skills/forms/SKILL.md",
    "line": 8,
    "column": 1,
    "severity": "error",
    "rule": "wrong-form",
    "message": "note cannot be called in leaf form; want container",
    "stage": "source"
  },
  {
    "path": "skills/forms/SKILL.md",
    "line": 10,
    "column": 1,
    "severity": "error",
    "rule": "wrong-form",
    "message": "badge cannot be called in container form; want leaf",
    "stage": "source"
  },
  {
    "path": "skills/forms/SKILL.md",
    "line": 15,
    "column": 1,
    "severity": "error",
    "rule": "disallowed-child",
    "message": "menu does not allow paragraph children; want list",
    "stage": "source"
  },
  {
    "path": "skills/forms/SKILL.md",
    "line": 18,
    "column": 1,
    "severity": "error",
    "rule": "invalid-body",
    "message": "note requires a body",
    "stage": "source"
  },
  {
    "path": "skills/includes/SKILL.md",
    "line": 12,
    "column": 1,
    "severity": "error",
    "rule": "missing-include",
    "message": "include nothing#usage: unknown skill nothing",
    "stage": "expanded"
  },
  {
    "path": "skills/includes/SKILL.md",
    "line": 14,
    "column": 1,
    "severity": "error",
    "rule": "invalid-include",
    "message": "include takes exactly one of ref and component",
    "stage": "expanded"
  },
  {
    "path": "skills/includes/SKILL.md",
    "line": 16,
    "column": 1,
    "severity": "error",
    "rule": "include-cycle",
    "message": "include of project:includes closes an include cycle",
    "stage": "expanded"
  },
  {
    "path": "skills/layout/SKILL.md",
    "line": 5,
    "column": 3,
    "severity": "error",
    "rule": "removed-composition",
    "message": "henia.layout is removed; compose with components",
    "stage": "source"
  },
  {
    "path": "skills/slotted/SKILL.md",
    "line": 8,
    "column": 1,
    "severity": "error",
    "rule": "invalid-attribute",
    "message": "context attribute slots: slot nowhere.slot is not declared by any package skill",
    "stage": "source"
  },
  {
    "path": "skills/unknown/SKILL.md",
    "line": 8,
    "column": 1,
    "severity": "error",
    "rule": "unknown-component",
    "message": "unknown component gone",
    "stage": "source"
  }
]
exit 1
```

## config

The config checks: `mcp-transport`, `mcp-header`, `config-schema` and
`config-unused` under `henia.toml`, `config-invalid` under
`henia-invalid.toml`.

Changed from henia-go: the `config-schema` message is jsonschema-rs's (AD-9),
and the `config-invalid` message is minijinja's, without Expr's source excerpt
(AD-4).

```scrut
$ lint config --format json
[
  {
    "path": "henia.toml",
    "line": 5,
    "column": 2,
    "severity": "warning",
    "rule": "config-schema",
    "message": "config file config.toml: /approval_policy: \"sometimes\" is not valid under any of the schemas listed in the 'oneOf' keyword",
    "stage": "config",
    "harness": "codex"
  },
  {
    "path": "henia.toml",
    "line": 7,
    "column": 2,
    "severity": "warning",
    "rule": "config-unused",
    "message": "profile codex reads no statusline",
    "stage": "config",
    "harness": "codex"
  },
  {
    "path": "henia.toml",
    "line": 13,
    "column": 2,
    "severity": "error",
    "rule": "mcp-transport",
    "message": "MCP server docs sets neither command nor url",
    "stage": "config"
  },
  {
    "path": "henia.toml",
    "line": 16,
    "column": 2,
    "severity": "error",
    "rule": "mcp-transport",
    "message": "MCP server both sets both command and url",
    "stage": "config"
  },
  {
    "path": "henia.toml",
    "line": 25,
    "column": 1,
    "severity": "error",
    "rule": "mcp-header",
    "message": "MCP server remote header X-Key references a variable as neither $NAME nor Bearer $NAME",
    "stage": "config"
  },
  {
    "path": "henia.toml",
    "line": 26,
    "column": 1,
    "severity": "error",
    "rule": "mcp-header",
    "message": "MCP server remote header X-Auth uses Bearer $NAME outside Authorization",
    "stage": "config"
  },
  {
    "path": "henia.toml",
    "line": 30,
    "column": 1,
    "severity": "error",
    "rule": "mcp-header",
    "message": "MCP server local sets headers without url",
    "stage": "config"
  }
]
exit 1
```

```scrut
$ lint config --format json --config henia-invalid.toml
[
  {
    "path": "henia-invalid.toml",
    "line": 3,
    "column": 2,
    "severity": "error",
    "rule": "config-invalid",
    "message": "config file main: codex forwards environment variables by name only; write each reference as \"$NAME\" of its own name",
    "stage": "config"
  }
]
exit 1
```

## custom

A project module importing a std define, a module without a stage, an inline
`[[lint.rules]]` rule, `[lint] disable` and a skill's `henia.lint.disable`.

```scrut
$ lint custom --format json
[
  {
    "path": "skills/notes/SKILL.md",
    "line": 10,
    "column": 1,
    "severity": "warning",
    "rule": "todo-marker",
    "message": "TODO marker in TODO: describe usage."
  },
  {
    "path": "skills/notes/SKILL.md",
    "line": 12,
    "column": 4,
    "severity": "warning",
    "rule": "repeated-usage",
    "message": "Usage repeats; first on line 8",
    "stage": "rendered"
  },
  {
    "path": "skills/notes/SKILL.md",
    "line": 14,
    "column": 1,
    "severity": "error",
    "rule": "no-fixme",
    "message": "FIXME left in FIXME: remove the repeat.",
    "stage": "source"
  }
]
exit 1
```

`lint test` runs every module's examples and fails the module without a stage.

```scrut
$ lint custom test
.henia/lint/team/markers.md: todo-marker declares no stage; set stage: source, expanded, rendered in the module frontmatter
exit 1
```
