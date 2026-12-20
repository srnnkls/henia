# Command matrix: exit codes and output streams

Exit codes follow AD-12 and the exit table of domain.md: 0 clean, 1 findings,
2 usage, config or read errors. `show`, `context` and `preload` exit 0 for
every outcome they deliver, a query without rows exits 0, and a malformed query
or unreadable query path exits 2. henia-go exits 1 on every error; each block
whose exit differs says so.

Results go to stdout. A command's error goes to stderr as `Error: <message>`,
with nothing on stdout. `show`, `context`, `preload` and `query` print their
problems on stdout as text.

| Command | 0 | 1 | 2 |
|---|---|---|---|
| `lint` | no findings, warnings only | errors, or warnings under `--strict` | usage, config or read errors, nothing to lint |
| `lint test` | every example passes | a failing example | usage or config errors |
| `fmt --check` | nothing to rewrite | files to rewrite | usage or read errors |
| `slots --check` | no problems | problems | usage or config errors |
| `query` | rows, no rows | none | usage errors, a malformed query, an unreadable path |
| `show`, `context` | every outcome, address errors included | none | usage errors |
| `preload` | every outcome | refused, failed or blocked under `--exit-code` (additions.md) | usage errors |
| every other command | success | none | usage, config or read errors |

## Fixture

A project skill with a broken link, a global package skill and a lint module.

```scrut
$ T=$(pwd -P); G="$T/data/henia/packages/global"; P="$T/repo"
> henia() { env HENIA_HARNESS=none XDG_DATA_HOME="$T/data" XDG_CACHE_HOME="$T/cache" XDG_STATE_HOME="$T/state" XDG_CONFIG_HOME="$T/config" henia "$@"; }
> mk() { mkdir -p "$(dirname "$1")"; printf -- "$2" > "$1"; }
> mk "$G/acme/skills/guide/SKILL.md" '---\nname: guide\ndescription: House style.\n---\n\n# Guide\n\n## Go\n\nRun gofmt.\n'
> mkdir -p "$P" && git -C "$P" init -q && cd "$P"
> mk .henia/skills/code/SKILL.md '---\nname: code\ndescription: Code workflows.\n---\n\n# Code\n\nSee [the notes](notes.md).\n'
> mk "$T/clean/skills/tidy/SKILL.md" '---\nname: tidy\ndescription: Tidy.\n---\n\n# Tidy\n'
> mkdir -p "$T/empty" && git -C "$T/empty" init -q
> echo staged
staged
```

## Lint

No findings exit 0; warnings alone exit 0, and 1 under `--strict`.

```scrut
$ henia lint "$T/clean"; echo "exit $?"
exit 0
```

A package resource the package holds lints clean from the package root.

```scrut
$ mk "$T/pkg/skills/guide/SKILL.md" '---\nname: guide\ndescription: Guide.\nhenia:\n  resources:\n    package:\n      blueprints/: blueprints/\n---\n\n# Guide\n'
> mk "$T/pkg/blueprints/README.md" '# Blueprints\n'
> (cd "$T/pkg" && henia lint); echo "exit $?"
exit 0
```

A link into a package-mapped resource resolves through the mapping: a mapped
file and its headings lint clean, a missing file or heading is broken.

```scrut
$ mk "$T/mapped/skills/guide/SKILL.md" '---\nname: guide\ndescription: Guide.\nhenia:\n  resources:\n    package:\n      languages/: languages/\n---\n\n# Guide\n\nSee [naming](languages/rust/quality.md#naming), [gone](languages/rust/gone.md) and [nowhere](languages/rust/quality.md#nowhere).\n\nRun `henia show guide/languages/rust/quality.md`.\n'
> mk "$T/mapped/languages/rust/quality.md" '# Quality\n\n## Naming\n\nName well.\n'
> (cd "$T/mapped" && henia lint); echo "exit $?"
skills/guide/SKILL.md:12:6: warning [relative-skill-link] link languages/rust/quality.md#naming names a Markdown file; write `henia show '<skill>[.<path>][#<section>]'`
skills/guide/SKILL.md:12:50: warning [broken-link] local reference does not exist: languages/rust/gone.md
skills/guide/SKILL.md:12:50: warning [relative-skill-link] link languages/rust/gone.md names a Markdown file; write `henia show '<skill>[.<path>][#<section>]'`
skills/guide/SKILL.md:12:85: warning [broken-link] Markdown heading anchor does not exist: languages/rust/quality.md#nowhere
skills/guide/SKILL.md:12:85: warning [relative-skill-link] link languages/rust/quality.md#nowhere names a Markdown file; write `henia show '<skill>[.<path>][#<section>]'`
exit 0
```

