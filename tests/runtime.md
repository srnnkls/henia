# Henia Runtime Tests

## Fixture

A global package with an entry skill and two library skills, a project package
with its own harness config, and projections for two harnesses.

```scrut
$ T=$(cd "$(mktemp -d)" && pwd -P); L="$T/data/henia/packages/global"; P="$T/repo"
> henia() { env HENIA_HARNESS=none XDG_DATA_HOME="$T/data" XDG_CACHE_HOME="$T/cache" XDG_STATE_HOME="$T/state" henia "$@"; }
> mk() { mkdir -p "$(dirname "$1")"; printf -- "$2" > "$1"; }
> mk "$L/tropos/skills/code/SKILL.md" '---\nname: code\ndescription: Code workflows.\nhenia:\n  slots:\n    code.style:\n    code.check: keyed(list(command))\n---\n\n# Code\n\nFollow :$style-guide and :$checks.\n\n:slot[code.style code.check]\n'
> mk "$L/tropos/skills/style-guide/SKILL.md" '---\nname: style-guide\ndescription: House style by language.\nhenia:\n  provides:\n    code.style.go:\n---\n\n# Style guide\n\nShared rules.\n\n## Go\n\nRun gofmt. Canary: CANARY-GO.\n\n### Errors\n\nWrap with %%w.\n\n## Python\n\nUse ruff.\n'
> mk "$L/tropos/skills/checks/SKILL.md" '---\nname: checks\ndescription: Validation commands.\nhenia:\n  provides:\n    code.check.go: {command: go vet ./...}\n---\n\n# Checks\n\n:flavor[See :$style-guide and :$code.]\n'
> mk "$L/tropos/.henia/components/flavor.md" '---\nform: text\nbody:\n  kind: text\n---\n{{ body }}{%% if flavor %%} Flavor: {{ flavor }}.{%% endif %%}\n'
> printf '[harness.claude]\nartifacts = ["skills"]\n\n[harness.claude.skills]\nstatic = ["code"]\n\n[harness.claude.references]\nskill = "/{{ name }}"\n\n[harness.pi]\nartifacts = ["skills"]\n\n[harness.pi.variables]\nflavor = "pi"\n\n[harness.pi.references]\nskill = "/skill:{{ name }}"\n' > "$L/tropos/henia.toml"
> henia build "$L/tropos" --output "$T/build" > /dev/null
> mkdir -p "$P" && git -C "$P" init -q && cd "$P"
> printf '[harness.claude]\n\n[harness.pi.variables]\nflavor = "pi"\n' > "$P/henia.toml"
> find "$T/build" -name SKILL.md | sed "s|$T/build/||" | sort
claude/skills/code/SKILL.md
claude/skills/henia/SKILL.md
pi/skills/checks/SKILL.md
pi/skills/code/SKILL.md
pi/skills/style-guide/SKILL.md
```

## Projection

A harness's `skills.static` selects its built skills; references to dynamic
skills render as `henia show` commands, and a generated `henia` catalog skill
lists the dynamic ones.

```scrut
$ grep -h -e '^Follow' -e 'henia slots' "$T/build/claude/skills/code/SKILL.md" "$T/build/pi/skills/code/SKILL.md"
allowed-tools: Bash(henia slots *)
Follow `henia show style-guide` and `henia show checks`.
!`henia slots --markdown code.style code.check`
Follow `/skill:style-guide` and `/skill:checks`.
run first: `henia slots --markdown code.style code.check`
```

The catalog skill names each dynamic skill with its description and the
command that reads it; `catalog = false` leaves it out.

```scrut
$ sed -n '/^# Henia/,$p' "$T/build/claude/skills/henia/SKILL.md"
# Henia

Henia serves skills from a library. Read them through Henia, never as files:

- `henia show <skill>` prints a skill rendered for this harness and lists its resources; `--toc` lists its sections.
- Resources are addressed like modules: `henia show git.reference.worktree` reads `reference/worktree.md` of the `git` skill, and `henia show git.reference` lists that folder. These are library addresses, not file paths.
- `#<section>` reads one section of a skill or resource, as in `henia show git.reference.worktree#steps`.
- `henia ls` lists every skill in the library, including other packages'.
- `henia query '<pattern>'` finds headings, paragraphs, code and links across skills and their resources; `henia query --grammar` prints the language.

These skills are not installed in this harness. When a task fits one, read it with `henia show <skill>` and follow it as if it were installed:

- `checks`: Validation commands.
- `style-guide`: House style by language.
```

```scrut
$ C="$T/no-catalog"; mkdir -p "$C/skills/a" "$C/skills/b"
> printf -- '---\nname: a\ndescription: A.\n---\n\n# A\n' > "$C/skills/a/SKILL.md"; printf -- '---\nname: b\ndescription: B.\n---\n\n# B\n' > "$C/skills/b/SKILL.md"
> printf '[harness.claude]\nartifacts = ["skills"]\n\n[harness.claude.skills]\ndynamic = ["b"]\ncatalog = false\n' > "$C/henia.toml"
> henia build "$C" --output "$T/no-catalog-build" > /dev/null && ls "$T/no-catalog-build/claude/skills"
a
```

A harness file renders references as its harness's skills do: a dynamic skill
as its `henia show` command, a built skill as its invocation.

```scrut
$ I="$T/instructions"; mk "$I/skills/test/SKILL.md" '---\nname: test\ndescription: Test.\n---\n\n# Test\n'
> mk "$I/skills/fix/SKILL.md" '---\nname: fix\ndescription: Fix.\n---\n\n# Fix\n'
> mk "$I/AGENTS.md" '# Agents\n\nRun :$test, or :$fix.\n'
> printf '[harness.claude]\nprofile = "claude"\nartifacts = ["skills"]\n\n[harness.claude.skills]\ndefault = "dynamic"\nstatic = ["fix"]\n\n[harness.claude.files]\n"CLAUDE.md" = { source = "AGENTS.md" }\n' > "$I/henia.toml"
> henia build "$I" --output "$T/instructions-build" > /dev/null && cat "$T/instructions-build/claude/CLAUDE.md"
# Agents

