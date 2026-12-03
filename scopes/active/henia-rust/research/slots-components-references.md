# Henia v0.1.0-alpha.37: inventory of artifact content semantics

All `file:line` citations are relative to `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/`. I oriented with `gestalt map`, then read the code. I modified nothing.

**Key files (absolute):**
- `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/internal/slots/{slots.go,resolve.go,explain.go}`
- `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/internal/cli/{slots.go,resolve.go,fmt.go}`
- `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/internal/config/config.go`
- `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/internal/lint/{slots.go,components.go,rendered.go}` and `internal/lint/std/{slots.md,references.md,metadata.md}`
- `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/internal/components/*.go`
- `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/internal/reference/*.go`
- `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/internal/transform/transform.go`
- `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/internal/templating/absent.go`
- `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/internal/expression/expression.go`
- `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/internal/markup/{markup.go,attributes.go,tree.go,document.go,write.go,render.go,unwrap.go}`
- `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/internal/pipeline/{pipeline.go,harness.go}`
- `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/internal/defaults/henia.toml`
- `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/internal/preload/project.go`

**Design docs:**
- `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37/scopes/active/components/design.md` (identical to the copy at `/Users/srnnkls/projects/henia/scopes/active/components/design.md`)
- `/Users/srnnkls/projects/henia/scopes/draft/reference-directives/scope.md` (draft, **not implemented in alpha37**)
- `/Users/srnnkls/projects/henia/scopes/draft/slot-content/scope.md` (draft; parts appear implemented)

---

## 1. Slots

### 1.1 Slot types

**Wire.** In frontmatter, `henia.slots: {<slot>: <type-string-or-null>}` (`slots/slots.go:152`). The type grammar is parsed by `ParseType` (`slots.go:46-77`):
- base: `list` | `unique`
- optional value: `(command|text|path|skill)`. `skill` is accepted and means the default.
- optional wrapper: `keyed(...)`
- examples: `list`, `unique(text)`, `keyed(list(command))`
- a null value means `Untyped` = `keyed(list)` (`slots.go:30,215`)
- canonical printing is `Type.String()` (`slots.go:32-44`); JSON uses `MarshalText`, so it emits the same string (`slots.go:91`)

**Go representation.**
- `Type{Keyed bool, Unique bool, Value Value}` (`slots.go:15`): two bools, so four composers.
- `Value` is a string enum. `SkillValue = ""` is an empty-string sentinel; the others are `command`, `text`, `path` (`slots.go:23-28`).

**Errors (exact text):**
- `unclosed type %q` (`:51,59`)
- `unknown value %q in type %q (use skill, command, text or path)` (`:66`)
- `unknown type %q (use list, unique or keyed(...), each optionally of command, text or path)` (`:76`)
- `slot %s: %w` (`:219`)
- `slot %s: the type is %T, expected a string such as keyed(list)` (`:223`)

### 1.2 Slot names and sub-slots

- Regex `^[A-Za-z0-9_-]+(\.[A-Za-z0-9_-]+)*$`; error `invalid slot name %q` (`slots.go:121-127`).
- Dotted keys are sub-slots. `Within(name, slot)` is equality or a `slot.` prefix (`:130`). `related` means within in either direction (`:134`).
- `Resolution.Owner(slot)` walks up the dot prefixes to the nearest declaration (`resolve.go:227-241`).
- **Sentinel:** when no declaration exists anywhere, every slot is owned by `Owner{Type: Untyped}` with an empty `Path`, and everything counts as known and declared (`resolve.go:228-229,249`). Explain prints this as `untyped: no declarations installed` (`explain.go:134-135`).
- `known(slot)` means the owner exists and is either the slot itself or keyed (`resolve.go:243-246`). A sub-slot of a non-keyed slot is therefore `unknown`.

### 1.3 Offers (`henia.provides`)

**Wire.** In frontmatter, `henia.provides: {<slot>: null | {priority, section, command, text, path}}`. Parsed by `offer()` at `slots.go:226-261`.

**Go representation.** `Offer{Slot, Priority, Explicit bool, Section string, Value string, Kind Value}` (`slots.go:112`).
- Offer kind:
  - whole skill: `Kind=""` and `Section=""`
  - section: `Section != ""`
  - command, text or path: `Kind` set and `Value` carries the payload
- `Explicit` is true only when `priority` is written in the entry.

