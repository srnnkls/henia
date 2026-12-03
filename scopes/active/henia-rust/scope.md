---
created: 2026-11-26
status: active
issue_type: Feature
---

# henia-rust

## Goal

Rewrite henia in Rust as `github.com/srnnkls/henia`, built on satz (markup, tq, similarity, lint engine) and meros (owned values in harness config files), and cut over from the Go henia in one release once henia's scrut suites pass with every divergence stated. The binary stays `henia`, so tropos, loqui and installed preloads keep working.

## Non-Goals

- New henia features beyond the components design and the reference design this scope restates (AD-5, AD-13).
- The antislop-lint, hq-tags, install-config and slot-content drafts; each is re-scoped against the Rust henia.
- Windows support (AD-7).
- Publishing henia, satz or meros to crates.io.
- Changing satz or meros beyond fixes this port finds and three upstream APIs: satz's inline-rule extension point (HRS-032), meros's adoption API (HRS-027) and meros's comment-preserving YAML (HRS-033); all land upstream (AD-11).
- Keeping Go text/template or expr-lang syntax working; every site moves to minijinja (AD-4).
- Further Go development; henia-go takes bug fixes only until it is archived (AD-2).

## Invariants

| ID | Invariant | Check |
|----|-----------|-------|
| INV-1 | The new repository is Rust only: no Go source, module or toolchain | `fd -e go` and `fd go.mod` find nothing; `mise.toml` pins no Go |
| INV-2 | On every scrut block ported from henia-go, the Rust henia's output equals henia-go's up to the divergences AD-9 lists, the input and template-engine migrations AD-4 and AD-13 list, and the exit changes AD-12 and A011 list | `mise run test:integration` |
| INV-3 | The binary is `henia`, released as `github:srnnkls/henia`, with the commands, flags, defaults and output streams of henia-go's command matrix (HRS-028) and the exit codes of AD-12 | `tests/contract/*.md` scrut blocks |
| INV-4 | Markup, tq, similarity and the lint engine come from satz, and owned config values from meros; henia re-implements none of them | review item; `cargo tree -i satz`, `cargo tree -i meros` |
| INV-5 | An install without `--force` never overwrites a config value it does not own: a unit is henia's only while meros reports it mine | `tests/install.md` scrut blocks; `crates/henia/src/install` tests (AC-8, AC-17) |
| INV-6 | The repository passes loqui's strict Rust lint; exceptions are `#[expect(lint, reason = "…")]` at the narrowest scope | `mise run loqui:check` |
| INV-7 | No `unsafe` outside `preload::sandbox`, and every `unsafe` block carries a `SAFETY:` comment | crate roots `#![deny(unsafe_code)]`; `preload::sandbox` gets `#[expect(unsafe_code, reason = "…")]` only with its first `unsafe` block; Clippy `undocumented_unsafe_blocks` |

## Conventions

| Axis | Resolution | Exemplar |
|------|------------|----------|
| Data & types | domain.md; loqui rust types (`henia show loqui.languages.rust.types`), model the domain in types (`henia show 'loqui#model-the-domain-in-types'`), parse at boundaries (`henia show 'loqui#parse-at-boundaries'`) | satz `crates/satz/src/tree.rs`, `crates/satz/src/lint.rs` |
| Errors | loqui rust errors (`henia show loqui.languages.rust.errors`): `thiserror` enums per module, `#[non_exhaustive]`, sources kept; one CLI error type maps to exit codes (AD-12) | satz `crates/satz/src/query.rs` (`ReadError`), `crates/satz-cli/src/failure.rs` |
| Effects | Parse at the boundary (`henia show 'loqui#parse-at-boundaries'`); library modules are pure over parsed data, and every filesystem, process and network effect goes through the `host` module or the CLI (AD-14) | satz `crates/satz-cli/src/input.rs` |
| State | No global mutable state; install state is a meros `Record` per config file plus henia-go's whole-file install record, both serde values on disk | meros `src/record.rs` |
| Dependencies & boundaries | One library crate `henia` and one binary crate `henia-cli` (binary `henia`); satz and meros as git dependencies at released tags (AD-1, AD-11); loqui rust modules (`henia show loqui.languages.rust.modules`) | satz `Cargo.toml` workspace |
| Naming | henia-go's domain nouns: package, skill, artifact, harness, profile, slot, component, reference, preload, stage | henia-go `config.go`, `internal/artifact` |
| Config & tooling | loqui rust and rust-release blueprints through `loqui init` (AD-8); edition 2024, resolver 3, pinned toolchain | satz `phora.toml`, `release-plz.toml`, `dist-workspace.toml` |
| Testing | loqui rust testing (`henia show loqui.languages.rust.test`); henia-go's Go tests ported or retired per the disposition table (HRS-029); CLI behaviour is scrut (`henia show scrut`) | satz `tests/cli/*.md`, henia-go `tests/*.md` |
| Prose & output | henia-go's output formats and docs voice; JSON shapes are henia-go's, owned by henia (AD-16) | henia-go `docs/`, `internal/lint/lint.go` |

