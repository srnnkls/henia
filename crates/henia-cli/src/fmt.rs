//! `fmt`: rewrite directive fence lengths to their canonical nesting.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use henia::fmt::{self, FmtMode};
use henia::library;
use satz::markdown::{Document, Frontmatter};

use crate::exit::Ended;
use crate::failure::Failure;
use crate::load::Context;

#[derive(Debug, clap::Args)]
pub(crate) struct Args {
    /// The paths to format.
    paths: Vec<PathBuf>,
    /// List files whose fences would change and exit unsuccessfully; write nothing
    #[arg(long)]
    check: bool,
    /// Rewrite deprecated backticked references
    #[arg(long)]
    references: bool,
}

pub(crate) fn run(args: &Args) -> Result<Ended, Failure> {
    let roots = if args.paths.is_empty() {
        vec![PathBuf::from(".")]
    } else {
        args.paths.clone()
    };
    let mut errors = Vec::new();
    let mut files = Vec::new();
    for root in &roots {
        if let Err(error) = markdown_files(root, &mut files) {
            errors.push(error);
        }
    }
    let support = if args.references {
        support_sources()?
    } else {
        Vec::new()
    };
    let mut changed = Vec::new();
    for file in files {
        let references = args.references
            && (library::artifact_kind(&file).is_some()
                || std::path::absolute(&file).is_ok_and(|file| support.contains(&file)));
        match format_file(&file, args.check, references) {
            Ok(true) => changed.push(file),
            Ok(false) => {}
            Err(error) => errors.push(error),
        }
    }
    if args.check {
        for file in &changed {
            println!("{}", file.display());
        }
    }
    if !errors.is_empty() {
        return Err(Failure::new(errors.join("\n")));
    }
    if args.check && !changed.is_empty() {
        eprintln!("Error: {} file(s) would change", changed.len());
        return Ok(Ended::CheckFailed);
    }
    Ok(Ended::Done)
}

/// The sources of the project's harness files.
fn support_sources() -> Result<Vec<PathBuf>, Failure> {
    let context = Context::new(None)?;
    let config = context.config(&context.config_path()?, false, &[])?.config;
    Ok(crate::load::support_sources(&context.project, &config).collect())
}

/// The Markdown files at `path`: the file itself, or every `.md` file below
/// a directory outside `.git`, in lexical order, directory links not
/// followed.
fn markdown_files(path: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    let meta = fs::metadata(path).map_err(|error| format!("stat {}: {error}", path.display()))?;
    if meta.is_dir() {
        walk(path, files)
    } else {
        files.push(path.to_owned());
        Ok(())
    }
}

/// The `.md` files below the directory `dir`, a link counted as a file.
fn walk(dir: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    let mut entries = fs::read_dir(dir)
        .and_then(Iterator::collect::<Result<Vec<_>, _>>)
        .map_err(|error| format!("{}: {error}", dir.display()))?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let name = entry.file_name();
        let path = if dir == Path::new(".") {
            PathBuf::from(&name)
        } else {
            dir.join(&name)
        };
        let is_dir = entry
            .file_type()
            .map_err(|error| format!("{}: {error}", path.display()))?
            .is_dir();
        if is_dir {
            if name != ".git" {
                walk(&path, files)?;
            }
        } else if path.extension().is_some_and(|extension| extension == "md") {
            files.push(path);
        }
    }
    Ok(())
}

/// Formats `file` in place, or only checks it; whether it changes.
fn format_file(file: &Path, check: bool, references: bool) -> Result<bool, String> {
    let name = file.display().to_string();
    let source = fs::read_to_string(file).map_err(|error| format!("{name}: {error}"))?;
    let head = Frontmatter::parse(&Arc::new(satz::tree::Source::new(
        name.as_str(),
        source.as_str(),
    )));
    if let Some(problem) = head.problems.first() {
        return Err(format!("{name}:{}", problem.message));
    }
    let start = head.value.map_or(0, |head| head.body);
    let parsed = Document::parse(
        &Arc::new(satz::tree::Source::new(name.as_str(), &source[start..])),
        0,
    );
    if !parsed.problems.is_empty() {
        let problems: Vec<String> = parsed
            .problems
            .iter()
            .map(|problem| format!("{name}:{}", problem.message))
            .collect();
        return Err(problems.join("\n"));
    }
    let mode = if references {
        FmtMode::References
    } else {
        FmtMode::Fences
    };
    let formatted = fmt::format(&parsed.value, mode);
    if !formatted.changed() {
        return Ok(false);
    }
    if !check {
        let text = format!("{}{}", &source[..start], formatted.text());
        fs::write(file, text).map_err(|error| format!("{name}: {error}"))?;
    }
    Ok(true)
}
