//! `query`: rows of a tq pattern over the library or over files.

use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

use henia::query::{Limit, NodeText, Output, View};

use crate::exit::Ended;
use crate::failure::Failure;
use crate::runtime::Runtime;

#[derive(Debug, clap::Args)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "henia-go's flags, parsed into View and Output"
)]
pub(crate) struct Args {
    /// The tq pattern.
    pattern: Option<String>,
    /// Print the query language
    #[arg(long)]
    grammar: bool,
    /// Read skills as authored instead of rendered for the caller
    #[arg(long)]
    canonical: bool,
    #[arg(
        long,
        value_name = "MODEL",
        help = "Model2Vec directory or Hugging Face repo id for (similar ...) (default: [lint.semantic] model or model_path)"
    )]
    model: Option<String>,
    /// Print whole nodes
    #[arg(long)]
    text: bool,
    /// Print rows as JSON objects keyed by capture
    #[arg(long)]
    json: bool,
    /// Print the number of rows
    #[arg(long)]
    count: bool,
    /// Order rows by ?var or @capture.key, descending with a leading -
    #[arg(long, value_name = "KEY", allow_hyphen_values = true)]
    sort: Option<String>,
    /// Print at most N rows
    #[arg(long, value_name = "N", default_value_t = 0)]
    limit: usize,
    /// Markdown directory or file to query instead of the library (repeatable)
    #[arg(long = "path", value_name = "PATH")]
    paths: Vec<PathBuf>,
    #[command(flatten)]
    runtime: Runtime,
}

#[expect(clippy::todo, reason = "ported in HRS-021")]
pub(crate) fn run(args: &Args, config: Option<&Path>) -> Result<Ended, Failure> {
    let view = if args.canonical {
        View::Canonical
    } else {
        View::Rendered
    };
    if !args.paths.is_empty()
        && let Some(flag) = args
            .runtime
            .library_flag()
            .or((view == View::Canonical).then_some("canonical"))
    {
        return Err(Failure::new(format!(
            "--path replaces the library; drop --{flag}"
        )));
    }
    let output = match (args.count, args.json, args.text) {
        (true, _, _) => Output::Count,
        (false, true, _) => Output::Json,
        (false, false, true) => Output::Rows {
            text: NodeText::Whole,
        },
        (false, false, false) => Output::Rows {
            text: NodeText::FirstLine,
        },
    };
    let limit = NonZeroUsize::new(args.limit).map_or(Limit::Unlimited, Limit::At);
    let _ = (
        &args.pattern,
        args.grammar,
        &args.model,
        &args.sort,
        output,
        limit,
        config,
    );
    todo!()
}
