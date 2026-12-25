# Lint rule inventory

Every rule id of henia-go v0.1.0-alpha.37 (114a348): the rules of the std modules in `internal/lint/std/`, and the diagnostic ids the Go checks in `internal/lint/` emit or accept in `[lint] disable`. Each row names the henia-go module, the file:line that defines or emits the id, the severity and stage it reports with, and its target layer in the Rust henia per design.md, Lint layers (AD-15). henia-go paths are relative to its repository root; satz paths are relative to satz v0.1.0 (7a6af10).

A row is `open` until HRS-014 reports the id from its target layer as the row's fixture records it, then `done`. HRS-023 checks that no row is `open` (FR-11).

## Std rule ids

Each module's frontmatter `stage` gives its rules' stage; a table maps rule ids to stages.

| Rule id | henia-go module | Defined at | Severity | Stage | Params and data | Rust layer | Fixture | Status |
|---|---|---|---|---|---|---|---|---|
| duplicate-skill | `std/duplicates` | internal/lint/std/duplicates.md:15 | warning | source (duplicates.md:3) | none | `henia/duplicates` | duplicates | done |
| duplicate-content | `std/duplicates` | internal/lint/std/duplicates.md:30 | warning | source (duplicates.md:3) | `min-words` 12 | satz `std/duplicates` | duplicates | done |
| metadata | `std/metadata` | internal/lint/std/metadata.md:17, :22, :29, :36 | error for a frontmatter problem (:18), else warning | source (metadata.md:3) | none | `henia/metadata` | metadata | done |
| stale-review | `std/metadata` | internal/lint/std/metadata.md:66 | warning | source (metadata.md:3) | `max-age-days` 180 | `henia/metadata` | metadata | done |
| invalid-markup | `std/metadata` | internal/lint/std/metadata.md:98 | error | source (metadata.md:3) | none | `henia/metadata` | metadata | done |
| broken-link | `std/references` | internal/lint/std/references.md:31, :35, :39, :44 | error for a link problem (:40), else warning | rendered (references.md:3) | none | `henia/references` | references | done |
| missing-reference | `std/references` | internal/lint/std/references.md:70 | warning | rendered (references.md:3) | tables `builtin`, `sigils` (internal/lint/module.go:293-294) | `henia/references` | references | done |
| outdated-reference | `std/references` | internal/lint/std/references.md:103 | warning | rendered (references.md:3) | data `outdated` {} | satz `std/links` | references | done |
| similar-content | `std/similarity` | internal/lint/std/similarity.md:28, :37 | warning | source (similarity.md:3) | `min-words` 12, `similarity` 0, `containment` 0, `threshold` 0 | satz `std/similarity` | similarity | done |
| semantic-content | `std/similarity` | internal/lint/std/similarity.md:70 | warning | source (similarity.md:3) | as similar-content; `[lint.semantic]` model | satz `std/similarity` | semantic | done |
| invalid-slot | `std/slots` | internal/lint/std/slots.md:19, :24, :31 | error | source (slots.md:4) | slot facts (internal/lint/slots.go:14-136) | `henia/slots` | slots | done |
| unused-slot | `std/slots` | internal/lint/std/slots.md:71 | warning | rendered (slots.md:5) | slot facts | `henia/slots` | slots | done |
| unprovided-slot | `std/slots` | internal/lint/std/slots.md:129 | warning | rendered (slots.md:6) | slot facts | `henia/slots` | slots | done |
| unknown-slot | `std/slots` | internal/lint/std/slots.md:189 | error | rendered (slots.md:7) | slot facts | `henia/slots` | slots | done |
| missing-section | `std/slots` | internal/lint/std/slots.md:240 | error | rendered (slots.md:8) | slot facts | `henia/slots` | slots | done |
| large-skill | `std/structure` | internal/lint/std/structure.md:19 | warning | source (structure.md:4) | `max-lines` 500 | `henia/structure` | structure | done |
| large-head | `std/structure` | internal/lint/std/structure.md:52 | warning | rendered (structure.md:5) | `max-head-lines` 150 | `henia/structure` | structure | done |
| duplicate-heading | `std/structure` | internal/lint/std/structure.md:93 | warning | rendered (structure.md:6) | none | satz `std/structure` | structure | done |

### Defines

| Define | henia-go module | Defined at | Rust layer |
|---|---|---|---|
| `reference` | `std/references` | internal/lint/std/references.md:18 | `henia/references` |
| `paragraph-at` | `std/similarity` | internal/lint/std/similarity.md:20 | satz `std/similarity` (crates/satz/std/similarity.md:19) |
| `repeated-heading` | `std/structure` | internal/lint/std/structure.md:88 | satz `std/structure` (crates/satz/std/structure.md:14) |

## Stage table for satz std rule ids

