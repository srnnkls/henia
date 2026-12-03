use std::error::Error;
use std::fmt;
use std::num::{NonZeroI32, NonZeroUsize};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use henia::library::Miss;
use henia::lint::{LintOutcome, Severity};
use henia::name::SkillName;
use henia::preload::{Outcome, RunNote};

use crate::Cli;
use crate::exit::{self, Ended, FailOn, PreloadExit};
use crate::failure::Failure;

#[derive(Debug)]
struct Layer {
    message: &'static str,
    source: Option<Box<Layer>>,
}

impl fmt::Display for Layer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message)
    }
}

impl Error for Layer {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.source
            .as_deref()
            .map(|cause| cause as &(dyn Error + 'static))
    }
}

fn layers(messages: &[&'static str]) -> Layer {
    messages
        .iter()
        .rev()
        .fold(None, |source, message| {
            Some(Layer {
                message,
                source: source.map(Box::new),
            })
        })
        .unwrap_or_else(|| panic!("at least one layer"))
}

#[test]
fn failure_chain_prints_each_cause_once_outermost_first() {
    let error = layers(&["load config", "henia.toml", "expected a table"]);
    assert_eq!(
        Failure::chain(&error).to_string(),
        "load config: henia.toml: expected a table"
    );
    assert_eq!(
        Failure::chain(&layers(&["no skill named x"])).to_string(),
        "no skill named x"
    );
}

fn preload_status(outcome: Outcome, exit: PreloadExit) -> ExitCode {
    exit::code(&Ok(Ended::Preload { outcome, exit }))
}

fn ran(notes: Vec<RunNote>) -> Outcome {
    Outcome::Ran {
        output: Vec::new(),
        notes,
    }
}

fn missing_skill() -> Outcome {
    let name = "missing"
        .parse::<SkillName>()
        .unwrap_or_else(|err| panic!("skill name: {err}"));
    Outcome::MissingSkill(Miss::NoSkill { name })
}

#[test]
fn preload_exits_1_only_for_a_blocked_or_failed_outcome_under_exit_code() {
    let truncated = || ran(vec![RunNote::Truncated(NonZeroUsize::MIN)]);
    let exited = || ran(vec![RunNote::Exit(NonZeroI32::MIN)]);
    assert_eq!(
        preload_status(truncated(), PreloadExit::Outcome),
        ExitCode::SUCCESS
    );
    assert_eq!(
        preload_status(exited(), PreloadExit::Outcome),
        ExitCode::FAILURE
    );
    assert_eq!(
        preload_status(exited(), PreloadExit::Success),
        ExitCode::SUCCESS
    );
    assert_eq!(
        preload_status(missing_skill(), PreloadExit::Success),
        ExitCode::SUCCESS
    );
    assert_eq!(
        preload_status(missing_skill(), PreloadExit::Outcome),
        ExitCode::FAILURE
    );
}

#[test]
fn lint_fails_on_an_error_or_on_any_finding_when_strict() {
    let clean = Ok(Ended::Lint {
        outcome: LintOutcome::Clean,
        fail_on: FailOn::Findings,
    });
    assert_eq!(exit::code(&clean), ExitCode::SUCCESS);
    assert!(!FailOn::Errors.fails([Severity::Warning, Severity::Warning]));
    assert!(FailOn::Errors.fails([Severity::Warning, Severity::Error]));
    assert!(FailOn::Findings.fails([Severity::Warning]));
}

#[test]
fn a_check_with_problems_exits_1_and_a_failure_exits_2() {
    assert_eq!(exit::code(&Ok(Ended::CheckFailed)), ExitCode::FAILURE);
    assert_eq!(exit::code(&Ok(Ended::Done)), ExitCode::SUCCESS);
    assert_eq!(exit::code(&Err(Failure::new("no"))), ExitCode::from(2));
}

#[test]
fn an_omitted_config_is_unset_not_its_default() {
    let parse = |args: &[&str]| {
        Cli::try_parse_from(args).unwrap_or_else(|err| panic!("henia {args:?}: {err}"))
    };
    assert_eq!(parse(&["henia", "lint"]).config, None);
    assert_eq!(
        parse(&["henia", "lint", "--config", "henia.toml"]).config,
        Some(PathBuf::from("henia.toml"))
    );
}