**Rules and errors:**
- `henia.%s must be a map of slot names` (`:197`)
- `slot %s: the offer is %T, expected a map with priority, section, command, text or path` (`:233`)
- `slot %s: %s is %T, expected a string` (`:238`)
- `slot %s: unknown priority %q (use force, normal or fallback)` (`:243`)
- `slot %s: an offer takes one of command, text and path` (`:250`)
- `slot %s: unknown key %q (use priority, section, command, text or path)` (`:254`)
- `slot %s: a section offers the skill, not a %s` (`:258`)

**Priority** is an `int` newtype; lower wins (`slots.go:80-87`):

| Name | Rank | How it arises |
|---|---|---|
| `force` | 50 | entry only |
| `normal` | 100 | implied for the project tier |
| `dependency` | 500 | implied for the dependency tier; Go name is the unexported `inherited` |
| `fallback` | 1000 | implied for the global tier |

- Only `force`, `normal` and `fallback` are writable (`:89`). `dependency` exists only by implication.
- `String()` prints `dependency` for 500 and otherwise falls back to the integer (`:95-105`).
- Tier to implied priority is `Tier.priority()` (`resolve.go:26-34`). Tiers are the strings `project`, `dependency`, `global` (`resolve.go:14-22`; `library/library.go:27-29`).

### 1.4 Config-side provide and disable (`henia.toml`)

**Wire.** `[slots."<slot>"]` with `disable = ["<pkg>:<skill>", ...]` and `provide = ["<pkg>:<skill>[#<section>]", ...]` (`config/config.go:34,48-71`).
- Nested tables are flattened by `flattenSlots`: `[slots.code.style]` is the same as `[slots."code.style"]` (`config.go:489-528`).
- Errors: `slots.%s: want a slot table`, `slots.%s: configured twice; use one table per slot`.

**Provide.** `slots.Provide` (`resolve.go:57-91`):
- Repeated entries are deduplicated.
- Each entry gets an offer at the target skill's tier priority. It is not explicit and carries only an optional `section`.
- A missing skill becomes a problem on a pseudo-skill whose `Path` is the config path: `slot %s: no skill %s to provide it`.
- Package configs are read too (`cli/slots.go:166-180`). A load error becomes a pseudo-skill problem.

**Disable.** `off()` matches when the provider's slot is within the disabled key and the ref is listed (`resolve.go:324-331`). Status becomes `disabled`.

### 1.5 Applications: the `:slot[...]` directive

**Wire.** A text directive `:slot[a b c]`, optionally `{.inline}` (`slots.go:269-295`).
- It must be inline, i.e. text form (`attrs["inline"]=="true"`).
- The label is split on whitespace.
- A label containing `{{` is ignored, so templated labels are skipped.
- The built-in declaration is `slot`: form text, body text, attribute `class` (list) (`components/builtin.go:14`).

**Rendering.**
- String path: each application becomes the preload ``!`henia slots --markdown|--inline <slots>` `` (`slots.go:297-303`; `transform.go:116`).
- Tree path: `transform.Listings` produces the same preload (`transform.go:433-457`).
- `henia show` and the build resolve that preload in-process (`cli/resolve.go:28-31,103-107`). The preload regex is `^henia slots --(markdown|inline)((?: [A-Za-z0-9_.-]+)+)$` (`preload/project.go:12`).

### 1.6 Resolution (`Evaluate`, `resolve.go:148-225`)

1. Every skill `Problem` becomes a row of kind `invalid`.
2. Declarations are collected. The **first** declaration of a slot becomes the owner. A slot with more than one distinct type gives one `conflict` row per owner path.
3. Each offer becomes a `*Provider`. Status starts as `selected`.
   - Not known: status `unknown`, plus an `unknown` row.
   - Disabled: status `disabled`.
   - Otherwise `assign` runs (`resolve.go:333-351`). Its errors set status `invalid`, store the error in `Reason` and add an `invalid` row:
     - `%s takes a skill, not a %s`
     - `%s needs a %s`
     - for path: `os.Stat` of `dir(skill)/value`, and the error text is the `Reason`; on success `Value` becomes the joined absolute path.
4. Applications become `Consumer`s. An application that is not declared gives an `undeclared` row.
5. Shadowing: among `selected` and `shadowed` providers, a provider is shadowed by another with **strictly lower** priority whose slot encloses it. `ShadowedBy` keeps the best such provider (`:199-208`). Equal ranks coexist.
6. A `unique` owner with more than one distinct `Path` among the selected providers of the **exact** slot gives a `conflict` row with `Path "-"` (`:210-223`).

