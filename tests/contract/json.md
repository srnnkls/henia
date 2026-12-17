# Command matrix: JSON output

The JSON shapes of `lint --format json`, `query --json`, `slots --json` and
`ls --json`, as henia-go v0.1.0-alpha.37 emits them (AD-16, AD-17): objects
indented by two spaces, keys in the order shown, empty optional keys omitted.

## Fixture

A project skill that declares, provides and applies slots and carries a broken
link, a duplicate heading and an undeclared slot; a global package skill
provides a keyed slot from a section.

```scrut
$ T=$(pwd -P); G="$T/data/henia/packages/global"; P="$T/repo"
> henia() { env HENIA_HARNESS=none XDG_DATA_HOME="$T/data" XDG_CACHE_HOME="$T/cache" XDG_STATE_HOME="$T/state" XDG_CONFIG_HOME="$T/config" henia "$@"; }
> mk() { mkdir -p "$(dirname "$1")"; printf -- "$2" > "$1"; }
> mk "$G/acme/skills/guide/SKILL.md" '---\nname: guide\ndescription: House style.\nhenia:\n  provides:\n    code.style.go: {section: go}\n---\n\n# Guide\n\n## Go\n\nRun gofmt.\n'
> mkdir -p "$P" && git -C "$P" init -q && cd "$P"
> mk .henia/skills/code/SKILL.md '---\nname: code\ndescription: Code workflows.\nhenia:\n  slots:\n    code.style:\n    code.check: keyed(list(command))\n  provides:\n    code.check.go: {command: go vet ./...}\n---\n\n# Code\n\nSee [the notes](notes.md).\n\n## Steps\n\nOne.\n\n## Steps\n\nTwo.\n\n:slot[code.style code.check nowhere]\n'
> echo staged
staged
```

## Lint

One object per finding: `path`, `line`, `column`, `severity`, `rule`,
`message`, then `related`, `similarity`, `method`, `shared_phrases`, `model`,
`stage`, `harness` and `notes` when set.

```scrut
$ henia lint --format json 2> /dev/null
[
  {
    "path": ".henia/skills/code/SKILL.md",
    "line": 14,
    "column": 6,
    "severity": "warning",
    "rule": "broken-link",
    "message": "local reference does not exist: notes.md",
    "stage": "rendered"
  },
  {
    "path": ".henia/skills/code/SKILL.md",
    "line": 14,
    "column": 6,
    "severity": "warning",
    "rule": "relative-skill-link",
    "message": "link notes.md names a Markdown file; write `henia show '<skill>[.<path>][#<section>]'`",
    "stage": "source"
  },
  {
    "path": ".henia/skills/code/SKILL.md",
    "line": 20,
    "column": 4,
    "severity": "warning",
    "rule": "duplicate-heading",
    "message": "heading repeated; first occurrence on line 16",
    "related": [
      {
        "path": ".henia/skills/code/SKILL.md",
        "line": 16,
        "column": 4
      }
    ],
    "stage": "rendered"
  },
  {
    "path": ".henia/skills/code/SKILL.md",
    "line": 24,
    "column": 1,
    "severity": "error",
    "rule": "unknown-slot",
    "message": "\"nowhere\" is not declared by any scanned document",
    "stage": "rendered"
  }
]
[1]
```

## Query

One object per row, keyed by capture name. A node carries `address`, `attrs`,
`lines` and `text` before `type`; `skill` and `file` nodes omit `lines` and
`text`.

```scrut
$ henia query '(heading :level 2) @h' --json --limit 2
[
  {
    "h": {
      "address": "code#steps",
      "attrs": {
        "level": "2"
      },
      "lines": [
        5,
        5
      ],
      "text": "Steps",
      "type": "heading"
    }
  },
  {
    "h": {
      "address": "code#steps-1",
      "attrs": {
        "level": "2"
      },
      "lines": [
        9,
        9
      ],
      "text": "Steps",
      "type": "heading"
    }
  }
]
```