satz's std modules carry no `stage` key: the frontmatter of crates/satz/std/duplicates.md:1-5, links.md:1-5, similarity.md:1-8 and structure.md:1-3 holds only `description`, `params` and `data`. henia applies this table when a rule's meta lacks `stage`; each stage is henia-go's for the same rule id.

| satz rule id | satz module | Defined at | Stage | henia-go stage |
|---|---|---|---|---|
| outdated-reference | `std/links` | crates/satz/std/links.md:15 | rendered | internal/lint/std/references.md:3 |
| duplicate-heading | `std/structure` | crates/satz/std/structure.md:19 | rendered | internal/lint/std/structure.md:6 |
| duplicate-content | `std/duplicates` | crates/satz/std/duplicates.md:15 | source | internal/lint/std/duplicates.md:3 |
| similar-content | `std/similarity` | crates/satz/std/similarity.md:27, :36 | source | internal/lint/std/similarity.md:3 |
| semantic-content | `std/similarity` | crates/satz/std/similarity.md:69 | source | internal/lint/std/similarity.md:3 |

## Go checks

`checkIDs` (internal/lint/components.go:31-39) lists the ids `[lint] disable` and `--disable` accept beyond module rules (internal/lint/compile.go:53-59). Source-stage findings come from `components.Check`, a package's component problems and slot-typed attributes (internal/lint/components.go:93-104); expanded-stage findings come from expanding each harness's units (internal/lint/components.go:110-120, :316-320), less any that equal a source finding (internal/lint/components.go:106-117). Config findings take the `config` stage (internal/lint/config.go:43). None of these is an hq rule over the lint corpus, so each ports as a Rust check.

| Id | Group | Emitted at | Severity | Stage | Rust layer | Fixture | Status |
|---|---|---|---|---|---|---|---|
| unknown-component | components | internal/components/check.go:95; expand.go:93 | error | source; expanded | Rust check | components | done |
| missing-attribute | components | internal/components/check.go:193; expand.go:208 | error | source; expanded | Rust check | components | done |
| unknown-attribute | components | internal/components/check.go:183; expand.go:191 | error | source; expanded | Rust check | components | done |
| invalid-attribute | components | internal/components/check.go:188; expand.go:197; internal/lint/components.go:454-458 (slot-typed attributes) | error | source; expanded | Rust check | components | done |
| invalid-body | components | internal/components/check.go:205, :207; expand.go:222, :224, :382, :387 | error | source; expanded | Rust check | components | done |
| disallowed-child | components | internal/components/check.go:218; expand.go:235 | error | source; expanded | Rust check | components | done |
| wrong-form | components | internal/components/check.go:159; expand.go:175, :337 | error | source; expanded | Rust check | components | done |
| invalid-template | components | internal/components/check.go:264, :273; expand.go:353, :359; internal/pipeline/pipeline.go:337 | error | source; expanded | Rust check | components | done |
| unknown-field | components | internal/components/check.go:338 | error | source | Rust check | `lint::tests::source_stage_component_diagnostics` | done |
| unused-component | components | internal/components/check.go:48 | warning | source | Rust check | components | done |
| invalid-markup | components | internal/components/check.go:76, :148, :151; expand.go:364; include.go:95 | error | source; expanded | Rust check | `lint::tests::component_output_that_does_not_parse_is_invalid_markup` | done |
| missing-include | components | internal/components/include.go:32, :71, :76, :98 | error | expanded | Rust check | components | done |
| invalid-include | components | internal/components/include.go:21, :35 | error | expanded | Rust check | components | done |
| unknown-target | components | internal/components/expand.go:275 | error | expanded | Rust check | components | done |
| unknown-variable | components | internal/components/expand.go:283 | error | expanded | Rust check | components | done |
| component-cycle | components | internal/components/expand.go:348 | error | expanded | Rust check | components | done |
| include-cycle | components | internal/components/include.go:143 | error | expanded | Rust check | components | done |
| invalid-component | components | internal/components/load.go:51, :62 | error | source | Rust check | components | done |
| removed-composition | components | internal/components/load.go:36; check.go:81 | error | source | Rust check | components | done |
| duplicate-attribute | markup parse | internal/markup/attributes.go:38, through internal/components/check.go:151 | error | source | Rust check | components | done |
| unclosed-directive | markup parse | internal/markup/markup.go:245, through internal/components/check.go:151 | error | source | Rust check | metadata, components | done |
| mcp-transport | MCP config | internal/lint/config.go:87 | error | config | Rust check | config | done |
| mcp-header | MCP config | internal/lint/config.go:103, :119 | error | config | Rust check | config | done |
| config-invalid | harness config | internal/lint/config.go:51 | error | config | Rust check | config (`henia-invalid.toml`) | done |
| config-schema | harness config | internal/lint/config.go:59 | warning | config | Rust check | config | done |
| config-unused | harness config | internal/lint/config.go:62 | warning | config | Rust check | config | done |

