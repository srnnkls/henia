//! The exit table (AD-12): the status each command's outcome ends with.

use std::process::ExitCode;

use henia::lint::{Finding, LintOutcome, Severity};
use henia::preload::{Outcome, RunNote};
use henia::query::QueryOutcome;
use henia::runtime::{ContextShown, Shown};

use crate::failure::Failure;

/// What a command that ran to the end produced.
#[expect(
    dead_code,
    reason = "constructed by the commands ported in HRS-021 and HRS-022"
)]
pub(crate) enum Ended {
    Shown(Shown),
    Context(ContextShown),
    Preload {
        outcome: Outcome,
        exit: PreloadExit,
    },
    Query(QueryOutcome),
    Lint {
        outcome: LintOutcome,
        fail_on: FailOn,
    },
    /// A check that found files to rewrite, slot problems or failing
    /// examples.
    CheckFailed,
    Done,
}

/// The status a preload ends with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PreloadExit {
    /// 0 for every outcome, so a skill preload never aborts.
    Success,
    /// 1 for a refused, failed or blocked preload (`--exit-code`).
    Outcome,
}

/// Which lint findings fail the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FailOn {
    /// Errors only.
    Errors,
    /// Every finding (`--strict`).
    Findings,
}

impl FailOn {
    /// Whether findings of these severities fail the run.
    pub(crate) fn fails(self, severities: impl IntoIterator<Item = Severity>) -> bool {
        match self {
            Self::Findings => true,
            Self::Errors => severities
                .into_iter()
                .any(|severity| severity == Severity::Error),
        }
    }
}

pub(crate) fn code(ended: &Result<Ended, Failure>) -> ExitCode {
    let status = match ended {
        Ok(
            Ended::Shown(_)
            | Ended::Context(_)
            | Ended::Query(_)
            | Ended::Done
            | Ended::Preload {
                exit: PreloadExit::Success,
                ..
            }
            | Ended::Lint {
                outcome: LintOutcome::Clean,
                ..
            },
        ) => 0,
        Ok(Ended::Preload {
            outcome,
            exit: PreloadExit::Outcome,
        }) => match outcome {
            Outcome::Ran { notes, .. }
                if notes
                    .iter()
                    .all(|note| matches!(note, RunNote::Truncated(_))) =>
            {
                0
            }
            Outcome::Ran { .. }
            | Outcome::Refused(_)
            | Outcome::RefusedAfterRewrite { .. }
            | Outcome::PolicyFailed { .. }
            | Outcome::NoBash
            | Outcome::Unsandboxable
            | Outcome::MissingSkill(_)
            | Outcome::Undeclared { .. }
            | Outcome::ConfigError(_) => 1,
        },
        Ok(Ended::Lint {
            outcome: LintOutcome::Findings(findings),
            fail_on,
        }) => u8::from(fail_on.fails(findings.iter().map(Finding::severity))),
        Ok(Ended::CheckFailed) => 1,
        Err(_) => 2,
    };
    ExitCode::from(status)
}
