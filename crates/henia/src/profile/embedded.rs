//! The computed fields, sidecar values and config values of the embedded
//! profiles, as typed Rust (AD-4).

use serde_json::{Map, Value, json};

use super::{ComputeInput, merge};

/// A computed value; `Err` is `require`'s message.
pub(super) type Compute = fn(&ComputeInput) -> Result<Option<Value>, String>;

/// What one embedded profile computes, by field, sidecar or config file id.
#[derive(Default)]
pub(super) struct EmbeddedValues {
    pub(super) computed: &'static [(&'static str, Compute)],
    sidecars: &'static [(&'static str, Compute)],
    config: &'static [(&'static str, Compute)],
}

impl EmbeddedValues {
    pub(super) fn sidecar(&self, id: &str) -> Option<Compute> {
        find(self.sidecars, id)
    }

    pub(super) fn config(&self, id: &str) -> Option<Compute> {
        find(self.config, id)
    }
}

fn find(values: &[(&str, Compute)], id: &str) -> Option<Compute> {
    values
        .iter()
        .find(|(name, _)| *name == id)
        .map(|(_, compute)| *compute)
}

/// The values of the embedded profile `name`; none for another profile.
pub(super) fn values(name: &str) -> EmbeddedValues {
    match name {
        "agentskills" | "claude-upload" | "github" => EmbeddedValues {
            computed: &[("allowed-tools", allowed_tools)],
            ..EmbeddedValues::default()
        },
        "claude" => EmbeddedValues {
            computed: &[
                ("allowed-tools", allowed_tools),
                ("disallowed-tools", disallowed_tools),
                ("model", model),
                ("user-invocable", |input| Ok(user_invocable(input))),
                ("disable-model-invocation", disable_model_invocation),
            ],
            sidecars: &[],
            config: &[
                ("main", claude_settings),
                ("statusline", |input| Ok(statusline_script(input))),
                ("mcp", claude_mcp),
                ("user", claude_mcp),
            ],
        },
        "chatgpt" => EmbeddedValues {
            sidecars: &[("openai", |input| Ok(Some(openai(input))))],
            ..EmbeddedValues::default()
        },
        "codex" => EmbeddedValues {
            computed: &[],
            sidecars: &[("openai", |input| Ok(Some(openai(input))))],
            config: &[("main", codex_config)],
        },
        "cursor" => EmbeddedValues {
            computed: &[("disable-model-invocation", disable_model_invocation)],
            ..EmbeddedValues::default()
        },
        "omp" => EmbeddedValues {
            computed: &[("disable-model-invocation", disable_model_invocation)],
            sidecars: &[],
            config: &[("mcp", omp_mcp)],
        },
        "pi" => EmbeddedValues {
            computed: &[
                ("allowed-tools", allowed_tools),
                ("disable-model-invocation", disable_model_invocation),
            ],
            sidecars: &[],
            config: &[("mcp", pi_mcp)],
        },
        _ => EmbeddedValues::default(),
    }
}

/// `value[key]` unless unset or null.
fn field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.get(key).filter(|value| !value.is_null())
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    field(value, key).and_then(Value::as_str)
}

/// The first of `keys` `input` sets.
fn first<'a>(input: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    keys.iter().find_map(|key| field(input, key))
}

/// The tools of `value`, translated through `ctx.tools`.
fn tools(input: &ComputeInput, value: Option<&Value>) -> Result<Option<Value>, String> {
    value
        .map(|value| super::compile::tool_list(value, field(input.get("ctx"), "tools")))
        .transpose()
        .map(|tools| tools.map(Value::String))
}

fn allowed_tools(input: &ComputeInput) -> Result<Option<Value>, String> {
    let declared = first(
        input.get("input"),
        &["tools", "allowed_tools", "allowed-tools"],
    );
    tools(input, declared)
}

fn disallowed_tools(input: &ComputeInput) -> Result<Option<Value>, String> {
    let declared = first(
        input.get("input"),
        &["disallowed_tools", "disallowed-tools"],
    );
    tools(input, declared)
}

fn model(input: &ComputeInput) -> Result<Option<Value>, String> {
    let Some(tier) = field(input.get("input"), "model_tier") else {
        return Ok(None);
    };
    let variable = tier
        .as_str()
        .and_then(|tier| field(input.get("ctx"), "variables")?.get(format!("model_{tier}")))
        .filter(|model| !model.is_null() && model.as_str() != Some(""));
    variable
        .cloned()
        .map(Some)
        .ok_or_else(|| "model_tier has no configured model variable".to_owned())
}

