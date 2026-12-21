//! The `` !`cmd` `` and ```` ```! ```` preloads of a Markdown body.

use std::ops::Range;
use std::sync::Arc;

use satz::Frontend as _;
use satz::NodeRef;

use super::{Discovered, Indent, Placement, Shape};
use crate::reference::MARKDOWN;

/// The preloads of a Markdown body, in document order.
#[must_use]
pub fn find(body: &str) -> Vec<Discovered> {
    let tree = MARKDOWN.parse(&Arc::new(satz::tree::Source::new("", body)));
    tree.root()
        .descendants()
        .filter(|node| node.node().kind == "code")
        .filter_map(
            |node| match node.node().attrs.get("inline").map(String::as_str) {
                Some("true") => inline(body, node),
                Some("false") => fenced(body, node),
                _ => None,
            },
        )
        .collect()
}

fn inline(body: &str, node: NodeRef<'_>) -> Option<Discovered> {
    let text = &node.node().text;
    let ticks = fenced_span(body, node.node().position.as_ref()?.span(), text.len());
    let bang = ticks.start.checked_sub(1)?;
    if body.as_bytes()[bang] != b'!'
        || bang > 0 && !matches!(body.as_bytes()[bang - 1], b' ' | b'\t' | b'\n')
    {
        return None;
    }
    let command = text
        .lines()
        .enumerate()
        .map(|(i, line)| if i == 0 { line } else { line.trim_start() })
        .collect::<Vec<_>>()
        .join(" ");
    let line_start = body[..bang].rfind('\n').map_or(0, |i| i + 1);
    let placement = if own_line(body, bang, ticks.end) {
        Placement::OwnLine
    } else {
        Placement::MidSentence
    };
    Some(Discovered {
        command: command.trim().parse().ok()?,
        shape: Shape::Inline {
            placement,
            indent: content_indent(&body[line_start..ticks.start]),
        },
        span: bang..ticks.end,
    })
}

/// The span of an inline code node with its backtick fences; a span fenced by
/// several backticks positions only its content.
fn fenced_span(body: &str, span: Range<usize>, content: usize) -> Range<usize> {
    if span.len() > content {
        return span;
    }
    let before = &body[..span.start];
    let before = before.strip_suffix(' ').unwrap_or(before);
    let after = &body[span.end..];
    let after = after.strip_prefix(' ').unwrap_or(after);
    let open = before.len() - before.trim_end_matches('`').len();
    let close = after.len() - after.trim_start_matches('`').len();
    before.len() - open..body.len() - after.len() + close
}

fn fenced(body: &str, node: NodeRef<'_>) -> Option<Discovered> {
    if node.node().attrs.get("info").map(String::as_str) != Some("!") {
        return None;
    }
    let mut span = node.node().position.as_ref()?.span();
    span.end += usize::from(body[span.end..].starts_with('\n'));
    let fence_line = &body[span.start..];
    let indent = &fence_line[..fence_line.len() - fence_line.trim_start_matches([' ', '\t']).len()];
    Some(Discovered {
        command: node.node().text.trim_end_matches('\n').parse().ok()?,
        shape: Shape::Block {
            indent: Indent(indent.to_owned()),
        },
        span,
    })
}

fn own_line(body: &str, start: usize, stop: usize) -> bool {
    let before = body[..start].trim_end_matches([' ', '\t']);
    let after = body[stop..].trim_start_matches([' ', '\t']);
    (before.is_empty() || before.ends_with('\n')) && (after.is_empty() || after.starts_with('\n'))
}

/// The indent of a line's content after `prefix`: its leading blanks, and
/// blanks in place of a list marker.
fn content_indent(prefix: &str) -> Indent {
    let trimmed = prefix.trim_start_matches([' ', '\t']);
    let indent = &prefix[..prefix.len() - trimmed.len()];
    let bytes = trimmed.as_bytes();
    let marker = if bytes.len() >= 2 && b"-*+".contains(&bytes[0]) && bytes[1] == b' ' {
        2
    } else {
        let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
        if digits > 0
            && digits + 1 < bytes.len()
            && matches!(bytes[digits], b'.' | b')')
            && bytes[digits + 1] == b' '
        {
            digits + 2
        } else {
            0
        }
    };
    Indent(format!("{indent}{}", " ".repeat(marker)))
}
