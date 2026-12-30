//! Codex with its own `CODEX_HOME`. It finds `~/.agents/skills` from the home
//! directory all the same, so each skill there is disabled by its path.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use super::Launch;
use super::home::{Home, holds, read, user_dir};
use crate::failure::Failure;
use crate::load::Context;

pub(super) fn isolated(context: &Context, args: &[OsString]) -> Result<Launch, Failure> {
    let user = user_dir(context, "CODEX_HOME", ".codex");
    let home = Home::open(context, "codex")?;
    home.link("auth.json", &user.join("auth.json"))?;
    let mut launched = Vec::new();
    let skills = context.env.home().join(".agents/skills");
    if skills != context.project.join(".agents/skills") {
        let mut found = Vec::new();
        collect(&skills, &mut BTreeSet::new(), &mut found);
        if !found.is_empty() {
            launched.extend(["-c".into(), disabled(&found)?.into()]);
        }
    }
    launched.extend(args.iter().cloned());
    Ok(Launch {
        args: launched,
        vars: vec![("CODEX_HOME", Some(home.path("")))],
        hooks: hooks(context, &user),
    })
}

/// The `SKILL.md` files below `dir`, through links; what cannot be read is
/// no skill to Codex either.
fn collect(dir: &Path, seen: &mut BTreeSet<PathBuf>, found: &mut Vec<PathBuf>) {
    let Ok(real) = fs::canonicalize(dir) else {
        return;
    };
    if !seen.insert(real.clone()) {
        return;
    }
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, seen, found);
        } else if entry.file_name() == "SKILL.md" {
            found.push(path);
        }
    }
    seen.remove(&real);
    found.sort();
}

/// The config override that disables `skills`.
fn disabled(skills: &[PathBuf]) -> Result<String, Failure> {
    let entries = skills
        .iter()
        .map(|path| {
            let text = path
                .to_str()
                .ok_or_else(|| Failure::new(format!("{}: not UTF-8", path.display())))?;
            let path = toml::Value::String(text.to_owned());
            Ok(format!("{{path={path},enabled=false}}"))
        })
        .collect::<Result<Vec<String>, Failure>>()?;
    Ok(format!("skills.config=[{}]", entries.join(",")))
}

fn hooks(context: &Context, user: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let file = user.join("hooks.json");
    if holds(read(context, &file).get("hooks")) {
        found.push(file.display().to_string());
    }
    let file = user.join("config.toml");
    let inline = context
        .text(&file)
        .ok()
        .flatten()
        .and_then(|text| text.parse::<toml::Table>().ok())
        .and_then(|config| config.get("hooks")?.as_table().cloned())
        .is_some_and(|hooks| hooks.values().any(toml::Value::is_array));
    if inline {
        found.push(file.display().to_string());
    }
    found
}
