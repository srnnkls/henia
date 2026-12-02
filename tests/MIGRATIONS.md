# Parity migrations

The suites in this directory are henia-go v0.1.0-alpha.37's (114a348) `tests/*.md` and `tests/acceptance/` with their fixtures. This file lists every change the port makes to them by cause: input migrations (AD-4, AD-13), engine migrations (AD-4, AD-13), AD-9 divergences and exit changes (AD-12, A011).

A site names its line in the ported file, followed by the henia-go line when that differs. Strings written through `printf` escape `%` as `%%`; the tables show the file content they write.

## Input migrations

Each block keeps henia-go's expected rendered output.

### Templates (AD-4)

Go text/template becomes minijinja.

| Site | henia-go | Port |
|---|---|---|
| components.md:101 | `Run {{.tool}}.` | `Run {{ tool }}.` |
| components.md:161 (159) | ``Value {{.x}} in `{{.x}}`.`` | ``Value {{ x }} in `{{ x }}`.`` |
| components.md:169 (167) | `Value {{.nowhere}}.` | `Value {{ nowhere }}.` |
| components.md:175 (173) | `description: "{{.x}}"` | `description: "{{ x }}"` |
| components.md:277 (273) | `{{if false}}{{.typo}}{{end}}OK` | `{% if false %}{{ typo }}{% endif %}OK` |
| components.md:298 (292) | `description: "{{"` | unchanged: an unclosed expression in both languages |
| components.md:362 (356) | `[{{.optional}}]` | `[{{ optional }}]` |
| components.md:375 (369) | `{{if true}}::include{ref="c#usage"}{{end}}` | `{% if true %}::include{ref="c#usage"}{% endif %}` |
| components.md:432 (426) | `# {{.title}}` | `# {{ title }}` |
| components.md:448 (442) | `{{.label}}:` and `:slot[{{range .slots}}{{.}} {{end}}]` | `{{ label }}:` and `:slot[{% for slot in slots %}{{ slot }} {% endfor %}]` |
| components.md:459 (453) | `# {{.name}}` | `# {{ name }}` |
| runtime.md:15 | `{{.body}}{{with .flavor}} Flavor: {{.}}.{{end}}` | `{{ body }}{% if flavor %} Flavor: {{ flavor }}.{% endif %}` |
| runtime.md:16 | `skill = "/{{.Name}}"`, `skill = "/skill:{{.Name}}"` | `skill = "/{{ name }}"`, `skill = "/skill:{{ name }}"` |
| runtime.md:167 | `skill = "/{{.Name}}"` | `skill = "/{{ name }}"` |
| runtime.md:566 | ``!`echo {{.flavor}}` `` | ``!`echo {{ flavor }}` `` |
| fixtures/henia-claude.toml:18-19 | `"/{{.Name}}"` | `"/{{ name }}"` |
| fixtures/henia-flat.toml:19 | `"@{{.Name}}"` | `"@{{ name }}"` |
| fixtures/henia.toml:22-23, :43 | `"/{{.Name}}"`, `"@{{.Name}}"` | `"/{{ name }}"`, `"@{{ name }}"` |
| fixtures/components/head.md:11 | `## {{.title}}` | `## {{ title }}` |
| fixtures/components/routes.md:17-22 | `{{if .ordered}}`, `{{if .protocol}}`, `{{end}}` | `{% if ordered %}`, `{% if protocol %}`, `{% endif %}` |
| fixtures/simple-source/agents/test-agent/AGENT.md:4 | `"{{.model_weak}}"` | `"{{ model_weak }}"` |
| fixtures/simple-source/commands/test-command/COMMAND.md:3 | `{{.model_weak}}` | `{{ model_weak }}` |
| fixtures/simple-source/skills/test-skill/SKILL.md:4 | `"{{.model_strong}}"` | `"{{ model_strong }}"` |

### Template composition (AD-4)

| Site | henia-go | Port |
|---|---|---|
| components.md:502 (496) | `{{template "head" .}}` | `::head`, a component call |

### References (AD-13)

