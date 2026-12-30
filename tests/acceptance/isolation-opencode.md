# Isolation of OpenCode

A project with `isolation = true` keeps the user's global setup out of
OpenCode. A stand-in answers for the model, so this needs no login and spends
nothing; skipped without `opencode` or `node`.

Isolation rests on `OPENCODE_TEST_HOME`, which OpenCode does not document. When
the isolated runs list a `mark-global-dot-opencode` or `mark-global-agents`
marker, it is gone.

Started on its own, OpenCode shows the markers of the global setup. When this
list changes, OpenCode has changed what it reads: check that the isolated runs
still cover it.

```scrut
$ command -v opencode > /dev/null && command -v node > /dev/null || exit 80
> W=$("$TESTDIR/setup-isolation") && "$TESTDIR/launch-isolation" "$W" opencode plain
mark-global-agents-linked-skill
mark-global-agents-nested-skill
mark-global-agents-skill
mark-global-claude-skill
mark-global-dot-opencode-agent
mark-global-dot-opencode-skill
mark-global-opencode-agent
mark-global-opencode-instructions
mark-global-opencode-skill
mark-project-AGENTS
mark-project-agents-skill
mark-project-claude-skill
mark-project-opencode-skill
shared-login
started mark-global-opencode-mcp
```

```scrut
$ "$TESTDIR/launch-isolation" "$W" opencode run
mark-project-AGENTS
mark-project-agents-skill
mark-project-claude-skill
mark-project-opencode-skill
shared-login
```

```scrut
$ "$TESTDIR/launch-isolation" "$W" opencode env
mark-project-AGENTS
mark-project-agents-skill
mark-project-claude-skill
mark-project-opencode-skill
shared-login
```

```scrut
$ rm -rf "$W"
```
