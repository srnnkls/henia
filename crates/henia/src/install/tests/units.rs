use std::os::unix::fs::PermissionsExt as _;

use meros::Force;
use serde_json::{Value, json};

use super::{CLAUDE_SCHEMA, Fixture, Run, conflicted, conflicts, installed, unit_outcomes};
use crate::install::Trigger;
use crate::profile::Schemas;

const SETTINGS: &str = "p/.claude/settings.json";

/// A project henia.toml building claude's skills and config, with `tables`.
fn claude(tables: &str) -> String {
    format!("artifacts = [\"skills\", \"config\"]\n[harness.claude]\n{tables}")
}

#[test]
fn unowned_keys_survive() {
    let f = Fixture::global();
    let state = f.write(
        "home/.claude.json",
        r#"{"numStartups": 9007199254740993, "projects": {"/x": {"trust": true}}, "theme": "dark"}"#,
    );
    std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o600))
        .unwrap_or_else(|error| panic!("{state:?}: {error}"));
    let config = f.config(&claude("[shared.mcp.gh]\ncommand = \"gh-mcp\"\n"));
    let library = f.library(&["own"]);
    installed(&f.install("claude", "home/.claude", &config, &library, Force::Off));
    let got = f.read("home/.claude.json");
    for want in [
        "\"numStartups\": 9007199254740993",
        "\"/x\"",
        "\"theme\": \"dark\"",
        "\"gh\"",
    ] {
        assert!(got.contains(want), "missing {want} in {got}");
    }
    let mode = std::fs::metadata(&state)
        .unwrap_or_else(|error| panic!("{state:?}: {error}"))
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600, "mode changed");

    f.edit("home/.claude.json", |doc| {
        doc["numStartups"] = json!(10);
        doc["tipsHistory"] = json!({"a": 1});
        doc["mcpServers"]["mine"] = json!({"command": "mine"});
    });
    installed(&f.install("claude", "home/.claude", &config, &library, Force::Off));
    assert!(
        f.read("home/.claude.json").contains("\"mine\""),
        "user server lost"
    );
}

#[test]
fn owned_key_edited_conflicts() {
    let f = Fixture::project();
    let config = f.config(&claude(
        "[harness.claude.config]\nmodel = \"opus\"\nenv = { A = \"1\" }\n",
    ));
    let library = f.library(&["own"]);
    installed(&f.install("claude", "p/.claude", &config, &library, Force::Off));
    f.edit(SETTINGS, |doc| {
        doc["model"] = json!("sonnet");
        doc["theme"] = json!("light");
    });

    let outcome = f.install("claude", "p/.claude", &config, &library, Force::Off);
    assert_eq!(
        conflicts(conflicted(&outcome), &f.at(SETTINGS)),
        super::names(&["model"])
    );
    assert_eq!(
        f.json(SETTINGS)["model"],
        "sonnet",
        "a conflicting install wrote"
    );

    installed(&f.install("claude", "p/.claude", &config, &library, Force::On));
    let doc = f.json(SETTINGS);
    assert_eq!(
        (&doc["model"], &doc["theme"]),
        (&json!("opus"), &json!("light")),
        "force: {doc}"
    );
}

