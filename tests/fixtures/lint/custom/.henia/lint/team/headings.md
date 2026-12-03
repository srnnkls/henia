---
stage: rendered
data:
  banned: [usage]
---

# Headings

## repeated-usage

A document keeps a single Usage section.

```hq
(import std/structure)

(rule repeated-usage
  :message "{@h.text} repeats; first on line {@first.line}"
  :at @h
  (repeated-heading @first @h ?text)
  (row :table banned :value ?text))
```

### Matches

```md
## Usage

## Usage
```

### Passes

```md
## Setup

## Setup
```
