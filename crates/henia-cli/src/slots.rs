//! `slots`: the providers of skill slots across the library.

use henia::library::SkillRef;
use henia::runtime::{Answers, Reading};
use henia::slots::{self, Presentation, Row, SlotName};

use crate::exit::Ended;
use crate::failure::Failure;
use crate::runtime::{Runtime, json};

#[derive(Debug, clap::Args)]
#[expect(clippy::struct_excessive_bools, reason = "henia-go's flags")]
pub(crate) struct Args {
    /// The slots to resolve.
    slots: Vec<SlotName>,
    /// Report problems of every provider and fail when any exist
    #[arg(long)]
    check: bool,
    #[arg(
        long,
        help = "Show why each provider of the requested slots is selected, shadowed, disabled or unknown"
    )]
    explain: bool,
    /// List the providers of the requested slots as Markdown pointers
    #[arg(long)]
    markdown: bool,
    /// Print the content of the providers of the requested slots
    #[arg(long)]
    inline: bool,
    #[arg(
        long,
        help = "Emit declarations, providers and problems of the requested slots, or of all, as JSON"
    )]
    json: bool,
    /// Add every slot the skill applies (repeatable)
    #[arg(long = "skill", value_name = "SKILL")]
    skills: Vec<SkillRef>,
    /// Request each slot --skill adds as <slot>.<key> (repeatable)
    #[arg(long = "key", value_name = "KEY")]
    keys: Vec<String>,
    #[command(flatten)]
    runtime: Runtime,
}

pub(crate) fn run(args: &Args) -> Result<Ended, Failure> {
    let presenting = [args.explain, args.json, args.markdown, args.inline];
    if args.check && (!args.slots.is_empty() || presenting.contains(&true)) {
        return Err(Failure::new(
            "--check takes no slots, --explain, --json, --markdown or --inline",
        ));
    }
    if presenting.iter().filter(|flag| **flag).count() > 1 {
        return Err(Failure::new(
            "--explain, --json, --markdown and --inline are exclusive",
        ));
    }
    if args.check && !args.skills.is_empty() {
        return Err(Failure::new("--check takes no --skill"));
    }
    if !args.keys.is_empty() && args.skills.is_empty() {
        return Err(Failure::new("--key needs --skill"));
    }
    if !args.check && !args.explain && !args.json && args.slots.is_empty() && args.skills.is_empty()
    {
        return Ok(Ended::Done);
    }
    let context = args.runtime.context()?;
    let library = context.library(&args.runtime.packages);
    let caller = context.caller(args.runtime.harness.as_ref());
    let layers = context.profile_layers(&args.runtime.packages);
    let declarations = context.declarations();
    let answers = Answers::new(Reading {
        library: &library,
        caller: &caller,
        layers: &layers,
        declarations: &declarations,
        consumer: henia::runtime::consumer(&library),
    });
    let mut requested = args.slots.clone();
    let mut applied: Vec<SlotName> = Vec::new();
    for skill in &args.skills {
        for slot in answers.applied(skill).map_err(Failure::new)? {
            if !applied.contains(&slot) {
                applied.push(slot);
            }
        }
    }
    if args.keys.is_empty() {
        requested.extend(applied);
    } else {
        for slot in &applied {
            for key in &args.keys {
                let keyed = format!("{slot}.{key}");
                requested.push(
                    keyed
                        .parse()
                        .map_err(|_| Failure::new(format!("{keyed} is not a slot name")))?,
                );
            }
        }
    }
    let path = context.config_path()?;
    let config = context.config(&path, false, &[])?.config;
    let resolution = slots::resolve(&library, &config, &path);
    if args.markdown || args.inline {
        let presentation = if args.inline {
            Presentation::Inline
        } else {
            Presentation::Markdown
        };
        print!("{}", answers.slots(presentation, &requested));
        return Ok(Ended::Done);
    }
    if args.explain {
        print!("{}", slots::explain(&library, &resolution, &requested));
        return Ok(Ended::Done);
    }
    if args.json {
        println!("{}", json(&slots::json(&library, &resolution, &requested))?);
        return Ok(Ended::Done);
    }
    let rows = slots::select(&resolution, if args.check { &[] } else { &requested });
    for row in &rows {
        println!("{}", slots::line(&library, &resolution, row));
    }
    if args.check && rows.iter().any(|row| matches!(row, Row::Problem(_))) {
        eprintln!("Error: slots found {} problem(s)", rows.len());
        return Ok(Ended::CheckFailed);
    }
    Ok(Ended::Done)
}
