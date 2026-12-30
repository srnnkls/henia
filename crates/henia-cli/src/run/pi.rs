//! Pi with its own agent directory. Its settings leave out the skills of
//! `~/.agents`; the instructions above the project have no such switch, so
//! when there are any Pi gets the project's from henia instead.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::Launch;
use super::home::{Home, holds, instructions, is_script, listed, project_dirs, read, user_dir};
use crate::failure::Failure;
use crate::load::Context;

/// The instruction files Pi takes the first of in each directory.
const INSTRUCTIONS: [&str; 5] = [
    "AGENTS.override.md",
    "AGENTS.md",
    "AGENTS.MD",
    "CLAUDE.md",
    "CLAUDE.MD",
];

/// The arguments that make Pi run a command instead of a session.
const COMMANDS: [&str; 8] = [
    "auth",
    "config",
    "install",
    "list",
    "mcp",
    "remove",
    "uninstall",
    "update",
];

/// The pattern in Pi's `skills` setting that drops every global skill.
const NO_SKILLS: &str = "!**";

pub(super) fn isolated(context: &Context, args: &[OsString]) -> Result<Launch, Failure> {
    let user = user_dir(context, "PI_CODING_AGENT_DIR", ".pi/agent");
    let home = Home::open(context, "pi")?;
    home.link("auth.json", &user.join("auth.json"))?;
    without_skills(context, &home)?;
    let is = |flags: &[&str]| args.iter().any(|arg| flags.iter().any(|flag| arg == flag));
    let command = args
        .first()
        .is_some_and(|arg| COMMANDS.iter().any(|name| arg == name));
    let mut launched = Vec::new();
    let (own, outside) = instructions(context, &INSTRUCTIONS);
    if outside && !command && !is(&["--no-context-files", "-nc"]) {
        launched.push("--no-context-files".into());
        // Appending a prompt keeps Pi from finding the project's own.
        let appended = project_dirs(context)
            .first()
            .map(|cwd| cwd.join(".pi/APPEND_SYSTEM.md"))
            .filter(|file| file.is_file() && !is(&["--append-system-prompt"]));
        if let Some(file) = appended {
            launched.extend(["--append-system-prompt".into(), file.into()]);
        }
        if !own.is_empty() {
            let file = home.write(&context_file(&own), &rendered(context, &own)?)?;
            launched.extend(["--append-system-prompt".into(), file.into()]);
        }
    }
    launched.extend(args.iter().cloned());
    Ok(Launch {
        args: launched,
        vars: vec![("PI_CODING_AGENT_DIR", Some(home.path("")))],
        hooks: hooks(context, &user),
    })
}

/// Adds the pattern that drops every global skill to Pi's settings, which Pi
/// writes to as well.
fn without_skills(context: &Context, home: &Home) -> Result<(), Failure> {
    let path = home.path("settings.json");
    let mut settings: Value = match context.text(&path)? {
        Some(text) => serde_json::from_str(&text)
            .map_err(|error| Failure::new(format!("{}: {error}", path.display())))?,
        None => json!({}),
    };
    let Some(table) = settings.as_object_mut() else {
        return Err(Failure::new(format!("{}: no object", path.display())));
    };
    let skills = table.entry("skills").or_insert_with(|| json!([]));
    match skills.as_array_mut() {
        Some(skills) if skills.iter().any(|pattern| pattern == NO_SKILLS) => return Ok(()),
        Some(skills) => skills.push(json!(NO_SKILLS)),
        None => *skills = json!([NO_SKILLS]),
    }
    home.write("settings.json", &format!("{settings:#}\n"))?;
    Ok(())
}

/// The file for the instructions `own`, which differ by working directory.
fn context_file(own: &[PathBuf]) -> String {
    let nearest = own.last().map_or(Path::new(""), PathBuf::as_path);
    format!("context/{}.md", henia::library::project_key(nearest))
}

/// The instructions `own` as Pi puts them in its prompt.
fn rendered(context: &Context, own: &[PathBuf]) -> Result<String, Failure> {
    let mut text = "Project-specific instructions and guidelines:".to_owned();
    for path in own {
        let file = context.text(path)?.unwrap_or_default();
        let _ = write!(
            text,
            "\n\n<project_instructions path=\"{}\">\n{}\n</project_instructions>",
            path.display(),
            file.trim_start_matches('\u{feff}')
        );
    }
    Ok(text)
}

/// The user's extensions, which hold Pi's hooks.
pub(super) fn hooks(context: &Context, user: &Path) -> Vec<String> {
    let mut found = listed(&user.join("extensions"), is_script);
    let settings = user.join("settings.json");
    let table = read(context, &settings);
    if holds(table.get("extensions")) || holds(table.get("packages")) {
        found.push(settings.display().to_string());
    }
    found
}
