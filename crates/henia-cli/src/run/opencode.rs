//! `OpenCode` with its own config and home directory. Its login is in the data
//! directory, which stays.

use std::ffi::OsString;
use std::fs;
use std::path::Path;

use super::Launch;
use super::home::{Home, holds, is_script, listed, original, read, user_dir};
use crate::failure::Failure;
use crate::load::Context;

/// The directory of `OpenCode` in a config home.
const APP: &str = "opencode";

pub(super) fn isolated(context: &Context, args: &[OsString]) -> Result<Launch, Failure> {
    let config = user_dir(context, "XDG_CONFIG_HOME", ".config");
    let home = Home::open(context, APP)?;
    let own = home.dir("config")?;
    home.dir(&format!("config/{APP}"))?;
    mirror(&home, &own, &config)?;
    let mut vars = vec![
        ("XDG_CONFIG_HOME", Some(own.clone())),
        // Where it looks for .opencode, .claude and .agents; its commands
        // still see the real HOME.
        ("OPENCODE_TEST_HOME", Some(home.dir("home")?)),
    ];
    if !within_project(context, "OPENCODE_CONFIG_DIR") {
        vars.push(("OPENCODE_CONFIG_DIR", Some(own.join(APP))));
    }
    if !within_project(context, "OPENCODE_CONFIG") {
        vars.push(("OPENCODE_CONFIG", None));
    }
    Ok(Launch {
        args: args.to_vec(),
        vars,
        hooks: hooks(context, &config.join(APP)),
    })
}

/// Links every entry of the user's `config` home but `OpenCode`'s into `own`:
/// the commands an agent runs, git and gh among them, read theirs there too.
fn mirror(home: &Home, own: &Path, config: &Path) -> Result<(), Failure> {
    for dir in [own, config] {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = entry.file_name();
            if name != APP {
                let relative = Path::new("config").join(&name);
                let relative = relative.to_str().ok_or_else(|| {
                    Failure::new(format!("{}: not UTF-8", entry.path().display()))
                })?;
                home.link(relative, &config.join(&name))?;
            }
        }
    }
    Ok(())
}

/// Whether the variable `name` names something in the project.
fn within_project(context: &Context, name: &str) -> bool {
    std::path::absolute(original(name)).is_ok_and(|path| path.starts_with(&context.project))
}

/// The user's plugins, which hold `OpenCode`'s hooks.
fn hooks(context: &Context, user: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for dir in [user.to_owned(), context.env.home().join(".opencode")] {
        for plugins in ["plugin", "plugins"] {
            found.extend(listed(&dir.join(plugins), |path| {
                !path.is_dir() && is_script(path)
            }));
        }
        for file in ["opencode.json", "opencode.jsonc"] {
            let file = dir.join(file);
            if holds(read(context, &file).get("plugin")) {
                found.push(file.display().to_string());
            }
        }
    }
    found
}