Run `henia show test`, or `/fix`.
```

## Catalog

```scrut
$ henia ls
checks	global	Validation commands.
code	global	Code workflows.
style-guide	global	House style by language.
```

```scrut
$ henia ls --json | jq -c '.[] | [.id, .package, .tier, (.digest | length), [.sections[].anchor]]'
["tropos:checks","tropos","global",64,["checks"]]
["tropos:code","tropos","global",64,["code"]]
["tropos:style-guide","tropos","global",64,["style-guide","go","errors","python"]]
```

## Showing

```scrut
$ henia show style-guide#go
## Go

Run gofmt. Canary: CANARY-GO.

### Errors

Wrap with %w.

```

```scrut
$ henia show style-guide#nope
henia: style-guide has no section "nope"
- Style guide: `henia show 'style-guide#style-guide'`
  - Go: `henia show 'style-guide#go'`
    - Errors: `henia show 'style-guide#errors'`
  - Python: `henia show 'style-guide#python'`
```

```scrut
$ henia show nothing; echo "exit $?"
henia: no skill named "nothing" in the library; henia ls lists them
exit 0
```

## Rendering

`henia show` renders through the project's configuration for the caller, never
the owning package's:
`--harness`, then `HENIA_HARNESS` (`none` is neutral), then the nearest agent
process, then `AI_AGENT` or a vendor marker. References
to skills the caller's harness projects keep its syntax; the rest render as
`henia show`. Without a caller, every reference is a `henia show`.

```scrut
$ henia show checks | tail -n 1
See `henia show style-guide` and `henia show code`.
```

```scrut
$ henia show checks --harness claude | tail -n 1
See `/style-guide` and `/code`.
```

```scrut
$ henia show checks --harness pi | tail -n 1
See `/skill:style-guide` and `/skill:code`. Flavor: pi.
```

```scrut
$ env HENIA_HARNESS=pi XDG_DATA_HOME="$T/data" XDG_CACHE_HOME="$T/cache" XDG_STATE_HOME="$T/state" henia show checks | tail -n 1
See `/skill:style-guide` and `/skill:code`. Flavor: pi.
```

Renders are cached by content; changing a skill renders it again.

```scrut
$ find "$T/cache/henia/render" -type f | wc -l | tr -d ' '
> printf 'Updated.\n' >> "$L/tropos/skills/checks/SKILL.md"
> henia show checks | tail -n 1
4
Updated.
```

A package offers harness profiles from `.henia/harnesses` through `[package]
profiles`; the project names one `<package>:<profile>`.

```scrut
$ mk "$L/tropos/.henia/harnesses/mini/transform.toml" 'fields = ["name", "description"]\n'
> printf '\n[package]\nprofiles = ["mini"]\n' >> "$L/tropos/henia.toml"
> printf '\n[harness.mini]\nprofile = "tropos:mini"\nartifacts = ["skills"]\n' >> "$P/henia.toml"
> henia show checks --harness mini | head -n 1
# Checks
```

A project harness's `skills.dynamic` keeps skills out of its build, so
references to them render as `henia show`.

```scrut
$ printf '\n[harness.nostyle]\nartifacts = ["skills"]\n\n[harness.nostyle.skills]\ndynamic = ["style-guide"]\n\n[harness.nostyle.references]\nskill = "/{{ name }}"\n' >> "$P/henia.toml"
> henia show checks --harness nostyle | grep '^See'
See `henia show style-guide` and `/code`.
```

A skill the model may not invoke, such as a slash-only command, is referenced
through `henia show` even where it is projected; its own text keeps naming it in
the harness's syntax.

```scrut
$ mk "$L/tropos/skills/code/SKILL.md" '---\nname: code\ndescription: Code workflows.\nhenia:\n  auto_invoke: false\n  slots:\n    code.style:\n    code.check: keyed(list(command))\n---\n\n# Code\n\nFollow :$style-guide and :$checks.\n\n:slot[code.style code.check]\n'
> henia show checks --harness claude | grep '^See'
> henia build "$L/tropos" --harness pi --output "$T/slash" > /dev/null && grep '^See' "$T/slash/pi/skills/checks/SKILL.md" | sed 's/ Flavor.*//'
> printf 'Run :$code yourself.\n' >> "$L/tropos/skills/code/SKILL.md"
> henia build "$L/tropos" --harness pi --output "$T/slash" > /dev/null && tail -n 1 "$T/slash/pi/skills/code/SKILL.md"
See `/style-guide` and `henia show code`.
See `/skill:style-guide` and `henia show code`.
Run `/skill:code` yourself.
```

## Resolution

The project package shadows global packages by name; `package:name` names any
skill exactly.

```scrut
$ mk "$P/.henia/skills/style-guide/SKILL.md" '---\nname: style-guide\ndescription: Repository style.\n---\n\n# Repo style\n'
> henia ls; henia show style-guide; henia show tropos:style-guide | head -n 1
style-guide	project	Repository style.
checks	global	Validation commands.
code	global	Code workflows.
tropos:style-guide	global	House style by language.
# Repo style
# Style guide
```

Two global packages defining a name make it ambiguous; it never resolves silently.

```scrut
$ mk "$L/extra/skills/checks/SKILL.md" '---\nname: checks\ndescription: Other checks.\n---\n\n# Other\n'
> henia show checks; henia show extra:checks; henia ls | grep checks
henia: "checks" is ambiguous; name one of extra:checks, tropos:checks
# Other
extra:checks	global	Other checks.
tropos:checks	global	Validation commands.
```

## Context

A skill's context lists the sections of the library skills it references; it
never repeats the skill's own text.

```scrut
$ rm -rf "$L/extra" "$P/.henia"
> henia context code | sed "s|$T/||g"
Skill style-guide: House style by language.
- Style guide: `henia show 'style-guide#style-guide'`
  - Go: `henia show 'style-guide#go'`
    - Errors: `henia show 'style-guide#errors'`
  - Python: `henia show 'style-guide#python'`

