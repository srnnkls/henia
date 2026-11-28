use std::ffi::OsString;
use std::net::TcpListener;
use std::num::{NonZeroI32, NonZeroUsize};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{env, fs, process, thread};

use super::{helper, probe, run};
use crate::name::CommandLine;
use crate::preload::wire::PreloadToml;
use crate::preload::{Outcome, RunNote, RunResult, Sandbox, Settings};

/// Go's `TestMain`: run as `<test binary> __henia-preload-sandbox -- <command>`,
/// the test binary is the helper the landlock sandbox re-executes, as henia's
/// `main` is.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[expect(
    unsafe_code,
    reason = "a load-time constructor stands in for Go's TestMain, which libtest lacks"
)]
#[used]
#[cfg_attr(target_os = "linux", unsafe(link_section = ".init_array"))]
#[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__mod_init_func"))]
static HELPER_ENTRY: extern "C" fn() = {
    extern "C" fn entry() {
        helper(&env::args_os().collect::<Vec<OsString>>());
    }
    entry
};

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = env::temp_dir().join(format!("henia-sandbox-{name}-{}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("a scratch directory");
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn line(text: &str) -> CommandLine {
    text.parse()
        .unwrap_or_else(|error| panic!("{text:?} is a command line: {error}"))
}

fn settings(user: PreloadToml) -> Settings {
    Settings::from_layers(Some(user), None)
        .unwrap_or_else(|error| panic!("the preload settings load: {error}"))
}

/// henia-go's `unsandboxed` runner with `Timeout, Output = 200ms, 10`.
fn limited() -> Settings {
    unsandboxed("200ms")
}

/// The `limited` output budget with a timeout no loaded machine reaches.
fn budgeted() -> Settings {
    unsandboxed("10s")
}

fn unsandboxed(timeout: &str) -> Settings {
    settings(PreloadToml {
        timeout: Some(timeout.into()),
        output: Some(10),
        unsandboxed: Some("run".into()),
        ..PreloadToml::default()
    })
}

fn ran(command: &str, dir: &Path, settings: &Settings, sandbox: Option<Sandbox>) -> RunResult {
    match run(&line(command), dir, settings, sandbox) {
        Ok(result) => result,
        Err(outcome) => panic!("{command:?} did not run: {outcome:?}"),
    }
}

fn text(result: &RunResult) -> String {
    String::from_utf8_lossy(&result.output).into_owned()
}

#[test]
fn run_limits() {
    let scratch = Scratch::new("limits");

    let start = Instant::now();
    let timed_out = ran(
        "echo started; sleep 10",
        &scratch.0,
        &unsandboxed("1s"),
        None,
    );
    let elapsed = start.elapsed();
    assert_eq!(text(&timed_out), "started\n", "timeout output");
    assert_eq!(
        timed_out.notes,
        [RunNote::TimedOut(Duration::from_secs(1))],
        "timeout notes"
    );
    assert!(elapsed < Duration::from_secs(5), "timeout took {elapsed:?}");

    let budget = budgeted();
    let cut = ran("printf 0123456789abcdef", &scratch.0, &budget, None);
    assert_eq!(text(&cut), "0123456789", "budget output");
    let ten = NonZeroUsize::new(10).expect("10 is not zero");
    assert_eq!(cut.notes, [RunNote::Truncated(ten)], "budget notes");

    let failed = ran("echo out; echo err >&2; exit 4", &scratch.0, &budget, None);
    assert_eq!(text(&failed), "out\nerr\n", "failure output");
    let four = NonZeroI32::new(4).expect("4 is not zero");
    assert_eq!(failed.notes, [RunNote::Exit(four)], "failure notes");
}

#[test]
fn timeout_kills_the_process_group() {
    let scratch = Scratch::new("group");
    let late = scratch.0.join("late.txt");
    let result = ran(
        "(sleep 1; echo late > late.txt) & echo started; wait",
        &scratch.0,
        &limited(),
        None,
    );
    assert_eq!(
        result.notes,
        [RunNote::TimedOut(Duration::from_millis(200))],
        "{:?}",
        text(&result)
    );
    thread::sleep(Duration::from_millis(1500));
    assert!(
        !late.exists(),
        "the backgrounded subshell outlived the timeout and wrote {}",
        late.display()
    );
}

#[test]
fn run_sandbox() {
    let scratch = Scratch::new("sandbox");
    let defaults = settings(PreloadToml::default());

    let refused = run(&line("echo hi > ran.txt"), &scratch.0, &defaults, None);
    assert!(
        matches!(refused, Err(Outcome::Unsandboxable)),
        "unsandboxed default: {refused:?}"
    );
    assert!(
        !scratch.0.join("ran.txt").exists(),
        "the command ran without a sandbox"
    );

    // henia-go skips the rest where no sandbox is available.
    let Some(sandbox) = probe() else { return };
    let got = ran(
        r#"awk 'BEGIN { print "x" > "written.txt" }'; echo after"#,
        &scratch.0,
        &defaults,
        Some(sandbox),
    );
    assert!(
        !scratch.0.join("written.txt").exists(),
        "{sandbox:?} let a write through: {:?}",
        text(&got)
    );
    assert!(
        text(&got).contains("after"),
        "the command did not run under {sandbox:?}: {:?}",
        text(&got)
    );
}

#[test]
fn sandbox_leaves_reads_network_and_dev_null_open() {
    let Some(sandbox) = probe() else { return };
    let scratch = Scratch::new("open");
    let defaults = settings(PreloadToml::default());
    fs::write(scratch.0.join("read.txt"), "readable\n").expect("the read fixture");
    let listener = TcpListener::bind("127.0.0.1:0").expect("a local listener");
    let port = listener
        .local_addr()
        .expect("the listener's address")
        .port();

    let mut wrong = Vec::new();
    for (command, want) in [
        ("cat read.txt && ls".to_owned(), "readable\nread.txt\n"),
        (
            format!("exec 3<>/dev/tcp/127.0.0.1/{port} && echo connected"),
            "connected\n",
        ),
        ("echo x > /dev/null && echo written".to_owned(), "written\n"),
    ] {
        let got = ran(&command, &scratch.0, &defaults, Some(sandbox));
        if text(&got) != want || !got.notes.is_empty() {
            wrong.push(format!(
                "{command:?} under {sandbox:?}: got {:?} with {:?}, want {want:?}",
                text(&got),
                got.notes
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[cfg(target_os = "macos")]
#[test]
fn probe_selects_seatbelt_on_macos() {
    assert_eq!(probe(), Some(Sandbox::Seatbelt));
}

/// Reads the kernel's LSM list, so it presumes no seccomp filter denies
/// landlock to a kernel that lists it.
#[cfg(target_os = "linux")]
#[test]
fn probe_selects_landlock_exactly_where_the_kernel_enables_it() {
    let Ok(lsm) = fs::read_to_string("/sys/kernel/security/lsm") else {
        return;
    };
    let enabled = lsm.trim().split(',').any(|module| module == "landlock");
    let selected = probe();
    assert_eq!(
        selected == Some(Sandbox::Landlock),
        enabled,
        "selected {selected:?} with LSMs {lsm:?}"
    );
}

#[test]
fn helper_without_a_command_exits_126() {
    let want = if cfg!(target_os = "linux") {
        "henia: preload sandbox: no command\n"
    } else {
        "henia: preload sandbox: the sandbox helper runs only on Linux\n"
    };
    let me = env::current_exe().expect("the test binary");
    let out = process::Command::new(me)
        .args(["__henia-preload-sandbox", "--"])
        .stdin(process::Stdio::null())
        .output()
        .expect("the helper runs");
    assert_eq!(
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).as_ref()
        ),
        (Some(126), want)
    );
}
