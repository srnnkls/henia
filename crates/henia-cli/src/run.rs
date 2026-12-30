//! `henia run`: launches a harness in the project, without the user's global
//! setup of it when the project is isolated. `henia env` prints the variables
//! that do so for a shell.

mod claude;
mod codex;
mod copilot;
mod gemini;
mod home;
mod omp;
mod opencode;
mod pi;

use std::ffi::OsString;
use std::io::Write as _;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use henia::config::Isolation;
use henia::name::HarnessName;

use crate::exit::Ended;
use crate::failure::{Failure, io_message};
use crate::load::Context;

/// Silences the warning about global hooks when set and not empty.
const NO_HOOKS_WARNING: &str = "HENIA_NO_HOOKS_WARNING";

#[derive(Debug, clap::Args)]
pub(crate) struct Args {
    /// Harness to launch: claude, codex, pi, omp, opencode, gemini, cursor or github
    harness: HarnessName,
    /// The harness's own arguments; put `--` before them
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    args: Vec<OsString>,
}

#[derive(Debug, clap::Args)]
pub(crate) struct EnvArgs {
    /// Harness to isolate: omp, opencode, gemini or github
    harness: HarnessName,
}

/// What an isolated launch adds and gives up.
struct Launch {
    args: Vec<OsString>,
    /// The variables it sets, or removes.
    vars: Vec<(&'static str, Option<PathBuf>)>,
    /// The user's hooks that do not run, by where they are declared.
    hooks: Vec<String>,
}

impl Launch {
    /// Every variable the harness gets, or loses, by name. An isolated harness
    /// may launch another, which still has to find the user's own directory,
    /// so each comes with the user's own value.
    fn environment(&self) -> Vec<(String, Option<OsString>)> {
        self.vars
            .iter()
            .flat_map(|(name, value)| {
                [
                    (home::user_var(name), Some(home::original(name))),
                    (
                        (*name).to_owned(),
                        value.as_ref().map(|value| value.clone().into_os_string()),
                    ),
                ]
            })
            .collect()
    }
}

pub(crate) fn run(args: &Args, config: Option<&Path>) -> Result<Ended, Failure> {
    let harness = args.harness.as_str();
    let program = program(harness)
        .ok_or_else(|| Failure::new(format!("unknown harness {harness:?}: nothing to launch")))?;
    let launch = match isolating(&args.harness, config)? {
        Some(context) => {
            let launch = isolated(&context, harness, &args.args)?;
            warn(harness, &launch.hooks);
            launch
        }
        None => Launch {
            args: args.args.clone(),
            vars: Vec::new(),
            hooks: Vec::new(),
        },
    };
    Err(replaced_by(program, &launch))
}

/// `henia env`: the variables of a harness that needs nothing else.
pub(crate) fn env(args: &EnvArgs, config: Option<&Path>) -> Result<Ended, Failure> {
    let harness = args.harness.as_str();
    if program(harness).is_none() {
        return Err(Failure::new(format!(
            "unknown harness {harness:?}: nothing to isolate"
        )));
    }
    let Some(context) = isolating(&args.harness, config)? else {
        return Ok(Ended::Done);
    };
    if matches!(harness, "claude" | "codex" | "pi") {
        return Err(Failure::new(format!(
            "variables alone do not isolate {harness}; start it with `henia run {harness}`"
        )));
    }
    let launch = isolated(&context, harness, &[])?;
    warn(harness, &launch.hooks);
    std::io::stdout()
        .write_all(&script(&launch.environment()))
        .map_err(|error| Failure::new(io_message(&error)))?;
    Ok(Ended::Done)
}

/// The project to isolate `harness` from, none when the project is not
/// isolated or opts the harness out.
fn isolating(harness: &HarnessName, config: Option<&Path>) -> Result<Option<Context>, Failure> {
    let context = Context::new(None)?;
    let path = match config {
        Some(path) => path.to_owned(),
        None => context.config_path()?,
    };
    let context = context.configured_by(&path);
    let loaded = context.config(&path, config.is_some(), &[])?;
    let opted_out = loaded
        .config
        .harnesses()
        .tables()
        .get(harness)
        .is_some_and(|table| table.isolation == Some(false));
    Ok(match context.isolation() {
        Isolation::Isolated if !opted_out => Some(context),
        Isolation::Isolated | Isolation::Shared => None,
    })
}

/// The POSIX shell commands that apply `environment`.
fn script(environment: &[(String, Option<OsString>)]) -> Vec<u8> {
    let mut script = Vec::new();
    for (name, value) in environment {
        match value {
            Some(value) => {
                script.extend(format!("export {name}='").into_bytes());
                for byte in value.as_bytes() {
                    match byte {
                        b'\'' => script.extend(br"'\''"),
                        _ => script.push(*byte),
                    }
                }
                script.extend(b"'\n");
            }
            None => script.extend(format!("unset {name}\n").into_bytes()),
        }
    }
    script
}

/// The executable of `harness`.
fn program(harness: &str) -> Option<&'static str> {
    Some(match harness {
        "claude" => "claude",
        "codex" => "codex",
        "pi" => "pi",
        "omp" => "omp",
        "opencode" => "opencode",
        "gemini" => "gemini",
        "cursor" => "cursor-agent",
        "github" => "copilot",
        _ => return None,
    })
}

fn isolated(context: &Context, harness: &str, args: &[OsString]) -> Result<Launch, Failure> {
    match harness {
        "claude" => claude::isolated(context, args),
        "codex" => codex::isolated(context, args),
        "pi" => pi::isolated(context, args),
        "omp" => omp::isolated(context, args),
        "opencode" => opencode::isolated(context, args),
        "gemini" => gemini::isolated(context, args),
        "github" => copilot::isolated(context, args),
        _ => Err(Failure::new(format!(
            "henia cannot isolate {harness}; `isolation = false` under [harness.{harness}] launches it with its global setup"
        ))),
    }
}

/// Warns that the user's `hooks`, guards among them, do not run.
fn warn(harness: &str, hooks: &[String]) {
    let silenced = std::env::var_os(NO_HOOKS_WARNING).is_some_and(|value| !value.is_empty());
    if hooks.is_empty() || silenced {
        return;
    }
    eprintln!(
        "Warning: this project is isolated, so your global {harness} hooks do not run: {}; set {NO_HOOKS_WARNING}=1 to hide this",
        hooks.join(", ")
    );
}

/// Replaces this process with `program`, which keeps the terminal, signals
/// and exit status; returns only why it could not.
fn replaced_by(program: &str, launch: &Launch) -> Failure {
    use std::os::unix::process::CommandExt as _;

    let mut command = Command::new(program);
    command.args(&launch.args);
    for (name, value) in launch.environment() {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
    let error = command.exec();
    Failure::new(format!("launch {program}: {}", io_message(&error)))
}