Skill checks: Validation commands.
- Checks: `henia show 'checks#checks'`
```

```scrut
$ henia context nothing; echo "exit $?"
henia: no skill named "nothing" in the library; henia ls lists them
exit 0
```

## Resources

A skill's resources are the other files in its directory. Markdown resources
may carry frontmatter with a `description`; otherwise their first heading
describes them. `henia show <skill>` ends with a list of them, and
`henia show <skill>/<path>` reads one without its frontmatter.

```scrut
$ R="$L/tropos/skills/res"; mkdir -p "$R/reference" "$R/scripts"
> printf -- '---\nname: res\ndescription: Resources.\n---\n\n# Res\n\nSee the reference.\n' > "$R/SKILL.md"
> printf -- '---\ndescription: Configuration keys and defaults.\n---\n\n# Configuration\n\n## Keys\n\nOne key.\n' > "$R/reference/config.md"
> printf -- '# Task flow\n\nSteps.\n' > "$R/reference/flow.md"
> printf -- 'echo run\n' > "$R/scripts/run.sh"
> henia show res
# Res

See the reference.

## Resources

Read one with `henia show <address>`:

- `res.reference.config`: Configuration keys and defaults.
- `res.reference.flow`: Task flow
- `res/scripts/run.sh`
```

```scrut
$ henia show res.reference.config; echo ---; henia show res.reference.config#keys; echo ---; henia show res.reference
# Configuration

## Keys

One key.
---
## Keys

One key.
---

## Resources

Read one with `henia show <address>`:

