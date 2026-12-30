# Isolation of Pi

A project with `isolation = true` keeps the user's global setup out of
Pi. A stand-in answers for the model, so this needs no login and spends
nothing; skipped without `pi` or `node`.

Pi reads the instructions above the project and has no switch for those alone,
so it gets the project's from Henia. The login is the linked `auth.json`.

Started on its own, Pi shows the markers of the global setup. When this
list changes, Pi has changed what it reads: check that the isolated runs
still cover it.

```scrut
$ command -v pi > /dev/null && command -v node > /dev/null || exit 80
> W=$("$TESTDIR/setup-isolation") && "$TESTDIR/launch-isolation" "$W" pi plain
mark-global-above-AGENTS
mark-global-agents-linked-skill
mark-global-agents-nested-skill
mark-global-agents-skill
mark-global-home-AGENTS
mark-global-pi-instructions
mark-global-pi-prompt
mark-global-pi-skill
mark-project-AGENTS
mark-project-agents-skill
mark-project-pi-skill
shared-login
started mark-global-pi-extension
started mark-global-pi-mcp
```

```scrut
$ "$TESTDIR/launch-isolation" "$W" pi run
mark-project-AGENTS
mark-project-agents-skill
mark-project-pi-skill
shared-login
```

```scrut
$ rm -rf "$W"
```
