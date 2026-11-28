//! The preload policy command: JSON on stdin, its answer on stdout.

use std::io::{Read, Write};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use super::HostError;
use crate::name::NonEmpty;

const POLL: Duration = Duration::from_millis(10);

pub(super) fn run(
    cwd: &Path,
    argv: &NonEmpty<String>,
    request: &[u8],
    timeout: Duration,
) -> Result<Vec<u8>, HostError> {
    let program = argv.first().clone();
    let deadline = Instant::now() + timeout;
    // std resolves a relative program under `current_dir` per platform.
    let path = if program.contains('/') {
        cwd.join(&program)
    } else {
        program.clone().into()
    };
    let mut child = Command::new(path)
        .args(&argv.as_slice()[1..])
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(|source| HostError::Spawn {
            program: program.clone(),
            source,
        })?;
    if let Some(mut stdin) = child.stdin.take() {
        let request = request.to_vec();
        thread::spawn(move || stdin.write_all(&request));
    }
    let (sender, received) = mpsc::channel();
    drain(child.stdout.take(), Pipe::Out, sender.clone());
    drain(child.stderr.take(), Pipe::Err, sender);
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let mut open = 2;
    let status = loop {
        let now = Instant::now();
        if now >= deadline {
            kill_group(&mut child);
            return Err(HostError::TimedOut {
                program,
                after: timeout,
            });
        }
        if open > 0 {
            match received.recv_timeout(deadline - now) {
                Ok((Pipe::Out, bytes)) => (stdout, open) = (bytes, open - 1),
                Ok((Pipe::Err, bytes)) => (stderr, open) = (bytes, open - 1),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => open = 0,
            }
        } else if let Some(status) = child.try_wait().map_err(|source| HostError::Spawn {
            program: program.clone(),
            source,
        })? {
            break status;
        } else {
            thread::sleep(POLL.min(deadline - now));
        }
    };
    if status.success() {
        return Ok(stdout);
    }
    Err(HostError::Status {
        program,
        status: exit(status),
        stderr: String::from_utf8_lossy(&stderr).trim().to_owned(),
    })
}

enum Pipe {
    Out,
    Err,
}

fn drain(
    pipe: Option<impl Read + Send + 'static>,
    which: Pipe,
    sender: mpsc::Sender<(Pipe, Vec<u8>)>,
) {
    let Some(mut pipe) = pipe else {
        let _ = sender.send((which, Vec::new()));
        return;
    };
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        let _ = sender.send((which, bytes));
    });
}

/// Kills the child's process group while the child is unreaped, so its
/// group id cannot have been reused.
fn kill_group(child: &mut Child) {
    let _ = Command::new("kill")
        .args(["-s", "KILL", "--", &format!("-{}", child.id())])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = child.kill();
    let _ = child.wait();
}

/// Go's `ExitError` text.
fn exit(status: ExitStatus) -> String {
    match (status.code(), status.signal()) {
        (Some(code), _) => format!("exit status {code}"),
        (None, Some(signal)) => format!("signal: {signal}"),
        (None, None) => status.to_string(),
    }
}
