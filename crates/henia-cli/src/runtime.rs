//! The commands skills call at runtime: `ls`, `show`, `context`, `preload`.

use std::path::PathBuf;

use henia::library::{self, Address, Lookup, Resolved, SkillRef};
use henia::name::{CommandLine, HarnessName};
use henia::preload::{self, Command};
use henia::runtime::{
    self, Answers, ContextShown, Delivered, PreloadsRun, Reading, ShowView, Shown,
};

use crate::exit::{Ended, PreloadExit};
use crate::failure::Failure;
use crate::load::Context;

/// The library a runtime command reads and the harness it renders for.
#[derive(Debug, clap::Args)]
pub(crate) struct Runtime {
    /// Project root whose .henia library is read
    #[arg(long, value_name = "DIR")]
    pub(crate) project: Option<PathBuf>,
    #[arg(
        long = "package",
        value_name = "DIR",
        help = "Additional skill package root, read before the installed packages (repeatable)"
    )]
    pub(crate) packages: Vec<PathBuf>,
    #[arg(
        long,
        value_name = "NAME",
        help = "Harness to render for (default: HENIA_HARNESS, then the calling agent)"
    )]
    pub(crate) harness: Option<HarnessName>,
}

impl Runtime {
    /// The project these flags name, read through the host.
    pub(crate) fn context(&self) -> Result<Context, Failure> {
        Context::new(self.project.as_deref())
    }

    /// The first library flag given, by name.
    pub(crate) fn library_flag(&self) -> Option<&'static str> {
        [
            ("project", self.project.is_some()),
            ("package", !self.packages.is_empty()),
            ("harness", self.harness.is_some()),
        ]
        .into_iter()
        .find_map(|(name, given)| given.then_some(name))
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct LsArgs {
    /// Emit the catalog as JSON
    #[arg(long)]
    json: bool,
    #[command(flatten)]
    runtime: Runtime,
}

#[derive(Debug, clap::Args)]
pub(crate) struct ShowArgs {
    /// The skill address: skill[.module…][#section]
    address: String,
    #[arg(
        long,
        help = "Print the skill's :::head blocks, contents and related contents"
    )]
    head: bool,
    /// Print the skill's contents
    #[arg(long)]
    toc: bool,
    #[command(flatten)]
    runtime: Runtime,
}

#[derive(Debug, clap::Args)]
pub(crate) struct ContextArgs {
    /// The skill.
    skill: String,
    #[command(flatten)]
    runtime: Runtime,
}

#[derive(Debug, clap::Args)]
pub(crate) struct PreloadArgs {
    /// Skill the preload belongs to
    #[arg(long)]
    skill: String,
    /// Exit 1 when the preload is refused, fails or is blocked
    #[arg(long)]
    exit_code: bool,
    /// The preload's command.
    command: CommandLine,
    #[command(flatten)]
    runtime: Runtime,
}

pub(crate) fn ls(args: &LsArgs) -> Result<Ended, Failure> {
    let context = args.runtime.context()?;
    let library = context.library(&args.runtime.packages);
    let entries = library::entries(&library);
    if args.json {
        if entries.is_empty() {
            println!("null");
        } else {
            println!("{}", json(&entries)?);
        }
        return Ok(Ended::Done);
    }
    for entry in entries {
        let bare = entry.name.parse::<Address>().ok().and_then(|address| {
            match library::lookup(&library, &address) {
                Lookup::Found(Resolved::Skill(id)) => Some(id.to_string()),
                _ => None,
            }
        });
        let reference = if bare.as_deref() == Some(entry.id.as_str()) {
            &entry.name
        } else {
            &entry.id
        };
        println!("{reference}\t{}\t{}", entry.tier, entry.description);
    }
    Ok(Ended::Done)
}

pub(crate) fn show(args: &ShowArgs) -> Shown {
    let address = args.address.parse::<Address>();
    let view = match (args.head, args.toc) {
        (true, _) => ShowView::Head,
        (false, true) => ShowView::Toc,
        (false, false) => ShowView::Full,
    };
    let context = match args.runtime.context() {
        Ok(context) => context,
        Err(failure) => {
            let shown = Shown::Missing(failure.to_string());
            print!("{shown}");
            return shown;
        }
    };
    let library = context.library(&args.runtime.packages);
    let caller = context.caller(args.runtime.harness.as_ref());
    let layers = context.package_layers(&library);
    let declarations = context.declarations();
    let reading = Reading {
        library: &library,
        caller: &caller,
        layers: &layers,
        declarations: &declarations,
    };
    let installed = context.installed(&caller);
    let settings = context.runtime();
    let shown = runtime::show(reading, address, view, &installed, &settings);
    match &shown {
        Shown::Body {
            text,
            listing,
            stale,
            preloads,
        } => {
            if let Some(stale) = stale {
                eprintln!("{stale}");
            }
            if let PreloadsRun::NotRun(error) = preloads {
                print!("henia: preloads not run: {error}\n\n");
            }
            let answers = Answers::new(reading);
            print!("{}{listing}", expand_own(&answers, text));
        }
        other => print!("{other}"),
    }
    shown
}

/// `text` with henia's own preloads answered in-process.
pub(crate) fn expand_own(answers: &Answers<'_>, text: &str) -> String {
    runtime::expand(text, |found| match preload::classify(found.command()) {
        Command::Own(own) => answers.answer(&own).map(Delivered::Resolved),
        Command::Foreign(_) => None,
    })
}

pub(crate) fn context(args: &ContextArgs) -> ContextShown {
    let skill = args.skill.parse::<SkillRef>();
    let shown = match args.runtime.context() {
        Ok(context) => {
            let library = context.library(&args.runtime.packages);
            let caller = context.caller(args.runtime.harness.as_ref());
            let layers = context.package_layers(&library);
            let declarations = context.declarations();
            let reading = Reading {
                library: &library,
                caller: &caller,
                layers: &layers,
                declarations: &declarations,
            };
            runtime::context(reading, skill)
        }
        Err(failure) => ContextShown::Missing(failure.to_string()),
    };
    print!("{shown}");
    shown
}

/// `value` as two-space indented JSON.
pub(crate) fn json(value: &impl serde::Serialize) -> Result<String, Failure> {
    serde_json::to_string_pretty(value).map_err(|error| Failure::chain(&error))
}

#[expect(clippy::todo, reason = "ported in HRS-022")]
pub(crate) fn preload(args: &PreloadArgs) -> Ended {
    let exit = if args.exit_code {
        PreloadExit::Outcome
    } else {
        PreloadExit::Success
    };
    let skill = args.skill.parse::<SkillRef>();
    let _ = (skill, &args.command, &args.runtime, exit);
    todo!()
}
