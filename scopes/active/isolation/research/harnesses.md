# Isolating each harness

Measured on 2026-12-30 on Linux. A home held a marker in each global location of a harness: instructions, skills, agents, commands, hooks or extensions, and an MCP server. The project lay below that home and held its own controls. The harness ran one prompt against a mock model API, and the request bodies and started processes were searched for the markers.

Without isolation all seven leaked. "Closes" means no marker was left and the project's own `CLAUDE.md` or `AGENTS.md` and skills still arrived, except as noted.

| Harness | Version | Closes every marker | Cost |
|---|---|---|---|
| Claude | 2.1.358 | `--setting-sources project,local --settings '{"claudeMdExcludes": ["$HOME/CLAUDE.md", "$HOME/.claude/CLAUDE.md", "$HOME/.claude/rules/**"]}'` | the paths must be absolute; `~` does not match |
| Codex | 0.180 | `CODEX_HOME`, and in that home's `config.toml` one `[[skills.config]]` with `path` and `enabled = false` per skill in `~/.agents/skills` | the list is recomputed per launch; the project's `.codex/config.toml` has no such effect |
| OMP | 19.9.0 | `PI_CODING_AGENT_DIR`, and there `disabledProviders: [agents]` in `config.yml` | the project's `.agents/skills` go too; `.omp/skills` stay |
| OpenCode | 1.19.6 | `OPENCODE_CONFIG_DIR`, `XDG_CONFIG_HOME`, `OPENCODE_DISABLE_CLAUDE_CODE=1`, `OPENCODE_DISABLE_EXTERNAL_SKILLS=1` | child processes such as git see the moved `XDG_CONFIG_HOME`; only `.opencode/skills` stay |
| Gemini | 0.74.1 | `GEMINI_CLI_HOME` | none found |
| Copilot | 1.0.129 | `COPILOT_HOME` | none found |
| Pi | 1.12.0 | none: `PI_CODING_AGENT_DIR` with `{"skills": ["!**"]}` in its `settings.json` leaves `~/AGENTS.md` | `--no-context-files` closes that and drops the project's own `AGENTS.md` |
| Cursor | not measured | unknown | its documentation was unreachable |

Moving a harness's home is not enough for Codex, Pi, OMP and OpenCode: they find `~/.agents/skills` from `$HOME`. Claude and Pi also read the instruction files of every directory above the project.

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
| Codex | `auth.json`, or a keychain entry keyed by a hash of the home's path | the file can be a link: Codex resolves it before replacing it; the keychain needs a new login |
| Pi | `auth.json` | the file can be a link: Pi locks and writes the resolved file |
| OMP | `agent.db`, SQLite, beside its settings | open |
| Gemini | `oauth_creds.json`, or the keychain | not tried |

These come from the sources, not from a real login. Interactive sessions, macOS and installed plugins were not measured.
