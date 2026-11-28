//! Running a checked preload command: the platform's write sandbox, the
//! command's process group, its time limit and its output budget.

use std::ffi::OsString;
use std::io::{self, Read};
use std::num::NonZeroI32;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};
use std::{env, iter, process, thread};

use super::{Outcome, RunNote, RunResult, Sandbox, Settings, Unsandboxed};
use crate::host::phora::on_path;
use crate::name::CommandLine;

/// The first argument that makes henia the landlock sandbox helper.
const HELPER: &str = "__henia-preload-sandbox";

const SEATBELT: &str = r#"(version 1)
(allow default)
(deny file-write*)
(allow file-write* (literal "/dev/null"))"#;

const BWRAP: [&str; 8] = [
    "--ro-bind",
    "/",
    "/",
    "--dev",
    "/dev",
    "--proc",
    "/proc",
    "--die-with-parent",
];

/// How long output may keep arriving after the command exits or is killed.
const WAIT_DELAY: Duration = Duration::from_secs(1);

const POLL: Duration = Duration::from_millis(10);

/// The sandbox this platform offers: seatbelt.
#[cfg(target_os = "macos")]
#[must_use]
pub fn probe() -> Option<Sandbox> {
    succeeds(Command::new("sandbox-exec").args(["-p", SEATBELT, "/usr/bin/true"]))
        .then_some(Sandbox::Seatbelt)
}

/// The sandbox this platform offers: landlock when the sandbox helper can
/// restrict itself, else bubblewrap.
#[cfg(target_os = "linux")]
#[must_use]
pub fn probe() -> Option<Sandbox> {
    if env::current_exe()
        .is_ok_and(|me| succeeds(Command::new(me).args([HELPER, "--", "/bin/sh", "-c", "true"])))
    {
        return Some(Sandbox::Landlock);
    }
    succeeds(
        Command::new("bwrap")
            .args(BWRAP)
            .args(["--chdir", "/", "--", "true"]),
    )
    .then_some(Sandbox::Bwrap)
}

/// The sandbox this platform offers: none.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
#[must_use]
pub fn probe() -> Option<Sandbox> {
    None
}

fn succeeds(command: &mut Command) -> bool {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Runs a checked command with bash in `dir` under `sandbox`, or without one
/// where the user's settings allow it, in its own process group within the
/// settings' timeout; stdout and stderr share the output budget.
///
/// # Errors
///
/// [`Outcome::NoBash`] without bash on `PATH`, [`Outcome::Unsandboxable`]
/// without a sandbox while unsandboxed runs are off.
pub fn run(
    command: &CommandLine,
    dir: &Path,
    settings: &Settings,
    sandbox: Option<Sandbox>,
) -> Result<RunResult, Outcome> {
    let path: Vec<PathBuf> = env::var_os("PATH")
        .map(|path| env::split_paths(&path).collect())
        .unwrap_or_default();
    let bash = on_path(&path, "bash").ok_or(Outcome::NoBash)?;
    if sandbox.is_none() && settings.user.unsandboxed == Unsandboxed::Skip {
        return Err(Outcome::Unsandboxable);
    }
    let shell = [bash.into_os_string(), "-c".into(), command.as_str().into()];
    let ended = match sandbox.map(prefix).transpose() {
        Ok(prefix) => {
            let argv: Vec<OsString> = prefix.into_iter().flatten().chain(shell).collect();
            execute(&argv, dir, settings)
        }
        Err(error) => (Vec::new(), false, Ended::Failed(error.to_string())),
    };
    let (output, truncated, ended) = ended;
    let mut notes = Vec::new();
    if truncated {
        notes.push(RunNote::Truncated(settings.output));
    }
    match ended {
        Ended::TimedOut => notes.push(RunNote::TimedOut(settings.timeout())),
        Ended::Exited(status) => {
            notes.extend(NonZeroI32::new(status.code().unwrap_or(-1)).map(RunNote::Exit));
        }
        Ended::Failed(error) => notes.push(RunNote::Error(error)),
    }
    Ok(RunResult { output, notes })
}

fn prefix(sandbox: Sandbox) -> io::Result<Vec<OsString>> {
    Ok(match sandbox {
        Sandbox::Seatbelt => ["sandbox-exec", "-p", SEATBELT]
            .map(OsString::from)
            .to_vec(),
        Sandbox::Landlock => vec![env::current_exe()?.into(), HELPER.into(), "--".into()],
        Sandbox::Bwrap => iter::once("bwrap")
            .chain(BWRAP)
            .chain(["--"])
            .map(OsString::from)
            .collect(),
    })
}

enum Ended {
    Exited(ExitStatus),
    TimedOut,
    Failed(String),
}

/// The first `max` bytes written, and whether more were.
struct Budget {
    kept: Vec<u8>,
    max: usize,
    dropped: bool,
}

impl Budget {
    fn write(&mut self, chunk: &[u8]) {
        let keep = chunk.len().min(self.max.saturating_sub(self.kept.len()));
        self.kept.extend_from_slice(&chunk[..keep]);
        self.dropped |= keep < chunk.len();
    }
}

fn execute(argv: &[OsString], dir: &Path, settings: &Settings) -> (Vec<u8>, bool, Ended) {
    let deadline = Instant::now() + settings.timeout();
    let mut output = Budget {
        kept: Vec::new(),
        max: settings.output.get(),
        dropped: false,
    };
    let ended = match spawn(argv, dir) {
        Ok((child, chunks)) => supervise(child, &chunks, &mut output, deadline),
        Err(error) => Ended::Failed(format!("{}: {error}", Path::new(&argv[0]).display())),
    };
    (output.kept, output.dropped, ended)
}

fn spawn(argv: &[OsString], dir: &Path) -> io::Result<(Child, Receiver<Vec<u8>>)> {
    let (mut reader, writer) = io::pipe()?;
    let child = {
        let mut command = Command::new(&argv[0]);
        command
            .args(&argv[1..])
            .current_dir(dir)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .stdin(Stdio::null())
            .stdout(writer.try_clone()?)
            .stderr(writer)
            .process_group(0);
        if let Some(path) = search_path() {
            command.env("PATH", path);
        }
        command.spawn()?
    };
    let (sender, chunks) = mpsc::channel();
    thread::spawn(move || {
        let mut chunk = [0; 8192];
        while let Ok(read @ 1..) = reader.read(&mut chunk) {
            if sender.send(chunk[..read].to_vec()).is_err() {
                break;
            }
        }
    });
    Ok((child, chunks))
}

/// `PATH` with henia's own directory first.
fn search_path() -> Option<OsString> {
    let me = env::current_exe().ok()?;
    let mut path = me.parent()?.as_os_str().to_owned();
    path.push(":");
    path.push(env::var_os("PATH").unwrap_or_default());
    Some(path)
}

/// Waits for the child and its output until the deadline, then kills its
/// process group.
fn supervise(
    mut child: Child,
    chunks: &Receiver<Vec<u8>>,
    output: &mut Budget,
    deadline: Instant,
) -> Ended {
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(error) => {
                kill_group(&mut child);
                return Ended::Failed(error.to_string());
            }
        }
        let now = Instant::now();
        if now >= deadline {
            kill_group(&mut child);
            drain(chunks, output, now + WAIT_DELAY);
            return Ended::TimedOut;
        }
        let wait = POLL.min(deadline - now);
        match chunks.recv_timeout(wait) {
            Ok(chunk) => output.write(&chunk),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => thread::sleep(wait),
        }
    };
    let until = deadline.min(Instant::now() + WAIT_DELAY);
    if drain(chunks, output, until) {
        Ended::Exited(status)
    } else if until == deadline {
        Ended::TimedOut
    } else if status.success() {
        Ended::Failed("exec: WaitDelay expired before I/O complete".to_owned())
    } else {
        Ended::Exited(status)
    }
}