Backticked sigils become reference sugar.

| Site | henia-go | Port |
|---|---|---|
| runtime.md:12, :177 | ``Follow `$style-guide` and `$checks`.`` | `Follow :$style-guide and :$checks.` |
| runtime.md:14 | ``:flavor[See `$style-guide` and `$code`.]`` | `:flavor[See :$style-guide and :$code.]` |
| runtime.md:180 | ``Run `$code` yourself.`` | `Run :$code yourself.` |
| runtime.md:758 (753), :810 (805) | ``Use `$checks` first.`` | `Use :$checks first.` |
| fixtures/simple-source/skills/test-skill/SKILL.md:15-16 | `` `$code-review` ``, `` `!bash` `` | `:$code-review`, `:!bash` |
| fixtures/simple-source/commands/test-command/COMMAND.md:8 | `` `!bash` `` | `:!bash` |
| acceptance/runtime/source/skills/entry/SKILL.md:8 | `` `$canary-guide` `` | `:$canary-guide` |

`` `$ARGUMENTS` `` in fixtures/components/routes.md stays a code span: it is Claude Code's argument placeholder, which henia-go renders as written.

### Consumers of migrated fixtures

build.md and filtering.md build fixtures/simple-source through fixtures/henia-claude.toml, fixtures/henia-flat.toml and fixtures/henia-config.toml; components.md:44 and :310 (304) copy the routes and head components. No block reads fixtures/henia.toml.

## Engine migrations

Blocks whose expected output asserted Go template engine or Expr output, authored reference text or mvdan/sh's parse errors now assert minijinja's, the sugar's or brush-parser's.

| Block | Cause | henia-go expected | Port expected |
|---|---|---|---|
| components.md:161 (159) | AD-4: a code span echoes template source | ``Value Valued. in `{{.x}}`.`` | ``Value Valued. in `{{ x }}`.`` |
| components.md:277 (273) | AD-4: the unknown-field column is the undeclared variable's, `.typo` in Go and `typo` in minijinja | `.henia/components/typo.md:6:15` | `.henia/components/typo.md:6:18` |
| components.md:298 (292) | AD-4: the parse error is minijinja's | `parse template: template: content:1: unclosed action` | `parse template: syntax error: unexpected end of input, expected expression (in content:1)` |
| runtime.md:670 (668) | AD-13: a `--canonical` read echoes the authored reference sugar | ``:flavor[See `$style-guide` and `$code`.]`` | `:flavor[See :$style-guide and :$code.]` |
| fixtures/lint/parity.md:160 | AD-13: a backticked sigil lints as `deprecated-reference`, a source-stage warning henia-go lacks | six findings | the six and a `deprecated-reference` warning at skills/guide/SKILL.md:10:5, :10:27, :10:38 and :10:54, naming `:$helper`, `:$absent`, `:/vanished` and `:@ghost` |
| build.md:139 (137) | AD-13: an unresolved reference renders as its label (design.md, References) | ``Use `/code-review` after implementation.`` | `Use code-review after implementation.` |
| build.md:243 (239) | AD-13: an unresolved reference renders as its label (design.md, References) | ``Use `@code-review` after implementation.`` | `Use code-review after implementation.` |
| fixtures/lint/parity.md:538 | AD-4: the `invalid-template` parse error is minijinja's (domain.md, Parse-boundary divergences) | `template: garbled:1: function "label" not defined` at .henia/components/garbled.md:6:1, and after `component garbled: ` at skills/calls/SKILL.md:12:1 | `syntax error: unexpected end of input, expected end of variable block (in garbled:1)` at both sites |
| fixtures/lint/parity.md:828 | AD-4: the `config-invalid` profile-expression error is minijinja's (domain.md, Parse-boundary divergences) | the `require` message, then Expr's `(6:100)` position and source excerpt | `config file main: codex forwards environment variables by name only; write each reference as "$NAME" of its own name` |
| runtime.md:408 | AD-19: an unparseable preload's reason is brush-parser's message (domain.md divergence) | ``cannot parse the command: 1:6: reached EOF without closing quote `'` `` | `cannot parse the command: unterminated single quote at 1,6 (detected near line 1 col 19)` |

