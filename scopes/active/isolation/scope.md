---
created: 2026-12-30
status: active
issue_type: Feature
---

# isolation

## Goal

One root key, `isolation = true` in a project's `henia.toml`, keeps the user's global environment out of the project: out of what Henia reads, and out of every harness Henia launches there. Measurements: `research/harnesses.md`.

## Non-Goals

- No override of `$HOME`: git, ssh and every tool a harness runs would lose their configuration.
- No removal of managed or system settings such as `/etc/claude-code`; an administrator's policy still applies.
- No control over a harness started without `henia run`.
- No sandboxing of files a harness reads by path.

## Invariants

| ID | Invariant | Check |
|----|-----------|-------|
| INV-1 | A project without the key behaves as before | `cargo test --workspace`, the scrut suites |
| INV-2 | `--global` commands ignore the project's isolation | `crates/henia-cli/tests/isolation.rs` |
| INV-3 | No project lifts the user's `[preload]` limits | `crates/henia-cli/tests/isolation.rs` |
| INV-4 | Henia writes nothing into a harness's global home for an isolated launch, except through a linked credential file the harness itself refreshes | review of the launcher |

## Decisions

- AD-1: A root boolean, valid in `henia.toml` and `henia.local.toml`, the `.local` winning; an error in the user config; ignored in a dependency. Rejected a table or an enum: one level exists.
- AD-2: The user's `[preload]` stays in force under isolation. Rejected dropping it: a cloned repository could then switch off the user's refuse rules and policy command.
- AD-3: The key is read past TOML errors, and a value that is no boolean isolates: `ls` and `show` serve a project whose config is broken, and would otherwise leak while it is being edited.
- AD-4: `--package DIR` still adds its package, since the caller names it.
- AD-5: A launcher, `henia run <harness> [-- args]`, applies harness isolation. Rejected project files alone: Claude ignores `CLAUDE_CONFIG_DIR` in project settings. Rejected exported variables alone: Claude needs flags, and Codex a skill list recomputed per launch.
- AD-6: Isolated homes live in `$XDG_STATE_HOME/henia/isolation/<project key>/<harness>`. Rejected the repository: they hold sessions and logins.
- AD-7: An isolated home links the harness's credential files, and nothing else, from the user's home; a file the harness wrote there itself stays. Oh My Pi's `agent.db` counts as one: it keeps logins and usage, and its old settings are read only without a `config.yml`, which henia creates. Copilot keeps its login beside its settings, so none is linked. Codex logins in the keychain are keyed by the home's path and need a new login.
- AD-8: Claude keeps its own config directory and takes `--setting-sources project,local`, which keeps the login, and one `--settings` that excludes the instructions and disables the `.mcp.json` servers of every directory above the project, and the claude.ai connectors. The caller's `--settings` is merged, since Claude reads the last one alone. Rejected `--strict-mcp-config` with the project's servers: they would start without Claude's approval prompt. Rejected `CLAUDE_CONFIG_DIR`: it moves the login and history too.
- AD-9: `[harness.<name>] isolation = false` opts one harness out of the launcher's isolation.
- AD-10: `henia run` fails for a harness it has no isolation for. Cursor has none until it is measured.
- AD-11: A launch that drops global hooks warns on stderr, naming them, and starts; `HENIA_NO_HOOKS_WARNING` hides the warning. Rejected a refusal without a flag (user, 2026-12-30).
- AD-12: A project that is not isolated launches any harness unchanged, so one alias serves every project.
- AD-13: Pi and Oh My Pi have no switch for the instructions above the project alone. When there are any, both have that search turned off and get the project's own files from henia: Pi as an appended prompt, Oh My Pi as imports in the isolated home's `AGENTS.md`. Rejected a warning about the leftover: the leak would stay.
- AD-14: OpenCode gets `OPENCODE_TEST_HOME`, the one switch that covers `~/.opencode` and keeps the project's `.agents` and `.claude` skills. It is a test hook, so ISO-005's suite has to watch it. Its moved `XDG_CONFIG_HOME` links every other program's entry.
- AD-15: An isolated harness carries the user's own value of each changed variable in `HENIA_USER_<name>`, so a launch from inside it still finds the user's login. `henia env` prints them too, which lets a shell evaluate it twice.
- AD-16: `henia env` fails for Codex and Pi always, not only when the user has shared skills or instructions above the project: a skill added after the shell evaluated it would leak unseen. It prints nothing for a project that is not isolated, so one `.envrc` line serves every project.
- AD-17: The marker test runs the installed harnesses rather than pinned ones, since it is there to notice an update that changes what a harness reads. A control run without isolation lists the markers that arrive, so a marker the harness no longer looks for is noticed too.

## Requirements

- FR-1: Under isolation, every command reading the project MUST leave out the global packages and sources, the user's components, profiles and lint modules, and the user's `[resources]`.
- FR-2: `henia run <harness>` MUST launch the harness with the settings `research/harnesses.md` measured, computed at each launch.
- FR-3: `henia run` MUST pass its remaining arguments, standard streams and exit status through.
- FR-4: In an isolated project `henia run` MUST fail before launch for a harness it cannot isolate and the project does not opt out, naming it.
- FR-5: `henia env <harness>` MUST print the variables of a harness that variables alone isolate, and fail for the others.

## Acceptance Criteria

- [x] AC-1 (FR-1): Given a user with a package in each global store, a component, a profile and a lint module, when an isolated project runs `ls`, `show`, `query`, `build` and `lint`, then none of them appears, and each does without the key.
- [x] AC-2 (FR-2): Given a home with a marker in every global location, when `henia run` starts each supported harness against a mock model API, then no marker reaches a request, no global hook or MCP server starts, and the project's own controls do reach it.
- [x] AC-3 (FR-3): Given a harness exiting 3, then `henia run` exits 3.
- [x] AC-4 (FR-4): Given `isolation = true`, then `henia run cursor` fails and starts nothing.
- [ ] AC-5 (AD-7): Given a real login of each supported harness, when its isolated launch runs, then it needs no new login, or the documentation names it as an exception. Shown with API keys for Codex, Pi, OpenCode and Gemini; open for subscription logins and Oh My Pi's.

- [x] AC-6 (AD-11): Given a global hook in the settings or an enabled plugin, when an isolated Claude launches, then stderr names it and Claude starts; with `HENIA_NO_HOOKS_WARNING=1` stderr is empty.

## Verification

- `cargo test --workspace`: AC-1 and the invariants
- `mise run test:integration`: the `isolation` contract
- `mise run test:acceptance`: the `isolation-*` documents, AC-2 and the API keys of AC-5
- A manual run with real logins: AC-5