/// Collects output until the pipe closes, which it reports, or `until`.
fn drain(chunks: &Receiver<Vec<u8>>, output: &mut Budget, until: Instant) -> bool {
    loop {
        match chunks.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(chunk) => output.write(&chunk),
            Err(RecvTimeoutError::Timeout) => return false,
            Err(RecvTimeoutError::Disconnected) => return true,
        }
    }
}

/// Kills the child's process group while the child is unreaped, so its
/// group id cannot have been reused, then reaps the child.
#[expect(unsafe_code, reason = "std cannot signal a process group")]
pub(crate) fn kill_group(child: &mut Child) {
    if let Ok(group) = libc::pid_t::try_from(child.id()) {
        // SAFETY: kill takes no pointers and has no memory preconditions.
        unsafe { libc::kill(-group, libc::SIGKILL) };
    }
    let _ = child.wait();
}

/// Acts as the landlock sandbox helper when the process's `args` are
/// `<self> __henia-preload-sandbox [--] <command>`: restricts itself to
/// reading files, writing only `/dev/null`, and execs the command, exiting
/// 126 when it cannot. Returns for any other arguments.
pub fn helper(args: &[OsString]) {
    if args.get(1).is_none_or(|arg| arg != HELPER) {
        return;
    }
    let command = match &args[2..] {
        [dashes, command @ ..] if dashes == "--" => command,
        command => command,
    };
    eprintln!("henia: preload sandbox: {}", exec_sandboxed(command));
    process::exit(126);
}

/// Restricts this process to read-only files except `/dev/null`, then execs
/// `command`; returns why it could not.
#[cfg(target_os = "linux")]
fn exec_sandboxed(command: &[OsString]) -> String {
    use landlock::{
        ABI, Access, AccessFs, RestrictionStatus, Ruleset, RulesetAttr, RulesetCreatedAttr,
        RulesetError, RulesetStatus, path_beneath_rules,
    };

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
        Err(error) => error.to_string(),
        Ok(status) if status.ruleset == RulesetStatus::NotEnforced => {
            format!("landlock is not enforced: {:?}", status.landlock)
        }
        Ok(_) => Command::new(program).args(args).exec().to_string(),
    }
}

#[cfg(not(target_os = "linux"))]
fn exec_sandboxed(_: &[OsString]) -> String {
    "the sandbox helper runs only on Linux".to_owned()
}

#[cfg(test)]
mod tests;