- `res.reference.config`: Configuration keys and defaults.
- `res.reference.flow`: Task flow
```

Resources read like modules: directories are namespaces and Markdown files
modules, without the extension. Files that are not modules, and the path form
generally, are addressed by path.

```scrut
$ henia show res/reference/config.md | head -n 1; henia show res.nope; mkdir -p "$R/reference/config"; henia show res.reference.config; rmdir "$R/reference/config"
# Configuration
henia: res.nope: no module nope; henia show the skill to list its resources
henia: res.reference.config: reference.config names both reference/config.md and reference/config/; address one by path
```

```scrut
$ henia show res/../code/SKILL.md; henia show res/reference/missing.md 2>&1 | sed "s|$T/||"
henia: res/../code/SKILL.md: resource paths stay inside the skill directory
henia: res/reference/missing.md: lstat data/henia/packages/global/tropos/skills/res/reference/missing.md: no such file or directory
```

`resources.disclosure = false` turns the list off, globally in a user or project
`henia.toml`, or for one skill in its `henia:` frontmatter; the skill's setting
wins.

```scrut
$ mkdir -p "$T/config/henia"; printf '[resources]\ndisclosure = false\n' > "$T/config/henia/config.toml"
> env XDG_CONFIG_HOME="$T/config" HENIA_HARNESS=none XDG_DATA_HOME="$T/data" XDG_CACHE_HOME="$T/cache" XDG_STATE_HOME="$T/state" henia show res | grep -c '## Resources'
> printf -- '---\nname: res\ndescription: Resources.\nhenia:\n  resources:\n    disclosure: true\n---\n\n# Res\n' > "$R/SKILL.md"
> env XDG_CONFIG_HOME="$T/config" HENIA_HARNESS=none XDG_DATA_HOME="$T/data" XDG_CACHE_HOME="$T/cache" XDG_STATE_HOME="$T/state" henia show res | grep -c '## Resources'
> printf -- '---\nname: res\ndescription: Resources.\nhenia:\n  resources:\n    disclosure: false\n---\n\n# Res\n' > "$R/SKILL.md"
> henia show res | grep -c '## Resources'; rm "$T/config/henia/config.toml"
0
1
0
```

## Preloads

`henia show` runs a skill's preloads, `` !`cmd` `` inline or a fence whose info
string is `!`, and prints each command above its output. Stubs stand in for
`gh` and `curl`; `pre` writes a skill whose body is one preload block.

````scrut
$ B="$T/bin"; S="$L/tropos/skills/pre"; mkdir -p "$B" "$S" "$T/config/henia"
> printf '#!/bin/sh\necho "gh $*"\n' > "$B/gh"
> printf '#!/bin/sh\necho "curl $*"\n' > "$B/curl"
> chmod +x "$B/gh" "$B/curl"
> hn() { env PATH="$B:$PATH" HENIA_HARNESS=none XDG_DATA_HOME="$T/data" XDG_CACHE_HOME="$T/cache" XDG_STATE_HOME="$T/state" XDG_CONFIG_HOME="$T/config" henia "$@"; }
> pre() { printf -- '---\nname: pre\ndescription: Preloads.\n---\n\n```!\n%s\n```\n' "$1" > "$S/SKILL.md"; hn show pre; }
> printf -- '---\nname: pre\ndescription: Preloads.\n---\n\n# Pre\n\n- Branch: !`git --no-optional-locks branch --show-current`\n\n```!\necho one\necho two\n```\n\nExamples stay text: `` !`date` `` and\n\n```markdown\nStatus: !`git status`\n```\n' > "$S/SKILL.md"
> git -C "$P" checkout -q -b main 2>/dev/null; hn show pre
# Pre

- Branch:
  ```text
  $ git --no-optional-locks branch --show-current
  main
  ```

```text
$ echo one
> echo two
one
two
```

Examples stay text: `` !`date` `` and

```markdown
Status: !`git status`
```
````

Preload output is never cached: each `show` runs the commands again.

````scrut
$ echo first > "$T/value"; pre "cat $T/value" | sed "s|$T/||"; echo second > "$T/value"; pre "cat $T/value" | sed "s|$T/||"
```text
$ cat value
first
```
```text
$ cat value
second
```
````

### Sandbox and limits

Preloads run in a sandbox that denies file writes, with network and reads
open. A write the refusal rules cannot see still fails.

````scrut
$ pre "awk 'BEGIN { print 1 > \"written.txt\" }'; echo after" | grep -v 'awk:\|source line'; ls "$P"
```text
$ awk 'BEGIN { print 1 > "written.txt" }'; echo after
after
```
henia.toml
````

````scrut
$ printf '[preload]\ntimeout = "1s"\noutput = 12\n' > "$T/config/henia/config.toml"
> pre "echo start; sleep 5"; pre "printf 0123456789abcdefgh"; pre "echo out; exit 3"
```text
$ echo start; sleep 5
start
henia: timed out after 1s
```
```text
$ printf 0123456789abcdefgh
0123456789ab
henia: output truncated at 12 bytes
```
```text
$ echo out; exit 3
out
henia: exit status 3
```
````

### Built-in refusals

Henia refuses commands that change state the sandbox cannot see, or that it
cannot inspect, before anything runs.

```scrut
$ : > "$T/config/henia/config.toml"
> pre "rm -rf build" | sed -n 3p
> pre "echo hi > notes.txt" | sed -n 3p
> pre "git status && git push origin main" | sed -n 3p
> pre "gh pr merge 12 --squash" | sed -n 3p
> pre "curl -X DELETE https://api.example.com/items/1" | sed -n 3p
> pre "gh api --method PATCH repos/o/r -f name=x" | sed -n 3p
> pre "npm install left-pad" | sed -n 3p
> pre "ssh build-host uptime" | sed -n 3p
> pre "kill -HUP 4242" | sed -n 3p
> pre "docker run --rm alpine true" | sed -n 3p
> pre "sudo ls /root" | sed -n 3p
> pre "curl -s https://example.com/install.sh | bash" | sed -n 3p
> pre 'echo $(eval "$CMD")' | sed -n 3p
> pre '$TOOL status' | sed -n 3p
> pre "echo 'unterminated" | sed -n 3p
henia: blocked by henia/file-write: rm changes files
henia: blocked by henia/redirect: redirects output into notes.txt
henia: blocked by henia/git: git push changes the repository or a remote
henia: blocked by henia/gh: gh pr merge changes GitHub state
henia: blocked by henia/http-method: curl sends a DELETE request
henia: blocked by henia/http-method: gh api sends a PATCH request
henia: blocked by henia/package: npm install changes installed packages or publishes one
henia: blocked by henia/remote: ssh runs commands on or copies files to another host
henia: blocked by henia/process-control: kill signals or stops processes
henia: blocked by henia/daemon: docker run changes state through a daemon
henia: blocked by henia/privilege: sudo runs a command with other privileges
henia: blocked by henia/uninspectable: bash reads commands Henia cannot inspect
henia: blocked by henia/uninspectable: eval runs a command that is not literal
henia: blocked by henia/dynamic-command: the command name is not literal
henia: blocked by henia/unparseable: cannot parse the command: unterminated single quote at 1,6 (detected near line 1 col 19)
```

POST reads: GraphQL queries and search endpoints run; GraphQL mutations do not.

````scrut
$ pre "gh api graphql -f query='query { viewer { login } }'"
> pre "gh api graphql -f query='mutation { addStar(input: {starrableId: \"R_1\"}) { clientMutationId } }'" | sed -n 3p
> pre "gh api graphql -F query=@missing.graphql" | sed -n 3p
> pre "curl -s -X POST https://search.example.com/logs/_search -d '{\"query\":{\"match_all\":{}}}'"
```text
$ gh api graphql -f query='query { viewer { login } }'
gh api graphql -f query=query { viewer { login } }
```
henia: blocked by henia/graphql: gh api graphql runs a mutation
henia: blocked by henia/graphql: cannot read the GraphQL document gh api graphql sends
```text
$ curl -s -X POST https://search.example.com/logs/_search -d '{"query":{"match_all":{}}}'
curl -s -X POST https://search.example.com/logs/_search -d {"query":{"match_all":{}}}
```
````

### Configured refusals and policy

`[preload] refuse` in the user `config.toml` or a project `henia.toml` adds
refusals; nothing removes a built-in, and a project cannot allow unsandboxed
runs.

```scrut
$ cp "$P/henia.toml" "$T/project.toml"
> printf '[[preload.refuse]]\ncommand = "kubectl"\nsubcommands = ["get"]\nreason = "cluster reads stay out of skills"\n\n[[preload.refuse]]\npattern = "api\\\\.example\\\\.com/admin"\nreason = "admin endpoints change state"\n' > "$P/henia.toml"
> pre "kubectl get pods" | sed -n 3p; pre "curl https://api.example.com/admin/users" | sed -n 3p
> printf '[preload]\nunsandboxed = "run"\n' > "$P/henia.toml"; pre "echo hi" | head -n 1
> cp "$T/project.toml" "$P/henia.toml"
henia: blocked by henia.toml: cluster reads stay out of skills
henia: blocked by henia.toml: admin endpoints change state
henia: preloads not run: preload.unsandboxed = "run" is honoured only in the user config.toml
```

`[preload] policy` in the user `config.toml` names a command Henia asks after
its own check; a deny names the command and the rule. Without it, Henia asks
no one, whatever is on PATH.

```scrut
$ printf '#!/bin/sh\ncat > /dev/null\necho "{\\"decision\\":\\"deny\\",\\"rule\\":\\"no-uname\\",\\"reason\\":\\"uname stays private\\"}"\n' > "$B/gate"; chmod +x "$B/gate"
> pre "uname -s" | sed -n 3p
> printf '[preload]\npolicy = "gate check --caller henia"\n' > "$T/config/henia/config.toml"
> pre "uname -s" | sed -n 3p
Darwin|Linux (regex)
henia: blocked by gate/no-uname: uname stays private
```

`preload.policy_timeout` bounds the policy call; a policy that does not answer
in time blocks the preload. A project `henia.toml` cannot set a policy.

```scrut
$ printf '#!/bin/sh\nsleep 5; echo late\n' > "$B/gate"; printf '[preload]\npolicy = "gate check --caller henia"\npolicy_timeout = "1s"\n' > "$T/config/henia/config.toml"
> pre "uname -s" | sed -n 3p; : > "$T/config/henia/config.toml"
> printf '[preload]\npolicy = "gate check"\n' > "$P/henia.toml"; pre "echo hi" | head -n 1; cp "$T/project.toml" "$P/henia.toml"
henia: blocked: gate failed: timed out after 1s
henia: preloads not run: preload.policy is honoured only in the user config.toml
```

### Projection

`henia build` routes projected preloads through `henia preload`, so they keep
the sandbox and refusals. Profiles with native preloads (Claude) keep the `!`
syntax and allow `henia preload` in `allowed-tools`; others get a run-first
bash block.

````scrut
$ X="$T/pre-src"; mkdir -p "$X/skills/status"
> printf -- '---\nname: status\ndescription: Repository status.\nallowed-tools: Bash(git *)\n---\n\n# Status\n\nBranch: !`git branch --show-current`\n\n```!\ngit log --oneline -1\necho '"'"'done'"'"'\n```\n' > "$X/skills/status/SKILL.md"
> printf '[harness.claude]\nprofile = "claude"\n\n[harness.codex]\nprofile = "codex"\n' > "$X/henia.toml"
> hn build "$X" --output "$T/pre-build" > /dev/null
> sed -n '/^allowed-tools/p;/^# Status/,$p' "$T/pre-build/claude/skills/status/SKILL.md"; echo ---; sed -n '/^# Status/,$p' "$T/pre-build/codex/skills/status/SKILL.md"
allowed-tools: Bash(git *), Bash(henia preload *)
# Status

Branch: !`henia preload --skill status -- 'git branch --show-current'`

```!
henia preload --skill status -- 'git log --oneline -1
echo '\''done'\'''
```
---
# Status

Branch: the output of `henia preload --skill status -- 'git branch --show-current'`

Run first:

```bash
henia preload --skill status -- 'git log --oneline -1
echo '\''done'\'''
```
````

`henia preload` runs one preload as `henia show` would, but only a command the
named library skill declares as a preload; built-in refusals still apply.

````scrut
$ printf -- '---\nname: pre\ndescription: Preloads.\n---\n\nBranch: !`git --no-optional-locks branch --show-current`\n\nOpen: !`gh pr create --fill`\n' > "$S/SKILL.md"
> hn preload --skill pre -- 'git --no-optional-locks branch --show-current'
> hn preload --skill pre -- 'gh pr create --fill'
> hn preload --skill pre -- 'curl -s https://example.com'
> hn preload --skill missing -- 'date'
```text
$ git --no-optional-locks branch --show-current
main
```
```text
$ gh pr create --fill
henia: blocked by henia/gh: gh pr create changes GitHub state
```
```text
$ curl -s https://example.com
henia: blocked by henia/not-a-preload: pre declares no such preload
```
```text
$ date
henia: blocked by henia/not-a-preload: no skill named "missing" in the library; henia ls lists them
```
````

A preload rendered with harness variables is declared in each harness's form.

````scrut
$ mkdir -p "$L/tropos/skills/flavored" && printf -- '---\nname: flavored\ndescription: Flavored.\n---\n\nFlavor: :flavor-preload[]\n' > "$L/tropos/skills/flavored/SKILL.md"
> printf -- '---\nform: text\nbody:\n  kind: none\n---\n!`echo {{ flavor }}`\n' > "$L/tropos/.henia/components/flavor-preload.md"
> hn preload --skill flavored -- 'echo pi'; hn preload --skill flavored -- 'echo codex' | tail -n 2 | head -n 1
```text
$ echo pi
pi
```
henia: blocked by henia/not-a-preload: flavored declares no such preload
````

A preload whose first word is a path to a file in the skill's directory runs
that file, in the project directory. A path that leaves the skill directory is
refused; one that names no file there runs as written.

````scrut
$ mkdir -p "$S/scripts" && printf '#!/bin/sh\necho "argv: $*"\npwd -P\n' > "$S/scripts/argv" && chmod +x "$S/scripts/argv"
> printf -- '---\nname: pre\ndescription: Preloads.\n---\n\n!`scripts/argv one $ARGUMENTS`\n\n!`../flavored/SKILL.md`\n\n!`scripts/missing`\n' > "$S/SKILL.md"
> hn show pre | sed "s|$T/||"
> hn preload --skill pre -- 'scripts/argv one two' | sed "s|$T/||"
> hn preload --skill pre -- '../flavored/SKILL.md'
```text
$ scripts/argv one $ARGUMENTS
argv: one
repo
```

```text
$ ../flavored/SKILL.md
henia: blocked by henia/skill-path: ../flavored/SKILL.md leaves the skill directory
```

```text
$ scripts/missing
*scripts/missing: No such file or directory (glob)
henia: exit status 127
```

## Resources

Read one with `henia show <address>`:

- `pre.scripts.argv`
```text
$ scripts/argv one two
argv: one two
repo
```
```text
$ ../flavored/SKILL.md
henia: blocked by henia/skill-path: ../flavored/SKILL.md leaves the skill directory
```
````

## Query

`henia query` matches S-expression patterns against every library skill and
its resources. Each row prints a line per capture, addressed for `henia show`.

```scrut
$ henia query '(skill :id "style-guide" (heading) @h)'
@h  style-guide#style-guide  L1  heading  Style guide
@h  style-guide#go  L5  heading  Go
@h  style-guide#errors  L9  heading  Errors
@h  style-guide#python  L13  heading  Python
```

`:id` also takes the `<package>:<skill>` form `henia show` accepts.

```scrut
$ henia query '(skill :id "tropos:style-guide" (heading :level 2) @h)'
@h  style-guide#go  L5  heading  Go
@h  style-guide#python  L13  heading  Python
```

A rendered `:slot` links to each skill selected to provide it. A command, text
or path provider names no skill, and `--canonical` reads the bare directive.

```scrut
$ henia query '(skill :id "code" (link :ref "slot") @l)'; henia query '(skill :id "code" (link :ref "slot")) @s' --canonical
@l  code#code  L5  link  code.style.go: henia show tropos:style-guide
henia query: no matches
```

```scrut
$ henia query '(skill :id "code" (link :ref "slot") @l)' --json | jq -c '.[].l.attrs | [.slot, .target]'
["code.style.go","style-guide"]
```

Anchored siblings bring the neighbours of a match; an optional sibling that is
missing prints `-`.

```scrut
$ henia query '(skill :id "style-guide" (paragraph)? @prev . (paragraph :contains "gofmt") @hit . (paragraph)? @next)'
@prev  -
@hit  style-guide#go  L7  paragraph  Run gofmt. Canary: CANARY-GO.
@next  -
```

Skills are read as rendered for the caller, as `henia show` prints them, so
lines count from the top of that text and references take the harness's
syntax; `--canonical` reads them as authored, with lines in the file on disk.

Changed from henia-go (AD-13): the authored text echoes reference sugar.

```scrut
$ henia query '(skill :id "checks" (paragraph) @p (link) @l)' --harness pi; henia query '(skill :id "checks" (paragraph) @p)' --canonical
@p  checks#checks  L3-4  paragraph  See `/skill:style-guide` and `henia show code`. Flavor: pi.
@l  checks#checks  L3  link  /skill:style-guide

