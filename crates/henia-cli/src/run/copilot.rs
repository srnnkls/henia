//! Copilot CLI with its own `COPILOT_HOME`. Its login shares a file with its
//! settings, so none is linked.

use std::ffi::OsString;

use super::Launch;
use super::home::{Home, holds, listed, read, user_dir};
use crate::failure::Failure;
use crate::load::Context;

pub(super) fn isolated(context: &Context, args: &[OsString]) -> Result<Launch, Failure> {
    let user = user_dir(context, "COPILOT_HOME", ".copilot");
    let home = Home::open(context, "github")?;
    let mut hooks = listed(&user.join("hooks"), |path| {
        path.extension()
            .is_some_and(|extension| extension == "json")
    });
    hooks.extend(
        ["settings.json", "config.json"]
            .map(|file| user.join(file))
            .iter()
            .filter(|file| holds(read(context, file).get("hooks")))
            .map(|file| file.display().to_string()),
    );
    Ok(Launch {
        args: args.to_vec(),
        vars: vec![("COPILOT_HOME", Some(home.path("")))],
        hooks,
    })
}