fn user_invocable(input: &ComputeInput) -> Option<Value> {
    field(input.get("settings"), "user_invocable").cloned()
}

fn disable_model_invocation(input: &ComputeInput) -> Result<Option<Value>, String> {
    field(input.get("settings"), "auto_invoke")
        .map(|auto| {
            auto.as_bool()
                .map(|auto| Value::Bool(!auto))
                .ok_or_else(|| "auto_invoke must be a boolean".to_owned())
        })
        .transpose()
}

/// `agents/openai.yaml`: `native.openai` with `auto_invoke` as its policy's
/// `allow_implicit_invocation` unless the native policy sets it.
fn openai(input: &ComputeInput) -> Value {
    let openai = field(input.get("native"), "openai")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let policy = match field(input.get("settings"), "auto_invoke") {
        None => json!({}),
        Some(auto) => {
            let native = field(&openai, "policy")
                .cloned()
                .unwrap_or_else(|| json!({}));
            json!({"policy": merge(json!({"allow_implicit_invocation": auto}), native, true)})
        }
    };
    merge(openai, policy, true)
}

/// Claude's `settings.json`: the status line.
fn claude_settings(input: &ComputeInput) -> Result<Option<Value>, String> {
    let Some(line) = field(input.get("harness"), "statusline") else {
        return Ok(None);
    };
    let sources = ["command", "script", "file"]
        .iter()
        .filter(|key| field(line, key).is_some())
        .count();
    if sources != 1 {
        return Err("statusline takes exactly one of command, script or file".to_owned());
    }
    let ctx = input.get("ctx");
    let command = field(line, "command").cloned().unwrap_or_else(|| {
        let script = if text(ctx, "install") == Some("project") {
            let dir = text(ctx, "install_dir")
                .filter(|dir| !dir.is_empty())
                .unwrap_or(".claude");
            format!(
                "\"${{CLAUDE_PROJECT_DIR:-$(git rev-parse --show-toplevel 2>/dev/null || pwd)}}/{dir}/statusline.sh\""
            )
        } else {
            "\"${CLAUDE_CONFIG_DIR:-$HOME/.claude}/statusline.sh\"".to_owned()
        };
        Value::String(script)
    });
    Ok(Some(json!({"statusLine": {
        "type": "command",
        "command": command,
        "padding": line.get("padding"),
        "refreshInterval": line.get("refresh_interval"),
        "hideVimModeIndicator": line.get("hide_vim_mode"),
    }})))
}

/// The status line script a profile deploys.
fn statusline_script(input: &ComputeInput) -> Option<Value> {
    field(input.get("harness"), "statusline")
        .and_then(|line| field(line, "content"))
        .cloned()
}

/// `{key: {name: server(s)}}` over the servers of `shared.mcp`.
fn servers(
    input: &ComputeInput,
    key: &str,
    server: fn(&Value) -> Result<Value, String>,
) -> Result<Option<Value>, String> {
    let servers = match field(input.get("shared"), "mcp") {
        None => Map::new(),
        Some(Value::Object(mcp)) => mcp
            .iter()
            .map(|(name, s)| Ok((name.clone(), server(s)?)))
            .collect::<Result<_, String>>()?,
        Some(_) => return Err("shared.mcp must be a table".to_owned()),
    };
    Ok(Some(json!({key: servers})))
}

/// `table` with each text value rewritten by `rewrite`.
fn rewritten(table: &Value, rewrite: fn(&str) -> String) -> Value {
    match table {
        Value::Object(table) => Value::Object(
            table
                .iter()
                .map(|(key, value)| {
                    let value = value
                        .as_str()
                        .map_or_else(|| value.clone(), |text| Value::String(rewrite(text)));
                    (key.clone(), value)
                })
                .collect(),
        ),
        other => other.clone(),
    }
}

/// `$NAME` as `${NAME}`.
fn braced(value: &str) -> String {
    value
        .strip_prefix('$')
        .map_or_else(|| value.to_owned(), |name| format!("${{{name}}}"))
}

/// `$NAME` and `Bearer $NAME` with the name braced.
fn braced_header(value: &str) -> String {
    match value.strip_prefix("Bearer $") {
        Some(name) => format!("Bearer ${{{name}}}"),
        None => braced(value),
    }
}

fn unprefixed(value: &str) -> String {
    value.strip_prefix('$').unwrap_or(value).to_owned()
}

