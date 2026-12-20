# Command matrix: flag types, repetition, defaults and validation

How each flag of henia-go v0.1.0-alpha.37 (AD-17) takes its value: a string
flag takes one value, a `strings` flag splits at commas and repeats, a string
array flag repeats and keeps commas, an int flag parses its value, and a
default applies when the flag is absent.

## Fixture

A project skill with a broken link and a duplicate heading, a global package
skill, two harnesses, and package roots outside the library.

```scrut
$ T=$(pwd -P); G="$T/data/henia/packages/global"; P="$T/repo"
> henia() { env HENIA_HARNESS=none XDG_DATA_HOME="$T/data" XDG_CACHE_HOME="$T/cache" XDG_STATE_HOME="$T/state" XDG_CONFIG_HOME="$T/config" henia "$@"; }
> mk() { mkdir -p "$(dirname "$1")"; printf -- "$2" > "$1"; }
> mk "$G/acme/skills/guide/SKILL.md" '---\nname: guide\ndescription: House style.\nhenia:\n  provides:\n    code.style.go: {section: go}\n---\n\n# Guide\n\n## Go\n\nRun gofmt.\n'
> mk "$T/pkg,one/skills/one/SKILL.md" '---\nname: one\ndescription: One.\n---\n\n# One\n'
> mk "$T/pkg-two/skills/two/SKILL.md" '---\nname: two\ndescription: Two.\n---\n\n# Two\n'
> mkdir -p "$P" && git -C "$P" init -q && cd "$P"
> mk .henia/skills/code/SKILL.md '---\nname: code\ndescription: Code workflows.\nhenia:\n  slots:\n    code.style:\n---\n\n# Code\n\nSee [the notes](notes.md).\n\n## Steps\n\nOne.\n\n## Steps\n\nTwo.\n\n:slot[code.style]\n'
> printf '[harness.claude]\nartifacts = ["skills"]\n\n[harness.codex]\nartifacts = ["skills"]\n\n[lint]\ndisable = ["duplicate-heading"]\n' > henia.toml
> printf '[lint]\ndisable = ["broken-link"]\n' > other.toml
> : > plain.toml
> echo staged
staged
```

## `--config`

Without `--config`, henia reads `henia.toml`; the flag is global, so it selects
the file before or after the command.

```scrut
$ henia lint; henia --config other.toml lint; henia lint --config other.toml
.henia/skills/code/SKILL.md:11:6: warning [broken-link] local reference does not exist: notes.md
.henia/skills/code/SKILL.md:11:6: warning [relative-skill-link] link notes.md names a Markdown file; write `henia show '<skill>[.<path>][#<section>]'`
.henia/skills/code/SKILL.md:11:6: warning [relative-skill-link] link notes.md names a Markdown file; write `henia show '<skill>[.<path>][#<section>]'`
.henia/skills/code/SKILL.md:17:4: warning [duplicate-heading] heading repeated; first occurrence on line 13
.henia/skills/code/SKILL.md:11:6: warning [relative-skill-link] link notes.md names a Markdown file; write `henia show '<skill>[.<path>][#<section>]'`
.henia/skills/code/SKILL.md:17:4: warning [duplicate-heading] heading repeated; first occurrence on line 13
```

## `strings` flags

`lint --disable` splits at commas and repeats.

```scrut
$ henia lint --config plain.toml --disable broken-link,duplicate-heading; henia lint --config plain.toml --disable broken-link --disable duplicate-heading; echo "exit $?"
.henia/skills/code/SKILL.md:11:6: warning [relative-skill-link] link notes.md names a Markdown file; write `henia show '<skill>[.<path>][#<section>]'`
.henia/skills/code/SKILL.md:11:6: warning [relative-skill-link] link notes.md names a Markdown file; write `henia show '<skill>[.<path>][#<section>]'`
exit 0
```

`build --harness` and `install --harness` split at commas and repeat.

```scrut
$ henia build .henia --harness claude,codex; henia build .henia --harness claude --harness codex; henia build .henia --harness codex
Built 2 artifact(s) in .henia/build
Built 2 artifact(s) in .henia/build
Built 1 artifact(s) in .henia/build
```

```scrut
$ henia install --harness claude,codex | sed "s|$T/||"; henia install --harness claude --harness codex | sed "s|$T/||"
Installed 1 file(s) for claude into repo/.claude
Installed 1 file(s) for codex into repo/.codex
Installed 1 file(s) for claude into repo/.claude
Installed 1 file(s) for codex into repo/.codex
```

`add --skill` splits at commas and repeats; `--host` defaults to `github`, and
a forge shorthand in `--repo` names the host.

```scrut
$ mkdir -p "$T/deps" && cd "$T/deps"
> henia add one --repo o/r --skill a,b --skill c --no-sync
> henia add two --repo gitlab.com/o/r --no-sync
> henia add three --path ../pkg --no-sync
> cat henia.toml; cd "$P"
[dependencies.one]
host = "github"
repo = "o/r"
skills = ["a", "b", "c"]

[dependencies.two]
host = "gitlab"
repo = "o/r"

[dependencies.three]
path = "../pkg"
```

## String array flags

`--package` repeats, and a comma stays in the path.

```scrut
$ henia ls --package "$T/pkg,one" --package "$T/pkg-two"
code	project	Code workflows.
one	global	One.
two	global	Two.
guide	global	House style.
```

