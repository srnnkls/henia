---
description: Size of skills, commands, agents and hybrid heads.
stage:
  large-skill: source
  large-head: rendered
params:
  max-lines: 500
  max-head-lines: 150
---

# Structure

## large-skill

Long artifacts crowd the context window; move reference material into resources.

```sq
(rule large-skill
  :message "{@file.lines} lines exceeds {$max-lines}; consider moving reference material into resources"
  (file :kind /^(skill|command|agent)$/ :lines (> $max-lines)) @file)
```

### Matches

```md max-lines=2
---
name: example
description: An example skill.
---
one
two
three
```

### Passes

```md
---
name: example
description: An example skill.
---
# Short
```

## large-head

A hybrid skill carries its `:::head` blocks upfront in every invocation; keep
them to routes, hard rules and context, and leave reference material dynamic.

```sq
(rule large-head
  :message "{@block.lines} lines of :::head exceeds {$max-head-lines}; leave reference material outside it"
  (directive :name "head" :lines (> $max-head-lines)) @block)
```

### Matches

```md max-head-lines=2
---
name: example
description: An example skill.
---
:::head
one
two
three
:::
```

### Passes

```md
---
name: example
description: An example skill.
---
:::head
Routes.
:::
```