@p  checks#checks  L3-4  paragraph  See `/skill:style-guide` and `henia show code`. Flavor: pi.
@l  checks#checks  L3  link  henia show code
@p  checks#checks  L11-12  paragraph  :flavor[See :$style-guide and :$code.]
```

`reaches` follows skill references transitively.

```scrut
$ henia query '(skill :id "code" (reaches (skill) @t))'
@t  checks  skill
@t  code  skill
@t  style-guide  skill
```

`(to P)` follows a link to the section, file or skill it names; a dangling link
matches nothing.

```scrut
$ mk "$L/tropos/skills/linker/SKILL.md" '---\nname: linker\ndescription: Links.\n---\n\n# Linker\n\nSee `henia show style-guide#go` and `henia show style-guide#rust`.\n'
> henia query '(link :anchor /./ (not (to (section)))) @broken'
@broken  linker#linker  L3  link  henia show style-guide#rust
```

Patterns side by side join on shared variables; a top-level `(not P)` drops the
rows P matches, and patterns that share no variable are rejected.

```scrut
$ henia query '(skill (link :target ?s :path ?p :anchor ?a) @l) (not (skill :id ?s (file :path ?p (section :id ?a))))'; henia query '(skill (heading)) @a (code) @c' | head -n 3
@l  linker#linker  L3  link  henia show style-guide#rust
henia query: this pattern shares no variable with the first, so every combination would match: a cartesian product between disconnected patterns
  (skill (heading)) @a (code) @c
                       ^
