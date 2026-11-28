//! The view of a bash script the refusal policy reads, over brush-parser.

use std::ops::Range;

use brush_parser::ast::{
    self, AndOr, CommandPrefixOrSuffixItem, CompoundCommand, CompoundList, IoFileRedirectKind,
    IoFileRedirectTarget, IoRedirect, Pipeline, Program, SimpleCommand,
};
use brush_parser::word::{self, DoubleQuotedTextKind, WordPiece, WordPieceWithSource};
use brush_parser::{Parser, ParserOptions};

/// A word: its text when every part is literal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Word {
    pub(super) text: String,
    pub(super) literal: bool,
}

impl Word {
    pub(super) fn literal(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            literal: true,
        }
    }

    fn dynamic() -> Self {
        Self::default()
    }
}

/// A redirect, classified as the policy reads it.
#[derive(Clone, Debug)]
pub(super) enum Redirect {
    /// `>`, `>>`, `<>`, `>|`, `&>`, `&>>`.
    Write(Word),
    /// `>&`.
    DuplicateOutput(Word),
    /// `<`.
    Read(Word),
    /// `<<` and `<<-` with the body.
    HereDoc(Word),
    /// `<<<`.
    HereString(Word),
    Other,
}

/// One statement in walk order: its redirects and the words of its call, if any.
#[derive(Clone, Debug, Default)]
pub(super) struct Stmt {
    pub(super) redirects: Vec<Redirect>,
    pub(super) args: Vec<Word>,
}

fn options() -> ParserOptions {
    ParserOptions {
        tilde_expansion_at_word_start: false,
        ..ParserOptions::default()
    }
}

fn program(source: &str) -> Result<Program, String> {
    Parser::new(source.as_bytes(), &options())
        .parse_program()
        .map_err(|error| error.to_string())
}

/// Every statement of a script, nested ones included, in pre-order.
pub(super) fn parse(source: &str) -> Result<Vec<Stmt>, String> {
    let mut out = Vec::new();
    for list in &program(source)?.complete_commands {
        compound_list(list, &mut out)?;
    }
    Ok(out)
}

fn compound_list(list: &CompoundList, out: &mut Vec<Stmt>) -> Result<(), String> {
    for item in &list.0 {
        pipeline(&item.0.first, out)?;
        for next in &item.0.additional {
            let (AndOr::And(p) | AndOr::Or(p)) = next;
            pipeline(p, out)?;
        }
    }
    Ok(())
}

fn pipeline(p: &Pipeline, out: &mut Vec<Stmt>) -> Result<(), String> {
    p.seq.iter().try_for_each(|c| command(c, out))
}

fn command(c: &ast::Command, out: &mut Vec<Stmt>) -> Result<(), String> {
    match c {
        ast::Command::Simple(simple) => simple_command(simple, out),
        ast::Command::Compound(compound, redirects) => {
            redirected(redirects.as_ref(), out)?;
            compound_command(compound, out)
        }
        ast::Command::Function(f) => {
            redirected(f.body.1.as_ref(), out)?;
            compound_command(&f.body.0, out)
        }
    }
}

fn redirected(list: Option<&ast::RedirectList>, out: &mut Vec<Stmt>) -> Result<(), String> {
    let mut stmt = Stmt::default();
    let mut nested = Vec::new();
    for r in list.iter().flat_map(|l| &l.0) {
        stmt.redirects.push(redirect(r, &mut nested)?);
    }
    out.push(stmt);
    out.extend(nested);
    Ok(())
}

fn simple_command(c: &SimpleCommand, out: &mut Vec<Stmt>) -> Result<(), String> {
    let mut stmt = Stmt::default();
    let mut nested = Vec::new();
    for item in c.prefix.iter().flat_map(|p| &p.0) {
        match item {
            CommandPrefixOrSuffixItem::AssignmentWord(_, w) => {
                convert(w, &mut nested)?;
            }
            item => suffix_item(item, &mut stmt, &mut nested)?,
        }
    }
    if let Some(name) = &c.word_or_name {
        stmt.args.push(convert(name, &mut nested)?);
    }
    for item in c.suffix.iter().flat_map(|s| &s.0) {
        suffix_item(item, &mut stmt, &mut nested)?;
    }
    out.push(stmt);
    out.extend(nested);
    Ok(())
}

fn suffix_item(
    item: &CommandPrefixOrSuffixItem,
    stmt: &mut Stmt,
    nested: &mut Vec<Stmt>,
) -> Result<(), String> {
    match item {
        CommandPrefixOrSuffixItem::IoRedirect(r) => stmt.redirects.push(redirect(r, nested)?),
        CommandPrefixOrSuffixItem::Word(w) | CommandPrefixOrSuffixItem::AssignmentWord(_, w) => {
            stmt.args.push(convert(w, nested)?);
        }
        CommandPrefixOrSuffixItem::ProcessSubstitution(_, sub) => {
            stmt.args.push(Word::dynamic());
            compound_list(&sub.list, nested)?;
        }
    }
    Ok(())
}

