# Lint rules

`henia lint` checks a skill package's contents with rules written as
[henia query](query.md) patterns. The standard rules run by default, and
projects and users add their own rules beside them.

Make a skill with two problems:

```bash
git init deploy-skills && cd deploy-skills
mkdir -p skills/deploy
cat > skills/deploy/SKILL.md <<'EOF'
---
name: deploy
description: Ship a release to production.
---

# Deploy

Read the [runbook](reference/runbook.md) first.

## Usage

Run `make release`.

## Usage

Tag the commit.
EOF
```

```console
$ henia lint skills --strict
skills/deploy/SKILL.md:8:11: warning [broken-link] local reference does not exist: reference/runbook.md
skills/deploy/SKILL.md:8:11: warning [relative-skill-link] link reference/runbook.md names a Markdown file; write `henia show '<skill>[.<path>][#<section>]'`
skills/deploy/SKILL.md:14:4: warning [duplicate-heading] heading repeated; first occurrence on line 10
Error: lint found 3 diagnostic(s)
```

Errors fail lint. Warnings fail it only under `--strict`. `--disable` turns
rules off by id, and `--format json` prints the diagnostics with their `stage`,
their `related` locations and, for similarity findings, `similarity`,
`method`, `shared_phrases` and `model`.

Lint exits 0 when it finds nothing that fails the run, 1 when it does, and 2
on a usage error, a configuration error, a module that does not compile or a
path it cannot read. An unknown rule id is such an error, and suggests the
nearest one:

```console
$ henia lint skills --disable duplicate-headings
Error: unknown lint rule "duplicate-headings"; did you mean duplicate-heading?
```

## What lint reads

Without paths, lint scans the project's package: the `skills`, `commands` and
`agents` directories that `henia.toml` names, at the project root and in
`.henia/`, plus the sources of its harness `files`. A directory argument yields
its skills, commands and agents, and the resources and references inside skill
directories; other Markdown is left out. A file argument is always linted.
Git-ignored files below each scanned path are skipped.

References resolve against everything lint can know, never a hand-kept list:

- the scanned files;
- the skills of the project's skill packages, transitively. Lint reads them for
  their names and anchors and never lints them.
- the commands and agents built into each harness in `henia.toml`, from its
  profile's `commands` and `agents`.

