# Design: henia-rust

---

## Problem

| Metric | Current | Target |
|--------|---------|--------|
| Implementations of markup, query, similarity and lint engine | 2: henia-go and satz, ported from it | 1: satz |
| Implementations of owned config units | 2: henia-go `internal/units` and meros | 1: meros |
| henia source owned | 23,984 Go LOC | ~17k LOC equivalent in Rust; the ~7k satz and meros cover move out |
| Template and expression languages users write | Go text/template, expr-lang, directives | minijinja and directives |
| Release targets | linux, darwin, windows × amd64, arm64 | linux, darwin × x86_64, arm64 |

satz now holds henia's markup, tq, similarity and lint engine as a Rust library, and meros holds a stricter version of henia's owned config units. henia-go still carries its own copies, and its in-flight work (feat/reference-*) rewrites exactly that code. Keeping henia in Go means maintaining every engine twice or putting a process boundary between henia and satz. The rewrite moves henia onto both libraries and keeps the henia-only 71%: CLI, library and corpus, slots, components, references, transform, pipeline, build, profiles, config, install, deps and preload.

---

## Alternatives

### Go henia calling satz through its CLI

henia-go keeps its packages and shells out to `satz query` and `satz lint` for the engine.

Rejected: a process and a JSON round trip per query, two toolchains in every consumer, and henia's schema extensions (unit, link targets, typed attributes) would need a wire format satz does not have.

### Go henia with satz through FFI

satz builds a C ABI and henia-go links it through cgo.

Rejected: henia-go builds with CGO off for its static cross-compiled releases, and the tela scope already rejected FFI between runtimes.

### Incremental cutover (read path first, or install path first)

The Rust binary ships commands one group at a time while henia-go serves the rest.

Rejected by the owner: two binaries named henia in use at once, with shared state formats in flux. Big bang trades a longer branch for one cutover (AD-3).

### Go template and Expr compatibility

gtmpl renders Go templates and a Rust Expr port evaluates profile expressions, so existing files keep working.

