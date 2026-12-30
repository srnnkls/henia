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
- AD-7: An isolated home links the harness's credential file, and nothing else, from the user's home. Codex logins in the keychain are keyed by the home's path and need a new login.
- AD-8: Claude keeps its own config directory and takes `--setting-sources project,local`, which keeps the login, and one `--settings` that excludes the instructions and disables the `.mcp.json` servers of every directory above the project, and the claude.ai connectors. The caller's `--settings` is merged, since Claude reads the last one alone. Rejected `--strict-mcp-config` with the project's servers: they would start without Claude's approval prompt. Rejected `CLAUDE_CONFIG_DIR`: it moves the login and history too.
- AD-9: `[harness.<name>] isolation = false` opts one harness out of the launcher's isolation.
- AD-10: `henia run` fails for a harness it has no isolation for, and warns of each known leftover. Cursor has none until it is measured.
- AD-11: A launch that drops global hooks warns on stderr, naming them, and starts; `HENIA_NO_HOOKS_WARNING` hides the warning. Rejected a refusal without a flag (user, 2026-12-30).
- AD-12: A project that is not isolated launches any harness unchanged, so one alias serves every project.

## Open questions

- Q-2: OMP keeps logins in its `agent.db` beside its settings. Find out whether it can share one before ISO-004.

## Requirements

- FR-1: Under isolation, every command reading the project MUST leave out the global packages and sources, the user's components, profiles and lint modules, and the user's `[resources]`.
- FR-2: `henia run <harness>` MUST launch the harness with the settings `research/harnesses.md` measured, computed at each launch.
- FR-3: `henia run` MUST pass its remaining arguments, standard streams and exit status through.
- FR-4: In an isolated project `henia run` MUST fail before launch for a harness it cannot isolate and the project does not opt out, naming it.
- FR-5: `henia env <harness>` MUST print the variables of a harness that variables alone isolate, and fail for the others.

## Acceptance Criteria

- [x] AC-1 (FR-1): Given a user with a package in each global store, a component, a profile and a lint module, when an isolated project runs `ls`, `show`, `query`, `build` and `lint`, then none of them appears, and each does without the key.
- [ ] AC-2 (FR-2): Given a home with a marker in every global location, when `henia run` starts each supported harness against a mock model API, then no marker reaches a request, no global hook or MCP server starts, and the project's own controls do reach it.
- [x] AC-3 (FR-3): Given a harness exiting 3, then `henia run` exits 3.
- [x] AC-4 (FR-4): Given `isolation = true`, then `henia run cursor` fails and starts nothing.
- [ ] AC-5 (AD-7): Given a real login of each supported harness, when its isolated launch runs, then it needs no new login, or the documentation names it as an exception.

- [x] AC-6 (AD-11): Given a global hook in the settings or an enabled plugin, when an isolated Claude launches, then stderr names it and Claude starts; with `HENIA_NO_HOOKS_WARNING=1` stderr is empty.

## Verification

- `cargo test --workspace`: AC-1 and the invariants
- `mise run test:integration`: the `isolation` contract
- A manual run of the marker test per harness: AC-2, AC-5
