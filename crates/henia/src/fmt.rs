//! `henia fmt`: canonical formatting of Markdown sources.

use std::ops::Range;
use std::sync::Arc;

use satz::Frontend as _;
use satz::markdown::{Document, Item};

use crate::reference::{self, MARKDOWN, RefForm};

/// Why a document cannot be formatted.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum FmtError {}

/// What `fmt` rewrites.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FmtMode {
    /// Directive fences.
    Fences,
    /// Directive fences and backticked references, to directive sugar.
    References,
}

/// A formatted document and whether it changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Formatted {
    text: String,
    changed: bool,
}

impl Formatted {
    /// The formatted text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether formatting changed the document.
    #[must_use]
    pub fn changed(&self) -> bool {
        self.changed
    }
}

/// Formats a document as henia-go's `fmt` does: each container fence one
/// colon longer than the longest fence it contains, the innermost `:::`;
/// under [`FmtMode::References`] each backticked reference becomes the
/// directive that writes it.
#[must_use]
pub fn format(document: &Document, mode: FmtMode) -> Formatted {
    let source = document.to_string();
    let mut edits = Vec::new();
    for item in &document.children {
        fences(item, &source, &mut edits);
    }
    if mode == FmtMode::References {
        let tree = MARKDOWN.parse(&Arc::new(satz::tree::Source::new(
            document.file.as_str(),
            source.as_str(),
        )));
        for found in reference::recognize(&tree) {
            if found.form() == RefForm::Deprecated
                && let Some(at) = found.origin().position()
            {
                edits.push((at.span(), found.directive()));
            }
        }
    }
    edits.sort_by_key(|(span, _)| std::cmp::Reverse(span.start));
    let mut text = source.clone();
    for (span, replacement) in edits {
        text.replace_range(span, &replacement);
    }
    let changed = text != source;
    Formatted { text, changed }
}

/// Collects the fence rewrites of `item` and the containers in it.
fn fences(item: &Item, source: &str, edits: &mut Vec<(Range<usize>, String)>) {
    for child in &item.children {
        fences(child, source, edits);
    }
    let Some((open, close)) = container(item, source) else {
        return;
    };
    let colons = ":".repeat(fence_length(item, source));
    if open.len() != colons.len() {
        edits.push((open, colons.clone()));
    }
    if let Some(close) = close.filter(|close| close.len() != colons.len()) {
        edits.push((close, colons));
    }
}

/// The opening and, when written, closing colons of a container directive.
fn container(item: &Item, source: &str) -> Option<(Range<usize>, Option<Range<usize>>)> {
    if item.kind != "directive"
        || item
            .attrs
            .get("inline")
            .is_some_and(|inline| inline == "true")
    {
        return None;
    }
    let span = item.origin.position()?.span();
    let written = source.get(span.clone())?;
    let opened = colon_run(written);
    if opened < 3 {
        return None;
    }
    let last = written.rfind('\n').map_or(0, |at| at + 1);
    let line = &written[last..];
    let lead = line.len() - line.trim_start_matches([' ', '\t', '>']).len();
    let closed = colon_run(&line[lead..]);
    let close =
        (last > 0 && closed >= opened && line[lead + closed..].trim().is_empty()).then(|| {
            let start = span.start + last + lead;
            start..start + closed
        });
    Some((span.start..span.start + opened, close))
}

fn colon_run(text: &str) -> usize {
    text.bytes().take_while(|&byte| byte == b':').count()
}

/// One colon longer than the longest fence inside `item`, and at least three.
fn fence_length(item: &Item, source: &str) -> usize {
    fn inner(items: &[Item], source: &str) -> usize {
        items
            .iter()
            .map(|item| match container(item, source) {
                Some(_) => fence_length(item, source),
                None => inner(&item.children, source),
            })
            .max()
            .unwrap_or(0)
    }
    (inner(&item.children, source) + 1).max(3)
}