## Decisions

- AD-1: A Cargo workspace with crates `henia` (lib) and `henia-cli` (bin `henia`), depending by git tag on satz `v0.1.0` with feature `semantic` (moving to the satz release that carries the inline-rule extension point, HRS-032) and on meros `v0.2.0` for its adoption API and comment-preserving YAML; rejected keeping Go henia and calling satz through its CLI: a process boundary per query (design.md, Alternatives).
- AD-2: The new repository takes the name `srnnkls/henia` and the Go repository becomes `srnnkls/henia-go`, frozen to bug fixes and archived after cutover, renamed at cutover on the owner's go; rejected a new name: tropos, loqui and installed preloads call `henia`.
- AD-3: Big bang: everything is ported, then one release replaces henia-go, and tropos and loqui move to it in the same step; rejected read-path-first and install-first increments: two binaries named henia in use at once (design.md, Alternatives).
- AD-4: minijinja with strict undefined and a small helper set renders every template site (format strings, component bodies, frontmatter values, the computed and config value expressions of user and project profile layers), embedded profiles become typed Rust, tropos and the fixtures are migrated, and ported blocks asserting Go template engine output (error text, columns, echoed source) change their expected output as named AD-4 migrations; rejected gtmpl and a Rust Expr port: partial ports checked against Go anyway (design.md, Alternatives).
- AD-5: The rewrite implements the components design (active) and the reference design restated here (AD-13), and feat/reference-engine, feat/reference-facts, feat/reference-rewrite and feat/template-composition close unmerged; rejected landing them in Go first: it ports code the rewrite replaces.
- AD-6: A one-time install migration adopts each henia-go unit as a meros `Owned` entry through meros's adoption API where the file still holds exactly the recorded value, reports every other unit user-owned, and reads henia-go's whole-file record set (manifest, `.units`/`.project`/`.home` siblings, parked `@<hash>` sets, project and global locations) unchanged (design.md, Install migration); rejected a fresh start: every existing install would hit conflicts once.
- AD-7: Targets are macOS and Linux on x86_64 and arm64; rejected Windows: meros is Unix only and preload has no Windows sandbox.
- AD-8: Release through loqui's rust-release layer (release-plz release PRs, `v<version>` tags, cargo-dist binaries) with `git_only = true` while satz and meros are git dependencies; rejected release-please and goreleaser: loqui's blueprint is the Rust standard satz and meros use.
- AD-9: Parity is a regression oracle against henia-go v0.1.0-alpha.37 (AD-17): henia-go's scrut blocks are ported, each changed expected block names its cause, and satz's stated divergences (CommonMark over goldmark quirks, `Origin` positions, no JSON `<` escaping, Model2Vec through model2vec-rs) carry over; rejected byte parity: it would port goldmark and Go JSON quirks.
- AD-10: henia uses satz's canonical query fence with `tq` and `hq` accepted, its query docs follow satz's `docs/query.md`, and adopting a satz release that renames the language is its own AD-11 commit; rejected dropping `hq`: every existing lint module uses it.
- AD-11: A fix satz or meros needs lands upstream, henia may pin it by git `rev` during the port, every pin is a released tag at cutover, and adopting a later satz or meros release is its own commit with the parity diff reviewed; rejected vendoring or forking either library: two copies of the engine again.
- AD-12: Exit codes follow satz (0 clean, 1 findings, 2 usage, config or read errors) through `fn main() -> ExitCode` and one error type, with per-command rows in the command matrix (query with no rows exits 0, preload per A011) and the ported blocks whose exit changes listed in design.md Exit codes; rejected henia-go's 0/1: callers cannot tell findings from a broken run (design.md, Exit codes).
- AD-13: References are builtin directives with colon-sigil sugar, parsed by an inline rule henia registers on satz's Markdown extension point (HRS-032) so sugar yields directive nodes, backticked sigils still resolve in the cutover release and lint as `deprecated-reference`, `henia fmt --references` rewrites them, and tropos and loqui migrate at cutover; rejected literal code spans at cutover: a hard break for every other package (design.md, References).
- AD-14: Library modules are pure over parsed data, and the `host` module owns every effect they need (the `git ls-files` walk, XDG catalog reads, the schema cache fetch, `ps`, phora), its results passed in by the CLI; rejected I/O inside `artifact`, `library` and `profile`: effects would leak into every pure module.
- AD-15: henia's std lint is its own layer labelled `henia`, without the rules satz's std already provides (design.md, Lint layers); rejected shadowing satz's std modules: satz rejects a module defined twice.
- AD-16: henia owns its JSON shapes, equal to henia-go's (lint: `path`, `line`, `column`, `severity`, `rule`, `message`, `related`, `similarity`, `method`, `shared_phrases`, `model`, `stage`, `harness`, `notes`); rejected reusing satz-cli's serializers: they are private to its binary.
- AD-17: The oracle is henia-go v0.1.0-alpha.37 (114a348), which carries `slots --skill`/`--key`, with `fmt --references` and `preload --exit-code` as decided additions to the command matrix and fix/document-references (missing-reference skips plain documents) as a stated addition; rejected the alpha.36 commit 475f632: tropos already uses `--skill`/`--key`.
- AD-18: henia reads each YAML config target in its own meros read, reports a target meros refuses (anchors, aliases, tags, duplicate keys, several documents) as a per-file conflict that `--force` cannot override, and installs the rest; rejected aborting the install: one unrelated file would block every harness config.
- AD-19: The preload parser and sandbox crates are chosen by spike tasks (HRS-034, HRS-035) that adopt a crate only when every henia-go policy or sandbox case passes and otherwise stop for the owner, and the implementation tasks depend on them; rejected choosing crates in the scope: the evidence does not exist yet.
- AD-20: satz's inline-rule extension point (HRS-032) is a satz-owned `InlineRule` trait (`trigger() -> char`, `claim(&str) -> Option<Claim>` with `len`, `name`, `label`, `attrs`); satz builds its own directive node and positions, rules register per instance (`Markdown::new().with_inline_rule(..)`), the Tree parse and an instance-based `Document` parse and render both apply them, satz's built-in `:name[label]` rule runs before registered rules, every inline directive's Tree node carries its label as a `label` attr (the raw label text of the long form, `Claim.label` of a claimed one), `Markdown::empty_document(file)` binds an empty `Document` to the instance's rules, and markdown-it stays private; rejected re-exporting markdown-it's `InlineRule`: it would join satz's semver surface. Amended in HRS-010: `claim(&self, before: Option<char>, src: &str)` also receives the character before the trigger (None at the start of the inline text), so a rule can refuse a trigger glued to a word (AD-4's `ratio:$5`).
- AD-21: meros's adoption API (HRS-027) is one call per target, `adopt(snapshot: &Snapshot, file: &Path, accept: impl FnMut(&UnitKey, &Value) -> Option<Policy>) -> Result<Record, AdoptError>`: it visits every present unit the target's schema addresses, records `Some(Enforce)` as Owned and `Some(CreateOnly)` as Seeded over the target's existing record, leaves `None` unrecorded, never visits absent units, fails on an unhashable value, and writes nothing; rejected a `Snapshot::units` accessor with per-unit adopt: a wider public surface for the same migration.
- AD-22: The domain model is functional DDD (domain.md): every external format has a wire type that mirrors it, domain values are newtypes and sum types constructed only by parsing, states are enums rather than `Option`, `bool` or strings, workflows are pure functions returning outcome sum types with `Err` reserved for failures that stop a command, and the CLI maps outcomes to exit codes; rejected transcribing henia-go's structs: Go encodes sum types as strings, empty values and nil pointers, which would carry its invalid states into Rust.

## Context

### Key Files

| File | Lines | Role |
|------|-------|------|
| henia-go `internal/cli/` | 3520 | cobra commands; the CLI contract |
| henia-go `internal/library/`, `internal/artifact/` | 1421, 464 | Package catalog, skill addresses, corpus, artifact parsing |
| henia-go `internal/slots/`, `internal/components/`, `internal/reference/` | 984, 1785, 268 | Slots, typed components, reference grammar |
| henia-go `internal/transform/`, `pipeline/`, `build/`, `profile/`, `target/` | 479, 601, 723, 1166, 214 | Canonical → harness rendering, vendor profiles, build output |
| henia-go `internal/config/`, `defaults/`, root `config.go` | 782, 30, 108 | Layered henia.toml |
| henia-go `internal/units/`, `internal/cli/install.go`, `config_install.go` | 513, 666, 291 | Owned config units and install records; migration source |
| henia-go `internal/deps/` | 844 | phora-backed dependency manifest |
| henia-go `internal/preload/` | 1734 | Preload discovery, refusal policy, sandboxes |
| henia-go `internal/lint/`, `internal/lint/std/` | 2106, 6 modules | Henia-side lint and rule ids (AD-15) |
| henia-go `tests/*.md`, `tests/acceptance/` | 170 + 15 blocks | Parity oracle (AD-9) |
| satz `crates/satz/src/` | all | Tree, frontends, tq, similarity, lint engine |
| meros `src/` | all | Units, schema, record, plan, apply |
| henia-go `scopes/active/components/`, `scopes/draft/reference-directives/` | all | Designs the rewrite implements (AD-5, AD-13) |
| tropos `.henia/components/`, `.henia/harnesses/`, `henia.toml`, `skills/` | 23 template actions, 4 profile layers (Expr only in pi-omp), ~37 backticked references | Consumer migration (HRS-025) |

### Constraints

- satz and meros are git dependencies, so the henia crate cannot go on crates.io either (AD-8).
- meros is Unix only (`std::os::unix`); meros v0.1.0 keeps its value hash and unit keys private (HRS-027) and refuses YAML with comments, anchors, aliases, tags, duplicate keys or several documents for the whole read (HRS-033, AD-18).
- satz v0.1.0's Markdown frontend parses only `:name[label]{attrs}` inline directives and takes no extra inline rules (HRS-032).
- satz loads a Model2Vec model from a local directory only, behind its `semantic` feature; henia-go resolves Hugging Face repo ids to the hub cache.
- henia-go fetches phora as a pinned binary release; deps shells out to it.
- henia-go locates packages, state and caches through adrg/xdg, which falls back to `~/Library/Application Support/henia` on macOS (A010).
- 21 installed `` !`henia show …` `` preloads in `~/.claude/skills` and 42 `henia show` mentions in tropos call the binary by name.

### Data Model

domain.md is the domain model: wire types per external format, domain newtypes and sum types per context, the boundary parsers between them, and workflows as pure functions returning outcome sum types (AD-22).

| Context | Domain core | Wire |
|---------|-------------|------|
| config | `Config`, `Layer`, `Harnesses` | `henia.toml` layers |
| deps | `Dependency`, `Source`, `Pin`, `Contents` | `[dependencies.*]`, phora TOML and lock |
| library | `Package`, `Tier`, `Address`, `Part`, `Lookup`, `Miss` | `ls --json` entries, directory listings |
| artifact | `Artifact`, `SkillFrontmatter`, `HeniaTable` | frontmatter YAML |
| template | `Template`, `Scope`, `Binding` | template source text |
| slots | `SlotType`, `Offer`, `Priority`, `Status`, `Row`, `Resolution` | `henia.slots`, `henia.provides`, `[slots.*]`, `slots --json` |
| component | `Declaration`, `AttrType`, `BodySpec`, `Call`, `Include` | component frontmatter, directive nodes |
| reference | `Reference`, `RefTarget`, `RefForm`, `ResolutionRecord` | directive and sigil syntax |
| profile | `HarnessConfig`, `HarnessProfile`, `SkillTarget`, `ConfigFile`, `ConfigContent` | profile TOML, `[harness.*]` |
| build | `RenderContext`, `HarnessBuild`, `OutputFile`, `DocumentOutcome` | `.henia/build/<harness>` tree |
| install | `InstallRecord`, `RecordSet`, `Units`, `FileState`, `Report` | manifest, `.units`, `.project`, `.home`, `.meros` JSON |
| lint | `Stage`, `Reach`, `Finding`, `Evidence`, `SemanticSettings`, `RuleSet` | `[lint]`, module frontmatter, finding JSON |
| query | `Corpus`, `View`, `Output`, `Limit`, `QueryOutcome` | query flags, row JSON |
| preload | `Discovered`, `Command`, `Settings`, `RefuseRule`, `Refusal`, `Outcome` | `[preload]`, policy JSON |
| runtime | `Caller`, `ShowView`, `Shown`, `ContextShown` | show and context text |

## Requirements

### Functional Requirements

- FR-1: `henia` MUST provide every command, alias, flag, default and output stream of the command matrix (HRS-028), with the exit codes of AD-12.
- FR-2: `henia show`, `ls`, `context` and `slots` MUST resolve skills, sections, modules and slot providers across project, dependency and global packages.
- FR-3: `henia build` MUST render canonical artifacts per harness through profiles, components, references and slots into `.henia/build/<harness>`.
- FR-4: `henia install` MUST write builds and config through meros, run the AD-6 migration on first use, keep henia-go's whole-file record semantics, replace value conflicts only under `--force`, and report released, conflicting, forced and user-owned units.
- FR-5: `henia query` and `henia lint` MUST run on satz, with henia's schema (unit, link targets, typed attributes, reference nodes) as satz `SchemaSpec` and `Environment` data, henia's rules as the `henia` layer with a `stage` meta key, and satz std rules staged per design.md Lint layers.
- FR-6: `henia add`, `rm`, `sync` and `update` MUST manage dependencies through phora as henia-go does.
- FR-7: `henia preload` MUST apply henia-go's refusal policy and run the command under seatbelt on macOS and landlock or bwrap on Linux.
- FR-8: `henia fmt` MUST rewrite directive fence lengths as henia-go does, and `henia fmt --references` MUST rewrite deprecated backticked references to directives (AD-13).
- FR-9: References MUST follow AD-13 and design.md References, and composition MUST be typed components per the components design.
- FR-10: Every template site MUST render with minijinja under strict undefined, and embedded profile computed fields MUST be typed Rust (AD-4).
- FR-11: Every rule id in the lint rule inventory (HRS-030) MUST be reported by the `henia` layer or satz's std as the inventory assigns it.

### Technical Requirements

- TR-1: Each of henia-go's 465 Go tests has a disposition, ported to a named Rust test or retired with its reason, in the table HRS-029 keeps.
- TR-2: henia-go's 170 integration and 15 acceptance scrut blocks run against the Rust henia (AD-9).
- TR-3: All code passes loqui's strict lint (INV-6).
- TR-4: Library modules take parsed values and return values or errors; effects live in `host` and the CLI (AD-14).
- TR-5: At cutover, satz and meros resolve to released tags in `Cargo.lock` (AD-11).

## Acceptance Criteria

- [ ] AC-1 (FR-1, INV-3): Given the command matrix, when `tests/contract/*.md` runs, then every command, alias, flag, default and output stream matches it.
- [ ] AC-2 (FR-2): Given tropos installed as a dependency, when `henia show scope#templates` runs, then it prints the section rendered for the caller as henia-go does.
- [ ] AC-3 (FR-2): Given the slots fixtures, when `henia slots --inline --skill scope` runs, then providers and priorities match henia-go alpha.37's blocks.
- [ ] AC-4 (FR-3, FR-9): Given tests/fixtures/simple-source migrated per AD-4, when `henia build` runs, then `.henia/build/<harness>` matches henia-go's tree up to AD-9 divergences.
- [ ] AC-5 (FR-5, FR-11): Given the per-family fixtures of the rule inventory, when `henia lint --format json` runs, then every rule id reports as henia-go reports it, in henia-go's JSON shape, up to AD-9 divergences.
- [ ] AC-6 (FR-5): Given `henia lint test`, then every `henia` layer and satz std example passes.
- [ ] AC-7 (FR-4, AD-6): Given a `~/.claude/settings.json` and units record written by henia-go, when the Rust `henia install` runs first, then unchanged units become meros-owned and edited units are reported user-owned.
- [ ] AC-8 (FR-4, INV-5): Given a value the user edited after an install, when `henia install` runs without `--force`, then the value stays and the report names it.
- [ ] AC-9 (FR-7): Given a preload that writes outside the project, when `henia preload` runs on macOS or Linux, then the sandbox denies the write and the printed outcome reports the denial.
- [ ] AC-10 (FR-7): Given a refused command shape (for example a GraphQL mutation through `gh api`), when `henia preload` runs, then it refuses before running anything, as henia-go does.
- [ ] AC-11 (FR-10, AD-4): Given tropos's migrated henia.toml with `skill = "/skill:{{ name }}"`, when `henia build --harness pi` runs, then references render as henia-go rendered the Go template.
- [ ] AC-12 (FR-6): Given `henia add loqui --repo srnnkls/loqui`, when `henia sync` runs, then the package is fetched at its locked commit through phora.
- [ ] AC-13 (TR-2, INV-2): Given the ported scrut suites, then `mise run test:integration` passes, and every changed expected block names its AD-9 cause, AD-4/AD-13 migration or AD-12/A011 exit change.
- [ ] AC-14 (AD-3): Given the cutover release, when tropos and loqui pin it, then their scrut suites and `henia lint` pass.
- [ ] AC-15 (TR-3, INV-6): Given the scaffold commit, then `mise run loqui:check` passes and a bare `#[allow]` fails Clippy.
- [ ] AC-16 (FR-8): Given a skill with directive fences of uneven length, when `henia fmt --check` runs, then it reports the file and exits 1, and `henia fmt` rewrites the fences as henia-go does.
- [ ] AC-17 (FR-4, INV-5): Given a value the user edited after an install, when `henia install --force` runs, then the declared value replaces it and the report names it forced.
- [ ] AC-18 (FR-4, AD-6): Given henia-go whole-file record sets (manifest with `.units`, `.project` and `.home` siblings, and a parked `@<hash>` set) in the project and global locations with an unchanged, an edited and a stale file, when the Rust `henia install` runs, then it updates, reports and removes them as henia-go would and migrates every units file in the sets.
- [ ] AC-19 (FR-8, AD-13): Given a skill with a backticked skill sigil, when `henia lint` runs, then `deprecated-reference` reports it, and `henia fmt --references` rewrites it to colon-sigil sugar.
- [ ] AC-20 (FR-10): Given a component body or frontmatter value naming an undefined variable, when `henia lint` runs, then the source stage reports it.
- [ ] AC-21 (FR-5): Given `--model` naming a local Model2Vec directory, when `henia query` with a cosine predicate and `henia lint` with `semantic-content` run, then both score with that model.
- [ ] AC-22 (FR-4, A010): Given `XDG_*` unset, when the Rust henia runs against packages and install records henia-go wrote, then it finds them in henia-go's directories.
- [ ] AC-23 (FR-1, AD-12): Given a usage error, a config error and an unreadable path, then henia exits 2, and given lint findings it exits 1.
- [ ] AC-24 (FR-4, AD-18): Given a commented YAML config target and an anchored one, when `henia install` runs, then the commented file is edited with its comments kept, the anchored file is reported as a conflict even under `--force`, and every other target installs.
- [ ] AC-25 (FR-9, AD-13): Given `:$git` and `:skill[git]` in a skill, when the skill is parsed, then both yield the same reference directive node, and `henia fmt --references` output re-parses to it.
- [ ] AC-26 (FR-7, A011): Given `henia preload --skill missing -- date`, then it prints the blocked outcome and exits 0, and with `--exit-code` it exits 1.

## API Contract

| Method | Path | Purpose |
|--------|------|---------|
| CLI | `henia build [source-dir] [--clean] [-o\|--output DIR] [--harness H]` | Compile canonical artifacts per harness |
| CLI | `henia lint [paths] [--format text\|json] [--strict] [--disable ID…]`; `henia lint test` | Lint skills; run module examples |
| CLI | `henia slots [slot…] [--check] [--explain] [--markdown] [--inline] [--json] [--skill S] [--key K]` | Resolve slot providers |
| CLI | `henia ls [--json]`; `henia show <skill>[.<module>…][#section] [--head] [--toc]`; `henia context <skill>` | Read the library |
| CLI | `henia preload --skill S [--exit-code] -- <cmd>` | Run one preload under policy and sandbox; `--exit-code` exits 1 on a refused or failed preload |
| CLI | `henia query\|q '<pattern>…' [--path P…] [--grammar] [--canonical] [--model M] [--text\|--json\|--count] [--sort K] [--limit N]` | tq over the library or paths |
| CLI | `henia add <name> (--repo\|--git\|--path) [--host H] [--branch B\|--tag T\|--rev R] [--root DIR] [--skill S…] [--transitive] [--global] [--no-sync]` | Declare and fetch a dependency |
| CLI | `henia rm <name>`, `henia sync`, `henia update` `[--global] [--no-install]` | Dependencies through phora |
| CLI | `henia install [--harness H] [--force] [--global]` | Write builds and config into harness homes |
| CLI | `henia fmt [paths] [--check] [--references]` | Normalize directive fences; migrate deprecated references |
| CLI | global `--config` (default henia.toml), `--version`, `--help`; runtime commands `--project`, `--package`, `--harness` | Shared flags |
| Matrix | `tests/contract/*.md` from henia-go v0.1.0-alpha.37 (HRS-028, AD-17): every command, alias, argument, flag type, repetition, default, output stream and exit row, plus the decided additions `fmt --references` and `preload --exit-code` | Authoritative over this table |
| Exit codes | 0 clean; 1 findings (lint, `fmt --check`, `slots --check`); 2 usage, config or read errors; query with no rows 0; preload per A011 | AD-12 |
| JSON | `lint` findings per AD-16; `query` rows (address, type, attrs, captures); `slots` and `ls` as henia-go emits them; snapshots in the matrix | henia-owned, henia-go's shapes |
| TOML | henia.toml tables `[lint]`, `[artifacts]`, `[shared]`, `[build]`, `[harness.*]`, `[preload]`, `[resources]`, `[dependencies]`, `[slots]`, `[install]`, `install_henia_skill`; template strings in minijinja (AD-4) | User and project config |

## Verification

- `mise run loqui:check`: format, Clippy, unit tests, cargo deny.
- `mise run test:integration`: the ported 170 scrut blocks and `tests/contract`, `tests/install` (INV-2, INV-3, INV-5).
- `mise run test:acceptance`: the 15 live-harness blocks against claude and codex.
- `henia lint test`: `henia` layer and satz std module examples.
- tropos and loqui: `mise run` their scrut suites with the cutover release pinned (AC-14).
