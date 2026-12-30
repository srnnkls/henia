# Isolation of Oh My Pi

A project with `isolation = true` keeps the user's global setup out of
Oh My Pi. A stand-in answers for the model, so this needs no login and spends
nothing; skipped without `omp` or `node`.

Oh My Pi reads the instructions between the home and the project and has no
switch for those alone, so it imports the project's from the file Henia writes.
The login, in a database, is not covered here.

Started on its own, Oh My Pi shows the markers of the global setup. When this
list changes, Oh My Pi has changed what it reads: check that the isolated runs
still cover it.

```scrut
$ command -v omp > /dev/null && command -v node > /dev/null || exit 80
> W=$("$TESTDIR/setup-isolation") && "$TESTDIR/launch-isolation" "$W" omp plain
mark-global-above-AGENTS
mark-global-agents-linked-skill
mark-global-agents-rule
mark-global-agents-skill
mark-global-omp-instructions
mark-global-omp-prompt
mark-global-omp-skill
mark-project-AGENTS
mark-project-agents-skill
mark-project-claude-skill
mark-project-codex-skill
mark-project-omp-skill
mark-project-opencode-skill
started mark-global-omp-extension
started mark-global-omp-mcp
```

```scrut
$ "$TESTDIR/launch-isolation" "$W" omp run
mark-project-AGENTS
mark-project-agents-skill
mark-project-claude-skill
mark-project-codex-skill
mark-project-omp-skill
mark-project-opencode-skill
```

```scrut
$ "$TESTDIR/launch-isolation" "$W" omp env
mark-project-AGENTS
mark-project-agents-skill
mark-project-claude-skill
mark-project-codex-skill
mark-project-omp-skill
mark-project-opencode-skill
```

```scrut
$ rm -rf "$W"
```