**Specificity for unique slots.** `specific()` and `answers()` (`resolve.go:305-322`): for a request, the selected provider of the most specific sub-key within the request supersedes the enclosing provider. `Select` re-marks the superseded provider as a `shadowed` copy (`:291-295`).

**Provider status** is a string: `selected`, `shadowed`, `disabled`, `unknown`, `invalid` (`resolve.go:101-110`). `ShadowedBy *Provider` is nil when not shadowed. `Reason` is `""` unless invalid.

### 1.7 Row states

`Row{Slot, Kind, Path, Value, provider}` (`resolve.go:93-99`). `Kind` is overloaded:

| Kind value | Meaning |
|---|---|
| `project`, `dependency`, `global` | a selected provider row |
| `none` | requested slot with no provider; `Path "-"` |
| `invalid` | problem |
| `unknown` | problem |
| `undeclared` | problem |
| `conflict` | problem |

- `Row.Problem()` means the kind is neither `none` nor a tier (`:388-390`).
- Sentinel: `Path "-"` marks request-level or aggregate rows.
- `Rows(requested, check)` (`:252-273`):
  - with `check` set, it returns only problems;
  - otherwise it returns selected rows answering the requests (in tier order), then problems relevant to them, then an `undeclared` or `none` row per request; rows are deduplicated.
- Text line format: `slot\tkind\tpath[\tvalue]` (`:380-386`). For providers, path is `henia show <ref[#section]>`, single-quoted when not shell-safe (`library/address.go:78-85`).

### 1.8 `henia slots` CLI (`cli/slots.go:21-108`)

**Flags:** `--check`, `--explain`, `--json`, `--markdown`, `--inline`, `--skill` (repeatable), `--key` (repeatable), plus the runtime flags.

**Flag errors:**
- `--check takes no slots, --explain, --json, --markdown or --inline`
- `--explain, --json, --markdown and --inline are exclusive`
- `--check takes no --skill`
- `--key needs --skill`

**Behaviour:**
- With no args and no mode flag (other than `--markdown`/`--inline`), it prints nothing and exits 0 (`:59-61`).
- `--check` fails with `slots found %d problem(s)`, where `%d` is the number of all rows (`:93-95`).
- `--skill` collects the slots that the skill's rendered body preloads. `--key k` rewrites each one as `<slot>.<k>` (`:110-142`).

**Output formats:**
- **`--markdown`**: one line per row, ``- `slot`: <pointer>`` (`resolve.go:434-440`). The pointer is (`resolve.go:455-479`):
  - `no provider`
  - `<kind>`, or ``<kind> in `path` ``
  - for command: `` `value` ``
  - for text: the raw value
  - for path: `` `henia show <ref>.<module>` `` when the file is inside the skill dir, else `` `value` ``
  - for skill: `` `henia show ref[#section]` ``
- **`--inline`** (`resolve.go:394-432`; content from `cli/resolve.go:66-98`):
  - problem: ``henia: slot `X`: <pointer>``
  - command: a bash fence
  - text: verbatim
  - path: the file content
  - skill or section: the rendered body or section
  - identical content is printed once, headed `` `a`, `b`:\n\n ``
  - nested preloads are substituted up to depth 4 (`inlineDepth`), after which output falls back to Markdown (`cli/resolve.go:13,60`)
  - error texts: `henia: %s: %s has no section %q`, `henia: slots not resolved: %v`
- **`--explain`** (`explain.go:10-98`):
  - `<request>`
  - `  undeclared: no skill declares this slot or an enclosing one`
  - `  <slot> (<typing>)`, where typing is one of: `(undeclared)`, `(T, untyped: no declarations installed)`, `(T, declared by P)`, `(T of S, declared by P)`
  - `    applied by a, b`
  - `    %-8s <skill> [<tier>, <priority> from tier|entry] <path>`
  - `      = value`
  - `      by X [..] for S, more specific, P` or `      by X [..] for S, P`
  - for unknown: `<owner> is <T>, not keyed` or `no declaration covers this slot`
  - for invalid: the `Reason`
  - `    no providers`
  - `    conflict: %s admits one provider, %d are selected`
  - trailing `invalid|conflict <slot> <path>` lines for problems not otherwise explained
