# Command matrix: commands, aliases, flags and positionals

The command surface of henia-go v0.1.0-alpha.37 (114a348), read from its help
output (AD-17). Help text is free; the command names, the alias, each command's
flags and its positional arity are the contract.

| Command | Positionals | Flags besides `--config` and `-h, --help` |
|---|---|---|
| `add` | exactly 1: `<name>` | `--repo`, `--host`, `--git`, `--path`, `--branch`, `--tag`, `--rev`, `--root` (string); `--skill` (strings, comma-separated and repeatable); `--transitive`, `--global`, `--no-sync` (bool) |
| `build` | at most 1: `[source-directory]` | `--clean` (bool); `-o, --output` (string, default `.henia/build`); `--harness` (strings) |
| `completion` | subcommands `bash`, `fish`, `powershell`, `zsh` | none |
| `context` | exactly 1: `<skill>` | runtime flags |
| `fmt` | any: `[paths...]` | `--check` (bool); `--references` (bool, added) |
| `install` | none | `--harness` (strings); `--force`, `--global` (bool) |
| `lint` | any: `[paths...]`; subcommand `test` | `--format` (string, `text` or `json`, default `text`); `--strict` (bool); `--disable` (strings) |
| `lint test` | none | none |
| `ls` | none | runtime flags; `--json` (bool) |
| `preload` | exactly 1: `-- <command>` | runtime flags; `--skill` (string, required); `--exit-code` (bool, added) |
| `query`, alias `q` | at most 1: `'<pattern>...'` | runtime flags; `--grammar`, `--canonical`, `--text`, `--json`, `--count` (bool); `--model`, `--sort` (string); `--limit` (int, default 0: no limit); `--path` (string array) |
| `rm` | exactly 1: `<name>` | `--global`, `--no-install` (bool) |
| `run` (added) | at least 1: `<harness> [-- <args>...]` | none |
| `show` | exactly 1: `<skill>[.<module>…][#section]` | runtime flags; `--head`, `--toc` (bool) |
| `slots` | any: `[slot...]` | runtime flags; `--check`, `--explain`, `--markdown`, `--inline`, `--json` (bool); `--skill`, `--key` (string array) |
| `sync`, `update` | none | `--global`, `--no-install` (bool) |

The runtime flags are `--project` (string; default the git toplevel, else the
working directory), `--package` (string array) and `--harness` (string;
default `HENIA_HARNESS`, then the calling agent). `--config` (string, default
`henia.toml`) is global; `-v, --version` belongs to the root command. A
`strings` flag splits each value at commas and repeats; a string array flag
repeats and keeps commas. Flags marked added are decided additions to
henia-go (AD-17).

## Fixture

`flags` lists the flags a command's help names.

```scrut
$ T=$(pwd -P) && git init -q "$T/repo" && cd "$T/repo"
> henia() { env HENIA_HARNESS=none XDG_DATA_HOME="$T/data" XDG_CACHE_HOME="$T/cache" XDG_STATE_HOME="$T/state" XDG_CONFIG_HOME="$T/config" henia "$@"; }
> flags() { henia "$@" --help | grep -oE '^ +(-[a-zA-Z], )?--[a-z][a-z-]*' | sed 's/^ *//' | LC_ALL=C sort | paste -sd' ' -; }
> echo staged
staged
```

## Commands

The root command names every command, including `completion` and `help`.

```scrut
$ henia --help | sed -n 's/^  \([a-z][a-z]*\)  .*/\1/p' | LC_ALL=C sort | paste -sd' ' -
add build completion context env fmt help install lint ls preload query rm run show slots sync update
```

`lint` carries the `test` subcommand.

```scrut
$ henia lint --help | sed -n 's/^  \([a-z][a-z]*\)  .*/\1/p' | grep -x test
test
```

`q` is an alias of `query`.

```scrut
$ [ "$(henia q --grammar)" = "$(henia query --grammar)" ] && henia q --grammar | head -1
# henia query
```

`help <command>` prints the command's help.

```scrut
$ [ "$(henia help ls)" = "$(henia ls --help)" ] && echo same
same
```