A broken `henia show` reference in inline code is reported at the column
after its opening backtick.

```scrut
$ mk "$T/shown/skills/guide/SKILL.md" '---\nname: guide\ndescription: Guide.\n---\n\n# Guide\n\nRun `henia show guide/a.md`.\n'
> (cd "$T/shown" && henia lint); echo "exit $?"
skills/guide/SKILL.md:8:6: error [broken-link] henia show guide/a.md: guide has no file a.md
exit 1
```

```scrut
$ henia lint; echo "exit $?"; henia lint --strict; echo "exit $?"
.henia/skills/code/SKILL.md:8:6: warning [broken-link] local reference does not exist: notes.md
.henia/skills/code/SKILL.md:8:6: warning [relative-skill-link] link notes.md names a Markdown file; write `henia show '<skill>[.<path>][#<section>]'`
exit 0
.henia/skills/code/SKILL.md:8:6: warning [broken-link] local reference does not exist: notes.md
.henia/skills/code/SKILL.md:8:6: warning [relative-skill-link] link notes.md names a Markdown file; write `henia show '<skill>[.<path>][#<section>]'`
exit 1
```

An error finding exits 1; the findings go to stdout and the summary to stderr.

```scrut
$ mk .henia/skills/odd/SKILL.md '---\nname: odd\ndescription: Odd.\n---\n\n# Odd\n\n:slot[nowhere]\n'
> henia lint 2> "$T/err"; echo "exit $?"; cat "$T/err"
.henia/skills/code/SKILL.md:8:6: warning [broken-link] local reference does not exist: notes.md
.henia/skills/code/SKILL.md:8:6: warning [relative-skill-link] link notes.md names a Markdown file; write `henia show '<skill>[.<path>][#<section>]'`
.henia/skills/odd/SKILL.md:8:1: error [unknown-slot] "nowhere" is not declared by any scanned document
exit 1
Error: lint found 3 diagnostic(s)
```

`slots --check` exits 1 on problems.

```scrut
$ rm -r .henia/skills/odd && mk .henia/skills/typed/SKILL.md '---\nname: typed\ndescription: Typed.\nhenia:\n  slots:\n    a: bogus\n---\n\n# Typed\n'
> henia slots --check 2>&1 | sed "s|$T/||"; echo "exit ${PIPESTATUS[0]}"; rm -r .henia/skills/typed
a	invalid	repo/.henia/skills/typed/SKILL.md
Error: slots found 1 problem(s)
exit 1
```

```scrut
$ henia slots --check; echo "exit $?"
exit 0
```

`lint test` exits 0 when every example passes and 1 when one fails.

```scrut
$ henia lint test; echo "exit $?"
[0-9]+ lint examples passed (regex)
exit 0
```

