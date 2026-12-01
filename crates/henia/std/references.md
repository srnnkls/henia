---
description: Links and references that point nowhere.
stage: rendered
---

# References

## broken-link

Local links, images and `henia show` references must name files and heading
anchors that exist. Targets whose anchors only exist once rendered are skipped.

```sq
(rule broken-link
  :message "invalid link {@l.dest}"
  (_ :valid "false") @l)

(rule broken-link
  :message "local reference does not exist: {@l.dest}"
  (_ :exists "false") @l)

(rule broken-link
  :severity error
  :message "{@l.problem}"
  (_ :problem /./) @l)

(rule broken-link
  :message "Markdown heading anchor does not exist: {@l.dest}"
  (_ :anchored "false") @l)
```

### Matches

```md
See [the guide](missing.md).
```

### Passes

```md
# Usage

See [usage](#usage).
```

## missing-reference

Skill, command and agent references must name a scanned artifact, a skill of
a dependency, or a command or agent built into a configured harness. Plain
documents are skipped: outside an artifact the same spans quote code, such as
tq `$params` and `@captures`.

```sq
(rule missing-reference
  :message "{@l.kind} reference \"{@l.name}\" is absent from scanned artifacts"
  (file :kind (not "document") (reference :kind /^(skill|command|agent)$/ :artifact ?a) @l)
  (not (file :artifact ?a))
  (not (row :table "builtin" :value ?a)))
```

### Matches

```md
---
name: example
description: An example skill.
---
Use `$missing`.
```

### Passes

```md
---
name: example
description: An example skill.
---
Use `$example`.
```
