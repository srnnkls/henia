# henia-go v0.1.0-alpha.37: inventory of command inputs and outcomes

Root: `/Users/srnnkls/projects/henia/.worktrees/henia-go-alpha37` (HEAD `114a348`, tag `v0.1.0-alpha.37`). All paths below are relative to it. I read the code only and ran nothing except `gestalt map` and git/grep.

---

## 1. Preload

### 1.1 Discovery in skill bodies (`internal/preload/find.go`)
- **Wire type** `Preload{Start, Stop int; Command string; Block bool; Indent string}` (find.go:13-18). These are byte offsets into the body.
- **Parser.** `markup.ParseCommonMark`, walked with goldmark `ast.Walk` (find.go:22-39). Only `CodeSpan` and `FencedCodeBlock` nodes count.
- **Inline form** `` !`cmd` `` (find.go:42-84):
  - The text sibling before the span must end in `!`.
  - That `!` must be at offset 0 or follow a space, tab or newline (find.go:47).
  - The command is any number of ticks, then the span text. Soft line breaks become spaces, and the result is `TrimSpace`d.
  - `Block=false`. `Indent` is the list-marker content indent (`- `, `* `, `+ `, `N.` / `N)`; find.go:127-144).
- **Block form** (find.go:86-115): a fenced block whose info string, trimmed, is exactly `!`.
  - The command is the block lines with trailing `\n` removed.
  - `Block=true`. `Indent` is the fence line's leading whitespace.
  - The span runs to the end of the closing-fence line.
- **States** (implicit): inline vs block (`Block` bool); own-line vs mid-sentence (`ownLine`, run.go:172-176).

### 1.2 Declaration: what a preload "declares"
- **No frontmatter list exists, and `[preload]` declares nothing.** The `henia.toml` `[preload]` table holds only runner settings (§1.4). I found no frontmatter preload declaration in alpha37.
- **`declaresPreload`** (internal/cli/runtime.go:275-293) decides whether a command is declared:
  - It is true when `build.HeadCommand(name, cmd)` matches. That function matches `^henia (show (\S+) --(head|toc)|context (\S+))$` for the skill's own name (internal/build/head.go:20-25).
  - Otherwise the skill body is rendered for the neutral harness `""` and for every harness in the skill's package `henia.toml` (`config.Harnesses`). Each rendered `Find` result is tested with `preload.Declares`.