- **`--json`**: `Resolution.Select(args)`, indented (`cli/slots.go:83-85`; struct tags at `resolve.go:112-146`):
  - `{"declarations":[{slot,type,path}], "providers":[{slot,skill,path,tier,priority,explicit,status,value?,section?,ref,reason?,shadowed_by?:<Provider, recursive>}], "consumers":[{slot,skill,path,tier}], "problems":[{slot,kind,path,value?}]}`
  - `type` and `priority` are strings
  - empty arrays are `[]`, never null (`:149,276`)

### 1.9 Lint

Rules in `lint/std/slots.md`, using `slot` elements built by `lint/slots.go:14-136` with attrs `role` (declare/provide/apply), `slot`, `type`, `priority`, `section`, `found`, `error`, `provided`:
- `invalid-slot` (source):
  - `{@s.error}`
  - `slot {?name} is declared with conflicting types {?type}, {@other.type}`
- `unused-slot` (warning): `slot {?name} is declared but no scanned skill applies it`
- `unprovided-slot` (warning): `slot {@slot.slot} is declared but no provider is selected for it`
- `unknown-slot`: `"{?name}" is not declared by any scanned document`
- `missing-section`: `slot {@s.slot} offers section #{@s.section}, which the skill does not render`

Component attributes typed `slot` or `list` of `slot` are checked at the source stage (`lint/components.go:429-465`), reported as `invalid-attribute` with `%s attribute %s: slot %s is not declared by any package skill`.

### 1.10 Relations

- Slots consume the library tiers and refs (`pkg:skill`).
- Section offers depend on heading anchors from goldmark auto IDs (`library.Section`).
- Applications are directives.
- Rendering goes through preload syntax.
- Component attributes can be typed `slot`.

---

## 2. Components

### 2.1 Declaration files

**Wire.** `.henia/components/<name>.md` (project) shadows `<user>/components/<name>.md` (`components/load.go:23-43`). The user root is `UserRoot`, set only for the project package (`build/build.go:369-371`; `lint/components.go:161-163`); the design doc says it is `$XDG_CONFIG_HOME/henia`. Dependency packages load their own components.
- The component name is the filename without `.md`. I found no grammar check on it.
- A `.henia/templates` directory gives `removed-composition`: `shared templates are removed; declare components in .henia/components`.

**Schema.** YAML frontmatter decoded with `KnownFields(true)`, so unknown keys are errors (`declaration.go:71-104`):

| Key | Values | Notes |
|---|---|---|
| `form` | `container`, `leaf`, `text` | **required**: an empty value fails |
| `doc` | string | |
| `attributes.<n>` | `{type, of, required, default, values, matches, doc}` | |
| `body` | `{kind: markdown\|text\|none (default markdown), children: [..], required: bool}` | |
| `render` | `expand` (default) \| `keep` | |

- The body of the file is the template (`Declaration.Template`).
- Go type: `Declaration{Name, Path, Forms []string, Doc, Attributes, Body, Render, Template, Builtin, Open}` (`declaration.go:39-50`). Sentinel: `Path == ""` means built-in.
- Attribute types (`:33`): `string`, `boolean`, `number`, `list`, `enum`, `slot`, `skill`, `ref`. `of` ∈ `slot`, `skill`, `ref`, `string`.

**Schema errors:**
- `schema: %w`
- `form %q: want one of container, leaf, text`
- `body.kind %q: want one of markdown, text, none`
- `render %q: want one of expand, keep`
- `attribute %s: type %q: want one of …`
- `of %q: only a list takes one of …`
- `values: an enum and only an enum takes values`
- `matches: %w` (the pattern is anchored `^(?:…)$`)
- `default %v: not a scalar or list`
- `default: %w`
- `%s is a built-in component`
- `head must have form container`

All of these load as `invalid-component` (`load.go:15,62`).

### 2.2 Built-ins (`builtin.go:5-19`)

| Name | Forms | Body | Attributes | Open |
|---|---|---|---|---|
| `head` | container | markdown | – | no; overridable, the user decl is marked `Builtin` |
| `include` | leaf | none | `ref` (ref), `component` (string) | yes |
| `when`, `unless` | container | markdown | `target` (list) | yes |
| `slot` | text | text | `class` (list) | no |
| `contents` | text | text | – | no |
| `related` | text, container | markdown | – | no |
| `body` | leaf | none | – | no |

`Reserved` covers every built-in except `head` (`:36-39`).

### 2.3 Attribute coercion (`declaration.go:190-257`)

