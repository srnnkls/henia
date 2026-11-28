# Parity migrations

The suites in this directory are henia-go v0.1.0-alpha.37's (114a348) `tests/*.md` and `tests/acceptance/` with their fixtures. This file lists every change the port makes to them by cause: input migrations (AD-4, AD-13), engine migrations (AD-4, AD-13) and exit changes (AD-12, A011). AD-9 divergences are recorded apart from it.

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

Blocks whose expected output asserted Go template engine output, authored reference text or mvdan/sh's parse errors now assert minijinja's, the sugar's or brush-parser's.

| Block | Cause | henia-go expected | Port expected |
|---|---|---|---|
| components.md:161 (159) | AD-4: a code span echoes template source | ``Value Valued. in `{{.x}}`.`` | ``Value Valued. in `{{ x }}`.`` |
| components.md:277 (273) | AD-4: the unknown-field column is the undeclared variable's, `.typo` in Go and `typo` in minijinja | `.henia/components/typo.md:6:15` | `.henia/components/typo.md:6:18` |
| components.md:298 (292) | AD-4: the parse error is minijinja's | `parse template: template: content:1: unclosed action` | `parse template: syntax error: unexpected end of input, expected expression (in content:1)` |
| runtime.md:670 (668) | AD-13: a `--canonical` read echoes the authored reference sugar | ``:flavor[See `$style-guide` and `$code`.]`` | `:flavor[See :$style-guide and :$code.]` |
| fixtures/lint/parity.md:153 | AD-13: a backticked sigil lints as `deprecated-reference`, a source-stage warning henia-go lacks | six findings | the six and a `deprecated-reference` warning at skills/guide/SKILL.md:10:5, :10:27, :10:38 and :10:54, naming `:$helper`, `:$absent`, `:/vanished` and `:@ghost` |
| runtime.md:408 | AD-19: an unparseable preload's reason is brush-parser's message (domain.md divergence) | ``cannot parse the command: 1:6: reached EOF without closing quote `'` `` | `cannot parse the command: unterminated single quote at 1,6 (detected near line 1 col 19)` |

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