- **`Declares(declared, command)`** (project.go:87-107): true on exact equality, or when `declared` contains harness placeholders matching `\$\{CLAUDE_[A-Z_]+\}|\$ARGUMENTS(?:\[\d+\])?|\$\d+` (project.go:85).
  - Each placeholder becomes a wildcard: `${…}` becomes ``[^\s;&|$`'"()<>\\]*``, while `$ARGUMENTS` and `$n` become ``[^\n;&|$`'"()<>\\]*``.
  - With no placeholder and no exact match, the result is false.

### 1.3 Henia's own commands (resolved in-process, never sandboxed)
- **Regexes** (project.go:12-14):
  - `SlotsCommand = ^henia slots --(markdown|inline)((?: [A-Za-z0-9_.-]+)+)$`
  - `ShowCommand = ^henia show (\S+) --(head|toc)$`
  - `ContextCommand = ^henia context (\S+)$`
- `Own()` is the OR of the three (project.go:17-19).
- **In-process resolution** (`resolver.resolve`, internal/cli/resolve.go:28-51): slots commands, `show X --toc` and `context X`.
  - `show X --head` is not resolved in-process. It runs through `Runner.Run` as a subprocess; PATH is prefixed with henia's own directory (run.go:325-327).
  - Errors return `"henia: <err>\n"` with `ok=true`.
  - Slot resolution failure prints `henia: slots not resolved: <err>\n` (resolve.go:58).
  - `inlineDepth = 4` caps nested `--inline` (resolve.go:13).

### 1.4 Settings (wire: henia.toml `[preload]`)
- **`Settings`** (run.go:25-32):

  | Key | Type | Meaning |
  |---|---|---|
  | `timeout` | string | duration |
  | `policy` | string | command line |
  | `policy_timeout` | string | duration |
  | `output` | int | byte limit |
  | `unsandboxed` | string | `""`, `"skip"` or `"run"` |
  | `refuse` | `[]Rule` | extra refusals |

- **`Rule`** (policy.go:24-29): `command`, `subcommands []string`, `pattern` (Go regexp), `reason`.
- **Defaults** (run.go:19-23): timeout 10s, policy_timeout 10s, output 8000 bytes.
- **Layers** (`loadRuntime`, runtime.go:300-332):
  1. user `$XDG_CONFIG_HOME/henia/henia.toml`;
  2. project `config.Find(project)`, which is `henia.toml` or `.henia/henia.toml`. If both exist, the error is `both %s and %s configure the project; keep one` (config/config.go:138).
- **Not read:** `henia.local.toml`. The file is decoded with plain `toml.Unmarshal` into `{preload, resources}`, so unknown keys are ignored here. `config.Load` elsewhere is strict: `unknown henia.toml keys: …` (config.go:632).
- **Read error:** `"<path>: <err>"`.
- **Validation in `NewRunner`** (run.go:56-104). Exact messages:
  - `preload.%s %q is not a positive duration` (timeout / policy_timeout)
  - `preload.output must be positive, got %d` (negative; 0 means default)
  - `` preload.unsandboxed = "run" is honoured only in the user henia.toml ``
  - `` preload.unsandboxed must be "skip" or "run", got %q ``
  - `preload.policy is honoured only in the user henia.toml`
  - `preload.policy %q is not a command` (split with `shell.Fields`; must be non-empty)
- **Merge behaviour:** `refuse` lists from both layers are appended. Scalars from the project layer override the user layer.
- **`Runner` domain fields** (run.go:46-54): `Timeout`, `Policy []string`, `PolicyTimeout`, `Output int`, `RunUnsandboxed bool`, `Refuse []Rule`, `Sandbox func(dir, argv) ([]string, bool)`.
- **Run context** `Context{Dir, Skill, Package, Tier, Caller, SkillDir, Resolve}` (run.go:34-44).
  - `Tier` is a library tier string: `project` / `dependency` / `global` (library/library.go:27-29).
  - `Caller` is `""` when the harness is neutral.

### 1.5 Pipeline of one command (`Runner.Run`, run.go:240-270)
Order matters:
1. `Check(cmd, dir, Refuse)`
2. Policy (if configured)
3. `Check` again on the possibly rewritten command
4. `skillFile` rewrite
5. Look up `bash`
6. Sandbox wrap
7. `execute`

**Refusal type.** `Refusal{Rule, Reason}`, printed as `blocked by <Rule>: <Reason>` (policy.go:17-22). Rule namespaces:
- `henia/<id>`: built in, via `refuse()` (policy.go:31-33).
- `henia.toml`: user/project refuse rules, plus their config errors.
- `<basename(policy[0])>` or `<basename>/<rule>`: policy deny (run.go:414-419).
- `henia/not-a-preload`: CLI only (runtime.go:251,255).

**Refusal policy parser.** `mvdan.cc/sh/v3/syntax`, `LangBash` (policy.go:82). `syntax.Walk` covers every `Stmt`: its redirects first, then each `CallExpr`.
- **Literal words** (policy.go:110-134): `Lit`, single-quoted, and double-quoted with only `Lit` parts are literal. `$'…'` containing `\` and any expansion are not.
- **Nesting cap:** depth > 8 gives `henia/uninspectable: commands nest too deeply to inspect` (policy.go:77).
- **Parse failure:** `henia/unparseable: cannot parse the command: %v` (policy.go:84).

**User rules** (`Check`, policy.go:52-74):
- A rule must set exactly one of `command` or `pattern`. Otherwise: `blocked by henia.toml: a preload.refuse rule needs either a command or a pattern`. This is a runtime refusal, not a load error.
- A bad regexp gives `invalid preload.refuse pattern %q: %v`.
- A pattern match gives the reason `cmp.Or(reason, "matches <pattern>")`.
- A command rule (policy.go:211-219) matches when the basename equals `command`. It refuses if `subcommands` is empty, the subcommand is non-literal, or the subcommand is listed. The reason defaults to `"<name> <sub> is refused by preload.refuse"`.

**Built-in refusal ids** (all prefixed `henia/`):

| id | Trigger (file:line) | Reason text |
|---|---|---|
| `redirect` | output redirect ops to a non-literal target, or to a target other than `/dev/null`, `/dev/stdout`, `/dev/stderr`; `>&N` / `>&-` allowed (policy.go:153-173) | `redirects output to a target that is not literal` / `redirects output into %s` |
| `dynamic-command` | command name non-literal or containing `*?[` (206); non-literal subcommand of a family (283), of `security` (268), of `gh` or `gh <group>` (558, 575); non-literal gh api endpoint (607) | `the command name is not literal`, `the %s subcommand is not literal`, `the security subcommand is not literal`, `the gh command is not literal`, `the gh %s subcommand is not literal`, `the gh api endpoint is not literal` |
| `privilege` | `sudo doas su pkexec run0` (builtin.go:3; policy.go:222) | `%s runs a command with other privileges` |
| `uninspectable` | `eval` with non-literal args (231); `source` / `.` (237); a wrapper's uninspectable flag such as `env -S` / `--split-string` (359); a shell given a non-literal arg, a script file, `-c` without a command, or stdin that is not a heredoc, here-string or readable `<` file (380-411); `curl --config` / `-K` (492, 513); `wget -i --input-file -e --execute --config` (534) | `eval runs a command that is not literal`, `%s runs a script Henia cannot inspect`, `%s %s runs a command Henia cannot inspect`, `%s runs the script %s, which Henia does not inspect`, `%s -c has no command`, `%s reads commands Henia cannot inspect`, `curl --config reads options Henia cannot inspect`, `curl -K reads options Henia cannot inspect`, `wget %s reads instructions Henia cannot inspect` |
| `file-write` | `rm rmdir mv cp tee touch mkdir ln chmod chown chgrp truncate dd install shred unlink mkfifo mknod patch split csplit` (builtin.go:7-10); `find -delete`, `-fprint*`, `-fls`; `sed`/`gsed`/`perl -i` or `--in-place` (policy.go:414-452) | `%s changes files`, `find -delete deletes files`, `find %s writes a file`, `%s --in-place edits files`, `%s -i edits files in place` |
| `http-method` | `curl -X/--request`, `wget --method`, `gh api -X/--method`, httpie `METHOD url`: any method outside `GET HEAD OPTIONS POST QUERY` (policy.go:454-464); `curl -T` / `--upload-file` | `%s sends a request whose method is not literal`, `%s sends a %s request`, `curl --upload-file sends a PUT request`, `curl -T sends a PUT request` |
| `remote` | `ssh scp sftp rsync mosh telnet` | `%s runs commands on or copies files to another host` |
| `process-control` | `kill pkill killall shutdown reboot halt poweroff`; also the `systemctl`/`launchctl`/`service` families (builtin.go:106-108) | `%s signals or stops processes`; family: `<name> <sub> changes a running service` |
| `daemon` | `osascript`; `emacsclient -e`/`--eval`; `security` subcommands with prefix `add- delete- set- create- import unlock lock remove- authorizationdb trust-settings-import`; families docker, podman, kubectl, defaults, tmux | `osascript drives other applications`, `emacsclient --eval changes the running Emacs`, `security %s changes the keychain`; family effects `changes state through a daemon`, `changes macOS preferences`, `changes the tmux server` |
| `git` | `git push commit reset checkout switch restore merge rebase pull fetch clone init add rm mv clean cherry-pick revert am apply gc prune update-ref filter-branch send-email`; `git stash` other than `list`/`show`, and bare `stash`, which prints as `(default)` (builtin.go:54-64) | `git <sub> changes the repository or a remote` |
| `package` | npm, pnpm, yarn, bun, pip, pip3, pipx, uv, poetry, cargo, go, gem, brew, apt, apt-get, dnf, yum, zypper, apk, nix, mise, pnpx, bunx (subcommand lists); `pacman`, `nix-env`, `npx`, `uvx` always (builtin.go:65-91) | `changes installed packages or publishes one`, `changes installed packages`, `downloads and runs a package` |
| `gh` | `gh <group> <sub>` per `ghMutations` (builtin.go:110-134); `ruleset` refused for any subcommand | `gh %s changes GitHub state`, `gh %s %s changes GitHub state` |
| `graphql` | `gh api …/graphql` (§1.6) | see §1.6 |
| `skill-path` | first word is a relative path containing `/` that leaves the skill dir, lexically or via symlink (run.go:274-317) | `%s leaves the skill directory` |

**Wrappers are unwrapped and recursed** (builtin.go:25-38; policy.go:352-378): `env nice nohup time builtin command exec stdbuf caffeinate timeout gtimeout xargs`.
- Options that take a value are skipped.
- `env` also skips `VAR=val` words.
- `timeout`/`gtimeout` drop the duration word.
- `xargs` appends a pseudo-word `<stdin>`.
- `command -v` / `-V` short-circuits to allowed.

**`find -exec/-execdir/-ok/-okdir`**: the inner command is checked (policy.go:421-431).

**Family subcommand extraction.** `subcommand()` takes the first positional after options. The family's `valued` flags (e.g. `git -C`, `-c`, `--git-dir`) consume their values.

### 1.6 gh api GraphQL (`ghAPI` policy.go:583-685, `graphql.go`)
- **Endpoint gate:** only an endpoint whose `path.Base`, minus a trailing `/`, is `graphql` is inspected.
- **Document source**, in precedence order:
  - the last `-f`/`-F`/`--raw-field`/`--field` `query=…`;
  - typed `-F query=@-` reads stdin (heredoc, here-string or `<` file);
  - typed `query=@file` reads the file relative to `Dir`;
  - otherwise `--input <file|->` JSON `{"query": …}`.
- **Errors:**
  - `the GraphQL document is not literal`
  - `cannot read the GraphQL document gh api graphql sends`
  - `cannot read the GraphQL document: %v`
  - `gh api graphql runs a mutation`
- **Parser** `graphQLMutation` is a hand-written top-level tokenizer (graphql.go:8-78):
  - It skips whitespace, commas, `#` comments and strings, including `"""` block strings.
  - It counts braces and parentheses.
  - At top level, with a definition expected, `mutation` returns true; `query`, `subscription` and `fragment` are accepted; a bare `{` counts as an anonymous query.
- **Parser error texts:** `unexpected %q at the top level`, `unbalanced braces`, `unbalanced parentheses`, `unbalanced document`, `empty document`, `unterminated block string`, `unterminated string`.

### 1.7 Policy command (user-only)
- **Input** (stdin JSON, run.go:382-384): `{"command","skill","package","tier","caller","cwd"}`, all strings.
- **Process:** runs in `c.Dir` with timeout `PolicyTimeout`, in its own process group (`isolate`), `WaitDelay` 1s.
- **Response:** `policyResponse{decision, command, rule, reason}` (run.go:369-374).
  - `allow` passes the command through. A non-empty `command` replaces it.
  - `deny` returns `Refusal{Rule: base[/rule], Reason}`.
- **Failure errors** (run.go:398-421): `timed out after %s`, `%w: <stderr>`, `unreadable response %q`, `unknown decision %q`.

### 1.8 Sandboxes
- **darwin** (sandbox_darwin.go). Seatbelt profile, verbatim:
  ```
  (version 1)
  (allow default)
  (deny file-write*)
  (allow file-write* (literal "/dev/null"))
  ```
  - Probed once with `sandbox-exec -p <profile> /usr/bin/true`.
  - The run is wrapped as `sandbox-exec -p <profile> bash -c <cmd>`.
- **linux** (sandbox_linux.go). Tried in order:
  1. **Landlock:** needs ABI ≥ 1 and a passing self-test of `<self> __henia-preload-sandbox -- /bin/sh -c true`. The prefix is then `[self, "__henia-preload-sandbox", "--"]`.
  2. **bwrap:** self-test `bwrap --ro-bind / / --dev /dev --proc /proc --die-with-parent --chdir / -- true`. The run prefix is the same without `--chdir`.
- **Landlock rules:** `landlock.V5.BestEffort().RestrictPaths(RODirs("/"), RWFiles("/dev/null"))`, then `syscall.Exec`.
- **Sandbox helper** (sandbox_helper.go): `main` calls `RunSandboxHelper(os.Args)` first (cmd/henia/main.go:15). When `argv[1] == "__henia-preload-sandbox"`, the helper runs.
  - Failure prints `henia: preload sandbox: <err>` to stderr and exits **126**.
  - Off Linux the error is `the sandbox helper runs only on Linux` (sandbox_errors.go:5).
- **Other OS:** no sandbox (sandbox_other.go).
- **States:** sandboxed vs unsandboxed. When unsandboxed, the command runs only if `RunUnsandboxed`.

### 1.9 Execution (`execute`, run.go:319-354)
- **Environment:** `cwd = Dir`, env plus `GIT_OPTIONAL_LOCKS=0`, PATH prefixed with henia's own directory.
- **Output:** stdout and stderr merge into one buffer capped at `Output` bytes (`limited`, run.go:356-367).
- **Process:** process group; SIGKILL to the group on cancel (process_unix.go). `WaitDelay` 1s.
- **Trailing notes**, joined by `\n` after the output:
  - `henia: output truncated at %d bytes`
  - `henia: timed out after <dur>`
  - `henia: exit status %d`
  - `henia: <err>`

### 1.10 Every printed outcome (exact text)
**Runner outcomes** (each goes inside a text fence; see §1.11):

| Outcome | Text |
|---|---|
| Run | raw combined output plus the notes above |
| Refused | `henia: blocked by <rule>: <reason>` |
| Refused after rewrite | `henia: blocked by <rule>: <reason> (after <policy> rewrote it)` |
| Policy failed | `henia: blocked: <policy> failed: <err>` |
| No bash | `henia: not run: bash not found` |
| Unsandboxable | `` henia: not run: no write sandbox is available here; set [preload] unsandboxed = "run" in the user henia.toml to run preloads without one `` |

**`henia preload` outcomes** (runtime.go:234-273):

| Outcome | Text |
|---|---|
| Missing skill | fenced `henia: blocked by henia/not-a-preload: <resolve err>`, where the err is `no skill named %q in the library; henia ls lists them` or `%q is ambiguous; name one of …` (library.go:312,325) |
| Undeclared preload | fenced `henia: blocked by henia/not-a-preload: <ref> declares no such preload` |
| Config error | **not fenced**: `henia: preload not run: <err>\n` |

**`henia show` config error:** `henia: preloads not run: <err>\n\n` followed by the body. In that body only own-command preloads are substituted; other preloads stay as written (runtime.go:108-110).

### 1.11 Output projection
- **Fence** (run.go:216-238):
  - The ` ```text ` fence grows past any run of backticks inside it.
  - The command's first line gets `$ `, later lines `> `.
  - Output lines follow, then the closing fence.
- **Splicing** (`splice`, run.go:122-170). When an own command resolves in-process:
  - a single-line result (not starting with ` ``` ` or `#`) on a mid-sentence inline preload is inlined, with a leading `- ` stripped;
  - otherwise it is indented and spliced.
- **`Block`** (used by `henia preload`) prints in-process markdown or `Show(cmd, out)` (run.go:186-191).
- **Build projection** `preload.Project(body, skill, native)` (project.go:42-72):
  - Non-own commands become `henia preload --skill <skill> -- '<cmd>'` with `'` escaped as `'\''` (project.go:38-40).

  | Harness | Preload | Output |
  |---|---|---|
  | native | block | ` ```! ` fence |
  | native | inline | `` !`…` `` |
  | non-native | block | `Run first:\n\n```bash …` |
  | non-native | inline, mid-sentence | `` the output of `…` `` |
  | non-native | inline, own line | `` run first: `…` `` |

  - "Native" means the harness profile sets `[skill] preloads = true` (profile/profile.go:50; build/build.go:375-381).
  - Native only: the tools `Bash(henia preload *)`, or `Bash(henia <sub> *)` for own commands, are added to `allowed-tools` (build.go:383-405; project.go:21-36).
- **Hybrid heads** (build/head.go:27-39): native gets `` !`henia show <name> --head` ``. Otherwise `` !`henia show <name> --toc` `` and `` !`henia context <name>` `` are appended if absent.

### 1.12 Exit behaviour
- `henia preload` returns nil, so exit 0, for every outcome above.
- Cobra errors still exit 1:
  - missing `--skill` (`MarkFlagRequired`, runtime.go:271);
  - argument count other than one (`ExactArgs(1)`).

---

## 2. Lint

### 2.1 Options (`lint.Options`, internal/lint/lint.go:49-67)
- **TOML (`[lint]`):**
  - `rules []InlineRule`
  - `config map[ruleID]map[key]any`
  - `disable []string`
  - `semantic {enabled bool, model, revision, model_path}`
- **Computed (`toml:"-"`), filled by `lintOptions`** (internal/cli/lint.go:131-194):

  | Field | Source |
  |---|---|
  | `Modules []ModuleDir{Dir, Prefix}` | each dependency package's `<root>/.henia/lint` with prefix = package name; then `$XDG_CONFIG_HOME/henia/lint`; then `<project>/.henia/lint`. Std is always loaded first (module.go:65-73). |
  | `Builtin` | `"command:<n>"` and `"agent:<n>"` from each harness profile's `commands` / `agents` |
  | `Dependencies` | dependency-tier entry paths |
  | `Project` | project root |
  | `User` | config dir |
  | `Packages` | dependency layers |
  | `Configured` | `cfg.Harness` |
  | `Provided` | `slots.Provide(Discover(lib), cfg.ProvidedSkills(), configPath)` |
  | `Slots *SlotSetup{Skills, Disabled}` | slot setup |
  | `Artifacts` | `cfg.Artifacts` |
  | `ConfigFiles` | `[henia.local.toml, project henia.toml, user henia.toml]` |
  | `Schemas` | harness schemas |
  | `Now` | `time.Now` if zero |

- **Strict** is CLI only (`--strict`), not an option field.
- **Config loading:** `config.Load(configPath)`. A missing file is tolerated unless `--config` was given; then the error is `load config: %w`.
- **Configured harnesses:** if `Configured` is empty, the built-in default config's harnesses are used (rendered.go:83-92).

### 2.2 Inline rules (`InlineRule`, module.go:24-33)
- Fields: `id, query, message, severity?, at?, related?, params?, data?`.
- Built via `pattern.NewRule` (pattern/module.go:318-338). Each `at` capture adds a separate `:at`, so the last one wins, which looks like a quirk.
- Errors: `rule %s query: …` or `rule %s: %w`.
- Inline rules always run at stage `source` (module.go:139) and report module `"henia.toml"`.

### 2.3 Rule syntax (`pattern.Rule`, pattern/module.go:12-24, 216-302)
- **Rule id:** `^[a-z][a-z0-9-]*$`. Otherwise: `a rule needs an id of lowercase letters, digits and hyphens`.
- **Keys:** `:severity` (`warning` default | `error`; otherwise `:severity is warning or error`), `:message` (required: `rule %s needs a :message`), `:at @c…`, `:related @c…`, `:focus ?v`, `:score @c`, `:method name`, `:shared @a @b`.
- **Unknown key:** `a rule has no key :%s`, with a suggestion.
- **Capture validation:**
  - `rule %s scores with @%s, which its query does not capture as a value`
  - `rule %s points at @%s, which its query does not capture`
  - `rule %s's message uses @%s, which its query does not capture`
- **Message placeholders:** ``\{([@?$])name(?:\.key)?\}`` (pattern/module.go:41). Rendering is in `render` (lint/module.go:408-447):
  - `{@c}` gives `path:line`;
  - `.line`, `.column`, `.text`, `.lines` and any attribute key are supported;
  - value captures take `.percent` (`x*100` to one decimal plus `%`) or `.N` digits;
  - `{shared}` is replaced by the phrases joined with `; `.

### 2.4 Stages
- **Constants** `source`, `expanded`, `rendered`, plus `config` (components.go:20-25).
- **Declarable** only the first three (`stages`, components.go:27).
- **Declaration** in module frontmatter `stage:` (`ruleStage`, module.go:247-267). Either a string for all rules or a map from rule id to stage. A missing value gives `""`.
- **Errors:**
  - `stage must be a stage or a table of rule stages, not %T`
  - `stage of rule %s must be source, expanded, rendered, not %v`
- **An empty stage** runs at source in `Run` (compile.go:212-228). `lint test` reports it as a failure: `<module>: <rule> declares no stage; set stage: source, expanded, rendered in the module frontmatter` (compile.go:256-259).
- **Expanded/rendered** run per built harness, and only if any harness exists. Each builds a per-harness corpus (compile.go:213-229).
  - The expanded stage swaps the file children for the expanded tree.
  - The rendered stage uses the rendered body, relocated to source lines, plus the hybrid head block (rendered.go:114-154).
- **Config stage:** config checks only (config.go:22-68).
- **Per-harness collapse** (`perHarness`, rendered.go:156-192): a finding present in every harness gets no `harness` field. Otherwise it is emitted once per harness, with `Harness` set.

### 2.5 Diagnostic (finding) wire shape (lint.go:21-42)
```
{path, line, column, severity, rule, message,
 related?: [{path,line,column}], similarity?: float, method?, shared_phrases?: [str],
 model?, stage?, harness?, notes?: [str]}
```
- `line` and `column` are always emitted, as 0 when absent. `similarity` is `*float64`; nil means absent.
- **Pattern-rule findings** (`clause`, module.go:288-352):
  - `severity`, `rule`, `stage` (may be empty, then omitted).
  - `path/line/column` come from the first matching `:at` capture, else the first capture. Line and column are ≥ 1; if no file is found, the path is empty and both are 0.
  - `related` holds at most one location, from the first matching `:related` capture.
  - `similarity` is set iff `:score` is present and parses as a float.
  - `method` comes from `:method`.
  - `model` is set iff the query is semantic (`SemanticOptions.Name()`, which is `model[@revision]` or `model_path`).
  - `shared_phrases` is set iff `:shared`: up to 5 sorted shared 3-word shingles.
  - `harness` is set at expanded/rendered stage when the finding is not in every harness.
  - `notes` is never set.
- **Component checks** (components.go:139-141, 94): severity from `Level`, stage `source` or `expanded`, notes from components.
  - Note texts: `produced by component %s:%d` (components/expand.go:550), `included from %s:%d:%d` (include.go:154). Docs also show `expanded from component …`.
  - Load problems carry only a path (line 0).
- **Slot-attribute check:** rule `invalid-attribute`, error, source. Message: `%s attribute %s: slot %s is not declared by any package skill` (components.go:453-458).
- **Config checks:** stage `config`, location found by `keyLocator` in TOML key definitions (tomlpos.go), `harness` set when per-harness.
- **Suppression:**
  - `Options.Disable`;
  - frontmatter `henia.lint.disable` (pattern rules: `disabledHere`, module.go:398-406; component findings: `disabledRules`, components.go:253-268, string or list);
  - findings located in dependency files are dropped (module.go:522-528);
  - pattern findings for `invalid-markup` / `invalid-template` are dropped on component-checked files (`supersededRules`, components.go:29; compile.go:237).
- **Sort and dedup** by path, line, column, rule, message, harness (lint.go:90-97).

### 2.6 Severities
- Only `warning` and `error`: components/diagnostic.go:4-5; `[lint.config.<id>] severity` (`%s.severity must be warning or error, not %v`, compile.go:111-113).

### 2.7 Rule ids
- **Go check ids** (`checkIDs`, components.go:31-39):
  - components: `unknown-component missing-attribute unknown-attribute invalid-attribute invalid-body disallowed-child wrong-form invalid-template unknown-field unused-component invalid-markup missing-include invalid-include unknown-target unknown-variable component-cycle include-cycle invalid-component removed-composition`
  - markup: `duplicate-attribute unclosed-directive`
  - config: `mcp-transport mcp-header config-invalid config-schema config-unused`
- **Std modules** (internal/lint/std/*.md, embedded by std.go). Module name is `std/<file>`; reported path is `henia:std/<file>.md`.

  | Module | Rules (stage) | Params / data |
  |---|---|---|
  | `std/duplicates` | `duplicate-skill`, `duplicate-content` (source) | `min-words=12` |
  | `std/metadata` | `metadata` (4 clauses; clause 1 is error), `stale-review`, `invalid-markup` (error) (source) | `max-age-days=180` |
  | `std/references` | `broken-link` (problem clause is error), `missing-reference`, `outdated-reference` (rendered); define `reference` | data `outdated: {}`; tables `sigils` and `builtin` injected (module.go:293-294) |
  | `std/similarity` | `similar-content` (jaccard and containment clauses), `semantic-content` (cosine, semantic) (source); define `paragraph-at` | `min-words=12`, `similarity=0`, `containment=0`, `threshold=0` |
  | `std/slots` | `invalid-slot` (source); `unused-slot`, `unprovided-slot`, `unknown-slot`, `missing-section` (rendered) | none |
  | `std/structure` | `large-skill` (source); `large-head`, `duplicate-heading` (rendered) | `max-lines=500`, `max-head-lines=150` |

- **Config-check messages** (config.go:81-119):
  - `MCP server %s sets neither command nor url`
  - `… sets both command and url`
  - `… sets headers without url`
  - `… header %s references a variable as neither $NAME nor Bearer $NAME`
  - `… uses Bearer $NAME outside Authorization`
  - `profile <p> reads no <input>` (config-unused)
  - config-schema carries the warning text; config-invalid carries the error text.

### 2.8 Compile-time validation (compile.go:23-74, module.go)
| Case | Error text |
|---|---|
| Unknown `[lint.config]` rule | `lint.config.%s: no lint rule %q; <suggest>` |
| Unknown disable id | `unknown lint rule %q; <suggest>` |
| Missing param | `lint rule %s uses $%s, which %s does not define under params` |
| Non-number param | `lint rule %s compares $%s as a number, but it is %q` |
| Bad frontmatter param type | `%s: param %s must be a number, string or boolean` |
| Config key with no param or data | `%s: %s has no param or data %q; <suggest>` |
| Param type mismatch | `%v is not text` / `%q is not a number` |
| Data shape mismatch | `%s.%s must be a list` / `a table` |
| Duplicate module name | `lint module %s is defined by %s and %s; rename one and import it where needed` |
| Duplicate rule id | `lint rule %s is defined in %s and %s; rule ids are unique, so disable one or rename it` |
| Missing import | `no lint module %q` |
| Self-import | `lint module %q imports itself` |
| HQ parse error | `<path>:<line>: <message>` |

- A module may give one id several clauses; they merge into one spec (module.go:232-236).
- **Run errors:**
  - `no skills, commands, agents or skill resources found` (compile.go:181)
  - `lint rule %s: %w`
  - `$%s has no value; set it in the module frontmatter or [lint.config]` (pattern/match.go:110)

### 2.9 `henia lint test` (cli/lint.go:98-129; compile.go:252-272; module.go:163-245, 463-502)
- **Examples** are `md` / `markdown` code blocks under a level-3 `Matches` or `Passes` heading whose parent section title is the rule id.
- **Fence-info overrides:** `key=value`, and `table.row=value` for data.
- Each example is written to a temp dir as `skills/example/SKILL.md` and evaluated at source.
- **Failure texts:**
  - `<module>:<line>: <rule> should report this example, but did not`
  - `<module>:<line>: <rule> should pass this example, but reported %d diagnostics`
- **Output:** each failure on stdout; then error `%d of %d lint examples failed` (exit 1), or `%d lint examples passed`.

### 2.10 Semantic model resolution (lint/semantic.go; similarity/hub.go)
- **Validation** (semantic.go:22-35):
  - `semantic.model and semantic.model_path are mutually exclusive`
  - `semantic.revision requires semantic.model`
  - `semantic.model %q is not a Hugging Face repo id (org/name)`
  - `semantic.model or semantic.model_path is required when semantic checks are enabled; name a Hugging Face repo id or a local Model2Vec model directory`
- **Repo id regex:** `^[A-Za-z0-9][\w.-]*/[A-Za-z0-9][\w.-]*$`, with no `..` (hub.go:13-20).
- **Hub cache:** `$HF_HUB_CACHE`, else `$HF_HOME/hub`, else `$XDG_CACHE_HOME/huggingface/hub`, else `~/.cache/huggingface/hub`.
- **Snapshot resolution:**
  - path: `models--org--name/refs/<revision|main>`, which holds a 40-hex hash, then `snapshots/<hash>`;
  - a 40-hex revision is used directly;
  - errors: `semantic model %s: invalid revision %q`, `semantic model %s@%s: %s holds no commit hash`, `` semantic model %s@%s is not in the Hugging Face cache: %s does not exist; run `hf download <repo>[ --revision r]` ``.
- **Local dir** needs `tokenizer.json`, `config.json`, `model.safetensors`. It is loaded via `aikit/embed`; errors are `load semantic model %q: %w` and `semantic model has no embedding dimensions` (similarity.go:93-102).
- **Layer merge** (config/config.go:587-611): `model_path` is env-expanded and resolved against the declaring layer's root. A later layer that sets `model` or `model_path` clears the earlier layers' `model`, `revision` and `model_path`.
- **Run behaviour:** a semantic rule with `enabled=false` silently yields nothing (module.go:296-299). A model load failure aborts lint with an error.

### 2.11 `henia lint` CLI
- **Usage:** `lint [paths...]`. Flags: `--format text|json` (default `text`), `--strict` bool, `--disable` string slice (comma-separated, merged into `Options.Disable`).
- **Format check:** `unknown lint format %q (use text or json)`.
- **No paths:** lint scans `skills`, `commands`, `agents`, or cfg artifact names (plus harness artifact names), at the project root and in `.henia`, plus harness `files` sources (cli/lint.go:226-251). If none exist: `no package contents to lint: no skills, commands or agents under the project or its .henia; pass the paths to lint`.
- **Text line:** `<path>[:<line>:<col>]: <severity> [<rule>] [<harness>: ]<message>`, then `  note: <n>` per note (cli/lint.go:64-81).
- **JSON:** an indented array. An empty result probably encodes as `null`, because the diagnostics slice is nil; inferred, not run.
- **Paths:** made project-relative, including `related`; the project prefix is stripped from notes (cli/lint.go:196-210).
- **Exit:** error `lint found %d diagnostic(s)`, counting all diagnostics, if any is `error` or `--strict` is set and any exist. Exit code 1.

---

## 3. Query (`henia query`, alias `q`; internal/cli/query.go)
- **Usage:** `query '<pattern>...'`, at most one positional (`MaximumNArgs(1)`).
- **No argument, or `--grammar`:** prints `henia.QueryGuide`, which is `docs/query.md` embedded (docs.go:6).
- **Parse:** `pattern.Read(src, sort...)`. A parse error prints `Explain`: `henia query: <msg>\n  <line>\n  <caret>\n[  hint]`, then `examples:` with two `henia query '` lines from the guide, then `henia query --grammar prints the language` (query.go:230-247).
- **Flags:**

  | Flag | Type | Notes |
  |---|---|---|
  | `--project` | string | runtimeFlags |
  | `--package` | string array | runtimeFlags |
  | `--harness` | string | runtimeFlags |
  | `--grammar` | bool | |
  | `--canonical` | bool | read as authored instead of rendered for the caller |
  | `--model` | string | Model2Vec dir or HF id |
  | `--text` | bool | |
  | `--json` | bool | |
  | `--count` | bool | |
  | `--sort` | string | `?var`, `@value` or `@capture.key`; leading `-` for descending |
  | `--limit` | int | 0 means unlimited |
  | `--path` | string array, repeatable | |

- **`--sort` error:** `--sort %s is neither ?var, @value nor @capture.key`, with hint (pattern/sort.go:22-41).
- **`--path`:**
  - Combined with `--project`, `--package`, `--harness` or `--canonical`: `henia query: --path replaces the library; drop --%s`.
  - A missing path: `henia query: <p>: <err>`.
  - Omitted named file: `henia query: <p>: omitted: <cause>`.
  - Hidden files and directories are skipped. `SKILL.md` gives kind `skill`. Colliding skill names get the directory path as ID (query.go:121-205).
- **Corpus problems** go to stderr as `henia: <problem>`.
- **Model resolution** (`modelDir`, query.go:209-221):
  - `--model` that is an existing directory, or is not a repo id, is used as a path.
  - Otherwise it resolves with `Snapshot(id, "")`, revision `main`.
  - Without `--model`, `cfg.Lint.Semantic.Dir()` is used, ignoring `enabled`. A config load error gives no model.
  - Semantic query with no model: `henia query: similar needs a local Model2Vec model; pass --model or set [lint.semantic] model or model_path` (pattern/match.go:24).
- **Output** (query.go:249-361):
  - `--count` prints the total, ignoring `--limit`.
  - Zero rows prints `henia query: no matches`, also in `--json` mode.
  - **Text rows:**
    - an optional vars line `?v=val  ?w=…`;
    - per cell `@name  ` + `address  L<a>[-<b>]  type  <first line ≤80 runes>`. Unnamed cells have no label. The address is `<skill ref>[/<path>][#<section id>]`, or the file path.
    - collected cells print `N node(s)` or `N match(es)`;
    - value cells print `v1, v2` or `-`;
    - `--text` appends the whole node text.
    - output stops at budget 28000. Then: `henia query: %d of %d rows shown; narrow the query, or use --limit or --count`. With `--limit` applied: `henia query: %d of %d rows shown`.
  - **JSON row shape:** an array of objects, one per row.
    - Key = capture name, or `"match"` for an unnamed capture.
    - Node: `{"address","type","attrs":{…},"lines":[start,end],"text"}`. `lines` and `text` are omitted for `skill` and `file` nodes.
    - Several nodes give an array of nodes; no node gives `null`.
    - Value captures give a number (if `cell.Number` and finite) or a string. Several values, or a collected capture, give an array; none gives `null`.
    - Each variable (`Vars` key not starting with `@`) becomes `"?name": value`.
- **Exit:** every error path above returns nil, so exit 0. Only cobra argument errors exit 1.

---

## 4. CLI surface (cobra; internal/cli/root.go)
- **Root:** `henia`, `SilenceUsage: true`, `SilenceErrors` unset. Errors print `Error: <msg>` to stderr, and `main` exits 1 (cmd/henia/main.go:16-18).
- **Root flags:** persistent `--config string` (default `"henia.toml"`). `--version` comes from cobra, with `rootCmd.Version` set at build time via `-X main.version` (default `dev`).
- **Commands** (root.go:24): build, lint (+ `lint test`), slots, ls, show, context, preload, query/q, add, rm, sync, update, install, fmt. The only alias is `q`.
- **runtimeFlags** on ls, show, context, preload, query, slots (runtime.go:41-45):
  - `--project` string; default is the git toplevel, else the working directory (`projectRoot`, slots.go:184-191);
  - `--package` string array;
  - `--harness` string.

| Command | Args | Flags | Output, stream, exit |
|---|---|---|---|
| `build [source-directory]` | ≤1 | `--clean` bool; `-o/--output` (default `.henia/build`; `[build].output` wins unless the flag is set); `--harness` string slice | `Built %d artifact(s) in %s` to stdout; `Warning: %s` to stderr; errors exit 1. Error texts: `source: %w`, `source must be a directory containing skills, commands or agents`, `no harnesses configured`, `unknown harness %q`, `no artifacts found for selected harnesses` (cli/build.go) |
| `lint [paths...]` | any | `--format`, `--strict`, `--disable` | §2.11 |
| `lint test` | none | (uses root `--config`) | §2.9 |
| `slots [slot...]` | any | `--check`, `--explain`, `--markdown`, `--inline`, `--json` (bools); `--skill` and `--key` (string arrays) | Errors exit 1: `--check takes no slots, --explain, --json, --markdown or --inline`, `--explain, --json, --markdown and --inline are exclusive`, `--check takes no --skill`, `--key needs --skill`, `slots found %d problem(s)`. No args and no flags prints nothing, exit 0. Rows `<slot>\t<tier>\thenia show <pkg>:<skill>[\t<value>]` (cli/slots.go:21-108). **Not** "always succeeds". |
| `ls` | none | `--json` | Text `<ref>\t<tier>\t<description>`. JSON is the indented `[]Entry`: `{id ("pkg:name"), name, package, tier, path, description, digest, sections:[{anchor,title,level,start,end}]}` (library.go:94-106, markup/sections.go:9-15). Digest and sections are filled only with `--json` (`Index`). |
| `show <skill>[.<module>…][#section]` | exactly 1 | `--head`, `--toc` (no exclusivity check; `--head` wins) | stdout; stale notice on stderr; always exit 0 (Long text: "always exits successfully so a skill preload never aborts", runtime.go:99) |
| `context <skill>` | exactly 1 | runtimeFlags | stdout; always exit 0 |
| `preload --skill <skill> -- <command>` | exactly 1 | `--skill` (required) | §1.10; exit 0 |
| `query`/`q` | ≤1 | §3 | exit 0 |
| `add <name>` | exactly 1 | `--repo`, `--host`, `--git`, `--path`, `--branch`, `--tag`, `--rev`, `--root`; `--skill` (string slice); `--transitive`, `--global`, `--no-sync` (bools) | packages.go:98-157; errors `--repo %s names the forge %s, not %s`, `--repo %s names the root %s; drop --root` |
| `rm <name>` | exactly 1 | `--global`, `--no-install` | |
| `sync` | none | `--global`, `--no-install` | `Synced %d package(s) into %s: …` or `Synced: no packages declared in %s` |
| `update` | none | `--global`, `--no-install` | same with `Updated` |
| `install` | none | `--harness` (string slice), `--force`, `--global` | `Installed %d file(s) for %s into %s[, removed %d]`; `henia: %s not installed: %v` to stderr; conflict error `%d file(s) in %s were not installed by henia or were edited since, among them %s; move them away or pass --force` (install.go) |
| `fmt [paths...]` | any | `--check` | `--check` lists files, then error `%d file(s) would change` (fmt.go) |

- **Commands that "always exit successfully so a skill preload never aborts"** (stated in their Long text): `show` (runtime.go:99), `context` (runtime.go:446-447), `preload` (runtime.go:243-244), `query` (query.go:46-47). `slots` is not one of them; it returns errors.
- **ensurePackages:** lint and build auto-sync missing declared packages, printing `Synced %d package(s): …` to stderr (packages.go:42-63).

### 4.1 `henia show` outcomes (runtime.go:129-207, 350-408)
| Case | Output |
|---|---|
| Address error | `henia: <err>`; err like `%s: the library serves skills, not %ss` (library/address.go:20) |
| Resolve error | `henia: no skill named …` / `henia: "…" is ambiguous; …` |
| Module error | `henia: <ref>.<mods>: <err>` |
| Rendering stopped | `henia: rendering <id> for "<harness>" stopped:\n<diagnostics>\n` |
| Rendering failed | `henia: rendering <id> for "<harness>" failed (<err>); canonical text follows\n\n<body>` |
| `--head` / `--toc` | (head: expanded static head) then `Read the sections of <name> as the task needs them:\n\n` + contents; resource list if disclosed; with `--head`, related skills. Contents and related are skipped if the head already places `henia show <name> --toc|--head` / `henia context <name>` preloads (`places`, runtime.go:225-232) |
| Contents line | `<2 spaces per depth>- <Title>: `henia show <name>#<anchor>`` (single-quoted unless `^[A-Za-z0-9._:/-]+$`; library/address.go:78-85) |
| Missing section | `henia: <name> has no section "<a>"` + contents |
| Over budget (28000) | `<name>#<a> exceeds the output budget; read its subsections:` / `<name> exceeds the output budget; read its sections:` + contents |
| Resources block | `\n## Resources\n\nRead one with `henia show <address>`:\n\n- `<addr>`[ (N files)][: desc]` |

- **Resource disclosure:** `[resources] disclosure` from the user/project file, overridden by skill frontmatter `henia.resources.disclosure` (runtime.go:339-348).
- **Resource reads** (`showResource`) do **not** run preloads.
- **Stale notice** (stderr, only with `--head`/`--toc` and a detected harness): `henia: the <harness> copy of <ref> was installed from an older revision of the skill; run henia install to update it`. It compares `build.Digest` (12-hex sha256) with the install record's `Revisions[name]` (runtime.go:116, 419-437).
- **Render cache:** `$XDG_CACHE_HOME/henia/render/<k[:2]>/<k>`, JSON `{Refs:[{Package,Name,ID,Resource?}], Digest, Body}` (runtime.go:548-617). Preload output is never cached.

### 4.2 `henia context` (runtime.go:439-494)
- For each distinct library skill referenced by the body (`reference.Skills`), excluding itself: `\nSkill <ref>: <description>\n` + contents.
- No references: `<ref> references no other library skills`.
- Over 28000 bytes: cut at the last newline + `henia: context truncated at the budget`.
- Resolve error: `henia: <err>`.
- **Doc/code mismatch:** docs/runtime.md:338-340 says context also prints the providers of the slots the skill applies. The code prints only referenced skills.

### 4.3 Caller harness detection (internal/caller/caller.go)
- **Precedence** (`Harness`, caller.go:14-39):
  1. the `--harness` flag;
  2. `HENIA_HARNESS`. For both 1 and 2, `none` becomes `""` (neutral).
  3. the nearest ancestor process whose first or second argv field, basename minus extension, is one of `claude`, `claude-code`→claude, `codex`, `pi`, `omp`, `opencode` (caller.go:12, 48-57);
  4. `AI_AGENT`'s prefix before `_`: mapped via the agent table, otherwise returned **verbatim**, so an unknown name becomes the harness;
  5. `CODEX_THREAD_ID` gives `codex`;
  6. `CLAUDECODE` gives `claude`;
  7. else `""`.
- **Ancestors** (caller.go:59-84): `ps -A -o pid=,ppid=,args=`, walked from the parent PID while pid > 1, at most 64 levels. A ps failure yields nil.
- **States:** neutral `""` vs a named harness string. There is no typed enum.
- **Effects of a detected harness:**
  - `renderer.harnessFor` uses `[harness.<name>]` from the entry's own package `henia.toml` only if that package configures it; otherwise rendering stays neutral (runtime.go:525-541).
  - Skills that harness projects and lets the model invoke are removed from `served`, so references to them keep the harness syntax and the rest render as `henia show` (runtime.go:564-571).
  - The harness enters the render-cache key.
  - The stale-install notice can fire.
  - The policy input `caller` is set.
  - `query` uses the harness skill-reference syntax (`renderer.reference`, runtime.go:755-764).
  - Used by show, context, preload, query, and slots (`--skill`, `--markdown`, `--inline`).

---

## 5. Relations
- **Preload, library and rendering:** `preload` needs `library.Resolve` and `declaresPreload`, which renders for each harness via `renderer` and `config.Harnesses`. Projection depends on harness profile `skill.preloads` and `allowed-tools`.
- **Preload, slots, show, context:** own commands resolve in-process through `resolver`. `slots --skill` finds applied slots by scanning preload `SlotsCommand`s in the rendered body (cli/slots.go:110-129).
- **Lint and slots:** lint uses `SlotSetup` and `Provided`, the same as `henia slots` (`slotSetup`, cli/slots.go:152-182). Slot facts added to the corpus carry `role` declare, provide or apply, plus `provided` and `found` (lint/slots.go).
- **Lint and query:** rules are `pattern` queries. `henia query` and lint share `pattern.Read` / `ReadModule`, `library.Corpus` and the semantic model resolution (`SemanticOptions.Dir`).
- **Lint config:** keys come from `config.Config.Lint` (`[lint]`), validated in `config.Load` (config.go:657).

## 6. Unknown / not determined
- Exact JSON for an empty lint result. `null` is inferred from the nil slice; I did not run it.
- Full `henia slots` row, explain and JSON shapes, and the `install`/`sync` internals; outside this focus.
- Whether a frontmatter-level preload declaration exists anywhere. I found none in alpha37.

