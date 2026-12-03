# Install fixtures

`global/` holds what henia-go v0.1.0-alpha.37 (114a348) left after two global installs: the harness homes under `global/home` and the install records under `global/state/install`. `tests/install.md` copies them into a fresh `HOME`.

Two substitutions make them relocatable:

- `@HOME@` stands for the `HOME` henia-go ran under, in every record file.
- `KEY` stands for the parked set's key, `hex(sha256("$HOME/.claude-old")[:6])`, in the names `claude@KEY.json` and `claude@KEY.units.json`.

## Regenerating

Run on macOS with henia-go v0.1.0-alpha.37 as `henia-go` (`mise.toml`):

```sh
G=$(mktemp -d); H="$G/home"; C="$H/Library/Application Support/henia"
mkdir -p "$H/.claude" "$H/.codex" "$H/.claude-old" "$C/packages/global/tropos/skills/own"
printf -- '---\nname: own\ndescription: The own skill.\n---\n\n# own\n' > "$C/packages/global/tropos/skills/own/SKILL.md"
printf '[harness.claude]\n[harness.codex]\n' > "$C/packages/global/tropos/henia.toml"
CONFIG='artifacts = ["skills", "config"]
[harness.claude.config]
model = "opus&<sonnet>"
env = { URL = "https://x.test/?a=1&b=<2>", PLAIN = "p" }
ratio = 0.1
huge = 1e21
tiny = 1e-7
round = 100.0
big = 9007199254740993
[harness.codex.config]
model = "gpt&<5>"
ratio = 0.5
huge = 1e21
round = 100.0
offset = 1979-05-27T07:32:00Z
fraction = 1979-05-27T00:32:00.999999-07:00
local = 1979-05-27T07:32:00
day = 1979-05-27
clock = 07:32:00'
printf '%s\n[install.claude]\npath = "~/.claude-old"\n' "$CONFIG" > "$C/henia.toml"
(cd "$G" && env -i PATH="$PATH" HOME="$H" HENIA_HARNESS=none henia-go install --global --harness claude)
printf '%s\n' "$CONFIG" > "$C/henia.toml"
(cd "$G" && env -i PATH="$PATH" HOME="$H" HENIA_HARNESS=none henia-go install --global)
D=tests/fixtures/install/global
mkdir -p "$D/home" "$D/state/install"
cp -R "$H/.claude" "$H/.claude-old" "$H/.codex" "$D/home/"
KEY=$(printf %s "$H/.claude-old" | shasum -a 256 | cut -c1-12)
for f in "$C/install/"*; do
  n=${f##*/}
  sed "s|$H|@HOME@|g" "$f" > "$D/state/install/${n/@$KEY/@KEY}"
done
```

The first install parks `~/.claude-old`'s set when the second moves claude to `~/.claude`. Both runs exit 0; codex's schema warnings about the extra keys are expected.

The unit hashes in `crates/henia/src/install/tests/migrate.rs` come from these records. The verdicts on rewritten files come from editing `settings.json` and `config.toml` as that test does, then rerunning the second install: henia-go reports exactly the listed units as edited.
