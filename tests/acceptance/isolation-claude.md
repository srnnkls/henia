# Isolation of Claude Code

A project with `isolation = true` keeps the user's global setup out of
Claude Code. A stand-in answers for the model, so this needs no login and spends
nothing; skipped without `claude` or `node`.

Claude Code keeps its own directory, so the project is isolated by arguments
alone.

Started on its own, Claude Code shows the markers of the global setup. When this
list changes, Claude Code has changed what it reads: check that the isolated runs
still cover it.

```scrut
$ command -v claude > /dev/null && command -v node > /dev/null || exit 80
> W=$("$TESTDIR/setup-isolation") && "$TESTDIR/launch-isolation" "$W" claude plain
mark-global-above-CLAUDE
mark-global-above-claude-instructions
mark-global-above-claude-rule
mark-global-above-mcp
mark-global-claude-agent
mark-global-claude-command
mark-global-claude-instructions
mark-global-claude-mcp
mark-global-claude-rule
mark-global-claude-skill
mark-global-home-CLAUDE
mark-project-CLAUDE
mark-project-claude-skill
started mark-global-above-mcp
started mark-global-claude-hook
started mark-global-claude-mcp
```

```scrut
$ "$TESTDIR/launch-isolation" "$W" claude run
mark-project-CLAUDE
mark-project-claude-skill
```

```scrut
$ rm -rf "$W"
```