Lint follows no remote links. It expands and renders skills itself, for each
harness `henia build` builds, so it needs no build output; see
[stages](#stages).

## Stages

Lint runs in four stages. Each sees a different tree and runs its own rules:

| Stage | Sees | Runs |
|---|---|---|
| `source` | each file as written | directive syntax, component calls and declarations, templates, metadata, deprecated references, duplicates, similarity, skill size |
| `expanded` | each document after [component expansion](components.md#expansion), per harness | calls that expansion generates, includes, conditions, component output |
| `rendered` | each document as `henia show` renders it for the harness, every section included; hybrid heads apart | applied and offered slots, rendered headings, head size, links and references |
| `config` | `[shared]` and each harness's config, rendered as `henia build` renders it, for every harness whose `artifacts` include `config` | [config checks](#config-checks) |

A finding of the expanded or rendered stage that holds for some harnesses
only names them before its message, as in
`codex: project:git has no section tagging`. A finding on output a component
generated points at the call, with a note per component on the way:

```text
skills/rollback/SKILL.md:8:1: error [unknown-attribute] routes does not declare attribute order
  note: expanded from component .henia/components/steps.md:6
```

`--format json` gives each diagnostic its `stage`, and `harness` and `notes`
where it has them.

### Component checks

Henia checks components itself, at the source stage for authored calls and at
the expanded stage for generated ones. Each check is an error unless marked:

| Id | Reports |
|---|---|
| `duplicate-attribute` | an attribute key given twice in one call |
| `unclosed-directive` | a container without its closing fence |
| `invalid-markup` | Markdown or frontmatter that does not parse |
| `unknown-component` | a directive no component declares |
| `missing-attribute` | a `required` attribute left out |
| `unknown-attribute` | an attribute the component does not declare |
| `invalid-attribute` | a value its type rejects, or a slot no package skill declares |
| `invalid-body` | a body the component does not take or requires; `::body` missing or placed twice |
| `disallowed-child` | a body node outside `body.children` |
| `wrong-form` | a call in a form the component does not declare, or text output that is not inline |
| `invalid-template` | a template that does not parse or fails to render; a body variable no skill or harness knows |
| `unknown-field` | a component template variable that is neither an attribute nor a known value, in any branch |
| `invalid-component` | a declaration whose schema does not parse, or that takes a built-in's name |
| `unused-component` | a warning: a project component nothing calls |
| `removed-composition` | a `.henia/templates` directory or a `henia.layout` key |
| `missing-include` | an include of an unknown document, section or component |
| `invalid-include` | an include without exactly one of `ref` and `component`, or of a component whose body is not `none` |
| `include-cycle` | includes that reach back to their own document |
| `unknown-target` | a `when` or `unless` target no harness configures |
| `unknown-variable` | a `when` or `unless` variable no harness declares |
| `component-cycle` | a component whose output reaches its own call again |

`removed-composition` and `unused-component` name a path without a line.
Templates render with [minijinja](https://docs.rs/minijinja) under strict
undefined, so `unknown-field` reads every variable a template names, dead
branches included.

### Deprecated references

`deprecated-reference` is a source-stage warning on each backticked sigil,
such as `` `$deploy` ``, naming the directive that replaces it. It reads
skills, the Markdown files in their directories, commands, agents and the
sources of the project's harness `files`. Any other document named to lint is
skipped, even one a skill maps in with `henia.resources.package`: outside an
artifact the same spans quote code, such as `` `$var` `` or `` `@dataclass` ``.
In a project of its own:

```bash
cd .. && git init ship-skills && cd ship-skills
mkdir -p skills/deploy skills/ship
printf -- '---\nname: deploy\ndescription: Deploy.\n---\n\n# Deploy\n' > skills/deploy/SKILL.md
printf -- '---\nname: ship\ndescription: Ship a release.\n---\n\n# Ship\n\nFollow `$deploy`, then `$announce`.\n' > skills/ship/SKILL.md
printf '[harness.claude]\n' > henia.toml
```

```console
$ henia lint skills
skills/ship/SKILL.md:8:8: warning [deprecated-reference] backticked reference `$deploy` is deprecated; write :$deploy
skills/ship/SKILL.md:8:24: warning [deprecated-reference] backticked reference `$announce` is deprecated; write :$announce
skills/ship/SKILL.md:8:25: warning [missing-reference] skill reference "announce" is absent from scanned artifacts
```

A backticked sigil still resolves as a reference, so `missing-reference`
reports it too. `henia fmt --references` rewrites each one, to the sugar when
it reads back as the same reference and else to the long form, and
`henia fmt --check --references` reports the files it would rewrite and exits
1:

```console
$ henia fmt --check --references skills
skills/ship/SKILL.md
Error: 1 file(s) would change
$ henia fmt --references skills
$ tail -1 skills/ship/SKILL.md
Follow :$deploy, then :$announce.
```

### Config checks

Config checks point at the `henia.toml` key they concern, in the
highest-precedence layer that sets it: `henia.local.toml`, then the project's
`henia.toml`.

| Id | Reports |
|---|---|
| `mcp-transport` | a `[shared.mcp.<server>]` that sets neither or both of `command` and `url` |
| `mcp-header` | `headers` on a server without `url`, or a header value other than a literal, `$NAME`, or `Bearer $NAME` on `Authorization` |
| `config-invalid` | a profile config expression that fails, such as a codex env reference naming another variable |
| `config-schema` | a warning: a rendered config file its harness schema rejects |
| `config-unused` | a warning: a harness input, such as `statusline`, that the profile deciding the harness's config files never reads |

`mcp-transport` and `mcp-header` hold for all harnesses; the others name the
harness they concern. In the project above, its references rewritten:

```bash
cat > henia.toml <<'EOF'
artifacts = ["skills", "config"]

[harness.claude]

[shared.mcp.docs]
command = "docs-mcp"
url = "https://example.com/mcp"
EOF
```

```console
$ henia lint
henia.toml:5:2: error [mcp-transport] MCP server docs sets both command and url
skills/ship/SKILL.md:8:24: warning [missing-reference] skill reference "announce" is absent from scanned artifacts
Error: lint found 2 diagnostic(s)
```

With network access, `config-schema` checks against the schema each harness
publishes, so a warning from the current upstream Claude Code schema can join
these.

## Standard rules

Two layers of modules run by default. satz's standard library, named `std`,
holds the rules any Markdown corpus needs; Henia's layer, named `henia`, holds
the rules about skills, references and slots:

| Module | Rules and stages | Params and data |
|---|---|---|
| `henia/structure` | `large-skill` (source); `large-head` (rendered) | `max-lines` (500), `max-head-lines` (150) |
| `henia/metadata` | `metadata`, `stale-review`, `invalid-markup` (source) | `max-age-days` (180) |
| `henia/references` | `relative-skill-link` (source); `broken-link`, `missing-reference` (rendered) | `builtin` from Henia |
| `henia/duplicates` | `duplicate-skill` (source) | |
| `henia/slots` | `invalid-slot` (source); `unused-slot`, `unprovided-slot`, `unknown-slot`, `missing-section` (rendered) | |
| `std/structure` | `duplicate-heading` (rendered); define `repeated-heading` | |
| `std/links` | `outdated-reference` (rendered) | `outdated` map |
| `std/duplicates` | `duplicate-content` (source) | `min-words` (12) |
| `std/similarity` | `similar-content`, `semantic-content` (source); define `paragraph-at` | `min-words` (12), `similarity`, `containment`, `threshold` (0, off) |

satz's modules declare no stage; Henia runs them at the stages the table
gives. `henia lint test` runs the examples of every module, the standard
modules included:

```console
$ henia lint test
38 lint examples passed
```

It exits 1 when an example fails.

## Configuration

`henia.toml` tunes rules and holds one-off rules. Back in the deploy project:

```bash
cd ../deploy-skills
cat > henia.toml <<'EOF'
[lint]
disable = ["large-head"]

[lint.config.duplicate-heading]
severity = "error"

[lint.config.large-skill]
max-lines = 600

[lint.config.outdated-reference.outdated]
"old-model-id" = "replacement-model-id"

[[lint.rules]]
id = "no-make"
query = '(paragraph :matches /\bmake /) @p'
message = "Use the mise task, not make."
EOF
```

```console
$ henia lint skills
skills/deploy/SKILL.md:8:11: warning [broken-link] local reference does not exist: reference/runbook.md
skills/deploy/SKILL.md:8:11: warning [relative-skill-link] link reference/runbook.md names a Markdown file; write `henia show '<skill>[.<path>][#<section>]'`
skills/deploy/SKILL.md:12:1: warning [no-make] Use the mise task, not make.
skills/deploy/SKILL.md:14:4: error [duplicate-heading] heading repeated; first occurrence on line 10
Error: lint found 4 diagnostic(s)
```

- `disable` turns rules off by id.
- `[lint.config.<id>]` sets `severity` and overrides the rule's params and data
  tables. Each value is parsed against its default: a number param takes a
  number, and a list or table takes the same shape. An unknown key or rule is
  an error that suggests the nearest name.
- `[[lint.rules]]` declares a rule inline with `id`, `query` and `message`, and
  optionally `severity`, `at`, `related`, `params` and `data`.
- A skill turns a rule off for itself with `henia.lint.disable` in its
  frontmatter.

## Modules

A module is a Markdown file of rules. Save this as
`.henia/lint/team/headings.md`:

````md
---
stage: rendered
data:
  banned: [usage]
---

## repeated-usage

A document keeps a single Usage section.

```sq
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
````

```console
$ henia lint skills --disable duplicate-heading,no-make
skills/deploy/SKILL.md:8:11: warning [broken-link] local reference does not exist: reference/runbook.md
skills/deploy/SKILL.md:8:11: warning [relative-skill-link] link reference/runbook.md names a Markdown file; write `henia show '<skill>[.<path>][#<section>]'`
skills/deploy/SKILL.md:14:4: warning [repeated-usage] Usage repeats; first on line 10
```

- The frontmatter sets `stage`, `description`, `params` and `data`. `stage`
  is `source`, `expanded` or `rendered`, or a table from rule id to stage.
  `henia lint test` fails for a rule without one, and lint runs it at the
  source stage. Inline rules run at the source stage.
- Each `## <rule-id>` section explains its rule in prose, defines it in a
  ```` ```sq ```` block, and tests it with ```` ```md ```` examples under
  `### Matches` and `### Passes`. A Matches example must make its rule report;
  a Passes example must not. Blocks fenced ```` ```tq ```` or ```` ```hq ````,
  the language's earlier names, read the same.
- An example overrides params in its fence info, as in ```` ```md max-lines=2 ````
  or ```` ```md outdated.old=new ````.
- The module name is its path relative to the layer, without `.md`, as in
  `team/headings`.

Lint loads modules from these layers, in order:

1. satz's `std` and Henia's `henia` modules;
2. `.henia/lint/` in each skill package, named `<package>/<module>`;
3. `lint/` in the user config directory, `$HENIA_CONFIG_DIR` or else
   `$XDG_CONFIG_HOME/henia`, unless the project sets
   [`isolation = true`](runtime.md#isolation);
4. the project's `.henia/lint/`;
5. inline rules.

Rule ids and module names are unique across all layers, and nothing shadows
anything. To change a standard rule, configure it, or disable it and compose a
replacement.

### Forms

- `(rule id :key value ... pattern...)` defines a rule: a query whose rows
  become diagnostics. One module may give an id several clauses.
- `(define (name ?var @capture ...) pattern...)` names a pattern. Callers pass
  the variables and captures it binds; every other variable stays local to each
  use. A define that calls itself or is defined more than once is
  [recursive](query.md#defines).
- `(import module)` brings in a module's defines, as `(import std/structure)`
  brings in `repeated-heading`. Names that would collide are an error.

Frontmatter `params` scalars become `$`-prefixed values, as `{$max-lines}` in
a message or `(> $max-lines)` in a pattern. `data` maps and lists become
`row` nodes outside any file, with `:table`, `:key` or `:index`, and `:value`.
A Markdown table's rows are `row` nodes as well, inside their `table`, with
`:header` and a `cell` per column; see [henia query](query.md#types).

References are `reference` nodes with `:kind` (`skill`, `command`, `agent`,
`tool` or `file`), `:name`, `:anchor` and `:label`, whichever form they are
written in: the directive `:skill[git]`, the sugar `:$git`, or a deprecated
backticked sigil. `(reference :kind "skill") @r` matches each skill
reference.

### Rule keys

| Key | Meaning |
|---|---|
| `:severity` | `warning` (default) or `error` |
| `:message` | text with `{@c}` (path:line), `{@c.line}`, `{@c.column}`, `{@c.text}`, `{@c.lines}`, `{@c.KEY}`, a value capture `{@n}`, `{@n.percent}` or `{@n.3}`, `{?var}`, `{$param}` and `{shared}`; a `{?var}` counts as a use of the variable, and rows that print different values stay separate diagnostics |
| `:at @a @b` | location: the first of these captures that matched; else the first capture |
| `:related @c ...` | related location, chosen the same way |
| `:focus ?var` | moves the location to the variable's first occurrence in the node |
| `:score @capture` | fills `similarity` from a score capture |
| `:method name` | `jaccard`, `containment` or `cosine`; fills `method` |
| `:shared @a @b` | fills `shared_phrases` and `{shared}` with up to five shared phrases |

### Grouped rules

A rule may end with a [`(group ...)`](query.md#grouping) clause, whose filters
take params. Saved as `.henia/lint/team/reach.md`, this one flags skills that
no other skill links to:

````md
---
stage: source
params:
  min-inbound: 1
---

## unreferenced-skill

Every skill is linked from at least one other skill.

```sq
(rule unreferenced-skill
  :message "{@t.id} has {@n} inbound links; under {$min-inbound}"
  :at @t
  (skill :id ?s) @t
  (skill :id (not ?s) (link :target ?s) @l)?
  (group @t (count @l @n (< $min-inbound))))
```
````

```console
$ henia lint skills
skills/deploy/SKILL.md:1:1: warning [unreferenced-skill] deploy has 0 inbound links; under 1
skills/deploy/SKILL.md:8:11: warning [broken-link] local reference does not exist: reference/runbook.md
skills/deploy/SKILL.md:8:11: warning [relative-skill-link] link reference/runbook.md names a Markdown file; write `henia show '<skill>[.<path>][#<section>]'`
skills/deploy/SKILL.md:12:1: warning [no-make] Use the mise task, not make.
skills/deploy/SKILL.md:14:4: error [duplicate-heading] heading repeated; first occurrence on line 10
skills/deploy/SKILL.md:14:4: warning [repeated-usage] Usage repeats; first on line 10
Error: lint found 6 diagnostic(s)
```

Grouped rows feed `:at`, `:related`, `{@n}` and `{?var}` unchanged, and a
collected capture locates at its first node.

### Table rules

A rule can pair each `data` row with each document and keep the pairs that a
top-level [`(not ...)`](query.md#joins) misses. Saved as
`.henia/lint/team/axes.md`, this one reports each axis a Conventions table
leaves out:

````md
---
stage: source
data:
  axes: [Errors, Effects]
---

## missing-axis

A Conventions table has a row per axis.

```sq
(rule missing-axis
  :message "Conventions has no {?axis} row"
  :at @s
  (row :table axes :value ?axis)
  (file :path ?p (section :title "Conventions") @s)
  (not (file :path ?p (section :title "Conventions"
    (table (row (cell :column "Axis" :text ?axis)))))))
```
````

```bash
mkdir -p notes
cat > notes/errors.md <<'EOF'
## Conventions

| Axis | Rule |
| --- | --- |
| Errors | Wrap them with context. |
EOF
```

```console
$ henia lint notes/errors.md
notes/errors.md:1:1: warning [missing-axis] Conventions has no Effects row
```

### Facts lint adds

Lint rules see the document tree that queries see, plus these facts:

- `file`:
  - `:kind` is `skill`, `command`, `agent`, `resource` or `document`;
  - typed artifacts also carry `:name` and `:artifact` (`kind:name`);
  - `:path` is relative to the skill, or outside any skill the path lint was
    given;
  - `:file` is the path on disk.
- `problem` nodes under a file, with `:kind` `frontmatter` or `markup` and a
  `:message`.
- `directive` nodes carry their attributes typed by their package's component
  declarations; see [henia query](query.md#values).
- `entry` nodes under `frontmatter`, one per scalar, with a dotted `:key`,
  `:value`, `:index` for list items, and `:tag` (YAML type, as in `!!str`).
- `slot` nodes for `henia.slots` and `henia.provides` entries and `:slot[...]`
  directives, with `:role` (`declare`, `provide` or `apply`), `:slot`, `:type`,
  `:priority`, `:section`, `:found`, `:external` and `:error`. A provided
  slot's `:external` is `true` when `[package] fills` names it or a slot
  enclosing it. A declaration's `:provided` is `true` when slot resolution, as `henia slots --explain` runs it, selects
  a provider of the slot, a sub-slot or an enclosing slot.
- `reference` nodes also carry `:artifact` (`kind:name`).
- `link` and `image` facts:
  - `:dest` is the destination as written;
  - `:exists`, `:anchored` and `:valid` are `true` or `false`;
  - `:problem` holds an inspection error;
  - a `henia show` code span in rendered text is a link too, with `:ref`,
    `:name` and `:artifact`.
- `:position` orders nodes by file path, then offset, which gives "first
  occurrence" across files.
- `:dynamic true` marks source nodes whose text holds a template expression.

## Similarity

`similar-content` and `semantic-content` compare each paragraph of at least
`min-words` words with the earliest earlier paragraph above a threshold.
`duplicate-content` reports exact copies, and paragraphs matched lexically are
left out of the semantic check. Both rules stay off until a threshold is set:

```toml
[lint.config.similar-content]
similarity = 0.7   # word-shingle Jaccard
containment = 0.9  # shared shingles over the shorter paragraph

[lint.semantic]
enabled = true
model = "minishlab/potion-retrieval-32M"

[lint.config.semantic-content]
threshold = 0.35   # calibrate against accepted and rejected examples
```

`model` names a Model2Vec model by Hugging Face repo id and resolves it in the
local Hugging Face cache: `$HF_HUB_CACHE`, else `$HF_HOME/hub`, else
`$XDG_CACHE_HOME/huggingface/hub`, else `~/.cache/huggingface/hub`.
`revision` selects a ref, `main` by default, or a commit hash. A model missing
from the cache is an error naming the expected path; fetch it with
`hf download minishlab/potion-retrieval-32M`.

`model_path` instead names a local Model2Vec directory holding
`tokenizer.json`, `config.json` and `model.safetensors`. `~` and `$VAR` expand
first; a relative path then resolves against the configuration file that
declares it. `model` and `model_path` exclude each other; a later
configuration layer that sets either replaces both. Lint downloads no models
and calls no servers for them. Inference runs in process through satz, with
[model2vec-rs](https://github.com/MinishLab/model2vec-rs), and loads the
model once, only when a semantic rule runs.

[Model2Vec](https://github.com/MinishLab/model2vec) embeddings find related
wording with little lexical overlap. They lose token order and cannot tell
whether two instructions mean the same: a negated sentence may score higher
than a valid paraphrase. Findings ask for review and never rewrite content.
[Paragraph similarity](paragraph-similarity.md) has the evaluation.
