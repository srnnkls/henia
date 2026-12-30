# Isolation of Copilot CLI

A project with `isolation = true` keeps the user's global setup out of
Copilot CLI. A stand-in answers for the model, so this needs no login and spends
nothing; skipped without `copilot` or `node`.

The login is not covered: Henia shares none for Copilot.

Started on its own, Copilot CLI shows the markers of the global setup. When this
list changes, Copilot CLI has changed what it reads: check that the isolated runs
still cover it.

```scrut
$ command -v copilot > /dev/null && command -v node > /dev/null || exit 80
> W=$("$TESTDIR/setup-isolation") && "$TESTDIR/launch-isolation" "$W" github plain
mark-global-agents-linked-skill
mark-global-agents-nested-skill
mark-global-agents-skill
mark-global-copilot-agent
mark-global-copilot-instructions
mark-global-copilot-skill
mark-project-AGENTS
mark-project-CLAUDE
mark-project-GEMINI
mark-project-agents-skill
mark-project-claude-skill
mark-project-github-skill
started mark-global-copilot-mcp
```

```scrut
$ "$TESTDIR/launch-isolation" "$W" github run
mark-project-AGENTS
mark-project-CLAUDE
mark-project-GEMINI
mark-project-agents-skill
mark-project-claude-skill
mark-project-github-skill
```

```scrut
$ "$TESTDIR/launch-isolation" "$W" github env
mark-project-AGENTS
mark-project-CLAUDE
mark-project-GEMINI
mark-project-agents-skill
mark-project-claude-skill
mark-project-github-skill
```

```scrut
$ rm -rf "$W"
```
