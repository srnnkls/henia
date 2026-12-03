---
params:
  marker: TODO
---

# Markers

## todo-marker

Open work belongs in task state, not in a skill.

```hq
(rule todo-marker
  :message "{$marker} marker in {@p.text}"
  (paragraph :text /TODO/) @p)
```

### Matches

```md
TODO: write this.
```

### Passes

```md
Done.
```
