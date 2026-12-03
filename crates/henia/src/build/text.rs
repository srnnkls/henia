//! Text rewrites of a rendered body: listing preloads, links into served
//! skills and support file replacements.

use std::collections::BTreeSet;
use std::ops::Range;

use satz::Frontend as _;

use crate::name::ModuleSegment;
use crate::preload::{Command, Placement, Shape};
use crate::reference::MARKDOWN;

/// `text` with each `:contents[…]` and `:related[…]` rendered as its
/// preload and each `:::related` container as a Related section; an empty
/// label names `own`, and stays as written without it.
pub(crate) fn listings(text: &str, own: Option<&str>) -> String {
    if !text.contains(":contents[") && !text.contains(":related[") && !text.contains(":::related") {
        return text.to_owned();
    }
    let tree = MARKDOWN.parse("", text);
    let root = tree.root();
    let shift = text.len() - root.node().body.len();
    let mut edits = Vec::new();
    for node in root.descendants().map(satz::NodeRef::node) {
        let attr = |key: &str| node.attrs.get(key).map(String::as_str);
        let (Some(name @ ("contents" | "related")), "directive") =
            (attr("name"), node.kind.as_str())
        else {
            continue;
        };
        let Some(span) = node.position.as_ref().map(satz::Position::span) else {
            continue;
        };
        let span = span.start + shift..span.end + shift;
        let written = &text[span.clone()];
        let replacement = if attr("inline") == Some("true") {
            listing(name, written, own)
        } else if name == "related" && written.starts_with(":::") {
            Some(related(written, own))
        } else {
            None
        };
        edits.extend(replacement.map(|replacement| (span, replacement)));
    }
    apply(text, edits)
}

/// The preload of the inline listing `written`.
fn listing(name: &str, written: &str, own: Option<&str>) -> Option<String> {
    let (label, _) = written
        .strip_prefix(':')?
        .strip_prefix(name)?
        .strip_prefix('[')?
        .split_once(']')?;
    let target = Some(label.trim())
        .filter(|label| !label.is_empty())
        .or(own)?;
    Some(match name {
        "contents" => format!("!`henia show {target} --toc`"),
        _ => format!("!`henia context {target}`"),
    })
}

/// The `:::related` container `written` as a Related heading over its
/// content.
fn related(written: &str, own: Option<&str>) -> String {
    let mut lines: Vec<&str> = written.lines().skip(1).collect();
    if lines
        .last()
        .is_some_and(|last| last.trim_start().starts_with(":::"))
    {
        lines.pop();
    }
    let mut content: String = lines.iter().flat_map(|line| [*line, "\n"]).collect();
    if !written.ends_with('\n') && content.ends_with('\n') {
        content.pop();
    }
    format!("## Related\n\n{}", listings(&content, own))
}

/// `text` with each edit's span replaced, an edit inside an earlier one
/// dropped.
fn apply(text: &str, mut edits: Vec<(Range<usize>, String)>) -> String {
    edits.sort_by_key(|(span, _)| span.start);
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (span, replacement) in edits {
        if span.start < at {
            continue;
        }
        out.push_str(&text[at..span.start]);
        out.push_str(&replacement);
        at = span.end;
    }
    out.push_str(&text[at..]);
    out
}

/// `text` with each link into a `served` skill rendered as its
/// `henia show` command: alone when the link text only repeats the target,
/// else after the link text. With `own`, the skill holding `text`, every
/// relative link renders as its library address, and with `head` an
/// in-page link too.
pub(crate) fn links(
    text: &str,
    served: &BTreeSet<String>,
    own: Option<&str>,
    head: bool,
) -> String {
    if !text.contains("](") {
        return text.to_owned();
    }
    let tree = MARKDOWN.parse("", text);
    let root = tree.root();
    let shift = text.len() - root.node().body.len();
    let mut edits = Vec::new();
    for node in root.descendants().map(satz::NodeRef::node) {
        let (Some(dest), "link") = (node.attrs.get("url"), node.kind.as_str()) else {
            continue;
        };
        let Some(span) = node.position.as_ref().map(satz::Position::span) else {
            continue;
        };
        let (start, label) = label_span(text, span.start + shift..span.end + shift);
        let Some(end) = link_end(text, start, label) else {
            continue;
        };
        let Some(target) = library_target(dest, served, own, head) else {
            continue;
        };
        let link_text = &text[start..label];
        let command = format!("`{}`", crate::slots::show(&target));
        let shown = link_text.trim_matches(|c| matches!(c, '`' | '*' | '_' | '~'));
        let file = dest.split('#').next().unwrap_or_default();
        let cleaned = crate::library::clean(file);
        let repeats = [
            dest.as_str(),
            file,
            cleaned.strip_prefix("../").unwrap_or(&cleaned),
            target.split('#').next().unwrap_or_default(),
        ]
        .contains(&shown);
        let replacement = if repeats {
            command
        } else {
            format!("{link_text} ({command})")
        };
        edits.push((start - 1..end, replacement));
    }
    apply(text, edits)
}

/// The link text around `span`, which starts and ends inside the delimiters
/// of emphasis that wraps the whole text.
fn label_span(text: &str, span: Range<usize>) -> (usize, usize) {
    let delimiter = |byte: Option<&u8>| matches!(byte, Some(b'*' | b'_' | b'~'));
    let bytes = text.as_bytes();
    let (mut start, mut end) = (span.start, span.end);
    while start > 0 && delimiter(bytes.get(start - 1)) {
        start -= 1;
    }
    while delimiter(bytes.get(end)) {
        end += 1;
    }
    (start, end)
}