## AD-9 divergences

Blocks whose expected output asserted Go library formatting now assert the Rust library's.

| Block | Cause | henia-go expected | Port expected |
|---|---|---|---|
| build.md:18 (16), :52 (51), :73 (72) | AD-9: help text is free (contract/commands.md); the help is clap's layout and text | cobra's `henia --help`, `henia build --help` and `henia lint --help` | clap's |
| build.md:243 (239) | AD-9: rendered artifact frontmatter takes the Rust YAML encoder's formatting (domain.md, Parse-boundary divergences) | yaml.v3's indented sequence, `  - bash` | `- bash` |
| fixtures/lint/parity.md:74 | AD-9: the `metadata` message for malformed frontmatter is the Rust YAML parser's (domain.md, Parse-boundary divergences) | `parse frontmatter: yaml: line 1: did not find expected ',' or ']'` | `parse frontmatter: yaml: line 2: illegal placement of ':' indicator` |
| fixtures/lint/parity.md:301 | AD-9: a whole-number `similarity` score takes serde_json's float formatting (domain.md, Parse-boundary divergences) | `"similarity": 1` for the containment finding | `"similarity": 1.0` |
| fixtures/lint/parity.md:365 | AD-9: a whole-number `similarity` score takes serde_json's float formatting (domain.md, Parse-boundary divergences) | `"similarity": 1` for the cosine finding | `"similarity": 1.0` |
| fixtures/lint/parity.md:538 | AD-9: the `invalid-component` message for malformed component YAML is the Rust YAML parser's (domain.md, Parse-boundary divergences) | `schema: yaml: line 1: did not find expected ',' or ']'` at .henia/components/broken.md | `schema: yaml: line 2: while parsing a flow sequence, expected ',' or ']'` |
| fixtures/lint/parity.md:756 | AD-9: the `config-schema` message is jsonschema-rs's after henia's prefix (domain.md, Parse-boundary divergences) | the Go jsonschema validation tree under `jsonschema validation failed with 'https://developers.openai.com/codex/config-schema.json#'` | `config file config.toml: /approval_policy: "sometimes" is not valid under any of the schemas listed in the 'oneOf' keyword` |
| build.md:314 (308) | AD-9: rendered TOML config files take the Rust encoder's formatting (domain.md, Parse-boundary divergences) | go-toml's single-quoted strings and an empty `[mcp_servers]` header | double-quoted strings, no empty parent header |

## Exit changes

Blocks whose exit code changes, with the command whose exit the block observes.

| Block | Command | henia-go | Port | Cause |
|---|---|---|---|---|
| runtime.md:739 (735) | `henia query '(skill (headng))'` | 0 | 2 | AD-12: a malformed query |
| slots.md:154 (152) | `henia slots git.commits --check` | 1 | 2 | AD-12: a usage error |
| slots.md:365 (361) | `henia slots --key go` | 1 | 2 | AD-12: a usage error |

Blocks whose observed exit stays:

| Block | Command | Exit | Cause |
|---|---|---|---|
| runtime.md:543 | `hn preload --skill missing -- 'date'` | 0 | A011: a missing skill is a delivered outcome |
| runtime.md:584 | `hn preload --skill pre -- '../flavored/SKILL.md'` | 0 | A011: a refused preload is a delivered outcome |
| runtime.md:643 | `henia query … --canonical` without rows | 0 | AD-12: a query without rows exits 0 |
| fmt.md:23 | `henia fmt --check nested.md canonical.md` | 1 | AD-12: files to rewrite are findings |
| slots.md:82, :141, :233 (231) | `slots "$P" --check` | 1 | AD-12: unresolved slots are findings |
| components.md:56, :350 (344) | `grep -c` counting zero lines | 1 | not a henia exit |

Other henia invocations that fail change their own exit under AD-12, but each runs inside a pipeline or before a later command, so no block observes it: the build and lint failures in components.md, the stopped renders at components.md:322, :362, :388 and :501, and runtime.md:701 (699).

