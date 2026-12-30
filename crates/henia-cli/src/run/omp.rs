//! Oh My Pi with its own agent directory and one settings overlay, which turns
//! off the source that reads `~/.agents`.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::Launch;
use super::home::{Home, instructions, is_script, listed, original, project_dirs, user_dir};
use crate::failure::Failure;
use crate::load::Context;

/// The instruction files Oh My Pi takes the first of in each directory.
const INSTRUCTIONS: [&str; 2] = ["AGENTS.md", "CLAUDE.md"];

pub(super) fn isolated(context: &Context, args: &[OsString]) -> Result<Launch, Failure> {
    if args.iter().any(|arg| {
        let arg = arg.to_string_lossy();
        arg == "--profile" || arg.starts_with("--profile=")
    }) {
        return Err(Failure::new(
            "--profile would undo the project's isolation; drop it",
        ));
    }
    let user = agent_dir(context);
    let home = Home::open(context, "omp")?;
    // The database holds the logins, and no setting once a config.yml
    // exists: without one Oh My Pi would move old settings out of it.
    home.link("agent.db", &user.join("agent.db"))?;
    if !home.path("config.yml").exists() {
        home.write("config.yml", "{}\n")?;
    }
    let (own, outside) = instructions(context, &INSTRUCTIONS);
    if outside && !own.is_empty() {
        home.write("AGENTS.md", &imports(&own))?;
    } else {
        home.remove("AGENTS.md")?;
    }
    let overlay = home.write("isolation.yml", &overlay(context, outside))?;
    let mut hooks = Vec::new();
    for dir in ["extensions", "hooks/pre", "hooks/post"] {
        hooks.extend(listed(&user.join(dir), is_script));
    }
    Ok(Launch {
        args: args.to_vec(),
        vars: vec![
            ("PI_CODING_AGENT_DIR", Some(home.path(""))),
            ("PI_CONFIG_FILES", Some(overlay)),
            ("OMP_PROFILE", None),
            ("PI_PROFILE", None),
        ],
        hooks,
    })
}

/// The user's agent directory, that of the profile in effect.
fn agent_dir(context: &Context) -> PathBuf {
    let profile = ["OMP_PROFILE", "PI_PROFILE"]
        .into_iter()
        .map(original)
        .find(|profile| !profile.is_empty() && profile != "default");
    match profile {
        Some(profile) => context
            .env
            .home()
            .join(".omp/profiles")
            .join(profile)
            .join("agent"),
        None => user_dir(context, "PI_CODING_AGENT_DIR", ".omp/agent"),
    }
}

/// The settings that outrank the project's: what the project turns off stays
/// off, and its own `.agents/skills` come back by their paths.
fn overlay(context: &Context, outside: bool) -> String {
    let config: Value = context
        .text(&context.project.join(".omp/config.yml"))
        .ok()
        .flatten()
        .and_then(|text| serde_norway::from_str(&text).ok())
        .unwrap_or_default();
    let listed = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let mut providers = listed(&config["disabledProviders"]);
    let mut skills = listed(&config["skills"]["customDirectories"]);
    let off: &[&str] = if outside {
        &["agents", "agents-md", "claude-md"]
    } else {
        &["agents"]
    };
    providers.extend(off.iter().map(|provider| json!(provider)));
    let shared = context.env.home().join(".agents/skills");
    skills.extend(
        project_dirs(context)
            .iter()
            .map(|dir| dir.join(".agents/skills"))
            .filter(|dir| dir.is_dir() && *dir != shared)
            .map(|dir| json!(dir)),
    );
    // YAML reads JSON.
    format!(
        "{:#}\n",
        json!({"disabledProviders": providers, "skills": {"customDirectories": skills}})
    )
}

/// The user-level instructions that import the project's `own`.
fn imports(own: &[PathBuf]) -> String {
    let mut text = String::new();
    for path in own {
        let _ = writeln!(text, "@{}\n", import(path));
    }
    text
}

fn import(path: &Path) -> String {
    path.display().to_string().replace(' ', "\\ ")
}
