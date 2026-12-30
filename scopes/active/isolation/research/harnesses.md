# Isolating each harness

Measured on 2026-12-30 on Linux. A home held a marker in each global location of a harness: instructions, skills, agents, commands, hooks or extensions, and an MCP server. The project lay below that home and held its own controls. The harness ran one prompt against a mock model API, and the request bodies and started processes were searched for the markers.

Without isolation all seven leaked. "Closes" means no marker was left and the project's own `CLAUDE.md` or `AGENTS.md` and skills still arrived, except as noted.

| Harness | Version | Closes every marker | Cost |
|---|---|---|---|
| Claude | 2.1.358 | `--setting-sources project,local` and one `--settings`, see below | none found |
| Codex | 0.180 | `CODEX_HOME`, and `-c skills.config=[{path=…,enabled=false},…]` with every `SKILL.md` below `~/.agents/skills` | the list is recomputed per launch; the project's `.codex/config.toml` has no such effect |
| Pi | 1.12.0 | `PI_CODING_AGENT_DIR` with `{"skills": ["!**"]}` in its `settings.json`; `--no-context-files` and the project's instructions through `--append-system-prompt` | the instructions are those at launch |
| OMP | 19.9.0 | `PI_CODING_AGENT_DIR`; an overlay in `PI_CONFIG_FILES` with `disabledProviders: [agents, agents-md, claude-md]` and the project's `.agents/skills` in `skills.customDirectories`; the project's instructions as `@` imports in the agent directory's `AGENTS.md` | the project's `.agents` rules, commands and instructions go |
| OpenCode | 1.19.6 | `XDG_CONFIG_HOME` and `OPENCODE_TEST_HOME` | child processes such as git see the moved `XDG_CONFIG_HOME` |
| Gemini | 0.74.1 | `GEMINI_CLI_HOME` | a `.env` above the project still loads, by its source |
| Copilot | 1.0.129 | `COPILOT_HOME` | none found |
| Cursor | not measured | unknown | its documentation was unreachable |

Moving a harness's home is not enough for Codex, Pi, OMP and OpenCode: they find `~/.agents/skills` from `$HOME`, and OpenCode `~/.opencode`. Claude, Pi and OMP also read the instruction files of the directories above the project; OMP stops below the home directory.

The final run went through `henia run`, with markers in the home, in `~/.agents` as plain, nested and linked skills, in `~/.opencode`, and in every harness's directory and instruction file of the folder above the project. None of the seven let one through, and each kept the project's instructions and skills.

## Claude in detail

Measured through `henia run claude` with everything below planted at once: 14 markers and two servers from outside the project arrived without isolation, none with it.

- The last `--settings` and the last `--setting-sources` win; earlier ones are dropped, not merged.
- `CLAUDE.md`, `CLAUDE.local.md`, `.claude/CLAUDE.md` and `.claude/rules` load from every directory above the project; `AGENTS.md`, skills, agents, commands and hooks there do not.
- An `.mcp.json` above the project starts its servers. `disabledMcpjsonServers` stops them by name; for a name the project also uses, the project's server wins.
- `--setting-sources project,local` stops the user's plugins with their hooks and skills.
- A backslash does not escape a special character in `claudeMdExcludes`; `?` in its place matches.
- A symlinked `~/.claude`, `CLAUDE.md`, `rules` or checkout is excluded by its path as given.

`disableClaudeAiConnectors` is set from the documentation; no account was signed in to measure it.

## Logins

| Harness | Where | In an isolated home |
|---|---|---|
| Claude | its config directory, or the macOS keychain | untouched: the flags keep the directory |
| Codex | `auth.json`, or a keychain entry keyed by a hash of the home's path | the file is a link; measured with an API key: status reads it, a new login writes through it, a logout removes the link alone |
| Pi | `auth.json` | the file is a link: Pi locks and writes the resolved file, by its source |
| OMP | `agent.db`, SQLite | the file is a link; measured: it stays one, and settings in it stay |
| OpenCode | the data directory | untouched |
| Gemini | `oauth_creds.json`, or the keychain | the files are links; a refresh replaces one with a file, by its source |
| Copilot | a keychain entry, or its `config.json` | not linked |

API keys reached the model from the linked file of Codex, Pi and Gemini, and from OpenCode's data directory (`tests/acceptance/isolation-*.md`). No subscription login was tried. Interactive sessions and macOS were not measured.