| Type | Coercion | Error |
|---|---|---|
| boolean | `""` becomes `true`; a bare key yields `"true"` | `%q is not a boolean` |
| number | float64 | `%q is not a number` |
| enum | must be in `values` | `%q is not one of %s` |
| list | whitespace fields, each checked by `of` | – |
| `skill` | `reference.ParseAddress`; must be skill kind with no resource and no anchor | `%q is not a skill name` |
| `ref` | `reference.ParseAddress` | address errors (see 3.2) |
| `matches` | regex check | `%q does not match %s` |

- Zero values: `false`, `0.0`, `[]string{}`, `""`, or the default if one is set (`:244-257`).
- `slot` values are not checked for existence here. That happens only in lint (section 1.9).
- I found no resolution check for `skill`/`ref` beyond syntax: **unknown**.

### 2.4 Call forms

| Form | Syntax | How it is detected |
|---|---|---|
| text | `:n[label]{attrs}` | `attrs["inline"]=="true"` |
| leaf | `::n[label]{attrs}` | not inline, not fenced |
| container | `:::n{attrs} … :::` | fence ≥ 3 colons (`expand.go:160-168`; `check.go:165-173`) |

### 2.5 Source check (`check.go:27-106`)

Diagnostics with their exact messages:
- `unknown-component`: `unknown component %s`
- `wrong-form`: `%s cannot be called in %s form; want %s`
- `unknown-attribute`: `%s does not declare attribute %s` (skipped when `Open`)
- `invalid-attribute`: `%s attribute %s: %v`
- `missing-attribute`: `%s requires attribute %s`
- `invalid-body`: `%s takes no body` or `%s requires a body`
- `disallowed-child`: `%s does not allow %s children; want %s` (sections are dissolved first)
- `removed-composition`: `henia.layout is removed; compose with components`
- `invalid-template` (template parse error)
- `unknown-field`: `field %s is neither an attribute of %s nor a known skill value`. This is static: it checks root-level `.x` and `$.x` fields; fields inside range/with are skipped (`:296-390`).
- `unused-component` (warning): `component %s is never called` (non-built-ins only)
- markup errors are passed through with their ID, e.g. `duplicate-attribute`, `unclosed-directive`, default `invalid-markup`

Other rules:
- Directives inside a `text`-kind body are not scanned (`:96-98`).
- All diagnostic IDs are listed at `diagnostic.go:8-27`. Levels are the strings `error` and `warning`.

### 2.6 Expansion (`expand.go`, `include.go`, `graph.go`)

**Loop.**
- Expansion runs to a fixpoint (`expand.go:55-66`).
- A directive is expanded inside-out: `settle` expands the body first (`:136-143`).
- `done` marks an item as finished, `kept` marks a directive left for the harness, `sealed` marks included items that must not be re-expanded.

**Kept directives.** A built-in, or a declaration with `render: keep`, stays as a directive. It is validated after the loop (`:104-106,145-152`).

**Template data** (`:420-442`), in order, later layers overwriting earlier ones:
1. every Known name set to nil;
2. every harness variable name set to nil;
3. the current target's variables;
4. the unit's values (frontmatter, then `henia.variables`, then harness variables);
5. the attribute values;
6. `body`: a string, for text-kind bodies only.

Execution uses `missingkey=error` together with `BlankAbsent` (`:475-500`).

**Output checks:**
- The output is parsed as markup.
- A text-form call must produce exactly one paragraph: `text component %s must produce inline Markdown`.
- `::body` must be placed at most once: `component %s places ::body %d times`.
- `component %s does not place its body with ::body` when a markdown body is non-empty and the component is not `head`.
- Cycle detection uses the backtrace: `component %s reaches its own call again` (`component-cycle`).
- `component %s: %v` (`invalid-template`), `component %s output: %v` (`invalid-markup`), `template no longer matches its file`.

**Backtraces.**
- Each generated item carries `Backtrace []markup.Call{Directive, Component Origin}`.
- Notes: `expanded from component %s:%d`, `produced by component %s:%d`.

**`head`.** The component output replaces the children inside the head; the fences are kept (`:319-328`).

**`when` / `unless`** (`:252-292`):
- `target` holds when the current target is listed.
- Any other attribute names a harness variable and holds on string equality.
- All conditions are ANDed. `when` keeps the body when they hold; `unless` keeps it when they do not.
- Errors: `unknown target %s; want one of %s` and `no harness declares variable %s`. On error the directive is kept unresolved.