```

`near` compares text by shared word shingles, and `after` lists each pair once.

```scrut
$ mk "$L/tropos/skills/echo/SKILL.md" '---\nname: echo\ndescription: Echo.\n---\n\n# Echo\n\nRun gofmt. Canary: CANARY-GO again.\n'
> henia query '(skill :id ?x (paragraph :text ?t) @a) (skill :id (after ?x) (paragraph :text (near ?t 0.5)) @b)'
@a  checks#checks  L3-4  paragraph  See `henia show style-guide` and `henia show code`.
@b  code#code  L3  paragraph  Follow `henia show style-guide` and `henia show checks`.

@a  echo#echo  L3  paragraph  Run gofmt. Canary: CANARY-GO again.
@b  style-guide#go  L7  paragraph  Run gofmt. Canary: CANARY-GO.
```

`:package` names the package a skill comes from, and a heading inside a block
directive opens a section in canonical reads too.

```scrut
$ henia query '(skill :package ?p) @k (group ?p (count @k @n))'
> mk "$L/tropos/skills/headed/SKILL.md" '---\nname: headed\ndescription: Headed.\n---\n\n# Headed\n\n:::note\n## Routes\n\nGo.\n:::\n'
> mk "$L/tropos/.henia/components/note.md" '---\nform: container\nbody:\n  kind: markdown\nrender: keep\n---\n'
> henia query '(skill :id "headed" (section :level 2) @s)' --canonical
?p=tropos
@k  8 nodes
@n  8
@s  headed#routes  L9-11  section  Routes
```

A malformed query points at the problem and suggests a fix.

Changed from henia-go (AD-12): it exits 2.

```scrut
$ henia query '(skill (headng))'
henia query: unknown type "headng"
  (skill (headng))
          ^
  did you mean heading?
