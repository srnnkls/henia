//! Claude Code without the user's setup: `--setting-sources` drops the user's
//! settings, hooks, plugins, skills, agents and MCP servers, and one
//! `--settings` drops the instructions and MCP servers Claude finds in the
//! directories above the project. Its config directory stays, and with it the
//! login. Measured in `scopes/active/isolation/research/harnesses.md`.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use super::Launch;
use crate::failure::Failure;
use crate::load::Context;

/// The instruction files Claude reads in each directory from the working
/// directory up.
const INSTRUCTIONS: [&str; 4] = [
    "CLAUDE.md",
    "CLAUDE.local.md",
    ".claude/CLAUDE.md",
    ".claude/rules/**",
];

pub(super) fn isolated(context: &Context, args: &[OsString]) -> Result<Launch, Failure> {
    let (given, args) = split_settings(args)?;
    let mut settings = match given {
        Some(value) => settings(context, &value)?,
        None => Map::new(),
    };
    let home = config_dir(context);
    append(&mut settings, "claudeMdExcludes", excludes(context, &home)?);
    append(
        &mut settings,
        "disabledMcpjsonServers",
        outside_servers(context),
    );
    settings.insert("disableClaudeAiConnectors".to_owned(), json!(true));
    let mut launched: Vec<OsString> = vec![
        "--setting-sources".into(),
        "project,local".into(),
        "--settings".into(),
        Value::Object(settings).to_string().into(),
    ];
    launched.extend(args);
    Ok(Launch {
        args: launched,
        hooks: hooks(context, &home),
    })
}

/// The user's Claude directory.
fn config_dir(context: &Context) -> PathBuf {
    context
        .env
        .var("CLAUDE_CONFIG_DIR")
        .filter(|dir| !dir.is_empty())
        .map_or_else(|| context.env.home().join(".claude"), PathBuf::from)
}

/// The caller's `--settings` and the other arguments. Claude reads the last
/// `--settings` alone, so the caller's joins henia's instead of replacing it.
fn split_settings(args: &[OsString]) -> Result<(Option<OsString>, Vec<OsString>), Failure> {
    let mut given = None;
    let mut others = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy();
        if text == "--" {
            others.push(arg.clone());
            others.extend(args.cloned());
            break;
        }
        if text == "--setting-sources" || text.starts_with("--setting-sources=") {
            return Err(Failure::new(
                "--setting-sources would undo the project's isolation; drop it",
            ));
        }
        if text == "--settings" {
            let value = args
                .next()
                .ok_or_else(|| Failure::new("--settings needs a file or a JSON object"))?;
            given = Some(value.clone());
        } else if let Some(value) = text.strip_prefix("--settings=") {
            given = Some(value.into());
        } else {
            others.push(arg.clone());
        }
    }
    Ok((given, others))
}

/// The settings `value` holds, a JSON object or the file with one.
fn settings(context: &Context, value: &OsString) -> Result<Map<String, Value>, Failure> {
    let inline = value.to_string_lossy();
    let text = if inline.trim_start().starts_with('{') {
        inline.into_owned()
    } else {
        context.text(Path::new(value))?.ok_or_else(|| {
            Failure::new(format!("--settings {inline}: no such file or directory"))
        })?
    };
    serde_json::from_str(&text).map_err(|error| Failure::new(format!("--settings: {error}")))
}

/// Adds `values` to the array at `key`.
fn append(settings: &mut Map<String, Value>, key: &str, values: Vec<String>) {
    let entry = settings.entry(key).or_insert_with(|| json!([]));
    if !entry.is_array() {
        *entry = json!([]);
    }
    if let Some(array) = entry.as_array_mut() {
        array.extend(values.into_iter().map(Value::String));
    }
}

/// Globs for the instructions outside the project: the user's, and those in
/// each directory above it.
fn excludes(context: &Context, home: &Path) -> Result<Vec<String>, Failure> {
    let mut globs = Vec::new();
    if home != context.project.join(".claude") {
        let dir = glob(home)?;
        globs.extend(["CLAUDE.md", "rules/**"].map(|file| format!("{dir}/{file}")));
    }
    for dir in context.project.ancestors().skip(1) {
        let dir = glob(dir)?;
        let dir = dir.trim_end_matches('/');
        globs.extend(INSTRUCTIONS.map(|file| format!("{dir}/{file}")));
    }
    Ok(globs)
}

/// `path` as a glob: Claude's globs have no working escape, so `?` stands for
/// every character that could be special in one.
fn glob(path: &Path) -> Result<String, Failure> {
    let path = path
        .to_str()
        .ok_or_else(|| Failure::new(format!("{}: not UTF-8", path.display())))?;
    let literal = |c: char| c.is_alphanumeric() || !c.is_ascii() || "/._- ~".contains(c);
    Ok(path
        .chars()
        .map(|c| if literal(c) { c } else { '?' })
        .collect())
}

/// The MCP servers of the `.mcp.json` files above the project, but those the
/// project's own files name: Claude disables by name, and the nearest file
/// already wins.
fn outside_servers(context: &Context) -> Vec<String> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| context.project.clone());
    let own: BTreeSet<String> = cwd
        .ancestors()
        .take_while(|dir| dir.starts_with(&context.project))
        .chain([context.project.as_path()])
        .flat_map(|dir| servers(context, dir))
        .collect();
    let outside: BTreeSet<String> = context
        .project
        .ancestors()
        .skip(1)
        .flat_map(|dir| servers(context, dir))
        .collect();
    outside.difference(&own).cloned().collect()
}

fn servers(context: &Context, dir: &Path) -> Vec<String> {
    read(context, &dir.join(".mcp.json"))
        .get("mcpServers")
        .and_then(Value::as_object)
        .map_or_default(|servers| servers.keys().cloned().collect())
}

/// Where the user declares hooks: the settings, with their events, and each
/// enabled plugin that ships some.
fn hooks(context: &Context, home: &Path) -> Vec<String> {
    let file = home.join("settings.json");
    let settings = read(context, &file);
    if settings.get("disableAllHooks") == Some(&json!(true)) {
        return Vec::new();
    }
    let mut found = Vec::new();
    let events: Vec<&str> = events(&settings).collect();
    if !events.is_empty() {
        found.push(format!("{} ({})", file.display(), events.join(", ")));
    }
    let installed = read(context, &home.join("plugins/installed_plugins.json"));
    for (plugin, _) in settings
        .get("enabledPlugins")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter(|(_, enabled)| **enabled == json!(true))
    {
        let ships = installed["plugins"][plugin]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|install| install["installPath"].as_str())
            .any(|root| {
                ["hooks/hooks.json", ".claude-plugin/plugin.json"]
                    .iter()
                    .any(|file| {
                        let hooks = read(context, &Path::new(root).join(file));
                        hooks.get("hooks").is_some_and(|hooks| !hooks.is_null())
                    })
            });
        if ships {
            found.push(format!("plugin {plugin}"));
        }
    }
    found
}

/// The events `settings` hooks.
fn events(settings: &Value) -> impl Iterator<Item = &str> {
    settings
        .get("hooks")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter(|(_, hooks)| hooks.as_array().is_some_and(|hooks| !hooks.is_empty()))
        .map(|(event, _)| event.as_str())
}

/// The JSON at `path`, null when it cannot be read as such.
fn read(context: &Context, path: &Path) -> Value {
    context
        .text(path)
        .ok()
        .flatten()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}