`invalid-markup` is both a std rule and a component check id. For a file the component check covers, findings of the std rules `invalid-markup` and `invalid-template` are dropped (`supersededRules`, internal/lint/components.go:29; internal/lint/compile.go:236-240); the parse problem then reports under its own id, as `unclosed-directive` in the metadata fixture. `unused-component` is not reported for components under the user's config directory (internal/lint/components.go:97).

`unknown-field` has no fixture: it needs a template that names an undeclared field, and that syntax differs between Go templates and minijinja (AD-4). `lint::tests::source_stage_component_diagnostics` reports it instead.

### Go mechanisms without a rule id

| Mechanism | henia-go | Rust |
|---|---|---|
| tomlpos: the `henia.toml` key locator that places config findings, in layer precedence | internal/lint/tomlpos.go:10-94 | Rust check (`toml` spans) |
| Rendered and expanded stage views, per harness | internal/lint/rendered.go:16-154; internal/lint/compile.go:212-229 | resolution record (HRS-010) |
| Per-harness findings, merged when every harness reports them | internal/lint/rendered.go:156-192 | Rust check |
| Skill references read as another artifact | internal/lint/rendered.go:194-220 | Rust check |
| Slot facts (`slot` nodes with `role`, `provided`, `found`) | internal/lint/slots.go:14-136 | `henia` layer corpus |
| Semantic model options | internal/lint/semantic.go:15-54 | satz semantic feature |
| Per-skill `henia.lint.disable` | internal/lint/module.go:398-406; internal/lint/components.go:125, :253-268 | Rust check |
| `lint test` failure for a rule without a stage | internal/lint/compile.go:256-259 | Rust check |

## deprecated-reference

henia-go v0.1.0-alpha.37 has no `deprecated-reference`: no file of the repository names it. The rule comes from the reference design (design.md, References), so it has no henia-go fixture; HRS-014 states its expected findings.

The port reports it as a Rust check at the source stage: a warning per backticked sigil of a project skill, its files, a command, an agent or a harness file's source, at its code span, naming the directive that replaces it, the sugar when it reads back as the same reference, else the long form. `[lint] disable` accepts the id.

## Custom modules

Lint loads modules from these layers, in order: std (internal/lint/module.go:65-73); each skill package's `.henia/lint/`, named `<package>/<module>` (internal/cli/lint.go:147-151); `$XDG_CONFIG_HOME/henia/lint/` and the project's `.henia/lint/` (internal/cli/lint.go:192); inline `[[lint.rules]]`, at the source stage (internal/lint/module.go:130-142). A module name defined twice is an error (internal/lint/module.go:95-97), as is a rule id defined twice (internal/lint/module.go:111-114). The custom fixture covers a project module, a module without a stage, an inline rule, `[lint] disable` and a skill's `henia.lint.disable`.

A custom module that imports `std/structure` for `repeated-heading` finds it in satz's std. One that imports `std/references` for `reference` finds no such define there: the define moves to `henia/references`.

## Fixtures

Each directory of tests/fixtures/lint/ is a project for one rule family. tests/fixtures/lint/parity.md lints each project in a fresh Git repository with `henia lint --format json` and records the output and exit status of henia-go v0.1.0-alpha.37, changed where tests/MIGRATIONS.md names a cause: the `deprecated-reference` warnings (AD-13), the `invalid-template` and `config-invalid` messages (AD-4), and the malformed-frontmatter `metadata` and `config-schema` messages and the whole-number `similarity` scores (AD-9); the custom block also records `henia lint test`. Its `henia` wrapper sets an unreachable proxy so the `config-schema` finding validates against the pinned codex schema. `mise run test:integration` runs it against the workspace henia.

| Fixture | Rule ids recorded |
|---|---|
| duplicates | duplicate-skill, duplicate-content |
| metadata | metadata, stale-review, invalid-markup, unclosed-directive, unknown-component |
| references | broken-link, missing-reference, outdated-reference |
| similarity | similar-content (jaccard, containment) |
| semantic | semantic-content |
| slots | invalid-slot, unused-slot, unprovided-slot, unknown-slot, missing-section |
| structure | large-skill, large-head, duplicate-heading |
| components | unknown-component, missing-attribute, unknown-attribute, invalid-attribute, invalid-body, disallowed-child, wrong-form, invalid-template, unused-component, missing-include, invalid-include, unknown-target, unknown-variable, component-cycle, include-cycle, invalid-component, removed-composition, duplicate-attribute |
| config | mcp-transport, mcp-header, config-schema, config-unused; config-invalid under `henia-invalid.toml` |
| custom | repeated-usage (project module importing `std/structure`), todo-marker (no stage), no-fixme (inline rule) |
