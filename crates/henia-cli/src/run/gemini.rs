//! Gemini CLI with its own `GEMINI_CLI_HOME`, which stands in for the home
//! directory: its files are in `.gemini` below it.

use std::ffi::OsString;

use serde_json::json;

use super::Launch;
use super::home::{Home, holds, read, user_dir};
use crate::failure::Failure;
use crate::load::Context;

/// The files a login or an API key is in.
const LOGIN: [&str; 3] = ["oauth_creds.json", "google_accounts.json", ".env"];

pub(super) fn isolated(context: &Context, args: &[OsString]) -> Result<Launch, Failure> {
    let user = user_dir(context, "GEMINI_CLI_HOME", "").join(".gemini");
    let home = Home::open(context, "gemini")?;
    home.dir(".gemini")?;
    for file in LOGIN {
        home.link(&format!(".gemini/{file}"), &user.join(file))?;
    }
    let settings = user.join("settings.json");
    let global = read(context, &settings);
    let selected = &global["security"]["auth"]["selectedType"];
    if selected.is_string() && !home.path(".gemini/settings.json").exists() {
        let seed = json!({"security": {"auth": {"selectedType": selected}}});
        home.write(".gemini/settings.json", &format!("{seed:#}\n"))?;
    }
    let hooks = if holds(global.get("hooks")) {
        vec![settings.display().to_string()]
    } else {
        Vec::new()
    };
    Ok(Launch {
        args: args.to_vec(),
        vars: vec![("GEMINI_CLI_HOME", Some(home.path("")))],
        hooks,
    })
}