**`include`** (`include.go`):
- Exactly one of `ref` and `component`; otherwise `include takes exactly one of ref and component` (`invalid-include`).
- `component=` must name a declared, non-built-in component with body kind `none`:
  - `include names unknown component %s` (`missing-include`)
  - `include component %s must be a declared component whose body kind is none`
  - the remaining attributes are passed as that component's arguments
- `ref=` resolves to a document. The order is:
  1. a package-qualified ref is used as is;
  2. otherwise the same package;
  3. otherwise a unique match across packages.
  - Errors: `unknown %s %s`, `%s %s is ambiguous across packages %s`, `include names unknown %s`, `%s has no section %s`, `include of %s closes an include cycle` (with `included from f:l:c` notes) (`:68-156`).
  - Non-skill kinds are keyed as `<kind>/<name>`.
- The graph node state is an int enum `pending`, `expanding`, `expanded` (`graph.go:29-35`). `Key{Package, Name, Resource}` prints as `pkg:name<resource>`.
- Section selection uses rendered heading anchors (`graph.go:111-150`).

**Doc/code mismatch.** The design doc (`design.md:107,111`) says `include{template=…}`, but the code uses `component=` (`include.go:18`).

### 2.7 Pipeline position (`pipeline.go:300-327`, `add()` `:189-235`)

1. Prepare templates the frontmatter.
2. The skill body is templated (section 5).
3. The body is parsed.
4. Components expand.
5. `Finish` runs `transform.Listings`, which expands slot, contents and related.
6. `RenderDocument`: head split, link rewrite, directive format, references.

`pipeline.Known` (`:398-419`) is the union of every skill's frontmatter keys, every `henia.variables` key and every harness variable name across the package.

---

## 3. References

The directive form, the sugar and `deprecated-reference` exist **only in the draft** `scopes/draft/reference-directives`. In alpha37 there are no matches for `CodeSpans` or `deprecated-reference`. The single-backtick code span is the **only** live form.

### 3.1 Kinds and sigils (`reference/address.go:12`; `reference.go:11-19`)

| Sigil | Kind |
|---|---|
| `$` | skill |
| `/` | command |
| `@` | agent |
| `#` | file |
| `!` | tool |

`Type` is a string enum.

### 3.2 Parsing

**`reference.Parse`** (`reference.go:41-87`) is used for rendering:
- The span must be a single-backtick code span: no adjacent backtick, a single text child.
- The content must match `^([$/@#!])([a-zA-Z0-9._/-]+)$`.
- `$`, `/`, `@` additionally need the name to match `^[a-z0-9][a-z0-9._-]*$`.
- `#` needs a `.` or `/` in the name.
- **No anchors** in sigil references, because `#` is not in the charset.
- Fields: `Reference{Type, Name, Raw, Resource, Module, Anchor, Start, End}`. `Resource`, `Module` and `Anchor` are filled only by `Shown`.

**`reference.Recognize`** (`recognize.go`) is used by lint and the corpus. It runs the hq `(reference @r ?kind ?name)` define from `lint/std/references.md:12-17`, which has the same patterns.