`query --path` repeats, and a comma stays in the path.

```scrut
$ mkdir -p "$T/docs/a,b" "$T/docs/c" && printf '# A\n' > "$T/docs/a,b/x.md" && printf '# C\n' > "$T/docs/c/y.md"
> cd "$T/docs" && henia query --path a,b --path c '(heading) @h'; cd "$P"
@h  a,b/x.md#a  L1  heading  A
@h  c/y.md#c  L1  heading  C
```

`slots --skill` and `--key` repeat.

```scrut
$ henia slots --skill code --skill guide --key go --key python
code.style.go	global	henia show 'acme:guide#go'
code.style.python	none	-
```

## Defaults

`build --output` defaults to `.henia/build`; a set flag wins over
`[build].output`, which resolves against its file's directory.

```scrut
$ henia build .henia --harness claude -o out; henia build .henia --harness claude --output out
> printf '[harness.claude]\nartifacts = ["skills"]\n\n[build]\noutput = "configured"\n' > built.toml
> henia build .henia --config built.toml | sed "s|$T/||"; henia build .henia --config built.toml -o .henia/build
Built 1 artifact(s) in out
Built 1 artifact(s) in out
Built 1 artifact(s) in repo/configured
Built 1 artifact(s) in .henia/build
```

`query --limit` defaults to 0, no limit, and parses an int.

```scrut
$ henia query '(heading :level 2) @h' --canonical; henia query '(heading :level 2) @h' --canonical --limit 1
@h  code#steps  L13  heading  Steps
@h  code#steps-1  L17  heading  Steps
@h  guide#go  L11  heading  Go
@h  code#steps  L13  heading  Steps
henia query: 1 of 3 rows shown
```

`--project` defaults to the git toplevel of the working directory.

```scrut
$ mkdir -p sub/dir && cd sub/dir && henia ls; cd "$P"
code	project	Code workflows.
guide	global	House style.
```

`show --head` and `--toc` are not exclusive; `--head` wins.

```scrut
$ [ "$(henia show code --head --toc)" = "$(henia show code --head)" ] && echo same
same
```

## Validation

`lint --format` takes `text` or `json`.

Changed from henia-go (AD-12): an unknown format is a usage error and exits 2.

```scrut
$ henia lint --format xml > "$T/out" 2> "$T/err"; echo "exit $? stdout $(wc -c < "$T/out" | tr -d ' ') stderr $([ -s "$T/err" ] && echo written)"
exit 2 stdout 0 stderr written
```

`slots` rejects flag combinations on stderr.

Changed from henia-go (AD-12): each exits 2.

```scrut
$ for args in '--check code.style' '--explain --json' '--check --skill code' '--key go'; do henia slots $args; echo "exit $?"; done 2>&1
Error: --check takes no slots, --explain, --json, --markdown or --inline
exit 2
Error: --explain, --json, --markdown and --inline are exclusive
exit 2
Error: --check takes no --skill
exit 2
Error: --key needs --skill
exit 2
```

`query --path` replaces the library, so it rejects the library flags; `--sort`
takes `?var`, `@value` or `@capture.key`. Both print on stdout.

Changed from henia-go (AD-12): each exits 2.

```scrut
$ for flag in --project --package --harness; do henia query --path . $flag x '(heading) @h' 2> /dev/null; echo "exit $?"; done; henia query --path . --canonical '(heading) @h' 2> /dev/null; echo "exit $?"
henia query: --path replaces the library; drop --project
exit 2
henia query: --path replaces the library; drop --package
exit 2
henia query: --path replaces the library; drop --harness
exit 2
henia query: --path replaces the library; drop --canonical
exit 2
```

Changed from henia-go (AD-12): it exits 2.

```scrut
$ henia query --sort bad '(heading) @h' 2> /dev/null; echo "exit $?"
henia query: --sort bad is neither ?var, @value nor @capture.key
  (heading) @h
              ^
  e.g. --sort -@n, --sort ?l or --sort @s.words
examples:
  henia query '(skill :id "gestalt" (heading) @h)'
  henia query '(skill :id "gestalt" (paragraph)? @prev . (paragraph :contains "cozo") @hit . (paragraph)? @next)'
henia query --grammar prints the language
exit 2
```

`add` takes exactly one of `--repo`, `--git` and `--path`, a `--repo` forge
or root that agrees with `--host` and `--root`, and no pin on a path.

Changed from henia-go (AD-12): each exits 2.

```scrut
$ cd "$T/deps"
> henia add a --no-sync 2>&1; echo "exit $?"
> henia add b --repo o/r --git https://example.com/r.git --no-sync 2>&1; echo "exit $?"
> henia add c --repo gitlab:o/r --host github --no-sync 2>&1; echo "exit $?"
> henia add d --repo o/r/sub --root x --no-sync 2>&1; echo "exit $?"
> henia add e --path ../pkg --tag v1 --no-sync 2>&1; echo "exit $?"
> cd "$P"
Error: dependency a needs exactly one of repo, git and path
exit 2
Error: dependency b needs exactly one of repo, git and path
exit 2
Error: --repo gitlab:o/r names the forge gitlab, not github
exit 2
Error: --repo o/r/sub names the root sub; drop --root
exit 2
Error: dependency e: a path dependency has no branch, tag or rev
exit 2
```