fn compound_command(c: &CompoundCommand, out: &mut Vec<Stmt>) -> Result<(), String> {
    match c {
        CompoundCommand::BraceGroup(b) => compound_list(&b.list, out),
        CompoundCommand::Subshell(s) => compound_list(&s.list, out),
        CompoundCommand::ForClause(f) => {
            for w in f.values.iter().flatten() {
                convert(w, out)?;
            }
            compound_list(&f.body.list, out)
        }
        CompoundCommand::ArithmeticForClause(f) => compound_list(&f.body.list, out),
        CompoundCommand::CaseClause(c) => {
            convert(&c.value, out)?;
            for item in &c.cases {
                for w in &item.patterns {
                    convert(w, out)?;
                }
                if let Some(list) = &item.cmd {
                    compound_list(list, out)?;
                }
            }
            Ok(())
        }
        CompoundCommand::IfClause(i) => {
            compound_list(&i.condition, out)?;
            compound_list(&i.then, out)?;
            for e in i.elses.iter().flatten() {
                if let Some(condition) = &e.condition {
                    compound_list(condition, out)?;
                }
                compound_list(&e.body, out)?;
            }
            Ok(())
        }
        CompoundCommand::WhileClause(w) | CompoundCommand::UntilClause(w) => {
            compound_list(&w.0, out)?;
            compound_list(&w.1.list, out)
        }
        CompoundCommand::Coprocess(c) => command(&c.body, out),
        CompoundCommand::Arithmetic(_) | CompoundCommand::ExtendedTest(_) => Ok(()),
    }
}

fn redirect(r: &IoRedirect, nested: &mut Vec<Stmt>) -> Result<Redirect, String> {
    Ok(match r {
        IoRedirect::File(_, kind, target) => {
            let target = match target {
                IoFileRedirectTarget::Filename(w) | IoFileRedirectTarget::Duplicate(w) => {
                    convert(w, nested)?
                }
                IoFileRedirectTarget::Fd(fd) => Word::literal(fd.to_string()),
                IoFileRedirectTarget::ProcessSubstitution(_, sub) => {
                    compound_list(&sub.list, nested)?;
                    Word::dynamic()
                }
            };
            match kind {
                IoFileRedirectKind::Write
                | IoFileRedirectKind::Append
                | IoFileRedirectKind::ReadAndWrite
                | IoFileRedirectKind::Clobber => Redirect::Write(target),
                IoFileRedirectKind::DuplicateOutput => Redirect::DuplicateOutput(target),
                IoFileRedirectKind::Read => Redirect::Read(target),
                IoFileRedirectKind::DuplicateInput => Redirect::Other,
            }
        }
        IoRedirect::HereDocument(_, doc) => {
            let body = if doc.requires_expansion {
                let pieces = word::parse_heredoc(&doc.doc.value, &options())
                    .map_err(|error| error.to_string())?;
                fold(&pieces, nested)?
            } else {
                Word::literal(&doc.doc.value)
            };
            Redirect::HereDoc(body)
        }
        IoRedirect::HereString(_, w) => Redirect::HereString(convert(w, nested)?),
        IoRedirect::OutputAndError(w, _) => Redirect::Write(convert(w, nested)?),
    })
}

fn convert(w: &ast::Word, nested: &mut Vec<Stmt>) -> Result<Word, String> {
    let pieces = word::parse(&w.value, &options()).map_err(|error| error.to_string())?;
    fold(&pieces, nested)
}

fn fold(pieces: &[WordPieceWithSource], nested: &mut Vec<Stmt>) -> Result<Word, String> {
    let mut text = String::new();
    Ok(if append(pieces, &mut text, nested)? {
        Word::literal(text)
    } else {
        Word::dynamic()
    })
}

fn append(
    pieces: &[WordPieceWithSource],
    text: &mut String,
    nested: &mut Vec<Stmt>,
) -> Result<bool, String> {
    let mut literal = true;
    for piece in pieces {
        match &piece.piece {
            WordPiece::Text(s) | WordPiece::SingleQuotedText(s) => text.push_str(s),
            WordPiece::AnsiCQuotedText(s) => {
                if s.contains('\\') {
                    literal = false;
                } else {
                    text.push_str(s);
                }
            }
            WordPiece::DoubleQuotedSequence(inner)
            | WordPiece::GettextDoubleQuotedSequence(inner) => {
                literal &= append(inner, text, nested)?;
            }
            WordPiece::EscapeSequence(s) => {
                let escaped = s.strip_prefix('\\').unwrap_or(s);
                if escaped != "\n" {
                    text.push_str(escaped);
                }
            }
            WordPiece::CommandSubstitution(source)
            | WordPiece::BackquotedCommandSubstitution(source) => {
                nested.extend(parse(source)?);
                literal = false;
            }
            WordPiece::TildeExpansion(_)
            | WordPiece::ParameterExpansion(_)
            | WordPiece::ArithmeticExpression(_) => literal = false,
        }
    }
    Ok(literal)
}

/// The command word of a script's first statement when that statement is a
/// lone call, with its byte range in the source.
pub(super) fn first_word(source: &str) -> Option<(Word, Range<usize>)> {
    let program = program(source).ok()?;
    let item = program.complete_commands.first()?.0.first()?;
    if !item.0.additional.is_empty() || item.0.first.seq.len() != 1 {
        return None;
    }
    let ast::Command::Simple(simple) = item.0.first.seq.first()? else {
        return None;
    };
    let name = simple.word_or_name.as_ref()?;
    let loc = name.loc.as_ref()?;
    let word = convert(name, &mut Vec::new()).ok()?;
    Some((word, loc.start.byte_offset..loc.end.byte_offset))
}

/// A command line split into its literal words, as a shell reads them.
pub(super) fn fields(source: &str) -> Result<Vec<String>, String> {
    match parse(source)?.as_slice() {
        [] => Ok(Vec::new()),
        [stmt] if stmt.redirects.is_empty() && stmt.args.iter().all(|w| w.literal) => {
            Ok(stmt.args.iter().map(|w| w.text.clone()).collect())
        }
        _ => Err(format!("{source:?} is not a list of literal words")),
    }
}

/// `text` as one bash word that reads back as `text`; none for a NUL byte.
pub(super) fn quote(text: &str) -> Option<String> {
    (!text.contains('\0')).then(|| {
        format!(
            "\"{}\"",
            DoubleQuotedTextKind::WordInDoubleQuotes.quote(text)
        )
    })
}
