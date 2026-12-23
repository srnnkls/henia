---
description: Slot declarations, providers and applications in skills.
stage:
  invalid-slot: source
  unused-slot: rendered
  unprovided-slot: rendered
  unknown-slot: rendered
  missing-section: rendered
---

# Slots

## invalid-slot

`henia.slots` and `henia.provides` entries and `:slot[...]` directives must
parse, and one slot must not be declared with different types.

```sq
(rule invalid-slot
  :severity error
  :message "{@s.error}"
  (slot :error /./) @s)

(rule invalid-slot
  :severity error
  :message "slot {?name} is declared with conflicting types {?type}, {@other.type}"
  :at @slot
  (slot :role declare :slot ?name :type ?type) @slot
  (slot :role declare :slot ?name :type (after ?type)) @other)

(rule invalid-slot
  :severity error
  :message "slot {?name} is declared with conflicting types {@other.type}, {?type}"
  :at @slot
  (slot :role declare :slot ?name :type ?type) @slot
  (slot :role declare :slot ?name :type (before ?type)) @other)
```

### Matches

```md
---
name: example
description: An example skill.
henia:
  slots:
    code.style: bogus(
---
# Example
```

### Passes

```md
---
name: example
description: An example skill.
henia:
  slots:
    code.style:
---
# Example
```

## unused-slot

A declared slot needs a `:slot[...]` directive in a scanned skill that applies
it, a sub-slot of it or an enclosing slot.

```sq
(rule unused-slot
  :severity warning
  :message "slot {?name} is declared but no scanned skill applies it"
  (slot :role declare :slot ?name) @slot
  (not (slot :role apply :slot (covers ?name)))
  (not (slot :role apply :slot (within ?name))))
```

### Matches

```md
---
name: example
description: An example skill.
henia:
  slots:
    review.lenses:
---
# Example
```

### Passes

```md
---
name: example
description: An example skill.
henia:
  slots:
    review.lenses:
---
# Example

:slot[review.lenses.go]
```

```md
---
name: example
description: An example skill.
henia:
  slots:
    review.lenses:
---
# Example

:slot[review]
```

## unprovided-slot

A declared slot needs a provider that slot resolution selects, as
`henia slots --explain` shows it: one of the slot, a sub-slot of it or an
enclosing slot, across the scanned skills, the skill packages, the global
packages and the `[slots]` tables of `henia.toml`. A provider that
`[slots."<slot>"] disable` turns off does not count.

```sq
(rule unprovided-slot
  :severity warning
  :message "slot {@slot.slot} is declared but no provider is selected for it"
  (slot :role declare :provided false) @slot)
```

### Matches

```md
---
name: example
description: An example skill.
henia:
  slots:
    review.lenses:
---
# Example

:slot[review.lenses]
```

### Passes

```md
---
name: example
description: An example skill.
henia:
  slots:
    review.lenses:
  provides:
    review.lenses.go:
---
# Example

:slot[review.lenses]
```

```md
---
name: example
description: An example skill.
henia:
  slots:
    review.lenses:
  provides:
    review.lenses:
---
# Example

:slot[review.lenses]
```

## unknown-slot

A provided or applied slot must lie within a slot that a scanned skill or a
skill package declares, so `code.style.go` needs `code.style` or
`code.style.go` declared. A provided slot may also lie within one that
`[package] fills` in the package's `henia.toml` names.

```sq
(rule unknown-slot
  :severity error
  :message "\"{?name}\" is not declared by any scanned document"
  (slot :role /^(provide|apply)$/ :slot ?name) @ref
  (not (slot :role declare :slot (covers ?name)))
  (not (slot :role provide :slot ?name :external true)))
```

### Matches

```md
---
name: example
description: An example skill.
henia:
  provides:
    code.style.go:
---
# Example
```

```md
---
name: example
description: An example skill.
---
# Example

:slot[git.commits]
```

### Passes

```md
---
name: example
description: An example skill.
henia:
  slots:
    code.style:
  provides:
    code.style.go:
---
# Example
```

## missing-section

A `section` offer in `henia.provides` must name a heading the skill renders
for the harness, either its own or one a component or include renders.

```sq
(rule missing-section
  :severity error
  :message "slot {@s.slot} offers section #{@s.section}, which the skill does not render"
  (slot :role provide :found false) @s)
```

### Matches

```md
---
name: example
description: An example skill.
henia:
  slots:
    git.commits:
  provides:
    git.commits: {section: commits}
---
# Example

:slot[git.commits]
```

### Passes

```md
---
name: example
description: An example skill.
henia:
  slots:
    git.commits:
  provides:
    git.commits: {section: commits}
---
# Example

:slot[git.commits]

## Commits
```