The template surface is wider than format strings: tropos has 23 Go template actions in 8 component files and Expr in one of its four profile layers (`pi-omp`'s `toolNames(...)`), henia-go has 8 default reference formats and a templated default SKILL.md, and its scrut suites hold 28 inline template occurrences in `tests/components.md` and `tests/runtime.md` plus 14 in `tests/fixtures`. Rejected anyway: gtmpl and the Rust Expr ports are partial, so each of these sites would need checking against Go regardless, and carrying two foreign languages forever costs more than migrating about fifty sites once. minijinja covers both: `{{ name }}` strings and blocks for templates, and its expression evaluator for computed fields, with strict undefined standing in for Go's `missingkey=error` (AD-4).

### Selected: Rust henia on satz and meros, cut over once

A new repository named henia, Rust only, with satz and meros as git dependencies at tags. The henia-only packages are ported along the seams below, henia-go's scrut suites are the oracle, and one release replaces henia-go.

---

## Complexity

| Dimension | Before | After | Delta |
|-----------|--------|-------|-------|
| Runtimes in henia's toolchain | Go | Rust | swap |
| Engine code henia owns | ~6.9k LOC (markup, pattern, similarity, lint core, units) | 0 | −6.9k |
| Template and expression languages | 3 (Go template, Expr, directives) | 2 (minijinja, directives) | −1 |
| Install state formats | units JSON + whole-file records | meros `Record` + unchanged whole-file records, with a one-time migration | migration code once |
| Upstream changes | none | satz inline-rule extension point; meros adoption API and comment-preserving YAML (v0.2.0) | +1 satz release, +1 meros release |
| Release targets | 6 | 4 | −Windows |
| External binaries at runtime | git, ps, phora | git, ps, phora | 0 |

---

## Crate layout and seams

| henia module | Ports | Builds on |
|---|---|---|
| `host` | the effects of `artifact`, `library`, `profile`, `caller`, `deps` | filesystem, `git ls-files`, XDG directories, HTTP schema fetch, `ps`, phora (AD-14) |
| `artifact` | `internal/artifact`, `internal/canonical` | satz `markdown::{Frontmatter, Document}` |
| `library` | `internal/library` (catalog, addresses, corpus, links, resources) | satz `tree`, `frontend::Frontends`; `host` reads |
| `template` | `internal/templating`, `internal/expression` | minijinja, strict undefined, helper set |
| `slots` | `internal/slots` | `library` |
| `component` | `internal/components` per scopes/active/components/design.md | satz `markdown::Document` expansion, `template` |
| `reference` | the reference design below | satz directive nodes, a sigil-sugar inline rule on satz's extension point (HRS-032) |
| `profile` | `internal/profile`, embedded `profiles/*.toml`, JSON schemas | typed embedded fields, `template` expressions in layers, `jsonschema` crate |
| `transform`, `pipeline`, `target`, `build` | same-named packages | `template` |
| `config` | `internal/config`, `internal/defaults`, root `config.go` | `toml` with spans for diagnostics |
| `lint` | `internal/lint` minus the satz core | satz `lint`, the `henia` layer (Lint layers) |
| `install` | `internal/units`, `cli/install.go`, `cli/config_install.go`, migration | meros (Install mapping) |
| `deps` | `internal/deps` | phora through `host` |
| `preload` | `internal/preload` | shell parser, seatbelt, landlock or bwrap |
| `henia-cli` | `internal/cli`, `cmd/henia` | clap, `ExitCode` (Exit codes) |

---

## References

The reference-directives draft (henia-go `scopes/draft/reference-directives`) is the base; its decisions AD-1 to AD-4 and AD-9 to AD-12 carry over (builtin directives `:skill[…]`, `:command[…]`, `:agent[…]`, `:tool[…]`, `:file[…]`; colon-sigil sugar; one directive node per sugar or long form; the trigger rule; `deprecated-reference` at the source stage; canonical sigil form; reserved names; the label as raw bytes). Its five blocking verify findings resolve here:

| Draft finding | Resolution in the Rust henia |
|---|---|
| expanded-stage-has-no-links | The recognizer runs on the expanded tree and emits one `reference` node per directive (kind, name, anchor, label, span) into the lint corpus, so `missing-reference` at the expanded stage queries those nodes |
| ad14-wiring-and-deps | Rendering returns a resolution record (output span → source reference); `transform` produces it, and the rendered-stage lint views and `henia show` read it; HRS-010 builds it before HRS-012, HRS-014 and HRS-021 consume it |
| support-files-classified-as-documents | Harness support files (`[harness.X.files]`) are an artifact kind of their own, so `fmt --references` and `deprecated-reference` process them; only `kind: document` is skipped |
| no-fallback-for-unresolved-directives | An unresolved reference renders as its label text, and `missing-reference` reports it; `build` succeeds, `lint --strict` fails |
| define-shape-violates-hq-rules | No tq define: references are `reference` nodes in henia's `SchemaSpec` with keys `:kind`, `:name`, `:anchor`, `:label`, queried by plain patterns |

Sugar parsing lives in the parser, not in a text pass: satz's Markdown frontend gains a generic extension point for extra inline rules (HRS-032), henia registers its sigil-sugar rule there, and the rule emits the same directive node the long form produces. So `fmt`, lint origins and the expanded-stage recognizer all see one node kind with satz positions, and no henia code splices nodes into satz trees.

Backticked sigils (`` `$git` ``) are recognized in authored text for the cutover release as deprecated references, reported by `deprecated-reference` and rewritten by `henia fmt --references` (sugar when it re-parses to the same directive, else the long form). A follow-up release turns code-span recognition off.

---

## Install mapping

henia-go writes a config file as units: top-level values, members of declared entry paths, or elements of declared list paths; defaults fill missing leaves and are never recorded; `--force` overwrites conflicts and fills every default leaf; any comment in a TOML or YAML file is a conflict. meros maps them as:

| henia-go construct | meros | Divergence |
|---|---|---|
| Value outside every entry path | `Atomic` unit at its path, `Enforce` | none |
| Entry path holding a map | `Members` at that path, `Enforce` per member | none |
| Entry path holding a list of scalars | `Set` at that path | none |
| Entry path holding a list of maps | `Keyed(field)` with the identity field the embedded profile declares for that path (A012) | an element without the field is untouched instead of compared by value |
| Defaults | `CreateOnly` per leaf, recorded `Seeded` | defaults are recorded; `--force` no longer refills them |
| `--force` | `Force::On` | structural conflicts stay conflicts |
| Comment in a TOML file | edited in place, comments kept | no longer a conflict |
| Comment in a YAML file | edited in place, comments kept (meros v0.2.0, HRS-033) | no longer a conflict |
| Anchors, aliases, tags, duplicate keys or several documents in a YAML file | meros refuses the read; henia reads each target in its own call, reports the file as a conflict and installs the rest (AD-18) | `--force` no longer overwrites such a file |
| `extend` across profile layers | merged in `profile` before declaring | none |
| Validation (`Strict`) | `jsonschema` over `Plan::documents()` after plan and before apply, warning or failing per `Strict` | none |

## Install state

henia-go keeps a record set per harness install: the manifest `<harness>.json`, its siblings `<harness>.units.json`, `<harness>.project.json` and `<harness>.home.json`, and parked sets `<harness>@<hex of sha256[:6]>.json` (12 hex characters) (with their siblings) when another target holds the manifest. Project installs keep the sets in `.henia/state/install/`, global installs in `<StateHome>/henia/install/` (A010). The Rust henia reads and writes these files in henia-go's schema, except that the `.units` sibling is replaced by `<harness>.meros.json`: a map from config file path to its meros `Record`.

One install runs in this order: read each config target in its own meros call (AD-18); plan; validate `Plan::documents()`; apply, which meros writes file by file atomically; then write `<harness>.meros.json` and the whole-file manifest through a temporary file and a rename. A crash between a file write and the record write leaves a written but unrecorded unit; the next run reports it user-owned, and `--force` re-owns it.

## Install migration

henia-go records owned units as `map[path]map[unit]sha256` over its own value encoding; meros hashes RFC 8785 JSON of a typed projection, and keeps that hash private. The migration compares values, not hashes: for each recorded unit it reads the file's current value, re-hashes it exactly as henia-go's `hash()` did (Go `json.Marshal` with HTML escaping of `<`, `>` and `&`, sorted map keys, `json.Number` text from JSON files, go-toml's int64, float64 and time encodings; A004, exempt from A007), and if that equals the recorded hash, calls meros's adoption API (HRS-027) to record the unit `Owned` under the mapped schema. Defaults henia-go filled but never recorded stay unrecorded, so meros treats them as user-owned.

It runs on the first install that finds a `.units` sibling, over every units file in every record set, parked sets and the global location included. Per units file it writes the adopted entries into `<harness>.meros.json`, then renames the units file to `<name>.units.json.migrated`. A rerun skips renamed units files and repeats unrenamed ones; adopting an equal value twice records the same entry, so a crash mid-migration is safe to rerun. The rest of each record set keeps its schema and paths, so stale-file removal and edited-file reports continue across the cutover.

---

## Lint layers

satz's std (label `std`) keeps the modules and rules satz owns; the `henia` layer holds the rest and imports satz's std where a rule builds on it. No module name repeats across the two layers.

| henia-go module | Rule ids | Rust layer |
|---|---|---|
| `std/duplicates` | duplicate-skill | `henia/duplicates` |
| `std/duplicates` | duplicate-content | satz `std/duplicates` |
| `std/metadata` | metadata, stale-review, invalid-markup | `henia/metadata` |
| `std/references` | broken-link, missing-reference; the `reference` define | `henia/references` |
| `std/references` | outdated-reference | satz `std/links` |
| `std/similarity` | similar-content, semantic-content, paragraph-at define | satz `std/similarity` |
| `std/slots` | invalid-slot, unused-slot, unprovided-slot, unknown-slot, missing-section | `henia/slots` |
| `std/structure` | large-skill, large-head | `henia/structure` |
| `std/structure` | duplicate-heading, repeated-heading define | satz `std/structure` |
| Go checks | components (`duplicate-attribute`, `unclosed-directive` among them), rendered stages, config (`config-invalid`, `config-schema`, `config-unused`, `mcp-transport`, `mcp-header`), tomlpos, deprecated-reference; full list in docs/port/lint-rules.md | `henia` layer modules or Rust checks |

satz std modules carry no `stage` meta, while henia requires one per rule; henia applies this table when a rule's meta lacks `stage`:

| satz std rule id | Stage |
|---|---|
| outdated-reference, duplicate-heading | rendered |
| duplicate-content, similar-content, semantic-content | source |

HRS-030 verifies both tables against henia-go and adds a fixture per rule family.

---

## Exit codes

| Command | 0 | 1 | 2 |
|---|---|---|---|
| every command | success | — | usage error, config error, unreadable input |
| `lint`, `lint test` | no findings, examples pass | findings, failing examples | as above |
| `fmt --check`, `slots --check` | clean | files to rewrite, unresolved slots | as above |
| `query` | rows or no rows | — | malformed query, unreadable path |
| `preload` | an outcome was delivered: run, refused, unsandboxable, failed, missing skill, undeclared preload or preload config error (A011) | refused, failed or blocked preload, only with `--exit-code` | clap usage errors only |

henia-go exits 1 on every error and 0 on query errors. Of the four ported blocks expecting `[1]`, two are findings (`fmt --check`, `slots --check`) and two are `grep -c` counting zero lines, so all four keep 1. Blocks passing today on an implicit 0 change where AD-12 reclassifies the case: `tests/runtime.md:735` (`henia query '(skill (headng))'`, a malformed query) now exits 2. `tests/runtime.md:543` (`hn preload --skill missing`) keeps 0 under A011. HRS-004 searches every ported block for further implicit-0 error cases and lists each with its new code.

---

## Verification

### Test Cases

| Test | Validates | Expected |
|------|-----------|----------|
| `fd -e go` in the repository | INV-1 | no output |
| `mise run test:integration` | INV-2 | every ported block passes; changed blocks name their AD-9 cause, AD-4/AD-13 migration, or AD-12/A011 exit change |
| `tests/contract/*.md` | INV-3 | the command matrix and AD-12 |
| `cargo tree -i satz`, `cargo tree -i meros` | INV-4 | both present; no markup, query or units code in `crates/henia/src` |
| `tests/install.md` and `install` module tests | INV-5 | unchanged units migrate; edited units are kept without `--force` and replaced with it |
| `mise run loqui:check` | INV-6 | passes |
| Clippy `undocumented_unsafe_blocks`, crate-root `deny(unsafe_code)` | INV-7 | only `preload::sandbox` holds `unsafe` |

---

## Design Notes

- henia-go's hub.go resolves Hugging Face repo ids to the hub cache; satz loads local directories only, so henia keeps that resolution and passes satz a directory.
- The reference-engine branch's ideas (code spans as inline code nodes, regexp named groups binding vars, rewrite modules) are inputs to `reference`, not code to carry over.
- The scrut suites' Go template sites (28 inline occurrences in tests/components.md and tests/runtime.md, 14 in tests/fixtures) migrate with AD-4. A block whose expected output is rendered content keeps it, so a change there is a defect. A block asserting Go template engine output (`tests/components.md:292` parse error text, `:273` the dead-branch unknown-field column, `:159` an echoed `{{.x}}`) changes its expected output as a named AD-4 migration.
- unknown-field becomes a static check of minijinja's undeclared variables over the whole template, dead branches included (HRS-031).