/// The end of the inline link whose text spans `start..label`: past the
/// `)` that closes its destination.
fn link_end(text: &str, start: usize, label: usize) -> Option<usize> {
    if start == 0 || text.as_bytes().get(start - 1) != Some(&b'[') {
        return None;
    }
    let rest = text.get(label..)?.strip_prefix("](")?;
    let mut depth = 0usize;
    for (at, c) in rest.char_indices() {
        match c {
            '(' => depth += 1,
            ')' if depth == 0 => return Some(label + 2 + at + 1),
            ')' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// The library address a relative link destination names in another,
/// served skill; from `own`, in any skill, and with `head` in-page too.
fn library_target(
    dest: &str,
    served: &BTreeSet<String>,
    own: Option<&str>,
    head: bool,
) -> Option<String> {
    if dest.is_empty()
        || dest.contains("://")
        || dest.starts_with('/')
        || dest.starts_with("mailto:")
    {
        return None;
    }
    let (file, anchor) = dest.split_once('#').unwrap_or((dest, ""));
    let suffix = if anchor.is_empty() {
        String::new()
    } else {
        format!("#{anchor}")
    };
    if file.is_empty() {
        return own.filter(|_| head).map(|own| format!("{own}{suffix}"));
    }
    let cleaned = crate::library::clean(file);
    let (owner, rest) = match (cleaned.strip_prefix("../"), own) {
        (Some(other), _) => other.split_once('/').unwrap_or((other, "")),
        (None, Some(own)) if cleaned != ".." => (own, cleaned.as_str()),
        (None, _) => return None,
    };
    if owner.is_empty() || owner == ".." || own.is_none() && !served.contains(owner) {
        return None;
    }
    Some(if rest.is_empty() || rest == "SKILL.md" {
        format!("{owner}{suffix}")
    } else if let Some(module) = module(rest) {
        format!("{owner}.{module}{suffix}")
    } else {
        format!("{owner}/{rest}{suffix}")
    })
}

/// The module address of a Markdown file path: its segments joined by dots.
fn module(path: &str) -> Option<String> {
    let segments: Vec<&str> = path.strip_suffix(".md")?.split('/').collect();
    segments
        .iter()
        .all(|segment| segment.parse::<ModuleSegment>().is_ok())
        .then(|| segments.join("."))
}

/// `bytes` with each match of a `replacements` key replaced by its value:
/// leftmost first, the first key in order at a position, a replacement's
/// output never scanned again, as Go's `strings.Replacer` does.
pub(crate) fn replace(bytes: &[u8], replacements: &[(String, String)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(rest) = bytes.get(at..).filter(|rest| !rest.is_empty()) {
        let matched = replacements
            .iter()
            .find(|(old, _)| !old.is_empty() && rest.starts_with(old.as_bytes()));
        if let Some((old, new)) = matched {
            out.extend_from_slice(new.as_bytes());
            at += old.len();
        } else {
            out.push(rest[0]);
            at += 1;
        }
    }
    out
}

/// `body` with each preload of the document `name` in the form the harness
/// takes: run as written by a harness with `native` preloads, else as an
/// instruction to run it first; a foreign command through `henia preload`.
/// Also the tools the preloads need, in order of first use.
pub(crate) fn preloads(body: &str, name: &str, native: bool) -> (String, Vec<String>) {
    let mut tools: Vec<String> = Vec::new();
    let mut edits = Vec::new();
    for preload in crate::preload::find(body) {
        let command = preload.command().as_str();
        let (invocation, tool) = match crate::preload::classify(preload.command()) {
            Command::Own(_) => {
                let word = command.split_whitespace().nth(1).unwrap_or_default();
                (command.to_owned(), format!("Bash(henia {word} *)"))
            }
            Command::Foreign(_) => (
                format!(
                    "henia preload --skill {name} -- '{}'",
                    command.replace('\'', r"'\''")
                ),
                "Bash(henia preload *)".to_owned(),
            ),
        };
        if !tools.contains(&tool) {
            tools.push(tool);
        }
        let replacement = match preload.shape() {
            Shape::Block { indent } => {
                let indent = indent.as_str();
                let invocation = invocation.replace('\n', &format!("\n{indent}"));
                if native {
                    format!("{indent}```!\n{indent}{invocation}\n{indent}```\n")
                } else {
                    format!(
                        "{indent}Run first:\n\n{indent}```bash\n{indent}{invocation}\n{indent}```\n"
                    )
                }
            }
            Shape::Inline { placement, indent } => {
                let invocation = invocation.replace('\n', &format!("\n{}", indent.as_str()));
                let span = code_span(&invocation);
                match (native, placement) {
                    (true, _) => format!("!{span}"),
                    (false, Placement::MidSentence) => format!("the output of {span}"),
                    (false, Placement::OwnLine) => format!("run first: {span}"),
                }
            }
        };
        edits.push((preload.span(), replacement));
    }
    (apply(body, edits), tools)
}

/// `text` as an inline code span, its fence longer than any backtick run
/// inside.
fn code_span(text: &str) -> String {
    let mut ticks = "`".to_owned();
    while text.contains(&ticks) {
        ticks.push('`');
    }
    if ticks.len() == 1 {
        format!("`{text}`")
    } else {
        format!("{ticks} {text} {ticks}")
    }
}
