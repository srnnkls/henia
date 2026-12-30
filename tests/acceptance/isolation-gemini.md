# Isolation of Gemini CLI

A project with `isolation = true` keeps the user's global setup out of
Gemini CLI. A stand-in answers for the model, so this needs no login and spends
nothing; skipped without `gemini` or `node`.

The key comes from the linked `~/.gemini/.env`.

Started on its own, Gemini CLI shows the markers of the global setup. When this
list changes, Gemini CLI has changed what it reads: check that the isolated runs
still cover it.

```scrut
$ command -v gemini > /dev/null && command -v node > /dev/null || exit 80
> W=$("$TESTDIR/setup-isolation") && "$TESTDIR/launch-isolation" "$W" gemini plain
mark-global-agents-linked-skill
mark-global-agents-skill
mark-global-gemini-instructions
mark-global-gemini-skill
mark-project-GEMINI
mark-project-agents-skill
mark-project-claude-skill
mark-project-codex-skill
mark-project-gemini-skill
mark-project-github-skill
mark-project-omp-skill
mark-project-opencode-skill
mark-project-pi-skill
shared-login
started mark-global-gemini-hook
started mark-global-gemini-mcp
```

```scrut
$ "$TESTDIR/launch-isolation" "$W" gemini run
mark-project-GEMINI
mark-project-agents-skill
mark-project-claude-skill
mark-project-codex-skill
mark-project-gemini-skill
mark-project-github-skill
mark-project-omp-skill
mark-project-opencode-skill
mark-project-pi-skill
shared-login
```

```scrut
$ "$TESTDIR/launch-isolation" "$W" gemini env
mark-project-GEMINI
mark-project-agents-skill
mark-project-claude-skill
mark-project-codex-skill
mark-project-gemini-skill
mark-project-github-skill
mark-project-omp-skill
mark-project-opencode-skill
mark-project-pi-skill
shared-login
```

```scrut
$ rm -rf "$W"
```
