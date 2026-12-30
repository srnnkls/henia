# Isolation of Codex

A project with `isolation = true` keeps the user's global setup out of
Codex. A stand-in answers for the model, so this needs no login and spends
nothing; skipped without `codex` or `node`.

Codex finds `~/.agents/skills` from the home directory even when `CODEX_HOME`
moves, so Henia disables each skill there by its path. The login is the linked
`auth.json`.

Started on its own, Codex shows the markers of the global setup. When this
list changes, Codex has changed what it reads: check that the isolated runs
still cover it.

```scrut
$ command -v codex > /dev/null && command -v node > /dev/null || exit 80
> W=$("$TESTDIR/setup-isolation") && "$TESTDIR/launch-isolation" "$W" codex plain
mark-global-agents-linked-skill
mark-global-agents-nested-skill
mark-global-agents-skill
mark-global-codex-config
mark-global-codex-instructions
mark-global-codex-skill
mark-project-AGENTS
mark-project-agents-skill
mark-project-codex-skill
shared-login
started mark-global-codex-mcp
```

```scrut
$ "$TESTDIR/launch-isolation" "$W" codex run
mark-project-AGENTS
mark-project-agents-skill
mark-project-codex-skill
shared-login
```

```scrut
$ rm -rf "$W"
```
