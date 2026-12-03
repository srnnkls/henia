//! The parser-neutral view of a script that henia-go's preload policy reads.

use std::ops::Range;

/// A word as the policy sees it: its text when every part is literal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Word {
    pub text: String,
    pub literal: bool,
}

impl Word {
    pub fn literal(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            literal: true,
        }
    }

    pub fn dynamic() -> Self {
        Self::default()
    }
}

/// A redirect, classified as the policy reads it.
#[derive(Clone, Debug)]
pub enum Redirect {
    /// `>`, `>>`, `<>`, `>|`, `&>`, `&>>`.
    Write(Word),
    /// `>&`.
    DuplicateOutput(Word),
    /// `<`.
    Read(Word),
    /// `<<` and `<<-` with the body, `None` when the parser kept no body.
    HereDoc(Option<Word>),
    /// `<<<`.
    HereString(Word),
    Other,
}

/// One statement in walk order: its redirects and the words of its call, if any.
#[derive(Clone, Debug, Default)]
pub struct Stmt {
    pub redirects: Vec<Redirect>,
    pub args: Vec<Word>,
}

/// A literal-or-not word with its byte range in the source.
pub type SpannedWord = (Word, Range<usize>);

/// What a candidate parser supplies for henia-go's preload code.
pub struct Candidate {
    pub name: &'static str,
    pub version: &'static str,
    /// Every statement of a script, nested ones included, in pre-order.
    pub parse: fn(&str) -> Result<Vec<Stmt>, String>,
    /// The first word of the first statement when that statement is a lone call,
    /// with its byte range in the source.
    pub first_word: fn(&str) -> Option<SpannedWord>,
    /// mvdan `shell.Fields`.
    pub fields: fn(&str) -> Result<Vec<String>, String>,
    /// mvdan `syntax.Quote` for bash.
    pub quote: fn(&str) -> Result<String, String>,
}
