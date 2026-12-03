//! Preload sandbox spike (HRS-035): henia-go's `internal/preload` sandbox cases
//! run against seatbelt on macOS and the landlock crate or bwrap on Linux.
//!
//! Usage: `preload-sandbox-spike seatbelt|landlock|bwrap|none`, naming the
//! sandbox the platform must select. Exits 1 when any case fails.

use std::env;
use std::fs;
use std::io::{self, Read};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

const HELPER: &str = "__henia-preload-sandbox";

const UNSANDBOXABLE: &str = "henia: not run: no write sandbox is available here; \
    set [preload] unsandboxed = \"run\" in the user henia.toml to run preloads without one";

#[cfg(target_os = "macos")]
const SEATBELT: &str = "(version 1)
(allow default)
(deny file-write*)
(allow file-write* (literal \"/dev/null\"))";

struct Sandbox {
    name: &'static str,
    prefix: Vec<String>,
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    if args.get(1).map(String::as_str) == Some(HELPER) {
        let command = match args.get(2).map(String::as_str) {
            Some("--") => &args[3..],
            _ => &args[2..],
        };
        eprintln!("henia: preload sandbox: {}", exec_sandboxed(command));
        return ExitCode::from(126);
    }
    let Some(expected) = args.get(1) else {
        eprintln!("usage: preload-sandbox-spike seatbelt|landlock|bwrap|none");
        return ExitCode::from(2);
    };
    let sandbox = probe();
    println!(
        "platform: {} {}, kernel {}, sandbox: {}",
        env::consts::OS,
        env::consts::ARCH,
        kernel(),
        sandbox.as_ref().map_or("none", |s| s.name)
    );
    let mut failed = false;
    for (name, result) in cases(expected, sandbox.as_ref()) {
        match result {
            Ok(()) => println!("ok   {name}"),
            Err(detail) => {
                failed = true;
                println!("FAIL {name}: {detail}");
            }
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

type Case = (&'static str, Result<(), String>);

fn cases(expected: &str, sandbox: Option<&Sandbox>) -> Vec<Case> {
    let selected = sandbox.map_or("none", |s| s.name);
    let mut cases = vec![(
        "probe selects the platform's sandbox",
        check(
            selected == expected,
            format!("selected {selected}, want {expected}"),
        ),
    )];
    if let Some(sandbox) = sandbox {
        cases.extend([
            (
                "TestRunSandbox: a write is denied and the command runs on",
                write_denied(sandbox),
            ),
            ("runtime.md: reads stay open", reads_open(sandbox)),
            ("runtime.md: network stays open", network_open(sandbox)),
            ("/dev/null stays writable", dev_null_writable(sandbox)),
        ]);
    }
    cases.extend([
        (
            "TestRunSandbox: without a sandbox nothing runs",
            unsandboxed_refused(),
        ),
        (
            "RunSandboxHelper: no command exits 126",
            helper_without_command(),
        ),
    ]);
    if cfg!(target_os = "linux") && expected != "landlock" {
        cases.push((
            "landlock helper fails closed without landlock",
            helper_fails_closed(),
        ));
    }
    cases
}

fn check(ok: bool, detail: String) -> Result<(), String> {
    if ok { Ok(()) } else { Err(detail) }
}

fn write_denied(sandbox: &Sandbox) -> Result<(), String> {
    in_scratch("write", |dir| {
        let got = run(
            r#"awk 'BEGIN { print "x" > "written.txt" }'; echo after"#,
            dir,
            Some(sandbox),
        );
        if dir.join("written.txt").exists() {
            return Err(format!("sandbox let a write through: {got:?}"));
        }
        check(
            got.contains("after"),
            format!("command did not run: {got:?}"),
        )
    })
}

fn reads_open(sandbox: &Sandbox) -> Result<(), String> {
    in_scratch("read", |dir| {
        fs::write(dir.join("read.txt"), "readable\n").map_err(|e| e.to_string())?;
        let got = run("cat read.txt && ls", dir, Some(sandbox));
        check(got == "readable\nread.txt\n", format!("got {got:?}"))
    })
}

fn network_open(sandbox: &Sandbox) -> Result<(), String> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    in_scratch("network", |dir| {
        let got = run(
            &format!("exec 3<>/dev/tcp/127.0.0.1/{port} && echo connected"),
            dir,
            Some(sandbox),
        );
        check(got == "connected\n", format!("got {got:?}"))
    })
}

fn dev_null_writable(sandbox: &Sandbox) -> Result<(), String> {
    in_scratch("devnull", |dir| {
        let got = run("echo x > /dev/null && echo written", dir, Some(sandbox));
        check(got == "written\n", format!("got {got:?}"))
    })
}

fn unsandboxed_refused() -> Result<(), String> {
    in_scratch("unsandboxed", |dir| {
        let got = run("echo hi", dir, None);
        check(
            got.starts_with("henia: not run: no write sandbox"),
            format!("got {got:?}"),
        )
    })
}

fn helper_without_command() -> Result<(), String> {
    let want = if cfg!(target_os = "linux") {
        "henia: preload sandbox: no command\n"
    } else {
        "henia: preload sandbox: the sandbox helper runs only on Linux\n"
    };
    let (code, stderr) = helper(&[])?;
    check(
        code == Some(126) && stderr == want,
        format!("exit {code:?}, stderr {stderr:?}"),
    )
}

fn helper_fails_closed() -> Result<(), String> {
    let (code, stderr) = helper(&["/bin/sh", "-c", "true"])?;
    check(
        code == Some(126) && stderr.starts_with("henia: preload sandbox: "),
        format!("exit {code:?}, stderr {stderr:?}"),
    )
}

fn helper(command: &[&str]) -> Result<(Option<i32>, String), String> {
    let me = env::current_exe().map_err(|e| e.to_string())?;
    let out = Command::new(me)
        .arg(HELPER)
        .arg("--")
        .args(command)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    Ok((
        out.status.code(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    ))
}

/// Runs a command as henia-go's `Runner.Run` does past its refusal checks.
fn run(command: &str, dir: &Path, sandbox: Option<&Sandbox>) -> String {
    let Some(sandbox) = sandbox else {
        return UNSANDBOXABLE.to_owned();
    };
    execute(&sandbox.prefix, command, dir).unwrap_or_else(|e| format!("henia: {e}"))
}

fn execute(prefix: &[String], command: &str, dir: &Path) -> io::Result<String> {
    let (mut reader, writer) = io::pipe()?;
    let mut child = {
        let mut cmd = Command::new(&prefix[0]);
        cmd.args(&prefix[1..])
            .args(["bash", "-c", command])
            .current_dir(dir)
            .stdin(Stdio::null())
            .stdout(writer.try_clone()?)
            .stderr(writer);
        cmd.spawn()?
    };
    let mut text = String::new();
    reader.read_to_string(&mut text)?;
    let status = child.wait()?;
    if let Some(code) = status.code().filter(|&code| code != 0) {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&format!("henia: exit status {code}"));
    }
    Ok(text)
}

fn in_scratch(name: &str, case: impl FnOnce(&Path) -> Result<(), String>) -> Result<(), String> {
    let dir: PathBuf = env::temp_dir().join(format!("preload-spike-{}-{name}", std::process::id()));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let result = case(&dir);
    let _ = fs::remove_dir_all(&dir);
    result
}

fn succeeds(cmd: &mut Command) -> bool {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn kernel() -> String {
    Command::new("uname")
        .arg("-r")
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .unwrap_or_default()
}

#[cfg(target_os = "macos")]
fn probe() -> Option<Sandbox> {
    succeeds(Command::new("sandbox-exec").args(["-p", SEATBELT, "/usr/bin/true"])).then(|| {
        Sandbox {
            name: "seatbelt",
            prefix: ["sandbox-exec", "-p", SEATBELT].map(String::from).to_vec(),
        }
    })
}

#[cfg(target_os = "linux")]
fn probe() -> Option<Sandbox> {
    if let Ok(me) = env::current_exe()
        && succeeds(Command::new(&me).args([HELPER, "--", "/bin/sh", "-c", "true"]))
    {
        return Some(Sandbox {
            name: "landlock",
            prefix: vec![
                me.to_string_lossy().into_owned(),
                HELPER.into(),
                "--".into(),
            ],
        });
    }
    let bwrap = [
        "--ro-bind",
        "/",
        "/",
        "--dev",
        "/dev",
        "--proc",
        "/proc",
        "--die-with-parent",
    ];
    succeeds(
        Command::new("bwrap")
            .args(bwrap)
            .args(["--chdir", "/", "--", "true"]),
    )
    .then(|| Sandbox {
        name: "bwrap",
        prefix: std::iter::once("bwrap")
            .chain(bwrap)
            .chain(["--"])
            .map(String::from)
            .collect(),
    })
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn probe() -> Option<Sandbox> {
    None
}

/// Restricts this process to read-only files except `/dev/null`, then execs
/// `command`; returns only on failure.
#[cfg(target_os = "linux")]
fn exec_sandboxed(command: &[String]) -> String {
    use landlock::{
        ABI, Access, AccessFs, RestrictionStatus, Ruleset, RulesetAttr, RulesetCreatedAttr,
        RulesetError, RulesetStatus, path_beneath_rules,
    };
    use std::os::unix::process::CommandExt;

    fn restrict() -> Result<RestrictionStatus, RulesetError> {
        let abi = ABI::V5;
        Ruleset::default()
            .handle_access(AccessFs::from_all(abi))?
            .create()?
            .add_rules(path_beneath_rules(["/"], AccessFs::from_read(abi)))?
            .add_rules(path_beneath_rules(["/dev/null"], AccessFs::from_all(abi)))?
            .restrict_self()
    }

    let Some((program, args)) = command.split_first() else {
        return "no command".to_owned();
    };
    match restrict() {
        Err(e) => e.to_string(),
        Ok(status) if status.ruleset == RulesetStatus::NotEnforced => {
            format!("landlock is not enforced: {:?}", status.landlock)
        }
        Ok(_) => Command::new(program).args(args).exec().to_string(),
    }
}

#[cfg(not(target_os = "linux"))]
fn exec_sandboxed(_: &[String]) -> String {
    "the sandbox helper runs only on Linux".to_owned()
}
