//! `deprecated-reference`: the backticked sigils of the project's skills,
//! commands, agents and harness files, each with the directive that
//! replaces it (AD-13).

use std::num::NonZeroU32;
use std::path::PathBuf;

use satz::Frontend as _;

use super::corpus::{Base, DocKind};
use super::{Evidence, Finding, Location, RuleSet, Severity, Stage};
use crate::config::position;
use crate::reference::{self, MARKDOWN, RefForm};

/// The rule id.
pub(super) const RULE: &str = "deprecated-reference";

/// A warning per backticked reference of the project's Markdown documents,
/// but those of plain documents, which quote code.
pub(super) fn findings(base: &Base<'_>, rules: &RuleSet) -> Vec<Finding> {
    if rules.disabled(RULE) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for doc in &base.docs {
        let path = doc.source.path();
        let markdown = path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("md"));
        if doc.kind == DocKind::Dependency || !markdown || base.plain(doc) {
            continue;
        }
        let text = doc.source.text();
        let tree = MARKDOWN.parse(&path.to_string_lossy(), text);
        for found in reference::recognize(&tree) {
            if found.form() != RefForm::Deprecated {
                continue;
            }
            let Some(at) = found
                .origin()
                .position()
                .and_then(|at| position(text, at.span()))
            else {
                continue;
            };
            out.push(Finding {
                rule: RULE
                    .parse()
                    .unwrap_or_else(|_| unreachable!("deprecated-reference is a rule id")),
                severity: Severity::Warning,
                stage: Stage::Source,
                undeclared: false,
                at: Location::Point {
                    path: PathBuf::from(path),
                    line: NonZeroU32::new(at.line()).unwrap_or(NonZeroU32::MIN),
                    column: NonZeroU32::new(at.column()).unwrap_or(NonZeroU32::MIN),
                },
                message: format!(
                    "backticked reference `{}` is deprecated; write {}",
                    found.sigil_form(),
                    found.directive()
                ),
                evidence: Evidence::None,
                notes: Vec::new(),
            });
        }
    }
    out
}
