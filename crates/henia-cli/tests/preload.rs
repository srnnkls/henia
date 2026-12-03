//! `henia preload`, `show` with foreign preloads, and the sandbox helper
//! entry, against the built binary in a fresh project under isolated XDG
//! directories.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const MUTATION: &str = "gh api graphql -f query='mutation { addStar(input: {starrableId: \"R_1\"}) { clientMutationId } }'";
const GRAPHQL_QUERY: &str = "gh api graphql -f query='query { viewer { login } }'";

/// A scratch directory holding `home` (the XDG roots), `bin` (command
/// stubs first on `PATH`) and `project`.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("preload")
            .join(name);
        let _ = fs::remove_dir_all(&dir);
        for sub in ["home", "bin", "project"] {
            fs::create_dir_all(dir.join(sub)).unwrap_or_else(|err| panic!("{sub}: {err}"));
        }
        Self(fs::canonicalize(&dir).unwrap_or_else(|err| panic!("{}: {err}", dir.display())))
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.0.join(relative)
    }

    fn put(&self, relative: &str, text: &str) -> PathBuf {
        let path = self.path(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap_or_else(|err| panic!("{}: {err}", parent.display()));
        }
        fs::write(&path, text).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
        path
    }

    fn executable(&self, relative: &str, script: &str) {
        let path = self.put(relative, script);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
            .unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    }

    /// `henia args` in the project, with nothing of the caller's environment
    /// but `PATH`, behind `bin`, and no git checkout above the scratch.
    fn run(&self, args: &[&str]) -> Output {
        let home = self.path("home");
        let mut path = vec![self.path("bin")];
        path.extend(std::env::split_paths(
            &std::env::var_os("PATH").unwrap_or_default(),
        ));
        Command::new(env!("CARGO_BIN_EXE_henia"))
            .args(args)
            .current_dir(self.path("project"))
            .env_clear()
            .env(
                "PATH",
                std::env::join_paths(path).unwrap_or_else(|err| panic!("PATH: {err}")),
            )
            .env("HOME", &home)
            .env("XDG_DATA_HOME", home.join("data"))
            .env("XDG_STATE_HOME", home.join("state"))
            .env("XDG_CACHE_HOME", home.join("cache"))
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("HENIA_HARNESS", "none")
            .env("GIT_CEILING_DIRECTORIES", &self.0)
            .output()
            .unwrap_or_else(|err| panic!("henia {args:?} did not start: {err}"))
    }

    fn skill(&self, body: &str) {
        self.put(
            "project/.henia/skills/pre/SKILL.md",
            &format!("---\nname: pre\ndescription: Preloads.\n---\n\n# Pre\n\n{body}"),
        );
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// A preload's printed outcome: the command and what it delivered.
fn outcome(command: &str, delivered: &str) -> String {
    format!("```text\n$ {command}\n{delivered}```\n")
}

/// A011, AC-26: every delivered outcome exits 0; `--exit-code` exits 1 for
/// a blocked or failed preload and 0 for one that ran.
#[test]
fn preload_outcomes_exit_0_unless_exit_code() {
    let scratch = Scratch::new("exit-code");
    scratch.skill("Hi: !`echo hi`\n\nNo: !`false`\n");
    let missing = outcome(
        "date",
        "henia: blocked by henia/not-a-preload: no skill named \"missing\" in the library; henia ls lists them\n",
    );
    let cases: [(&[&str], String, i32); 5] = [
        (
            &["preload", "--skill", "missing", "--", "date"],
            missing.clone(),
            0,
        ),
        (
            &["preload", "--skill", "missing", "--exit-code", "--", "date"],
            missing,
            1,
        ),
        (
            &["preload", "--skill", "pre", "--", "false"],
            outcome("false", "henia: exit status 1\n"),
            0,
        ),
        (
            &["preload", "--skill", "pre", "--exit-code", "--", "false"],
            outcome("false", "henia: exit status 1\n"),
            1,
        ),
        (
            &["preload", "--skill", "pre", "--exit-code", "--", "echo hi"],
            outcome("echo hi", "hi\n"),
            0,
        ),
    ];
    for (args, printed, code) in cases {
        let output = scratch.run(args);
        assert_eq!(stdout(&output), printed, "henia {args:?}: stdout");
        assert_eq!(
            output.status.code(),
            Some(code),
            "henia {args:?}: exit; stderr: {}",
            stderr(&output)
        );
    }
}

/// AC-10: a GraphQL mutation through `gh api` is refused before anything
/// runs, while the declared GraphQL query reaches the `gh` stub.
#[test]
fn preload_refuses_a_graphql_mutation_before_running() {
    let scratch = Scratch::new("refusal");
    scratch.executable("bin/gh", "#!/bin/sh\necho \"gh ran: $*\"\n");
    scratch.skill(&format!(
        "Mutation: !`{MUTATION}`\n\nQuery: !`{GRAPHQL_QUERY}`\n"
    ));

    let refused = scratch.run(&["preload", "--skill", "pre", "--", MUTATION]);
    assert_eq!(
        stdout(&refused),
        outcome(
            MUTATION,
            "henia: blocked by henia/graphql: gh api graphql runs a mutation\n"
        )
    );
    assert_eq!(refused.status.code(), Some(0), "{}", stderr(&refused));

    let ran = scratch.run(&["preload", "--skill", "pre", "--", GRAPHQL_QUERY]);
    assert_eq!(
        stdout(&ran),
        outcome(
            GRAPHQL_QUERY,
            "gh ran: api graphql -f query=query { viewer { login } }\n"
        )
    );
}

/// AC-9: a skill script the refusal rules cannot see runs, but the sandbox
/// denies its write outside the project and the outcome prints the denial.
#[test]
fn preload_sandbox_denies_a_write_outside_the_project() {
    if cfg!(not(target_os = "macos")) && henia::preload::sandbox::probe().is_none() {
        return;
    }
    let scratch = Scratch::new("sandbox");
    let target = scratch.path("outside/written.txt");
    fs::create_dir_all(scratch.path("outside")).unwrap_or_else(|err| panic!("outside: {err}"));
    scratch.executable(
        "project/.henia/skills/pre/scripts/write",
        "#!/bin/sh\necho before\necho x > \"$1\"\necho after\n",
    );
    let command = format!("scripts/write {}", target.display());
    scratch.skill(&format!("Write: !`{command}`\n"));

    let output = scratch.run(&["preload", "--skill", "pre", "--", &command]);
    let printed = stdout(&output);
    assert!(!target.exists(), "the sandbox let the write through");
    let lines: Vec<&str> = printed.lines().collect();
    assert_eq!(lines.first().copied(), Some("```text"), "{printed}");
    assert_eq!(lines.get(1).copied(), Some(format!("$ {command}").as_str()));
    assert_eq!(
        lines.get(2).copied(),
        Some("before"),
        "the script ran:\n{printed}"
    );
    let denial = lines.get(3).copied().unwrap_or_default();
    assert!(
        denial.contains(&target.display().to_string())
            && [
                "Operation not permitted",
                "Permission denied",
                "Read-only file system"
            ]
            .iter()
            .any(|reason| denial.ends_with(reason)),
        "the outcome reports the denied write, got:\n{printed}"
    );
    assert_eq!(lines.get(4..), Some(&["after", "```"][..]), "{printed}");
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
}

/// `show` delivers foreign preloads through the preload driver, as
/// henia-go's show does: each echoed with its output in a text fence, a
/// list item's indented under it, a refused one with its refusal.
#[test]
fn show_runs_foreign_preloads() {
    let scratch = Scratch::new("show");
    scratch.executable("bin/gh", "#!/bin/sh\necho \"gh ran: $*\"\n");
    scratch.skill(&format!(
        "- Greeting: !`echo hello`\n\n```!\necho one\necho two\n```\n\nMutation: !`{MUTATION}`\n\nQuery: !`{GRAPHQL_QUERY}`\n"
    ));

    let output = scratch.run(&["show", "pre"]);
    assert_eq!(
        stdout(&output),
        format!(
            "# Pre\n\n- Greeting:\n  ```text\n  $ echo hello\n  hello\n  ```\n\n{}\nMutation:\n{}\nQuery:\n{}",
            outcome("echo one\n> echo two", "one\ntwo\n"),
            outcome(
                MUTATION,
                "henia: blocked by henia/graphql: gh api graphql runs a mutation\n"
            ),
            outcome(
                GRAPHQL_QUERY,
                "gh ran: api graphql -f query=query { viewer { login } }\n"
            ),
        )
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
}

/// The hidden sandbox helper entry runs before argument parsing: off Linux
/// it explains itself and exits 126; on Linux it runs the command under
/// landlock, or exits 126 with the reason it cannot.
#[test]
fn sandbox_helper_entry_precedes_argument_parsing() {
    let scratch = Scratch::new("helper");
    let output = scratch.run(&["__henia-preload-sandbox", "--", "/bin/sh", "-c", "exit 7"]);
    let code = output.status.code();
    if cfg!(target_os = "linux") && code == Some(7) {
        return;
    }
    let want = if cfg!(target_os = "linux") {
        "henia: preload sandbox: "
    } else {
        "henia: preload sandbox: the sandbox helper runs only on Linux\n"
    };
    let printed = stderr(&output);
    assert!(
        if cfg!(target_os = "linux") {
            printed.starts_with(want)
        } else {
            printed == want
        },
        "helper stderr: want {want:?}, got {printed:?}"
    );
    assert_eq!(code, Some(126), "helper exit");
}