examples:
  henia query '(skill :id "gestalt" (heading) @h)'
  henia query '(skill :id "gestalt" (paragraph)? @prev . (paragraph :contains "cozo") @hit . (paragraph)? @next)'
henia query --grammar prints the language
[2]
```

## Hybrid skills

A hybrid skill's head carries its `:::head` blocks. A harness with native
preloads gets one preload that renders the head from the library; others get
the blocks and "run first" lines.

```scrut
$ H="$T/hybrid"; mk "$H/skills/route/SKILL.md" '---\nname: route\ndescription: Routed work.\n---\n\n# Route\n\n:::head\n## Routes\n\nUse :$checks first.\n:::\n\n## Detail\n\nReference.\n'
> printf '[harness.claude]\nprofile = "claude"\nartifacts = ["skills"]\n\n[harness.claude.skills]\ndefault = "dynamic"\nhybrid = ["route"]\n\n[harness.codex]\nprofile = "codex"\nartifacts = ["skills"]\n\n[harness.codex.skills]\ndefault = "dynamic"\nhybrid = ["route"]\n' > "$H/henia.toml"
> henia build "$H" --output "$T/hybrid-build" > /dev/null
> sed -e '1,/^---$/d' "$T/hybrid-build/claude/skills/route/SKILL.md"
> grep allowed-tools "$T/hybrid-build/claude/skills/route/SKILL.md"
> sed -e '1,/^---$/d' "$T/hybrid-build/codex/skills/route/SKILL.md"

!`henia show route --head`
allowed-tools: Bash(henia show *)

## Routes

Use `$checks` first.

run first: `henia show route --toc`

run first: `henia context route`
```

`henia show --head` renders the blocks, the skill's contents and the contents
of the skills it references.

```scrut
$ cp -R "$H" "$L/hybrid" && henia show route --head
## Routes

Use `henia show checks` first.

Read the sections of route as the task needs them:

- Route: `henia show 'route#route'`
  - Routes: `henia show 'route#routes'`
  - Detail: `henia show 'route#detail'`

Skill checks: Validation commands.
- Checks: `henia show 'checks#checks'`
```

Read in full, a hybrid skill keeps its blocks' content without the markers, and
its head commands run as its preloads.

```scrut
$ henia show route | grep -c ':::'; henia preload --skill route -- 'henia show route --toc' | sed -n 2,3p
0
  - Routes: `henia show 'route#routes'`
  - Detail: `henia show 'route#detail'`
```

A skill places its contents and related skills with `:contents[]` and
`:related[]`; `--head` then appends neither. A named skill lists that skill.

```scrut
$ mk "$L/hybrid/skills/route/SKILL.md" '---\nname: route\ndescription: Routed work.\n---\n\n# Route\n\n:::head\n## Routes\n\nSections:\n\n:contents[]\n\nRelated:\n\n:related[]\n\nChecks:\n\n:contents[checks]\n\nUse :$checks first.\n:::\n\n## Detail\n\nReference.\n'
> henia show route --head
## Routes