**`Shown`** (`reference.go:89-114`):
- Pattern: `` `henia show '?ADDR'? ``.
- Skill addresses only.
- Yields anchor, resource and module.

**Addresses.** `ParseAddress` (`address.go:32-57`):
- Grammar: `[sigil | kind:] [pkg:] name [ /path | .module ] [#anchor]`.
- Only skill, agent and command are addressable.
- Errors: `%s names a %s, which has no document`, `%s is not an address`.
- `String()` gives `kind:[pkg:]name<resource>[#anchor]`.

### 3.3 Rendering per harness (`transform.go:248-327`)

| Reference | Output |
|---|---|
| tool | `` `Tools[name]` `` if `[harness.X.tools]` maps it; else unchanged |
| skill that is served and not self | `` `henia show <name>` `` |
| any other kind | `[harness.X.references].<kind>` template executed with `{Name, Type, Raw}`, wrapped in backticks unless the output contains `*`, `[` or `]` |
| no template, or template error | **left unchanged**; errors are swallowed |

- A skill is served when it is not projected to the harness or `henia.auto_invoke` is false (`pipeline/harness.go:86-97`).
- Default templates exist only for `skill` (`defaults/henia.toml:23-103`):

| Harness | Skill template |
|---|---|
| claude, cursor | `/{{.Name}}` |
| codex | `${{.Name}}` |
| chatgpt | `@{{.Name}}` |
| opencode | `skill({name: "{{.Name}}"})` |
| gemini | `activate_skill({name: "{{.Name}}"})` |
| pi, omp | `/skill:{{.Name}}` |
| claude-upload, github, agentskills | none |

- Command, agent and file references are left as written by default.
- Lint re-recognizes rendered skill syntax through `pipeline.ReferenceSyntax(template)`. This works only when the template holds exactly one `{{.Name}}` and no other action (`harness.go:112-122`).

**Markdown links.** `renderLinks` (`transform.go:329-387`) rewrites relative links to library files as `henia show` commands.

### 3.4 Unresolved references and lint (`references.md`; links from `library/corpus.go:375-473`)

- `missing-reference`: `{@l.ref} reference "{@l.name}" is absent from scanned artifacts`. It covers skill, command and agent, and skips names in the `builtin` table.
- Tool and file references get no missing-reference check. File references feed `broken-link` through `url`/`dest`.
- `broken-link` messages: `invalid link …`, `local reference does not exist: …`, `{@l.problem}`, `Markdown heading anchor does not exist: …`.
- `outdated-reference`: `"{key}" is marked outdated; use "{value}"`.

**Labels.** References have none in alpha37. Directive labels are `Element.Text`.

---

## 4. Templating and expressions

### 4.1 Absent-value blanking

`templating.BlankAbsent` appends `| henia_absent` to every action pipe that declares no variable. `henia_absent` maps nil to `""` (`templating/absent.go:10-68`). Nil values therefore print blank (test: `absent_test.go:5-14`).

### 4.2 Template sites

1. **Frontmatter strings**, recursively through maps and lists (`transform.go:48-59,153-168,216-243`):
   - Context: frontmatter, overwritten by `henia.variables`, overwritten by harness variables.
   - Default `missingkey`. A missing key then probably prints blank as well (Go passes it to `henia_absent` as nil); I inferred this, no test covers it.
   - Extra function: `required "x"` always fails with `block %q is required`.
   - Error wrapping: `transform frontmatter %q: %w`, `parse template:`, `execute template:`.
2. **Skill/resource body**: `components.TemplateBody` (`components/body.go:12-43`; called at `pipeline.go:313-317`):
   - Runs only when the body contains `{{`.
   - `{{` inside code spans and code blocks is escaped as literal.
   - `missingkey=error`.
   - Data: Known names set to nil, then variables, then values.
   - Error: an `invalid-template` diagnostic at line offset+1, column 1, and the body is left untemplated.
   - The design doc says bodies have no template actions (`design.md:39`), but the code still templates them and `docs/build.md:91-106` documents it.
3. **Component templates** (section 2.6): `missingkey=error`, `BlankAbsent`, a hidden `henia_mark` function for line mapping, and the static `unknown-field` check.
4. **Reference templates** (`transform.go:297-327`): no `Funcs`, cached in a `sync.Map`, data `map[string]string{Name, Type, Raw}`. A missing key presumably prints `<no value>` (Go default for a map of strings): **unknown, not tested**.
5. **Catalog skill**: `defaults/henia/SKILL.md` executed with `[]Entry{Name, Description}`; `template.Must` at init (`build/catalog.go:21-27,62`).

### 4.3 Expressions (expr-lang, `expression/expression.go`)

- Compile options: `Env`, `MaxNodes(2048)`, `DisableBuiltin("now")`, `Optimize(false)`.
- Source limit: more than 16384 bytes fails with `expression exceeds 16384 bytes`.
- Predicate mode adds `AsBool` and `WarnOnAny`. No production code uses it: every call passes `false`, and `Test` is unused.
- VM `MemoryBudget` is 100000.
- `Test` error text: `predicate returned %T, expected bool`.

Sites:
- profile `computed` fields and `files` (`profile/profile.go:226,239,331,381`). Environment: `input`, `settings`, `native`, `ctx{name, profile, path, variables, tools, keys, install, install_dir}`, `toolNames`, `merge`, `require` (`:56-74`).
- harness config files (`profile/config.go:93-97,149,174`). Environment: `shared`, `harness`, `ctx`, `merge`, `require`.
- `require(v, msg)` fails with `msg` when `v` is nil or `""`.

---

## 5. Directives in general and `henia fmt`

### 5.1 Syntax (`markup/markup.go`, `attributes.go`)

**Names.** First character `[A-Za-z_]`, then also digits, `-` and `.` (`markup.go:116-123`).

**Container.** `:::+ name {attrs}`; a blank is allowed after the fence.
- Close: a line of only colons, at least as long as the opening fence, indented less than 4.
- Only the innermost open container can close. Code and HTML blocks own their lines (`:213-240`).
- Unclosed: `unclosed-directive`, `directive %s is not closed`.

**Leaf.** `::name[label]{attrs}` must fill the whole line. Otherwise it is not a directive and falls back to a paragraph (`:167-211`).

**Text.** `:name[label]{attrs}`. `[` must follow the name directly. An unclosed label gives `unclosed inline directive` (no ID) (`:249-284`).

**Attributes** (`attributes.go:27-92`):
- `key=value`, `key="json-escaped"`, `key='raw'`, bare `key` (= `"true"`), `#id`, `.class`.
- Repeated classes concatenate. Any other repeated key gives `duplicate-attribute`: `attribute %q is repeated`.
- Errors:
  - `invalid directive attributes`
  - `unclosed directive attributes`
  - `missing %c value`
  - `invalid attribute name`
  - `attribute %q: missing value|unclosed quoted value|invalid quoted value`
  - `attribute %q is not valid UTF-8`, `attribute %q contains an invalid XML character`
  - `unexpected %q in directive attributes`
  - `unexpected text after directive attributes`
- Error type: `markup.Error{Line, Column, ID, Message}`, formatted as `L:C: [id: ]msg`. Lists are kept sorted (`:19-31`).

### 5.2 Tree and items

- Element and Item kinds are strings: `file`, `frontmatter`, `section`, `heading`, `paragraph`, `code`, `html`, `rule`, `list`, `item`, `quote`, `table`, `row`, `cell`, `directive`, `link`, `image`, `text`.
- Attributes are stringly typed: `name`, `inline="true"`, `level`, `lang`, `info`, `ticks`, `ordered`, `id`, `title`.
- Source: `tree.go:19-31,147-249,341-381`; `document.go:27-48`.
- Section anchors come from goldmark `AutoHeadingID`.

### 5.3 Render formats (`markup.go:293-418`; mapping at `pipeline/harness.go:124-132`)

The harness setting `directives` accepts `""`, `xml`, `markdown`, `md`, `keep`. Anything else fails with `harness %s: directives must be xml, markdown, md or keep, got %q` (`config/harness.go:63-68`).

| Setting | Internal name | Output |
|---|---|---|
| `xml` | `xml` | `<name a="v">…</name>`, HTML-escaped |
| `markdown`, `md` | `markdown` | `**name a="v":** label` inline; `**name …**` for blocks |
| `keep` | `directives` | re-serialized, values double-quoted with escapes |

Errors: `unsupported markup format %q`, `directive nesting exceeds 100 levels`, `overlapping directive source spans`.

Listings (`transform.go:389-457`):
- `:contents[x]` becomes ``!`henia show x --toc` ``.
- `:related[x]` becomes ``!`henia context x` ``.
- An empty label means the skill itself; in a non-skill file it is left as is.
- `:::related` becomes a `## Related` heading followed by the body.

`:::head` is split by `markup.Unwrap` / `UnwrapDocument` (`unwrap.go`).

### 5.4 `henia fmt` (`cli/fmt.go`; `markup/write.go`)

- Usage: `henia fmt [paths...] [--check]`. With no paths it formats `.`. Directories are walked for `*.md`, skipping `.git`.
- It runs `markup.Parse` then `markup.Write`. Unchanged nodes keep their bytes. A container fence becomes `max(3, longest inner container fence + 1)` (`write.go:309-323`).
- Rewritten attributes are ordered `#id`, then `.class` items, then sorted keys. A value is bare when it is safe, else JSON-quoted (`write.go:325-364`).
- On a parse error it reports `file:L:C: …` and does not write that file.
- `--check` prints the files that would change and fails with `%d file(s) would change`.
- Files are written in place with their original permissions; no temp file is used.
- `--references` does not exist yet; it is draft AD-8.

---

## Gaps and unknowns

- **Component names:** I found no validation of the name grammar.
- **`skill`/`ref` attributes:** existence is not checked in the code I read.
- **Missing keys in reference templates:** behaviour is unknown (likely `<no value>`).
- **`slot-content` draft:** the in-process Markdown preloads (AD-1) and `unused-slot` (AD-4) appear implemented. I did not verify whether `{{.contents}}` and `{{.related}}` (AD-2) exist as template values; I found no code for them.

