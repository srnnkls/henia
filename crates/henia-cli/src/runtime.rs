//! The commands skills call at runtime: `ls`, `show`, `context`, `preload`.

use std::path::PathBuf;

use henia::host::Host as _;
use henia::library::{self, Address, Library, Lookup, Miss, Part, Resolved, SkillId, SkillRef};
use henia::name::{CommandLine, HarnessName, NonEmpty, Sha256};
use henia::preload::{self, Command};
use henia::runtime::{
    self, Answers, ContextShown, Delivered, PreloadsRun, Reading, RenderCache, Runner, ShowView,
    Shown, Stopped,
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
    if let Some(miss) = address
        .as_ref()
        .ok()
        .and_then(|address| module_and_directory(&context, &library, address))
    {
        let shown = Shown::Missing(miss);
        print!("{shown}");
        return shown;
    }
    let caller = context.caller(args.runtime.harness.as_ref());
    let layers = context.profile_layers(&args.runtime.packages);
    let declarations = context.declarations();
    let reading = Reading {
        library: &library,
        caller: &caller,
        layers: &layers,
        declarations: &declarations,
        consumer: runtime::consumer(&library),
    };
    let installed = context.installed(&caller);
    let settings = context.runtime();
    let cache = DiskCache::new(&context);
    let mut shown = runtime::show(reading, address, view, &installed, &settings, &cache);
    let removed = NonEmpty::new(context.component_diagnostics());
    if let (Shown::Body { .. }, Some(diagnostics), Some(id)) =
        (&shown, removed, skill_of(&library, &args.address))
    {
        shown = Shown::RenderStopped(Stopped::new(id, caller.clone(), diagnostics));
    }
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
            let body = match (settings.preload(), skill_of(&library, &args.address)) {
                (Ok(run), Some(id)) => {
                    let runner = Runner::new(&context.host, run, &context.project);
                    runtime::expand(text, |found| {
                        Some(answers.deliver(&runner, &id, found.command()))
                    })
                }
                _ => expand_own(&answers, text),
            };
            print!("{body}{listing}");
        }
        other => print!("{other}"),
    }
    shown
}

/// Rendered bodies under `$XDG_CACHE_HOME/henia/render`, keyed also by the
/// running executable, so a rebuilt henia renders again.
struct DiskCache<'a> {
    context: &'a Context,
    executable: String,
}

impl<'a> DiskCache<'a> {
    fn new(context: &'a Context) -> Self {
        let executable = std::env::current_exe()
            .and_then(std::fs::metadata)
            .map(|meta| {
                let modified = meta
                    .modified()
                    .ok()
                    .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
                    .unwrap_or_default();
                format!("{} {}", meta.len(), modified.as_nanos())
            })
            .unwrap_or_default();
        Self {
            context,
            executable,
        }
    }

    fn path(&self, key: &str) -> PathBuf {
        let key = Sha256::of(format!("{}\0{key}", self.executable).as_bytes()).to_string();
        self.context
            .dirs
            .cache
            .join("render")
            .join(&key[..2])
            .join(&key)
    }
}

/// An entry is the digest of its body, a newline and the body, so a cut or
/// mixed entry reads as a miss.
impl RenderCache for DiskCache<'_> {
    fn get(&self, key: &str) -> Option<String> {
        let bytes = self.context.host.read(&self.path(key)).ok()?;
        let entry = String::from_utf8(bytes).ok()?;
        let (digest, body) = entry.split_once('\n')?;
        (Sha256::of(body.as_bytes()).to_string() == digest).then(|| body.to_owned())
    }

    fn put(&self, key: &str, body: &str) {
        let path = self.path(key);
        let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
        let entry = format!("{}\n{body}", Sha256::of(body.as_bytes()));
        let host = &self.context.host;
        if host.write(&temporary, entry.as_bytes()).is_err()
            || host.rename(&temporary, &path).is_err()
        {
            let _ = host.remove(&temporary);
        }
    }
}

/// Why `address` names nothing when its module is a file and, on disk, an
/// empty directory too, which the library's files do not show.
fn module_and_directory(context: &Context, library: &Library, address: &Address) -> Option<String> {
    let Part::Module { path, .. } = address.part() else {
        return None;
    };
    let Lookup::Found(Resolved::Module(skill, file)) = library::lookup(library, address) else {
        return None;
    };
    let dir = file.as_path().with_extension("");
    context.host.is_dir(&dir).unwrap_or(false).then(|| {
        let miss = Miss::FileAndDirectory {
            skill,
            path: path.clone(),
        };
        runtime::missed(library, address.skill(), &miss)
    })
}

/// The skill `address` names in `library`.
fn skill_of(library: &Library, address: &str) -> Option<SkillId> {
    match library::lookup(library, &address.parse::<Address>().ok()?) {
        Lookup::Found(
            Resolved::Skill(id)
            | Resolved::Module(id, _)
            | Resolved::Directory(id, _)
            | Resolved::File(id, _),
        ) => Some(id),
        Lookup::Missing(_) => None,
    }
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
            let layers = context.profile_layers(&args.runtime.packages);
            let declarations = context.declarations();
            let reading = Reading {
                library: &library,
                caller: &caller,
                layers: &layers,
                declarations: &declarations,
                consumer: runtime::consumer(&library),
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

pub(crate) fn preload(args: &PreloadArgs) -> Result<Ended, Failure> {
    let exit = if args.exit_code {
        PreloadExit::Outcome
    } else {
        PreloadExit::Success
    };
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
        consumer: runtime::consumer(&library),
    });
    let settings = context.runtime();
    let runner = settings
        .preload()
        .as_ref()
        .map(|preloads| Runner::new(&context.host, preloads, &context.project));
    let preloaded = answers.preload(
        runner.as_ref().map_err(|error| *error),
        &args.skill,
        &args.command,
    );
    print!("{}", preloaded.text);
    Ok(Ended::Preload {
        outcome: preloaded.outcome,
        exit,
    })
}