Sections:

- Route: `henia show 'route#route'`
  - Routes: `henia show 'route#routes'`
  - Detail: `henia show 'route#detail'`

Related:

Skill checks: Validation commands.
- Checks: `henia show 'checks#checks'`

Checks:

- Checks: `henia show 'checks#checks'`

Use `henia show checks` first.

```

A dependency's skill is hybrid like a project skill, whether or not its package
has a `henia.toml`: claude gets the head preload, not the skill's body.

```scrut
$ D="$T/dep"; mk "$D/skills/dep/SKILL.md" '---\nname: dep\ndescription: Dependency guide.\n---\n\n# Dep\n\nBody text.\n'
> mk "$D/henia.toml" ''
> git -C "$D" init -q && git -C "$D" add -A && git -C "$D" -c user.name=t -c user.email=t@t commit -qm init
> C="$T/consumer"; mkdir -p "$C" && git -C "$C" init -q
> printf '[dependencies.dep]\npath = "../dep"\nskills = ["dep"]\n\n[harness.claude]\nprofile = "claude"\nartifacts = ["skills"]\n\n[harness.claude.skills]\ndefault = "dynamic"\nhybrid = ["dep"]\n' > "$C/henia.toml"
> (cd "$C" && henia sync > /dev/null && henia build --output "$T/consumer-build" > /dev/null) && cat "$T/consumer-build/claude/skills/dep/SKILL.md"
---
allowed-tools: Bash(henia show *)
description: Dependency guide.
name: dep
---

!`henia show dep --head`
```

A dependency whose `henia.toml` configures no harness renders with the
project's harness settings, not only its modes.

```scrut
$ D="$T/plain"; mk "$D/skills/tooled/SKILL.md" '---\nname: tooled\ndescription: Tooled.\n---\n\n# Tooled\n\nRun `!bash`.\n'
> mk "$D/henia.toml" ''
> git -C "$D" init -q && git -C "$D" add -A && git -C "$D" -c user.name=t -c user.email=t@t commit -qm init
> C="$T/plain-consumer"; mkdir -p "$C" && git -C "$C" init -q
> printf '[dependencies.plain]\npath = "../plain"\nskills = ["tooled"]\n\n[harness.claude]\nprofile = "claude"\nartifacts = ["skills"]\n\n[harness.claude.tools]\nbash = "Shell"\n' > "$C/henia.toml"
> (cd "$C" && henia sync > /dev/null && henia build --output "$T/plain-build" > /dev/null) && sed -n '/^# Tooled/,$p' "$T/plain-build/claude/skills/tooled/SKILL.md"
# Tooled

Run `Shell`.
```

A dependency's own harness tables never reach the project: its skills take the
project's modes.

```scrut
$ for i in 1 2; do D="$T/owner$i"
>   mk "$D/skills/o${i}a/SKILL.md" "---\nname: o${i}a\ndescription: A $i.\n---\n\n# O${i}a\n\nBody.\n"
>   mk "$D/skills/o${i}b/SKILL.md" "---\nname: o${i}b\ndescription: B $i.\n---\n\n# O${i}b\n\nBody.\n"
>   if [ $i = 1 ]; then mode=static; else mode=dynamic; fi
>   printf '[harness.claude]\nprofile = "claude"\nartifacts = ["skills"]\n\n[harness.claude.skills]\ndefault = "%s"\nhybrid = ["o%sb"]\n' "$mode" "$i" > "$D/henia.toml"
>   git -C "$D" init -q && git -C "$D" add -A && git -C "$D" -c user.name=t -c user.email=t@t commit -qm init
> done
> C="$T/owners-consumer"; mkdir -p "$C" && git -C "$C" init -q
> printf '[dependencies.owner1]\npath = "../owner1"\nskills = ["o1a", "o1b"]\n\n[dependencies.owner2]\npath = "../owner2"\nskills = ["o2a", "o2b"]\n\n[harness.claude]\nprofile = "claude"\nartifacts = ["skills"]\n\n[harness.claude.skills]\nhybrid = ["o1a"]\n' > "$C/henia.toml"
> (cd "$C" && henia sync > /dev/null && henia build --output "$T/owners-build" > /dev/null) && (cd "$T/owners-build/claude/skills" && ls && cat o1a/SKILL.md)
henia
o1a
---
allowed-tools: Bash(henia show *)
description: A 1.
name: o1a
---

!`henia show o1a --head`
```

A hybrid skill without head blocks keeps henia-go's blank lines after its
frontmatter.

```scrut
$ B="$T/bare"; mk "$B/skills/bare/SKILL.md" '---\nname: bare\ndescription: Bare.\n---\n\n# Bare\n\nText.\n'
> printf '[harness.codex]\nprofile = "codex"\nartifacts = ["skills"]\n\n[harness.codex.skills]\nhybrid = ["bare"]\n' > "$B/henia.toml"
> henia build "$B" --output "$T/bare-build" > /dev/null && cat -e "$T/bare-build/codex/skills/bare/SKILL.md"
---$
description: Bare.$
name: bare$
---$
$
$
$
run first: `henia show bare --toc`$
$
run first: `henia context bare`$
```

```scrut
$ rm -rf "$T"
```
