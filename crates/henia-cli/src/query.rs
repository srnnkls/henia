//! `query`: rows of a tq pattern over the library or over files.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::iter;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

use henia::name::NonEmpty;
use henia::query::{
    self, Corpus, CorpusProblem, Limit, NodeText, Output, QueryInput, QueryOutcome, View,
    wire::NodeJson,
};
use henia::runtime::OUTPUT_BUDGET;
use satz::query::{Capture, Hit, Query, ReadError, Row, Value};
use satz::{NodeRef, Tree};
use serde_json::Value as Json;

use crate::exit::Ended;
use crate::failure::Failure;
use crate::runtime::{Runtime, json};

/// The query language, printed by `--grammar` and quoted for examples.
const GUIDE: &str = include_str!("../../../docs/query.md");

/// A snippet longer than this many characters is cut.
const SNIPPET: usize = 80;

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

pub(crate) fn run(args: &Args, config: Option<&Path>) -> Result<Ended, Failure> {
    let Some(pattern) = args.pattern.as_deref().filter(|_| !args.grammar) else {
        print!("{GUIDE}");
        return Ok(Ended::Done);
    };
    let view = if args.canonical {
        View::Canonical
    } else {
        View::Rendered
    };
    let query = Query::read(pattern, &query::schema(), args.sort.as_deref())
        .map_err(|error| Failure::new(explain(pattern, &error)))?;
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
    let context = args.runtime.context()?;
    let model = if query.is_semantic() {
        model(&context, args.model.as_deref(), config)?
    } else {
        None
    };
    let input = QueryInput::new(query, model, output, limit);
    let (corpus, library) = if let Some(paths) = NonEmpty::new(args.paths.clone()) {
        let missing: Vec<String> = paths
            .iter()
            .filter(|path| !path.exists())
            .map(|path| format!("{}: no such file or directory", path.display()))
            .collect();
        if !missing.is_empty() {
            return Err(Failure::new(missing.join("\nhenia query: ")));
        }
        (Corpus::Paths(paths), henia::library::open(Vec::new()))
    } else {
        let library = context.library(&args.runtime.packages);
        let harness = context.caller(args.runtime.harness.as_ref());
        let layers = context.profile_layers(&args.runtime.packages);
        (
            Corpus::Library {
                view,
                harness,
                layers,
            },
            library,
        )
    };
    let answer = query::query(
        &context.host,
        &input,
        &corpus,
        &library,
        &context.declarations(),
    );
    let mut unreadable = Vec::new();
    for problem in answer.problems() {
        match problem {
            CorpusProblem::Omitted { path, .. } => println!(
                "henia query: {}: omitted: over 1 MiB, invalid UTF-8 or contains NUL",
                path.display()
            ),
            CorpusProblem::Unreadable { path, cause } => {
                unreadable.push(format!("{}: {cause}", path.display()));
            }
        }
    }
    if !unreadable.is_empty() {
        return Err(Failure::new(unreadable.join("\nhenia query: ")));
    }
    print(&input, &answer)?;
    Ok(Ended::Done)
}

/// The semantic model directory: `--model`, else the configured one.
fn model(
    context: &crate::load::Context,
    model: Option<&str>,
    config: Option<&Path>,
) -> Result<Option<henia::lint::ModelDir>, Failure> {
    let config_path = match config {
        Some(path) => path.to_owned(),
        None => context.config_path()?,
    };
    let semantic = context
        .config(&config_path, false, &[])
        .map(|loaded| loaded.config.lint().semantic().clone())
        .unwrap_or_default();
    let cache = henia::similarity::hub_cache(&context.env);
    henia::similarity::model_dir(&context.host, model, &semantic, &cache)
        .map_err(|error| Failure::chain(&error))
}

/// Prints what the query yields.
fn print(input: &QueryInput, answer: &query::Answer) -> Result<(), Failure> {
    let rows_of = Printer {
        query: input.query(),
        tree: answer.tree(),
    };
    match answer.outcome() {
        QueryOutcome::Count(count) => println!("{count}"),
        QueryOutcome::NoMatches => println!("henia query: no matches"),
        QueryOutcome::RunFailed(error) => println!("henia query: {}", Failure::chain(error)),
        QueryOutcome::ModelFailed(error) => return Err(Failure::chain(error)),
        QueryOutcome::Rows(rows) => {
            let rows: Vec<Row> = rows.iter().cloned().collect();
            let total = rows.len();
            let shown = match input.limit() {
                Limit::At(limit) => &rows[..total.min(limit.get())],
                Limit::Unlimited => &rows[..],
            };
            if input.output() == Output::Json {
                println!("{}", json(&rows_of.json(shown))?);
            } else {
                let whole = input.output()
                    == Output::Rows {
                        text: NodeText::Whole,
                    };
                let (listing, printed) = rows_of.listing(shown, whole);
                print!("{listing}");
                if printed < shown.len() {
                    println!(
                        "henia query: {printed} of {total} rows shown; narrow the query, or use --limit or --count"
                    );
                } else if shown.len() < total {
                    println!("henia query: {printed} of {total} rows shown");
                }
            }
        }
    }
    Ok(())
}