```scrut
$ henia query '(skill :id "guide") @s' --json | sed "s|$T/||"
[
  {
    "s": {
      "address": "guide",
      "attrs": {
        "dir": "data/henia/packages/global/acme/skills/guide",
        "id": "guide",
        "name": "guide",
        "package": "acme",
        "ref": "guide"
      },
      "type": "skill"
    }
  }
]
```

No rows print the notice, also in JSON mode.

```scrut
$ henia query '(heading :level 6) @h' --json
henia query: no matches
```

## Slots

`slots --json` emits the declarations, providers, consumers and problems of
the requested slots.

```scrut
$ henia slots code.style code.check nowhere --json | sed "s|$T/||"
{
  "declarations": [
    {
      "slot": "code.check",
      "type": "keyed(list(command))",
      "path": "repo/.henia/skills/code/SKILL.md"
    },
    {
      "slot": "code.style",
      "type": "keyed(list)",
      "path": "repo/.henia/skills/code/SKILL.md"
    }
  ],
  "providers": [
    {
      "slot": "code.check.go",
      "skill": "code",
      "path": "repo/.henia/skills/code/SKILL.md",
      "tier": "project",
      "priority": "normal",
      "explicit": false,
      "status": "selected",
      "value": "go vet ./...",
      "ref": "project:code"
    },
    {
      "slot": "code.style.go",
      "skill": "guide",
      "path": "data/henia/packages/global/acme/skills/guide/SKILL.md",
      "tier": "global",
      "priority": "fallback",
      "explicit": false,
      "status": "selected",
      "section": "go",
      "ref": "acme:guide"
    }
  ],
  "consumers": [
    {
      "slot": "code.style",
      "skill": "code",
      "path": "repo/.henia/skills/code/SKILL.md",
      "tier": "project"
    },
    {
      "slot": "code.check",
      "skill": "code",
      "path": "repo/.henia/skills/code/SKILL.md",
      "tier": "project"
    },
    {
      "slot": "nowhere",
      "skill": "code",
      "path": "repo/.henia/skills/code/SKILL.md",
      "tier": "project"
    }
  ],
  "problems": [
    {
      "slot": "nowhere",
      "kind": "undeclared",
      "path": "repo/.henia/skills/code/SKILL.md"
    },
    {
      "slot": "nowhere",
      "kind": "undeclared",
      "path": "-"
    }
  ]
}
```

## Ls

`ls --json` emits each library skill with its sections; `digest` is the
skill's 64-hex SHA-256 revision.

```scrut
$ henia ls --json | sed "s|$T/||"
[
  {
    "id": "project:code",
    "name": "code",
    "package": "project",
    "tier": "project",
    "path": "repo/.henia/skills/code/SKILL.md",
    "description": "Code workflows.",
    "digest": "[0-9a-f]{64}", (regex)
    "sections": [
      {
        "anchor": "code",
        "title": "Code",
        "level": 1,
        "start": 0,
        "end": 105
      },
      {
        "anchor": "steps",
        "title": "Steps",
        "level": 2,
        "start": 36,
        "end": 52
      },
      {
        "anchor": "steps-1",
        "title": "Steps",
        "level": 2,
        "start": 52,
        "end": 105
      }
    ]
  },
  {
    "id": "acme:guide",
    "name": "guide",
    "package": "acme",
    "tier": "global",
    "path": "data/henia/packages/global/acme/skills/guide/SKILL.md",
    "description": "House style.",
    "digest": "[0-9a-f]{64}", (regex)
    "sections": [
      {
        "anchor": "guide",
        "title": "Guide",
        "level": 1,
        "start": 0,
        "end": 27
      },
      {
        "anchor": "go",
        "title": "Go",
        "level": 2,
        "start": 9,
        "end": 27
      }
    ]
  }
]
```
