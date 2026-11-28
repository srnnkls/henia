# Henia Install Migration Tests

## Fixture

A user's home after henia-go v0.1.0-alpha.37 installed the global packages
twice, first claude into `~/.claude-old`, then into `~/.claude`, so the first
set is parked. Every run below leaves `XDG_*` unset, so henia reads henia-go's
records from the platform's default directories. `tests/fixtures/install`
holds henia-go's files, with the home and the parked key put back here.

```scrut
$ T=$(cd "$(mktemp -d)" && pwd -P); export HOME="$T/home" HENIA_HARNESS=none
> unset XDG_CONFIG_HOME XDG_DATA_HOME XDG_STATE_HOME XDG_CACHE_HOME
> if [ "$(uname)" = Darwin ]; then C="$HOME/Library/Application Support/henia"; D="$C"; S="$C"; else C="$HOME/.config/henia"; D="$HOME/.local/share/henia"; S="$HOME/.local/state/henia"; fi
> key=$(printf %s "$HOME/.claude-old" | shasum -a 256 | cut -c1-12)
> cp -R "$TESTDIR/fixtures/install/global/home" "$HOME" && mkdir -p "$S/install" "$C" "$D"
> for f in "$TESTDIR/fixtures/install/global/state/install/"*; do n=${f##*/}; sed "s|@HOME@|$HOME|g" "$f" > "$S/install/${n/@KEY/@$key}"; done
> mk() { mkdir -p "$(dirname "$1")"; printf -- "$2" > "$1"; }
> mk "$D/packages/global/tropos/skills/own/SKILL.md" '---\nname: own\ndescription: The own skill.\n---\n\n# own\n'
> mk "$D/packages/global/tropos/henia.toml" '[harness.claude]\n[harness.codex]\n'
```

henia-go recorded a hash per unit in a `.units` sibling of each manifest, the
parked set's included, over values holding `&`, `<`, floats and TOML datetimes.

```scrut
$ ls "$S/install" | sed "s/$key/KEY/"
claude.json
claude.units.json
claude@KEY.json
claude@KEY.units.json
codex.json
codex.units.json
```

```scrut
$ cat "$HOME/.claude/settings.json"
{
  "$schema": "https://www.schemastore.org/claude-code-settings.json",
  "big": 9007199254740993,
  "env": {
    "PLAIN": "p",
    "URL": "https://x.test/?a=1&b=<2>"
  },
  "huge": 1e+21,
  "model": "opus&<sonnet>",
  "ratio": 0.1,
  "round": 100,
  "tiny": 1e-7
}
```

```scrut
$ cat "$HOME/.codex/config.toml"
clock = 07:32:00
day = 1979-05-27
fraction = 1979-05-27T00:32:00.999999-07:00
huge = 1000000000000000000000.0
local = 1979-05-27T07:32:00
model = 'gpt&<5>'
offset = 1979-05-27T07:32:00Z
ratio = 0.5
round = 100.0
```

## First install

The user edits claude's `ratio` and codex's `day`, and the user `henia.toml`
changes claude's `model` and drops `ratio`, `huge` and `tiny` from claude and
`day`, `fraction`, `huge` and `offset` from codex.

```scrut
$ sed 's/"ratio": 0.1/"ratio": 0.25/' "$HOME/.claude/settings.json" > "$T/s" && mv "$T/s" "$HOME/.claude/settings.json"
> sed 's/^day = .*/day = 1980-01-01/' "$HOME/.codex/config.toml" > "$T/c" && mv "$T/c" "$HOME/.codex/config.toml"
> cat > "$C/henia.toml" <<'TOML'
> artifacts = ["skills", "config"]
> [harness.claude.config]
> model = "haiku"
> env = { URL = "https://x.test/?a=1&b=<2>", PLAIN = "p" }
> round = 100.0
> big = 9007199254740993
> [harness.codex.config]
> model = "gpt&<5>"
> ratio = 0.5
> round = 100.0
> local = 1979-05-27T07:32:00
> clock = 07:32:00
> TOML
> henia install --global >/dev/null 2>&1; echo "exit $?"
exit 0
```

The first Rust install migrates every units file: each unit whose value
still hashes as henia-go recorded becomes meros-owned, so the changed `model`
is written and the dropped unchanged units are removed, while the edited
units stay the user's.

```scrut
$ tr -d ' \n' < "$HOME/.claude/settings.json"; echo
{"$schema":"https://www.schemastore.org/claude-code-settings.json","big":9007199254740993,"env":{"PLAIN":"p","URL":"https://x.test/?a=1&b=<2>"},"model":"haiku","ratio":0.25,"round":100}
```

```scrut
$ cat "$HOME/.codex/config.toml"
clock = 07:32:00
day = 1980-01-01
local = 1979-05-27T07:32:00
model = 'gpt&<5>'
ratio = 0.5
round = 100.0
```

Each set's adopted units go into its `<harness>.meros.json`, and its units
file is renamed, the parked set's included. The parked target is not touched.

```scrut
$ ls "$S/install" | sed "s/$key/KEY/"
claude.json
claude.meros.json
claude.units.json.migrated
claude@KEY.json
claude@KEY.meros.json
claude@KEY.units.json.migrated
codex.json
codex.meros.json
codex.units.json.migrated
```

```scrut
$ cmp "$TESTDIR/fixtures/install/global/home/.claude-old/settings.json" "$HOME/.claude-old/settings.json" && echo unchanged
unchanged
```

## Rerun

A rerun finds no units file left to migrate and changes nothing.

```scrut
$ henia install --global >/dev/null 2>&1; echo "exit $?"
exit 0
```

```scrut
$ ls "$S/install" | sed "s/$key/KEY/" | grep units
claude.units.json.migrated
claude@KEY.units.json.migrated
codex.units.json.migrated
```

```scrut
$ tr -d ' \n' < "$HOME/.claude/settings.json"; echo
{"$schema":"https://www.schemastore.org/claude-code-settings.json","big":9007199254740993,"env":{"PLAIN":"p","URL":"https://x.test/?a=1&b=<2>"},"model":"haiku","ratio":0.25,"round":100}
```