/// A query that does not read, pointed at and with two examples.
fn explain(pattern: &str, error: &ReadError) -> String {
    let mut out = format!("{}\n  {pattern}\n", error.message());
    let column = pattern[..error.offset().min(pattern.len())].chars().count();
    let _ = writeln!(out, "  {}^", " ".repeat(column));
    if let Some(hint) = error.hint() {
        let _ = writeln!(out, "  {hint}");
    }
    out.push_str("examples:\n");
    for example in GUIDE
        .lines()
        .filter(|line| line.starts_with("henia query '"))
        .take(2)
    {
        let _ = writeln!(out, "  {example}");
    }
    out.push_str("henia query --grammar prints the language");
    out
}

/// Prints rows of the corpus `tree`.
struct Printer<'a> {
    query: &'a Query,
    tree: &'a Tree,
}

impl Printer<'_> {
    /// Rows as JSON: each capture by name, the unnamed one as `match`, and
    /// each variable as `?name`.
    fn json(&self, rows: &[Row]) -> Json {
        let records = rows
            .iter()
            .map(|row| {
                let mut record: BTreeMap<String, Json> = BTreeMap::new();
                for name in self.query.captures() {
                    let key = if name.is_empty() { "match" } else { name };
                    let value = row
                        .captures
                        .get(name)
                        .map_or(Json::Null, |capture| self.capture_json(capture));
                    record.insert(key.to_owned(), value);
                }
                for (name, value) in &row.vars {
                    if !name.starts_with('@') {
                        record.insert(format!("?{name}"), Json::String(value.clone()));
                    }
                }
                Json::Object(record.into_iter().collect())
            })
            .collect();
        Json::Array(records)
    }

    fn capture_json(&self, capture: &Capture) -> Json {
        match capture {
            Capture::Nodes(hits) | Capture::Collected(hits) => match hits.as_slice() {
                [] => Json::Null,
                [hit] => self.hit_json(hit),
                hits => Json::Array(hits.iter().map(|hit| self.hit_json(hit)).collect()),
            },
            Capture::Value(value) => value_json(value),
            Capture::Values(values) => Json::Array(values.iter().map(value_json).collect()),
            _ => Json::Null,
        }
    }

    fn hit_json(&self, hit: &Hit) -> Json {
        let Some(node) = self.describe(hit) else {
            return Json::Null;
        };
        let whole = matches!(node.kind, "skill" | "file");
        let record = NodeJson {
            address: node.address,
            ty: node.kind.to_owned(),
            attrs: node
                .attrs
                .iter()
                .map(|(key, value)| (key.clone(), Json::String(value.clone())))
                .collect(),
            lines: (!whole).then_some([node.lines.0, node.lines.1]),
            text: (!whole).then(|| node.text.to_owned()),
        };
        serde_json::to_value(record).unwrap_or(Json::Null)
    }

    /// Rows as a listing: the shown variables, then a line per capture,
    /// and a blank line between rows of several lines; as many rows as fit
    /// the budget, and how many those are.
    fn listing(&self, rows: &[Row], whole: bool) -> (String, usize) {
        let shown_vars = self.query.shown_vars();
        let captures = self.query.captures();
        let mut out = String::new();
        let mut printed = 0;
        for row in rows {
            let mut block = String::new();
            let vars: Vec<String> = shown_vars
                .iter()
                .filter_map(|name| Some(format!("?{name}={}", row.vars.get(*name)?)))
                .collect();
            if printed > 0 && (captures.len() > 1 || !vars.is_empty()) && !whole {
                block.push('\n');
            }
            if !vars.is_empty() {
                let _ = writeln!(block, "{}", vars.join("  "));
            }
            for name in captures {
                let label = if name.is_empty() {
                    String::new()
                } else {
                    format!("@{name}  ")
                };
                match row.captures.get(name) {
                    Some(Capture::Value(value)) => {
                        let _ = writeln!(block, "{label}{value}");
                    }
                    Some(Capture::Values(values)) if !values.is_empty() => {
                        let values: Vec<String> = values.iter().map(Value::to_string).collect();
                        let _ = writeln!(block, "{label}{}", values.join(", "));
                    }
                    Some(Capture::Collected(hits)) if !whole && !hits.is_empty() => {
                        let (one, many) = if name.is_empty() {
                            ("match", "matches")
                        } else {
                            ("node", "nodes")
                        };
                        let noun = if hits.len() == 1 { one } else { many };
                        let _ = writeln!(block, "{label}{} {noun}", hits.len());
                    }
                    Some(Capture::Nodes(hits) | Capture::Collected(hits)) if !hits.is_empty() => {
                        for node in hits.iter().filter_map(|hit| self.describe(hit)) {
                            let _ = writeln!(block, "{label}{}", node.line());
                            if whole && !node.text.is_empty() {
                                let _ = write!(block, "{}\n\n", node.text);
                            }
                        }
                    }
                    _ => {
                        let _ = writeln!(block, "{label}-");
                    }
                }
            }
            if out.len() + block.len() > OUTPUT_BUDGET {
                break;
            }
            out.push_str(&block);
            printed += 1;
        }
        (out, printed)
    }

    fn describe<'h>(&'h self, hit: &'h Hit) -> Option<Described<'h>> {
        match hit {
            Hit::Node(id) => self.tree.get(*id).map(Described::node),
            Hit::Row(attrs) => Some(Described::row(attrs)),
            _ => None,
        }
    }
}