fn claude_mcp(input: &ComputeInput) -> Result<Option<Value>, String> {
    servers(input, "mcpServers", |s| {
        let mut server = braced_server(s);
        server.insert("type".to_owned(), json!(field(s, "url").map(|_| "http")));
        Ok(Value::Object(server))
    })
}

fn pi_mcp(input: &ComputeInput) -> Result<Option<Value>, String> {
    servers(input, "mcpServers", |s| Ok(Value::Object(braced_server(s))))
}

/// A server with its env and header references braced.
fn braced_server(s: &Value) -> Map<String, Value> {
    let mut server = command_server(s);
    server.insert(
        "env".to_owned(),
        json!(field(s, "env").map(|env| rewritten(env, braced))),
    );
    server.insert(
        "headers".to_owned(),
        json!(field(s, "headers").map(|headers| rewritten(headers, braced_header))),
    );
    server
}

/// A server's `command`, `args` and `url`.
fn command_server(s: &Value) -> Map<String, Value> {
    ["command", "args", "url"]
        .into_iter()
        .map(|key| (key.to_owned(), s.get(key).cloned().unwrap_or(Value::Null)))
        .collect()
}

fn omp_mcp(input: &ComputeInput) -> Result<Option<Value>, String> {
    servers(input, "mcpServers", |s| {
        let mut server = command_server(s);
        let transport = if field(s, "url").is_some() {
            "http"
        } else {
            "stdio"
        };
        server.insert("type".to_owned(), json!(transport));
        server.insert(
            "env".to_owned(),
            json!(field(s, "env").map(|env| rewritten(env, unprefixed))),
        );
        let header = |value: &str| match value.strip_prefix("Bearer $") {
            Some(name) => format!("!printf 'Bearer %s' \"${name}\""),
            None => unprefixed(value),
        };
        server.insert(
            "headers".to_owned(),
            json!(field(s, "headers").map(|headers| rewritten(headers, header))),
        );
        Ok(Value::Object(server))
    })
}

/// Codex's `config.toml`: its MCP servers, references forwarded by name.
fn codex_config(input: &ComputeInput) -> Result<Option<Value>, String> {
    servers(input, "mcp_servers", |s| {
        let mut server = command_server(s);
        let pairs = |key: &str| -> Vec<(String, Value)> {
            field(s, key)
                .and_then(Value::as_object)
                .map(|table| {
                    table
                        .iter()
                        .map(|(key, value)| (key.clone(), value.clone()))
                        .collect()
                })
                .unwrap_or_default()
        };
        let reference = |value: &Value| value.as_str().is_some_and(|text| text.starts_with('$'));
        let some = |items: Vec<(String, Value)>| {
            (!items.is_empty()).then(|| Value::Object(items.into_iter().collect()))
        };
        if field(s, "env").is_some() {
            let env = pairs("env");
            if env
                .iter()
                .any(|(key, value)| reference(value) && value.as_str() != Some(&format!("${key}")))
            {
                return Err("codex forwards environment variables by name only; write each reference as \"$NAME\" of its own name".to_owned());
            }
            let (refs, literal): (Vec<_>, Vec<_>) =
                env.into_iter().partition(|(_, value)| reference(value));
            server.insert(
                "env".to_owned(),
                Value::Object(literal.into_iter().collect()),
            );
            let names: Vec<Value> = refs
                .into_iter()
                .map(|(key, _)| Value::String(key))
                .collect();
            server.insert(
                "env_vars".to_owned(),
                json!((!names.is_empty()).then_some(names)),
            );
        }
        if field(s, "headers").is_some() {
            let headers = pairs("headers");
            let literal = headers
                .iter()
                .filter(|(_, value)| !value.as_str().is_some_and(|text| text.contains('$')))
                .cloned()
                .collect();
            let refs = headers
                .iter()
                .filter_map(|(key, value)| {
                    let name = value.as_str()?.strip_prefix('$')?;
                    Some((key.clone(), Value::String(name.to_owned())))
                })
                .collect();
            let bearer = headers.iter().find_map(|(key, value)| {
                let name = value.as_str()?.strip_prefix("Bearer $")?;
                key.eq_ignore_ascii_case("authorization").then_some(name)
            });
            server.insert("http_headers".to_owned(), json!(some(literal)));
            server.insert("env_http_headers".to_owned(), json!(some(refs)));
            server.insert("bearer_token_env_var".to_owned(), json!(bearer));
        }
        Ok(Value::Object(server))
    })
}
