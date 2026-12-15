# FAS rules

`fas eval` evaluates a Claude Code PreToolUse payload against `.fas/rules`
alone and prints the permission decision.

```scrut
$ rules="$TESTDIR/../.fas/rules"; \
> pre() { jq -nc --arg t "$1" --argjson i "$2" '{hook_event_name:"PreToolUse",tool_name:$t,tool_input:$i}' \
>   | fas eval --config "$rules" --global-config "$PWD/no-global" \
>   | jq -r '.hookSpecificOutput.permissionDecision // "-"'; }; \
> edit() { pre Edit "$(jq -nc --arg f "$1" '{file_path:$f,old_string:"a",new_string:"b"}')"; }; \
> sh() { pre Bash "$(jq -nc --arg c "$1" '{command:$c}')"; }
```

Files `henia install` writes into a harness home are denied to edits.

```scrut
$ for f in /Users/u/.claude/settings.json /Users/u/.claude/skills/git/SKILL.md /Users/u/.codex/AGENTS.md /Users/u/.pi/agent/agents/tester.md; do edit "$f"; done
deny
deny
deny
deny
```

```scrut
$ for c in "sed -i '' s/a/b/ ~/.claude/settings.json" 'echo x >> $HOME/.codex/AGENTS.md' 'cp a /Users/u/.claude/skills/git/SKILL.md'; do sh "$c"; done
deny
deny
deny
```

Their sources, project harness files, the harness's own state and reads stay
open.

```scrut
$ for f in /Users/u/.claude/settings.local.json /Users/u/.claude/settings.json.bak /Users/u/.claude/projects/x/memory.md /Users/u/dotfiles/henia/config.toml /Users/u/repo/.claude/settings.json; do edit "$f"; done
allow
allow
allow
allow
allow
```

```scrut
$ for c in 'jq .editorMode ~/.claude/settings.json' "sed -i '' s/a/b/ henia/config.toml"; do sh "$c"; done
allow
allow
```
