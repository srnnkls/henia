---
description: Artifact names repeated across the scanned artifacts.
stage: source
---

# Duplicates

## duplicate-skill

Two artifacts of one kind cannot share a name; the later one shadows the first.

```sq
(rule duplicate-skill
  :message "duplicate {@dup.kind} name \"{@dup.name}\"; first defined in {@original.file}"
  :at @dup-head @dup
  :related @original-head @original
  (file :artifact ?a :position ?p (frontmatter)? @original-head) @original
  (file :artifact ?a :position (after ?p) (frontmatter)? @dup-head) @dup
  (not (file :artifact ?a :position (before ?p))))
```
