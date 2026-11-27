//! Queries over the library or over files.

pub mod wire;

use std::num::NonZeroUsize;
use std::path::PathBuf;

use crate::library::Library;
use crate::lint::ModelDir;
use crate::name::NonEmpty;
use crate::runtime::Caller;

/// Why query input does not parse.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum QueryError {}

/// What a query reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Corpus {
    /// The library, as a harness sees it.
    Library {
        /// Rendered or canonical sources.
        view: View,
        /// The harness rendering for.
        harness: Caller,
    },
    /// Files given with `--path`.
    Paths(NonEmpty<PathBuf>),
}

/// Which text of the library a query reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// The rendered sources.
    Rendered,
    /// The canonical sources.
    Canonical,
}

/// How rows print.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    /// Text rows.
    Rows {
        /// How much of each node prints.
        text: NodeText,
    },
    /// JSON rows.
    Json,
    /// The row count.
    Count,
}

/// How much of a node a text row prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeText {
    /// Its first line.
    FirstLine,
    /// All of it.
    Whole,
}

/// How many rows print.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    /// Every row.
    Unlimited,
    /// At most this many.
    At(NonZeroUsize),
}

/// A parsed query and how to run and print it.
#[derive(Debug, Clone)]
#[expect(dead_code, reason = "read in HRS-015")]
pub struct QueryInput {
    query: satz::query::Query,
    model: Option<ModelDir>,
    output: Output,
    limit: Limit,
}

/// A query's result and the corpus problems met on the way.
#[derive(Debug)]
#[expect(dead_code, reason = "read in HRS-015")]
pub struct Answer {
    outcome: QueryOutcome,
    problems: Vec<CorpusProblem>,
}

/// A file the corpus could not take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CorpusProblem {
    /// The file is left out.
    Omitted {
        /// The file.
        path: PathBuf,
        /// Why.
        cause: OmitCause,
    },
    /// The file cannot be read.
    Unreadable {
        /// The file.
        path: PathBuf,
        /// Why.
        cause: String,
    },
}

/// Why a file is left out of the corpus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OmitCause {
    /// Over 1 MiB.
    TooLarge,
    /// Contains NUL.
    Binary,
    /// Invalid UTF-8.
    NotUtf8,
}

/// What a query run yields.
#[derive(Debug)]
pub enum QueryOutcome {
    /// Matching rows.
    Rows(NonEmpty<satz::query::Row>),
    /// No row matches.
    NoMatches,
    /// The row count.
    Count(usize),
    /// The query failed while running.
    RunFailed(satz::query::RunError),
}

/// Runs a query over a corpus.
#[must_use]
#[expect(clippy::todo, reason = "ported in HRS-015")]
pub fn query(input: &QueryInput, corpus: &Corpus, library: &Library) -> Answer {
    let _ = (input, corpus, library);
    todo!()
}