```scrut
$ mk .henia/lint/team.md '---\nstage: source\n---\n\n## shouting\n\n```hq\n(rule shouting :message "m" (heading) @h)\n```\n\n### Passes\n\n```md\n# Loud\n```\n'
> henia lint test 2>&1 | sed "s|$T/||"; rm -r .henia/lint
repo/.henia/lint/team.md:14: shouting should pass this example, but reported 1 diagnostics
Error: 1 of [0-9]+ lint examples failed (regex)
```

## Fmt

`fmt --check` exits 1 when a file would change.

```scrut
$ printf ':::a\n:::b\nx\n:::\n:::\n' > "$T/nested.md"; henia fmt --check "$T/clean"; echo "exit $?"; henia fmt --check "$T/nested.md" | sed "s|$T/||"; echo "exit ${PIPESTATUS[0]}"
exit 0
nested.md
exit 1
```

## Errors

Changed from henia-go (AD-12): an unreadable path and a source without
artifacts are errors and exit 2.

```scrut
$ for args in "lint $T/missing.md" "fmt $T/missing.md" "build $T/missing" "build $T/empty"; do henia $args > "$T/out" 2> "$T/err"; echo "$args: exit $? stdout $(wc -c < "$T/out" | tr -d ' ') stderr $(head -c 7 "$T/err")" | sed "s|$T/||"; done
lint missing.md: exit 2 stdout 0 stderr Error: 
fmt missing.md: exit 2 stdout 0 stderr Error: 
build missing: exit 2 stdout 0 stderr Error: 
build empty: exit 2 stdout 0 stderr Error: 
```

Changed from henia-go (AD-12): nothing to lint exits 2.

```scrut
$ cd "$T/empty" && henia lint 2>&1; echo "exit $?"; cd "$P"
Error: no package contents to lint: no skills, commands or agents under the project or its .henia; pass the paths to lint
exit 2
```

Changed from henia-go (AD-12): a config error exits 2, here an unknown key in
the default `henia.toml`.

```scrut
$ printf '[lint]\nbogus = 1\n' > henia.toml
> for args in 'lint' 'lint test' 'build .henia' 'install' 'slots --check'; do henia $args > "$T/out" 2> "$T/err"; echo "$args: exit $? stdout $(wc -c < "$T/out" | tr -d ' ') $(grep -o 'unknown henia.toml keys: lint.bogus' "$T/err")"; done; rm henia.toml
lint: exit 2 stdout 0 unknown henia.toml keys: lint.bogus
lint test: exit 2 stdout 0 unknown henia.toml keys: lint.bogus
build .henia: exit 2 stdout 0 unknown henia.toml keys: lint.bogus
install: exit 2 stdout 0 unknown henia.toml keys: lint.bogus
slots --check: exit 2 stdout 0 unknown henia.toml keys: lint.bogus
```

A `--config` file that does not exist is a config error too.

```scrut
$ henia --config nope.toml lint > "$T/out" 2> "$T/err"; echo "exit $? stdout $(wc -c < "$T/out" | tr -d ' ') $(grep -o nope.toml "$T/err")"
exit 2 stdout 0 nope.toml
```

An install that meets a file henia did not install, or one edited since,
prints its error alone, here for an edited skill and an edited config unit.

```scrut
$ I="$T/conflict"; mkdir -p "$I/skills/code" && git -C "$I" init -q && cd "$I"
> printf -- '---\nname: code\ndescription: Code.\n---\n\n# Code\n' > skills/code/SKILL.md
> printf '[harness.claude]\nartifacts = ["skills", "config"]\n\n[harness.claude.config]\nmodel = "opus"\n' > henia.toml
> henia install > /dev/null 2>&1; printf 'edited\n' >> .claude/skills/code/SKILL.md
> henia install > "$T/out" 2> "$T/err"; echo "stdout $(wc -c < "$T/out" | tr -d ' ')"; sed "s|$T/||" "$T/err"
> henia install --force > /dev/null 2>&1; sed 's/"opus"/"sonnet"/' .claude/settings.json > "$T/s" && mv "$T/s" .claude/settings.json
> henia install > "$T/out" 2> "$T/err"; echo "stdout $(wc -c < "$T/out" | tr -d ' ')"; sed "s|$T/||" "$T/err"; cd "$P"
stdout 0
Error: install claude: claude: not installed by henia or edited since: conflict/.claude/skills/code/SKILL.md; edit the Henia config to match, move the files away, or pass --force
stdout 0
Error: install claude: claude: not installed by henia or edited since: conflict/.claude/settings.json: model not installed by henia or edited since; edit the Henia config to match, move the files away, or pass --force
```

## Query

Rows and no rows both exit 0; no rows prints a notice on stdout.

```scrut
$ henia query '(heading :level 2) @h' --canonical; echo "exit $?"; henia query '(heading :level 6) @h' 2> /dev/null; echo "exit $?"
@h  guide#go  L8  heading  Go
exit 0
henia query: no matches
exit 0
```

Changed from henia-go (AD-12): an unreadable `--path` exits 2, its message on
stdout.

```scrut
$ henia query --path "$T/missing" '(heading) @h' 2> /dev/null | sed "s|$T/||"; echo "exit ${PIPESTATUS[0]}"
henia query: missing: no such file or directory
exit 2
```

## Show and context

Every outcome exits 0 and prints on stdout, so a skill preload never aborts.

```scrut
$ for address in missing command:x code.nothing; do henia show "$address" 2> /dev/null; echo "exit $?"; done
henia: no skill named "missing" in the library; henia ls lists them
exit 0
henia: command:x: the library serves skills, not commands
exit 0
henia: code.nothing: no module nothing; henia show the skill to list its resources
exit 0
```

```scrut
$ henia show 'code#nope' 2> /dev/null; echo "exit $?"
henia: code has no section "nope"
- Code: `henia show 'code#code'`
exit 0
```

```scrut
$ henia context code 2> /dev/null; echo "exit $?"; henia context missing 2> /dev/null; echo "exit $?"
code references no other library skills
exit 0
henia: no skill named "missing" in the library; henia ls lists them
exit 0
```

## Preload

A preload of a missing skill prints the blocked outcome on stdout and exits 0
(A011, AC-26).

````scrut
$ henia preload --skill missing -- date 2> /dev/null; echo "exit $?"
```text
$ date
henia: blocked by henia/not-a-preload: no skill named "missing" in the library; henia ls lists them
```
exit 0
````