#[test]
fn preexisting_key_conflicts_unless_equal() {
    let f = Fixture::project();
    f.write(SETTINGS, r#"{"model": "sonnet", "env": {"A": "1"}}"#);
    let config = f.config(&claude(
        "[harness.claude.config]\nmodel = \"opus\"\nenv = { A = \"1\" }\n",
    ));
    let outcome = f.install(
        "claude",
        "p/.claude",
        &config,
        &f.library(&["own"]),
        Force::Off,
    );
    assert_eq!(
        conflicts(conflicted(&outcome), &f.at(SETTINGS)),
        super::names(&["model"])
    );
}

#[test]
fn dropped_units_are_removed() {
    let f = Fixture::project();
    let library = f.library(&["own"]);
    let first = f.config(&claude(
        "[harness.claude.config]\nmodel = \"opus\"\neffortLevel = \"high\"\nenv = { A = \"1\" }\n",
    ));
    installed(&f.install("claude", "p/.claude", &first, &library, Force::Off));
    let second = f.config(&claude(
        "[harness.claude.config]\nmodel = \"opus\"\neffortLevel = \"high\"\n",
    ));
    installed(&f.install("claude", "p/.claude", &second, &library, Force::Off));
    assert_eq!(f.json(SETTINGS).get("env"), None, "dropped key kept");

    f.edit(SETTINGS, |doc| {
        doc["model"] = json!("haiku");
        doc["theme"] = json!("x");
    });
    let none = f.config(&claude(""));
    let outcome = f.install("claude", "p/.claude", &none, &library, Force::Off);
    let report = installed(&outcome);
    assert_eq!(
        unit_outcomes(report, &f.at(SETTINGS)).get("model"),
        Some(&meros::Outcome::Released),
        "an edited key is released, not removed"
    );
    let doc = f.json(SETTINGS);
    assert_eq!(doc["model"], "haiku", "removed an edited key: {doc}");
    assert_eq!(doc["theme"], "x", "removed a user key: {doc}");
    assert_eq!(
        doc.get("effortLevel"),
        None,
        "kept a dropped owned key: {doc}"
    );
}

#[test]
fn array_entries() {
    let f = Fixture::project();
    f.write(
        SETTINGS,
        r#"{"permissions": {"allow": ["Bash(ls)"], "defaultMode": "plan"}}"#,
    );
    let library = f.library(&["own"]);
    let both = f.config(&claude(
        "[harness.claude.config]\npermissions = { allow = [\"Read\", \"Grep\"] }\n",
    ));
    installed(&f.install("claude", "p/.claude", &both, &library, Force::Off));
    f.edit(SETTINGS, |doc| {
        let allow = doc["permissions"]["allow"]
            .as_array_mut()
            .unwrap_or_else(|| panic!("allow is a list"));
        allow.push(json!("WebFetch"));
    });

    let read = f.config(&claude(
        "[harness.claude.config]\npermissions = { allow = [\"Read\"] }\n",
    ));
    installed(&f.install("claude", "p/.claude", &read, &library, Force::Off));
    let doc = f.json(SETTINGS);
    assert_eq!(
        doc["permissions"]["allow"],
        json!(["Bash(ls)", "Read", "WebFetch"]),
        "{doc}"
    );
    assert_eq!(doc["permissions"]["defaultMode"], "plan", "{doc}");
}

#[test]
fn toml_comments_kept_in_place() {
    let f = Fixture::project();
    f.write(
        "p/.codex/config.toml",
        "# mine\nmodel = \"gpt\"\n\n[projects.\"/x\"]\ntrust_level = \"trusted\"\n",
    );
    let config = f.config(
        "artifacts = [\"skills\", \"config\"]\n[harness.codex.config.mcp_servers.gh]\ncommand = \"gh-mcp\"\n",
    );
    installed(&f.install(
        "codex",
        "p/.codex",
        &config,
        &f.library(&["own"]),
        Force::Off,
    ));
    let got = f.read("p/.codex/config.toml");
    for want in ["# mine\n", "trust_level = \"trusted\"", "gh-mcp"] {
        assert!(got.contains(want), "missing {want} in {got}");
    }
}

#[test]
fn unchanged_file_is_not_rewritten() {
    let f = Fixture::project();
    let text = format!("{{\"$schema\":\"{CLAUDE_SCHEMA}\",\"model\":\"opus\"}}");
    f.write(SETTINGS, &text);
    let config = f.config(&claude("[harness.claude.config]\nmodel = \"opus\"\n"));
    installed(&f.install(
        "claude",
        "p/.claude",
        &config,
        &f.library(&["own"]),
        Force::Off,
    ));
    assert_eq!(f.read(SETTINGS), text, "an unchanged file was rewritten");
}

#[test]
fn validate_warns_on_merged_result() {
    let schemas = || {
        Schemas::pinned().with(
            CLAUDE_SCHEMA.to_owned(),
            r#"{"not": {"required": ["bogus"]}}"#.to_owned(),
        )
    };
    let f = Fixture::project();
    f.write(SETTINGS, r#"{"bogus": true}"#);
    let config = f.config(&claude("[harness.claude.config]\nmodel = \"opus\"\n"));
    let library = f.library(&["own"]);
    let run = |config| Run {
        harness: "claude",
        target: f.at("p/.claude"),
        config,
        library: &library,
        force: Force::Off,
        trigger: Trigger::Explicit,
        schemas: schemas(),
    };
    let outcome = f
        .run(&run(&config))
        .unwrap_or_else(|error| panic!("a warning harness installs: {error}"));
    assert_eq!(installed(&outcome).warnings().len(), 1, "{outcome:?}");
    assert_eq!(f.json(SETTINGS)["model"], "opus");

    let strict = Fixture::project();
    strict.write(SETTINGS, r#"{"bogus": true}"#);
    let config = strict.config(&claude(
        "strict = true\n[harness.claude.config]\nmodel = \"opus\"\n",
    ));
    let run = Run {
        target: strict.at("p/.claude"),
        ..run(&config)
    };
    assert!(
        strict.run(&run).is_err(),
        "a strict harness installed an invalid merged file"
    );
    assert_eq!(
        strict.read(SETTINGS),
        r#"{"bogus": true}"#,
        "a failed validation wrote"
    );
}

#[test]
fn yaml_merge() {
    let f = Fixture::project();
    f.write(
        "p/.omp/config.yml",
        "theme: dark\nmodelRoles:\n  default: opus\n",
    );
    let config = f.config(
        "artifacts = [\"skills\", \"config\"]\n[harness.omp.config]\nretry = { maxRetries = 3 }\n",
    );
    installed(&f.install("omp", "p/.omp", &config, &f.library(&["own"]), Force::Off));
    let doc: Value = serde_norway::from_str(&f.read("p/.omp/config.yml"))
        .unwrap_or_else(|error| panic!("config.yml is YAML: {error}"));
    assert_eq!(doc["theme"], "dark", "{doc}");
    assert_eq!(doc["modelRoles"]["default"], "opus", "{doc}");
    assert_eq!(doc["retry"]["maxRetries"], 3, "{doc}");

    let commented = format!("# mine\n{}", f.read("p/.omp/config.yml"));
    f.write("p/.omp/config.yml", &commented);
    let config = f.config(
        "artifacts = [\"skills\", \"config\"]\n[harness.omp.config]\nretry = { maxRetries = 5 }\n",
    );
    installed(&f.install("omp", "p/.omp", &config, &f.library(&["own"]), Force::Off));
    let got = f.read("p/.omp/config.yml");
    assert!(got.starts_with("# mine\n"), "the comment was lost: {got}");
    let doc: Value =
        serde_norway::from_str(&got).unwrap_or_else(|error| panic!("config.yml is YAML: {error}"));
    assert_eq!(doc["retry"]["maxRetries"], 5, "{doc}");
    assert_eq!(doc["theme"], "dark", "{doc}");
}

const DEFAULTS: &str = "[harness.claude.default_config]\neffortLevel = \"medium\"\ntheme = \"auto\"\nmodelSettings = { opus = { effortLevel = \"medium\" }, fable = { effortLevel = \"low\" } }\n";

#[test]
fn defaults_fill_only_missing_leaves() {
    let f = Fixture::project();
    f.write(
        SETTINGS,
        r#"{"effortLevel": "high", "modelSettings": {"opus": {"effortLevel": "high"}}}"#,
    );
    let config = f.config(&claude(DEFAULTS));
    let library = f.library(&["own"]);
    installed(&f.install("claude", "p/.claude", &config, &library, Force::Off));
    let doc = f.json(SETTINGS);
    assert_eq!(
        (&doc["effortLevel"], &doc["theme"]),
        (&json!("high"), &json!("auto")),
        "top-level defaults misapplied: {doc}"
    );
    assert_eq!(
        (
            &doc["modelSettings"]["opus"]["effortLevel"],
            &doc["modelSettings"]["fable"]["effortLevel"]
        ),
        (&json!("high"), &json!("low")),
        "nested defaults misapplied: {doc}"
    );

    f.write(SETTINGS, r#"{"theme": "dark"}"#);
    installed(&f.install("claude", "p/.claude", &config, &library, Force::Off));
    assert_eq!(
        f.json(SETTINGS)["theme"],
        "dark",
        "an edited default was overwritten"
    );
}

#[test]
fn force_keeps_seeded_defaults() {
    let f = Fixture::project();
    f.write(
        SETTINGS,
        r#"{"theme": "dark", "modelSettings": {"opus": {"effortLevel": "high"}}, "verbose": true}"#,
    );
    let config = f.config(&claude(
        "[harness.claude.default_config]\ntheme = \"auto\"\nmodelSettings = { opus = { effortLevel = \"medium\" } }\n",
    ));
    installed(&f.install(
        "claude",
        "p/.claude",
        &config,
        &f.library(&["own"]),
        Force::On,
    ));
    let doc = f.json(SETTINGS);
    assert_eq!(doc["theme"], "dark", "--force refilled a default: {doc}");
    assert_eq!(
        doc["modelSettings"]["opus"]["effortLevel"], "high",
        "--force refilled a nested default: {doc}"
    );
    assert_eq!(doc["verbose"], true, "{doc}");
}

#[test]
fn owned_config_wins_over_defaults() {
    let f = Fixture::project();
    let config = f.config(&claude(
        "[harness.claude.config]\nenv = { A = \"1\" }\n[harness.claude.default_config]\nenv = { A = \"2\", B = \"2\" }\n",
    ));
    let library = f.library(&["own"]);
    for force in [Force::Off, Force::On] {
        installed(&f.install("claude", "p/.claude", &config, &library, force.clone()));
        let doc = f.json(SETTINGS);
        assert_eq!(
            doc["env"]["A"], "1",
            "{force:?}: a default replaced an owned value: {doc}"
        );
    }
}

#[test]
fn unit_moved_to_defaults_is_released() {
    let f = Fixture::project();
    let library = f.library(&["own"]);
    let owned = f.config(&claude(
        "[harness.claude.config]\nmodel = \"opus\"\nenv = { A = \"1\" }\n",
    ));
    installed(&f.install("claude", "p/.claude", &owned, &library, Force::Off));
    f.edit(SETTINGS, |doc| doc["model"] = json!("sonnet"));
    let moved = f.config(&claude(
        "[harness.claude.config]\nenv = { A = \"1\" }\n[harness.claude.default_config]\nmodel = \"opus\"\n",
    ));
    installed(&f.install("claude", "p/.claude", &moved, &library, Force::Off));
    assert_eq!(
        f.json(SETTINGS)["model"],
        "sonnet",
        "a released unit was changed"
    );
}

#[test]
fn defaults_create_missing_file() {
    let f = Fixture::project();
    let config = f.config(&claude(
        "[harness.claude.default_config]\ntheme = \"auto\"\n",
    ));
    installed(&f.install(
        "claude",
        "p/.claude",
        &config,
        &f.library(&["own"]),
        Force::Off,
    ));
    assert_eq!(
        f.json(SETTINGS)["theme"],
        "auto",
        "defaults did not create the file"
    );
}
