---
description: Links and references that point nowhere.
stage:
  broken-link: rendered
  missing-reference: rendered
  relative-skill-link: source
---

# References

## broken-link

Local links, images and `henia show` references must name files and heading
anchors that exist. Targets whose anchors only exist once rendered are skipped.
A `henia show` address is an error when it names no skill, a file or section
its skill lacks, or a bare skill name more than one package besides the
project holds, which `henia show` cannot resolve once those packages are
installed together.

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

## relative-skill-link

A skill reaches its own Markdown files and other skills' files through
`henia show` addresses, which resolve wherever the skill is installed. A
relative link to a `.md` file only resolves in the source tree. Links to
scripts and other assets stay relative. A package that requires `henia show`
addresses sets the rule's `severity` to `error`.

```sq
(rule relative-skill-link
  :message "link {@l.url} names a Markdown file; write `henia show '<skill>[.<path>][#<section>]'`"
  (file :kind /^(skill|resource)$/ (link :url /(?i)^[^:?#]*\.md(#.*)?$/) @l))
```

### Matches

```md
---
name: example
description: An example skill.
---
See [the guide](reference/guide.md).
```

```md
---
name: example
description: An example skill.
---
See [slots](../review/SKILL.md#slots).
```

### Passes

```md
---
name: example
description: An example skill.
---
Run [the script](scripts/check.sh), read [usage](#usage) or the
[upstream docs](https://example.com/guide.md).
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