`--version` and `-v` print the version on stdout.

```scrut
$ henia --version && henia -v
henia version [^ ]+ (regex)
henia version [^ ]+ (regex)
```

`completion` writes a script for each shell on stdout.

```scrut
$ for shell in bash fish powershell zsh; do henia completion "$shell" > "$T/completion.$shell" && [ -s "$T/completion.$shell" ] && echo "$shell"; done
bash
fish
powershell
zsh
```

## Flags

Each command's flags, with `--config` inherited from the root.

```scrut
$ for c in add build context install lint 'lint test' ls query rm show slots sync update; do echo "$c: $(flags $c)"; done
add: --branch --config --git --global --host --no-sync --path --repo --rev --root --skill --tag --transitive -h, --help
build: --clean --config --harness -h, --help -o, --output
context: --config --harness --package --project -h, --help
install: --config --force --global --harness -h, --help
lint: --config --disable --format --strict -h, --help
lint test: --config -h, --help
ls: --config --harness --json --package --project -h, --help
query: --canonical --config --count --grammar --harness --json --limit --model --package --path --project --sort --text -h, --help
rm: --config --global --no-install -h, --help
show: --config --harness --head --package --project --toc -h, --help
slots: --check --config --explain --harness --inline --json --key --markdown --package --project --skill -h, --help
sync: --config --global --no-install -h, --help
update: --config --global --no-install -h, --help
```

Added to henia-go (AD-17): `fmt --references` rewrites deprecated backticked
references.

```scrut
$ flags fmt
--check --config --references -h, --help
```

Added to henia-go (AD-17): `preload --exit-code` exits 1 on a refused, failed
or blocked preload.

```scrut
$ flags preload
--config --exit-code --harness --package --project --skill -h, --help
```

## Positionals

Each command accepts its arity: these runs get past argument parsing.

```scrut
$ henia show missing; henia context missing; henia query | head -1; henia query '(heading) @h' > /dev/null; henia slots a b c; echo "exit $?"
henia: no skill named "missing" in the library; henia ls lists them
henia: no skill named "missing" in the library; henia ls lists them
# henia query
a	none	-
b	none	-
c	none	-
exit 0
```

A count outside a command's arity, an unknown command, an unknown flag, a
missing flag value, a value of the wrong type and a missing required flag are
usage errors: nothing on stdout, a message on stderr.

Changed from henia-go (AD-12): usage errors exit 2; henia-go exits 1.

```scrut
$ for args in 'show' 'show a b' 'context' 'context a b' 'preload --skill s' 'preload --skill s -- a b' 'preload -- date' 'add' 'add a b' 'rm' 'rm a b' 'query a b' 'build a b' 'lint test x' 'install x' 'sync x' 'update x' 'bogus' 'ls --bogus' 'ls --config' 'query --limit x'; do henia $args > "$T/out" 2> "$T/err"; echo "$args: exit $? stdout $(wc -c < "$T/out" | tr -d ' ') stderr $([ -s "$T/err" ] && echo written)"; done
show: exit 2 stdout 0 stderr written
show a b: exit 2 stdout 0 stderr written
context: exit 2 stdout 0 stderr written
context a b: exit 2 stdout 0 stderr written
preload --skill s: exit 2 stdout 0 stderr written
preload --skill s -- a b: exit 2 stdout 0 stderr written
preload -- date: exit 2 stdout 0 stderr written
add: exit 2 stdout 0 stderr written
add a b: exit 2 stdout 0 stderr written
rm: exit 2 stdout 0 stderr written
rm a b: exit 2 stdout 0 stderr written
query a b: exit 2 stdout 0 stderr written
build a b: exit 2 stdout 0 stderr written
lint test x: exit 2 stdout 0 stderr written
install x: exit 2 stdout 0 stderr written
sync x: exit 2 stdout 0 stderr written
update x: exit 2 stdout 0 stderr written
bogus: exit 2 stdout 0 stderr written
ls --bogus: exit 2 stdout 0 stderr written
ls --config: exit 2 stdout 0 stderr written
query --limit x: exit 2 stdout 0 stderr written
```