## HRS-037

The package manifest (owner decision 2026-12-02): a package offers consumers only its `[package]` section, and user and project configs never layer. Blocks and tests that asserted the first-owner rule or user-over-project layering now assert the consumer's table alone; fixtures that still mean "the package offers X" declare it in `[package]`.

| Site | Cause | Old expected | New expected |
|---|---|---|---|
| crates/henia/src/build/tests.rs:445 dependency_skills_render_under_the_consumer_settings | a dependency's `[harness.*]` never reaches the consumer | a project skill takes the owner's tools; the dependency skill stays dynamic under its owner | both render under the project's table only |
| crates/henia/src/build/tests.rs:1516 configured_dependency | ProjectOverride goes | the dependency config layers the project's tables over its own | the dependency config is its own only |
| crates/henia/src/build/tests.rs:1593 dependency_harness_tables_never_reach_the_project | package variables stay local | own renders "Flavor: dependency."; dep never built | a variable only the dependency declares stops both; dep builds with the project's variables |
| crates/henia/src/build/tests.rs:2228 a_condition_reads_the_consumer_variables_only | package variables stay local | the project skill reads the owner's `effort` | both skills stop: no harness declares variable effort |
| crates/henia/src/build/tests.rs:2270 skills_render_under_the_project_harness_a_dependency_also_writes | the first-owner rule goes | "Run `ProjRead` and `DepBash`. Model: DEP." | "Run `ProjRead` and `Bash`. Model: opus." for project and dependency skills |
| crates/henia/src/lint/tests.rs:1091 lint_expands_dependencies_under_the_consumer_harnesses | a dependency's tables declare no target or variable for the consumer | no unknown-target or unknown-variable | unknown-target and unknown-variable at skills/p/SKILL.md |
| crates/henia/src/lint/tests.rs:2106 a_dependency_harness_that_does_not_parse_reaches_neither_build_nor_lint | consumers never read a dependency's `[harness.*]` | build fails, lint reports config-invalid on skills.default | build succeeds, no config-invalid |
| crates/henia/src/install/tests/cli.rs:428 global_install_ignores_a_package_harness_strictness | a global package's `[harness.*]` never reaches `install --global` | the package's strict table checks its own skills | the user's table checks every skill |
| crates/henia/src/install/tests/cli.rs global_install_layers_user_config_over_the_configuring_package | user and package configs never layer | the user's hooks and scalars merge over the configuring package's | deleted; write.rs install_global_takes_harness_config_from_the_user_alone covers the user-only merge |
| crates/henia/src/install/tests/cli.rs global_install_config | input: the config is the user's alone | tropos's `[shared]` and statusline under the user's layer | the same keys in the user layer; unchanged |
| crates/henia/src/install/tests/cli.rs global_install_into_another_target_keeps_the_first | input: the config is the user's alone | tropos's statusline under the user's `config` | the same keys in the user layer; unchanged |
| crates/henia/src/deps/tests.rs:658 closure_follows_stored_manifests | a consumer's own declaration of a name wins | "dependency leaf is declared differently" | the closure holds the consumer's leaf |
| crates/henia/src/deps/tests.rs:719 sync_keeps_transitive_pins_at_their_locked_commit | `requires` closes the sync over the named dependencies | every stored `[dependencies]` entry syncs | only `[package] requires` names sync |
| crates/henia/src/deps/tests.rs:799 update_past_a_stale_store_that_declares_a_dependency_differently | input: the stored manifest offers leaf through `[package] requires` | `[dependencies.leaf]` alone | unchanged |
| crates/henia-cli/tests/write.rs:444 build_renders_dependency_skills_under_the_project_harness | a dependency's artifacts, modes, agent profile and files stay its own | CLAUDE.md, agents/helper.md, the hybrid entry and the catalog skill | the four skills, static, no harness file or agent |
| crates/henia-cli/tests/write.rs:509 build_takes_project_modes_alone_over_dependency_skills | a dependency's `skills.default` stays its own | claude/skills/library absent | present |
| crates/henia-cli/tests/write.rs:589 build_applies_project_modes_alone_to_every_package | the project's modes alone select every package's skills | the owner's modes under the project's listings | each case's static set under the project's table alone; entry never hybrid |
| crates/henia-cli/tests/write.rs:665 build_ignores_a_dependency_harness_strictness | a dependency's `strict` stays its own | the owner's skill with unsupported frontmatter fails the build | the build passes |
| crates/henia-cli/tests/write.rs:734 build_takes_harness_config_from_the_project_alone | neither a dependency's nor the user's `config` reaches a project build | model opus; PreToolUse fas, peer, limen; Stop limen, project | no model; no PreToolUse; Stop project; the project states `artifacts` |
| crates/henia-cli/tests/write.rs:1391 install_uninstalls_a_disabled_project_harness | a dependency's `[harness.mine]` selects no project harness | the dependency's harness installs | `install.mine` errors until the project declares the harness |
| crates/henia-cli/tests/write.rs:1588 build_loads_the_user_config_from_the_henia_config_dir | user harness tables reach only `install --global` | the project build reads the user variables | the project build reads none; the global install reads them |
| crates/henia-cli/tests/read.rs:1277 lint_loads_profiles_a_dependency_offers | an unqualified profile never resolves to a package's `.henia/harnesses` | `profile = "terse"` builds and lints | `dep:terse`, offered, builds and lints; `terse` fails both |
| runtime.md:9 (fixture) | input: the project states its own claude and pi tables, with `flavor = "pi"` | tropos's tables reach the project | unchanged |
| runtime.md:146 | show renders under the project's table, never the owning package's | ``See `henia show style-guide` and `/code`.`` | ``See `/style-guide` and `/code`.`` |
| runtime.md:174 | input: tropos offers `mini` through `[package] profiles`; the project names `tropos:mini` | `profile = "mini"` in tropos | unchanged |
| runtime.md:185 | input: the nostyle table moves to the project config | unchanged | unchanged |
| runtime.md:195 | show renders under the project's table, never the owning package's | ``See `henia show style-guide` and `henia show code`.`` | ``See `/style-guide` and `henia show code`.`` |
| runtime.md:394, :486, :515 | follow-on: the project keeps its henia.toml | `ls` lists nothing; `rm "$P/henia.toml"` | `henia.toml` listed; the config is restored |
| runtime.md:891 | a dependency's modes never reach the project | `henia o1a o1b o2b` and the o2b head | `henia o1a` and the o1a head |
| components.md:425 | an included skill renders under the project's variables | `# Own`, `## Usage`, `Dep flavored.` | `# Own`, `## Usage` |
| slots.md:331 | `[package.slots]` provide for consumers, a package's plain `[slots]` do not | acme's `[slots]` | acme's `[package.slots]`, beside a plain `[slots]` that does not count; unchanged |
| slots.md:401 | input: tropos offers `files`; the user sources `{ package, source }` | tropos's `[harness.claude.files]` | unchanged |
| install.md:20 | input: a global package's tables select no harness; the user config names them | `[harness.claude]`, `[harness.codex]` | `[package]` |
| contract/config.md:3-25 | the schema gains `[package]`, `[package.slots]` and `files.*.package` | none | rows added |
| contract/config.md:51, :173, :210 | the every-key, dependency and unknown-keys blocks cover the manifest | none | `package.*` keys load; `package.bogus` and `package.slots.a.b.bogus` are named |
| crates/henia/src/install/tests/cli.rs:169 project_targets | a project `[install.X]` path outside the project is refused | `abs=/srv/abs` installs | `/srv/abs` errors |
| crates/henia/src/install/tests/cli.rs:228 target_paths_are_cleaned_as_henia_go_joins_them | a project `[install.X]` path outside the project is refused | `../pi`, `~/.omp/` and `/srv/./abs` resolve to `/pi`, `/home/u/.omp` and `/srv/./abs` | each errors; global paths unchanged |