/// What output shows of a hit.
struct Described<'a> {
    address: String,
    kind: &'a str,
    attrs: &'a BTreeMap<String, String>,
    lines: (u32, u32),
    text: &'a str,
}

impl<'a> Described<'a> {
    fn node(node: NodeRef<'a>) -> Self {
        let data = node.node();
        let lines = data
            .origin
            .position()
            .map_or((0, 0), |at| (at.line(), at.end_line()));
        Self {
            address: address(node),
            kind: &data.kind,
            attrs: &data.attrs,
            lines,
            text: &data.text,
        }
    }

    fn row(attrs: &'a BTreeMap<String, String>) -> Self {
        Self {
            address: String::new(),
            kind: "row",
            attrs,
            lines: (0, 0),
            text: "",
        }
    }

    /// `address  L3-5  type  snippet`.
    fn line(&self) -> String {
        let mut parts = vec![self.address.clone()];
        let (first, last) = self.lines;
        if first > 0 && !matches!(self.kind, "skill" | "file") {
            parts.push(if last > first {
                format!("L{first}-{last}")
            } else {
                format!("L{first}")
            });
        }
        parts.push(self.kind.to_owned());
        if let Some(snippet) = self.snippet() {
            parts.push(snippet);
        }
        parts.join("  ")
    }

    /// The first non-blank line of the text, a section's title or a slot
    /// link's slot and destination.
    fn snippet(&self) -> Option<String> {
        let attr = |key: &str| self.attrs.get(key).map_or("", String::as_str);
        let slot;
        let text = match self.kind {
            "section" => attr("title"),
            "link" if attr("ref") == "slot" => {
                slot = format!("{}: {}", attr("slot"), attr("dest"));
                &slot
            }
            _ => self.text,
        };
        let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
        Some(if line.chars().count() > SNIPPET {
            line.chars()
                .take(SNIPPET - 1)
                .chain(iter::once('…'))
                .collect()
        } else {
            line.to_owned()
        })
    }
}

/// The enclosing skill's reference, with the path of a file other than its
/// main one after `/`, else the enclosing file's path; with the enclosing
/// section's id after `#`.
fn address(node: NodeRef<'_>) -> String {
    let enclosing = |kind: &str| {
        iter::once(node)
            .chain(node.ancestors())
            .find(|n| n.node().kind == kind)
    };
    let attr =
        |node: NodeRef<'_>, key: &str| node.node().attrs.get(key).cloned().unwrap_or_default();
    let file = enclosing("file");
    let mut address = match (enclosing("skill"), file) {
        (Some(skill), file) => {
            let mut address = attr(skill, "ref");
            if let Some(file) = file.filter(|file| attr(*file, "main") != "true") {
                address.push('/');
                address.push_str(&attr(file, "path"));
            }
            address
        }
        (None, Some(file)) => attr(file, "path"),
        (None, None) => return String::new(),
    };
    if let Some(id) = enclosing("section")
        .map(|section| attr(section, "id"))
        .filter(|id| !id.is_empty())
    {
        address.push('#');
        address.push_str(&id);
    }
    address
}

/// A value as Go's encoder writes it: a whole number without a fraction.
fn value_json(value: &Value) -> Json {
    match value {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a whole number within i64's range converts exactly"
        )]
        Value::Number(n) if n.fract() == 0.0 && n.abs() < 9.0e15 => Json::from(*n as i64),
        Value::Number(n) => serde_json::Number::from_f64(*n)
            .map_or_else(|| Json::String(n.to_string()), Json::Number),
        Value::Text(text) => Json::String(text.clone()),
    }
}
