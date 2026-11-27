//! `henia fmt`: canonical formatting of Markdown sources.

use satz::markdown::Document;

/// Why a document cannot be formatted.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum FmtError {}

/// What `fmt` rewrites.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FmtMode {
    /// Query fences.
    Fences,
    /// Backticked references, to directive sugar.
    References,
}

/// A formatted document and whether it changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Formatted {
    text: String,
    changed: bool,
}

/// Formats a document.
#[must_use]
#[expect(clippy::todo, reason = "ported in HRS-022")]
pub fn format(document: &Document, mode: FmtMode) -> Formatted {
    let _ = (document, mode);
    todo!()
}
