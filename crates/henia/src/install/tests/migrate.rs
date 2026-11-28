use std::collections::BTreeSet;

use meros::Force;
use serde_json::json;

use super::{Fixture, conflicted, go_manifest, harness_config, installed, parked_key, parsed};
use crate::host::System;
use crate::install::migrate::go_hash;
use crate::install::{
    GoUnitId, InstallOutcome, InstallRecord, Migration, Report, Units, uninstall,
};
use crate::name::Sha256;
use crate::profile::StructuredFormat;

/// `~/.claude/settings.json` as henia-go v0.1.0-alpha.37 wrote it.
const GO_SETTINGS: &str = r#"{
  "$schema": "https://www.schemastore.org/claude-code-settings.json",
  "big": 9007199254740993,
  "env": {
    "PLAIN": "p",
    "URL": "https://x.test/?a=1&b=<2>"
  },
  "huge": 1e+21,
  "model": "opus&<sonnet>",
  "ratio": 0.1,
  "round": 100,
  "tiny": 1e-7
}
"#;

/// The units henia-go recorded for `GO_SETTINGS` in `claude.units.json`.
const SETTINGS_UNITS: [(&str, &str); 8] = [
    (
        "$schema",
        "bc18a3be14e5ef549f4fbbda3a4cc94fc055465755798f9d7e73998aeeb7332f",
    ),
    (
        "big",
        "a1c367c29158357e62a3ff5d3e800fb7698a22396439dbc0a9d4929322afd35d",
    ),
    (
        "env",
        "0951290c0dae147d8d36964a54a6da5400f045b1b6faabf03d2b58646d501ff3",
    ),
    (
        "huge",
        "241c4643fa70b1dcde1205b71be4e3bebb17e9f880c8e1a33d0ead6c27271d3c",
    ),
    (
        "model",
        "0b11aaaaafd320dbe3abfad36170d3d65b8f4eafc6fa9452214c77e62059551e",
    ),
    (
        "ratio",
        "14be4b45f18e0d8c67b4f719b5144eee88497e413709d11d85b096d8e2346310",
    ),
    (
        "round",
        "ad57366865126e55649ecb23ae1d48887544976efea46a48eb5d85a6eeb4d306",
    ),
    (
        "tiny",
        "5b33e02f2c5103a05d32f6ba9cb058294452bfbf393967f68bb30c1bdcbbab22",
    ),
];

/// `~/.codex/config.toml` as henia-go v0.1.0-alpha.37 wrote it.
const GO_CONFIG: &str = "clock = 07:32:00
day = 1979-05-27
fraction = 1979-05-27T00:32:00.999999-07:00
huge = 1000000000000000000000.0
local = 1979-05-27T07:32:00
model = 'gpt&<5>'
offset = 1979-05-27T07:32:00Z
ratio = 0.5
round = 100.0
";

/// The units henia-go recorded for `GO_CONFIG` in `codex.units.json`.
const CONFIG_UNITS: [(&str, &str); 9] = [
    (
        "clock",
        "87ab05a1c6834726998ec2bcb7361bc265ba23a1a7db1fab57e271089497cc86",
    ),
    (
        "day",
        "1e2d3de028c0025e0a54e7a55c51cd28514ea54768feb1a3cb69e26cf83fdc2e",
    ),
    (
        "fraction",
        "5bd6d3917682a5c28512dec2e9eb2944845e8d8650a39553965c5c9d9001f20d",
    ),
    (
        "huge",
        "241c4643fa70b1dcde1205b71be4e3bebb17e9f880c8e1a33d0ead6c27271d3c",
    ),
    (
        "local",
        "67ffab55f8a858fb62a3a2ef669bd604d25d7e2b9de582c6ad350bc680ececa0",
    ),
    (
        "model",
        "25448e14d1b7145e3692febc209917adc39f057293a9962092b0a1128fc6da7a",
    ),
    (
        "offset",
        "db0d5acb0c9dfeadebb9caf0e0c6ab27607ed4a16f4fc245b37dcec3f3335563",
    ),
    (
        "ratio",
        "d2cbad71ff333de67d07ec676e352ab7f38248eb69c942950157220607c55e84",
    ),
    (
        "round",
        "ad57366865126e55649ecb23ae1d48887544976efea46a48eb5d85a6eeb4d306",
    ),
];

/// The recorded units of `units` whose value in `document` hashes otherwise.
fn differing(format: StructuredFormat, document: &str, units: &[(&str, &str)]) -> BTreeSet<String> {
    units
        .iter()
        .filter(|(unit, hash)| {
            go_hash(format, document.as_bytes(), &[unit]) != Some(parsed::<Sha256>(hash))
        })
        .map(|(unit, _)| (*unit).to_owned())
        .collect()
}

#[test]
fn go_hash_matches_henia_go_records() {
    assert_eq!(
        differing(StructuredFormat::Json, GO_SETTINGS, &SETTINGS_UNITS),
        BTreeSet::new(),
        "units of henia-go's settings.json hash otherwise than henia-go recorded"
    );
    assert_eq!(
        differing(StructuredFormat::Toml, GO_CONFIG, &CONFIG_UNITS),
        BTreeSet::new(),
        "units of henia-go's config.toml hash otherwise than henia-go recorded"
    );

    // Rewrites of henia-go's files; henia-go's next install conflicts on
    // exactly the listed units: json.Number keeps the number's text, and a
    // map hashes with its keys sorted.
    let settings = r#"{
  "$schema": "https://www.schemastore.org/claude-code-settings.json",
  "big": 9007199254740993,
  "env": {"URL": "https://x.test/?a=1&b=<2>", "PLAIN": "p"},
  "huge": 1E21,
  "model": "opus&<sonnet>",
  "ratio": 0.10,
  "round": 100.0,
  "tiny": 1e-7
}"#;
    assert_eq!(
        differing(StructuredFormat::Json, settings, &SETTINGS_UNITS),
        super::names(&["huge", "ratio", "round"]),
    );
    // go-toml decodes floats to float64 and offset datetimes to time.Time,
    // while a local time keeps its written precision.
    let config = "clock = 07:32:00.000
day = 1979-05-27
fraction = 1979-05-27T00:32:00.999999000-07:00
huge = 1e21
local = 1979-05-27 07:32:00
model = \"gpt&<5>\"
offset = 1979-05-27T07:32:00+00:00
ratio = 5e-1
round = 1e2
";
    assert_eq!(
        differing(StructuredFormat::Toml, config, &CONFIG_UNITS),
        super::names(&["clock"]),
    );
}

const SETTINGS: &str = "p/.claude/settings.json";
const PARKED_SETTINGS: &str = "p/.claude-old/settings.json";

/// henia-go's `settings.json` holding `ratio`, and the units it recorded.
fn go_settings(ratio: &str) -> String {
    format!(
        "{{\n  \"$schema\": \"https://www.schemastore.org/claude-code-settings.json\",\n  \"model\": \"opus&<sonnet>\",\n  \"ratio\": {ratio}\n}}\n"
    )
}

/// henia-go's `.units` record of `go_settings("0.1")` at `file`.
fn go_units(file: &std::path::Path) -> String {
    go_units_of(file, &["$schema", "model", "ratio"])
}

/// henia-go's `.units` record of the `names` units of `go_settings("0.1")`
/// at `file`.
fn go_units_of(file: &std::path::Path, names: &[&str]) -> String {
    let unit = |name: &str| {
        let hash = SETTINGS_UNITS
            .iter()
            .find(|(unit, _)| *unit == name)
            .map_or_else(|| unreachable!(), |(_, hash)| *hash);
        (format!("{{\"path\":[\"{name}\"]}}"), json!(hash))
    };
    let units: serde_json::Map<String, serde_json::Value> =
        names.iter().copied().map(unit).collect();
    let record: serde_json::Map<String, serde_json::Value> =
        [(file.to_string_lossy().into_owned(), units.into())]
            .into_iter()
            .collect();
    serde_json::to_string_pretty(&record).unwrap_or_else(|error| panic!("units encode: {error}"))
}

/// The units of `file` a set's meros record holds.
fn meros_units(units: &Units, file: &std::path::Path) -> BTreeSet<String> {
    match units {
        Units::Meros(records) => records
            .iter()
            .find(|(path, _)| path.as_path() == file)
            .map(|(_, record)| {
                record
                    .entries
                    .keys()
                    .map(|key| key.as_str().to_owned())
                    .collect()
            })
            .unwrap_or_default(),
        other => panic!("not migrated to meros records: {other:?}"),
    }
}

/// Writes each `(name, text)` install record file of `f`.
fn write_records(f: &Fixture, records: &[(String, String)]) {
    for (name, text) in records {
        let path = f.record(name);
        std::fs::create_dir_all(path.parent().unwrap_or(&path))
            .unwrap_or_else(|error| panic!("{path:?}: {error}"));
        std::fs::write(&path, text).unwrap_or_else(|error| panic!("{path:?}: {error}"));
    }
}

/// What `report` says the migration did to `file`.
fn migration_of<'a>(report: &'a Report, file: &std::path::Path) -> &'a Migration {
    report
        .migrated
        .iter()
        .find(|(path, _)| path.as_path() == file)
        .map_or_else(
            || panic!("{file:?} is not migrated: {:?}", report.migrated),
            |(_, migration)| migration,
        )
}

#[test]
fn first_install_migrates_every_henia_go_units_file() {
    let f = Fixture::project();
    let active = f.at("p/.claude");
    let old = f.at("p/.claude-old");
    let key = parked_key(&old);
    f.write(SETTINGS, &go_settings("0.25"));
    f.write(PARKED_SETTINGS, &go_settings("0.1"));
    let records = [
        ("claude.json".to_owned(), go_manifest(&active, &[], &[])),
        ("claude.units.json".to_owned(), go_units(&f.at(SETTINGS))),
        (format!("claude@{key}.json"), go_manifest(&old, &[], &[])),
        (
            format!("claude@{key}.units.json"),
            go_units(&f.at(PARKED_SETTINGS)),
        ),
    ];
    write_records(&f, &records);
    let config = f.config(
        "artifacts = [\"skills\", \"config\"]\n[harness.claude]\n[harness.claude.config]\nmodel = \"sonnet\"\n",
    );
    let library = f.library(&["own"]);

    let outcome = f.install("claude", "p/.claude", &config, &library, Force::Off);
    let report = installed(&outcome);
    let migration = migration_of(report, &f.at(SETTINGS));
    assert!(
        migration.adopted.iter().any(|key| key.as_str() == "model"),
        "the unchanged model is not adopted: {migration:?}"
    );
    assert_eq!(
        migration.user_owned,
        vec![GoUnitId("{\"path\":[\"ratio\"]}".to_owned())],
        "the edited ratio is not the one user-owned unit"
    );
    let doc = f.json(SETTINGS);
    assert_eq!(
        (&doc["model"], &doc["ratio"]),
        (&json!("sonnet"), &json!(0.25)),
        "the adopted unit is not updated or the user-owned one not kept: {doc}"
    );

    for name in [
        "claude.units.json".to_owned(),
        format!("claude@{key}.units.json"),
    ] {
        assert!(
            !f.record(&name).exists() && f.record(&format!("{name}.migrated")).exists(),
            "{name} is not renamed to {name}.migrated"
        );
    }
    let record = InstallRecord::read(&System, parsed("claude"), f.location())
        .unwrap_or_else(|error| panic!("the records read: {error}"));
    let set = record.active().unwrap_or_else(|| panic!("no active set"));
    assert!(
        !meros_units(&set.units, &f.at(SETTINGS)).contains("ratio"),
        "the user-owned ratio is recorded"
    );
    let parked = record
        .parked()
        .get(&parsed(&key))
        .unwrap_or_else(|| panic!("the parked set is gone: {record:?}"));
    let units = meros_units(&parked.units, &f.at(PARKED_SETTINGS));
    assert!(
        units.contains("model") && units.contains("ratio"),
        "the parked set's unchanged units are not adopted: {units:?}"
    );

    let rerun = f.install("claude", "p/.claude", &config, &library, Force::Off);
    assert!(
        installed(&rerun).migrated.is_empty(),
        "a rerun migrated renamed units files again: {:?}",
        installed(&rerun).migrated
    );
}

/// `~/.claude/settings.json` as henia-go v0.1.0-alpha.37 wrote it from
/// `model = "opus"` and `permissions = { allow = ["Bash(ls:*)", "Read(~/x)", "WebFetch"] }`.
const GO_ALLOW_SETTINGS: &str = r#"{
  "$schema": "https://www.schemastore.org/claude-code-settings.json",
  "model": "opus",
  "permissions": {
    "allow": [
      "Bash(ls:*)",
      "Read(~/x)",
      "WebFetch"
    ]
  }
}
"#;

/// The element unit ids henia-go recorded for `GO_ALLOW_SETTINGS`'s
/// `permissions.allow` entries.
const BASH_ELEM: &str = "{\"path\":[\"permissions\",\"allow\"],\"elem\":true}#4e642c17f748a09c8abf39487250cc2afefef5942ab8d045f73d0e6c5dcfcd93";
const READ_ELEM: &str = "{\"path\":[\"permissions\",\"allow\"],\"elem\":true}#261381f6610c96944f4a642bce0f42a8bc12281ef77911aed58d7fdddf15cb44";
const WEBFETCH_ELEM: &str = "{\"path\":[\"permissions\",\"allow\"],\"elem\":true}#e67d4b52ff22c2e06ed43c06b8022ec28381a520315a44a4f797bbb74a3ab3e9";

/// henia-go's `.units` record of `GO_ALLOW_SETTINGS` at `file`.
fn go_allow_units(file: &std::path::Path) -> String {
    let units = json!({
        "{\"path\":[\"$schema\"]}": "bc18a3be14e5ef549f4fbbda3a4cc94fc055465755798f9d7e73998aeeb7332f",
        "{\"path\":[\"model\"]}": "242dbbf670c011d544cda19dacb3c55bfe51a769e1cc083b365e792538ceb90e",
        READ_ELEM: "261381f6610c96944f4a642bce0f42a8bc12281ef77911aed58d7fdddf15cb44",
        BASH_ELEM: "4e642c17f748a09c8abf39487250cc2afefef5942ab8d045f73d0e6c5dcfcd93",
        WEBFETCH_ELEM: "e67d4b52ff22c2e06ed43c06b8022ec28381a520315a44a4f797bbb74a3ab3e9",
    });
    serde_json::to_string_pretty(&json!({ file.to_string_lossy(): units }))
        .unwrap_or_else(|error| panic!("units encode: {error}"))
}

#[test]
fn list_elements_migrate_by_value() {
    let f = Fixture::project();
    let active = f.at("p/.claude");
    f.write(
        SETTINGS,
        &GO_ALLOW_SETTINGS
            .replace("      \"Read(~/x)\",\n", "")
            .replace("\"WebFetch\"", "\"WebFetch(domain:x.test)\""),
    );
    write_records(
        &f,
        &[
            ("claude.json".to_owned(), go_manifest(&active, &[], &[])),
            (
                "claude.units.json".to_owned(),
                go_allow_units(&f.at(SETTINGS)),
            ),
        ],
    );
    let config = f.config(
        "artifacts = [\"skills\", \"config\"]\n[harness.claude]\n[harness.claude.config]\nmodel = \"opus\"\npermissions = { allow = [\"Read(~/x)\", \"WebFetch\"] }\n",
    );
    let library = f.library(&["own"]);

    let outcome = f.install("claude", "p/.claude", &config, &library, Force::Off);
    let migration = migration_of(installed(&outcome), &f.at(SETTINGS));
    let adopted_elements = migration
        .adopted
        .iter()
        .filter(|key| key.as_str().starts_with("permissions.allow"))
        .count();
    assert_eq!(
        adopted_elements, 1,
        "not exactly the unchanged Bash(ls:*) entry is adopted: {migration:?}"
    );
    assert_eq!(
        migration
            .user_owned
            .iter()
            .cloned()
            .collect::<BTreeSet<_>>(),
        [READ_ELEM, WEBFETCH_ELEM]
            .into_iter()
            .map(|id| GoUnitId(id.to_owned()))
            .collect(),
        "the removed Read(~/x) and edited WebFetch are not the user-owned units"
    );
    let allow = f.json(SETTINGS)["permissions"]["allow"].clone();
    let entries: BTreeSet<&str> = allow
        .as_array()
        .unwrap_or_else(|| panic!("allow is a list: {allow}"))
        .iter()
        .filter_map(serde_json::Value::as_str)
        .collect();
    assert!(
        !entries.contains("Bash(ls:*)") && entries.contains("WebFetch(domain:x.test)"),
        "the adopted entry is not removed with the config or the user's edit is not kept: {allow}"
    );
    assert!(
        entries.contains("Read(~/x)"),
        "the declared entry the user removed is not added back: {allow}"
    );
}

#[test]
fn interrupted_migration_adopts_over_its_meros_record() {
    let f = Fixture::project();
    let active = f.at("p/.claude");
    f.write(SETTINGS, &go_settings("0.1"));
    write_records(
        &f,
        &[
            ("claude.json".to_owned(), go_manifest(&active, &[], &[])),
            ("claude.units.json".to_owned(), go_units(&f.at(SETTINGS))),
        ],
    );
    let library = f.library(&["own"]);
    let config = |model: &str| {
        f.config(&format!(
            "artifacts = [\"skills\", \"config\"]\n[harness.claude]\n[harness.claude.config]\nmodel = \"{model}\"\n"
        ))
    };
    installed(&f.install(
        "claude",
        "p/.claude",
        &config("sonnet"),
        &library,
        Force::Off,
    ));
    // Interrupted before the rename: the units file beside the meros record
    // that already owns model, now "sonnet" and no longer henia-go's value.
    std::fs::rename(
        f.record("claude.units.json.migrated"),
        f.record("claude.units.json"),
    )
    .unwrap_or_else(|error| panic!("the units file is restored: {error}"));
    assert!(
        f.record("claude.meros.json").exists(),
        "the first install wrote no meros record"
    );
    let record = InstallRecord::read(&System, parsed("claude"), f.location())
        .unwrap_or_else(|error| panic!("the records read: {error}"));
    let set = record.active().unwrap_or_else(|| panic!("no active set"));
    assert!(
        matches!(set.units, Units::Legacy(_)),
        "a set with a units file and a meros record is not Legacy: {:?}",
        set.units
    );

    let rerun = f.install(
        "claude",
        "p/.claude",
        &config("haiku"),
        &library,
        Force::Off,
    );
    installed(&rerun);
    assert_eq!(
        f.json(SETTINGS)["model"],
        json!("haiku"),
        "the earlier owned model is not updated"
    );
    let record = InstallRecord::read(&System, parsed("claude"), f.location())
        .unwrap_or_else(|error| panic!("the records read: {error}"));
    let set = record.active().unwrap_or_else(|| panic!("no active set"));
    let units = meros_units(&set.units, &f.at(SETTINGS));
    assert!(
        units.contains("model"),
        "the earlier owned model is not kept owned: {units:?}"
    );
    assert!(
        !f.record("claude.units.json").exists() && f.record("claude.units.json.migrated").exists(),
        "the units file is not renamed again"
    );
}

#[test]
fn uninstall_migrates_henia_go_units_first() {
    let f = Fixture::project();
    let active = f.at("p/.claude");
    let old = f.at("p/.claude-old");
    let key = parked_key(&old);
    f.write(SETTINGS, &go_settings("0.25"));
    f.write(PARKED_SETTINGS, &go_settings("0.1"));
    write_records(
        &f,
        &[
            ("claude.json".to_owned(), go_manifest(&active, &[], &[])),
            ("claude.units.json".to_owned(), go_units(&f.at(SETTINGS))),
            (format!("claude@{key}.json"), go_manifest(&old, &[], &[])),
            (
                format!("claude@{key}.units.json"),
                go_units(&f.at(PARKED_SETTINGS)),
            ),
        ],
    );
    let config = f.config(
        "artifacts = [\"skills\", \"config\"]\n[harness.claude]\n[harness.claude.config]\nmodel = \"sonnet\"\n",
    );

    let outcome = uninstall(&System, &harness_config(&config, "claude"), &f.location())
        .unwrap_or_else(|error| panic!("claude uninstalls: {error}"));
    assert!(
        matches!(outcome, InstallOutcome::Uninstalled { .. }),
        "{outcome:?}"
    );
    let doc = f.json(SETTINGS);
    assert!(
        doc.get("model").is_none(),
        "the unchanged henia-go model is not removed: {doc}"
    );
    assert_eq!(
        doc["ratio"],
        json!(0.25),
        "the user's ratio is not kept: {doc}"
    );
    for name in [
        "claude.units.json".to_owned(),
        format!("claude@{key}.units.json"),
    ] {
        assert!(
            !f.record(&name).exists(),
            "{name} is left beside the uninstalled records"
        );
    }
    let record = InstallRecord::read(&System, parsed("claude"), f.location())
        .unwrap_or_else(|error| panic!("the records read: {error}"));
    let parked = record
        .parked()
        .get(&parsed(&key))
        .unwrap_or_else(|| panic!("the parked set is gone: {record:?}"));
    assert!(
        meros_units(&parked.units, &f.at(PARKED_SETTINGS)).contains("model"),
        "the parked set is not migrated"
    );
}

#[test]
fn conflicting_first_install_writes_no_migration() {
    let f = Fixture::project();
    let active = f.at("p/.claude");
    f.write(SETTINGS, &go_settings("0.25"));
    let manifest = go_manifest(&active, &[], &[]);
    let units = go_units(&f.at(SETTINGS));
    write_records(
        &f,
        &[
            ("claude.json".to_owned(), manifest.clone()),
            ("claude.units.json".to_owned(), units.clone()),
        ],
    );
    let config = f.config(
        "artifacts = [\"skills\", \"config\"]\n[harness.claude]\n[harness.claude.config]\nmodel = \"sonnet\"\nratio = 0.5\n",
    );
    let library = f.library(&["own"]);

    let outcome = f.install("claude", "p/.claude", &config, &library, Force::Off);
    conflicted(&outcome);
    let read = |name: &str| std::fs::read_to_string(f.record(name)).ok();
    assert_eq!(
        (read("claude.json"), read("claude.units.json")),
        (Some(manifest), Some(units)),
        "a conflicting install changed the henia-go records"
    );
    assert!(
        !f.record("claude.meros.json").exists() && !f.record("claude.units.json.migrated").exists(),
        "a conflicting install wrote the migration"
    );
}

#[test]
fn units_of_one_file_in_two_sets_merge_their_migrations() {
    let f = Fixture::project();
    let active = f.at("p/.claude");
    let old = f.at("p/.claude-old");
    let key = parked_key(&old);
    f.write(SETTINGS, &go_settings("0.1"));
    write_records(
        &f,
        &[
            ("claude.json".to_owned(), go_manifest(&active, &[], &[])),
            (
                "claude.units.json".to_owned(),
                go_units_of(&f.at(SETTINGS), &["model"]),
            ),
            (format!("claude@{key}.json"), go_manifest(&old, &[], &[])),
            (
                format!("claude@{key}.units.json"),
                go_units_of(&f.at(SETTINGS), &["ratio"]),
            ),
        ],
    );
    let config = f.config(
        "artifacts = [\"skills\", \"config\"]\n[harness.claude]\n[harness.claude.config]\nmodel = \"sonnet\"\n",
    );
    let library = f.library(&["own"]);

    let outcome = f.install("claude", "p/.claude", &config, &library, Force::Off);
    let migration = migration_of(installed(&outcome), &f.at(SETTINGS));
    let adopted: BTreeSet<&str> = migration
        .adopted
        .iter()
        .map(meros::UnitKey::as_str)
        .collect();
    assert_eq!(
        adopted,
        ["model", "ratio"].into_iter().collect(),
        "the two sets' adoptions of one file are not both reported"
    );
}

#[test]
fn unit_paths_holding_a_hash_sign_migrate() {
    let f = Fixture::project();
    let active = f.at("p/.claude");
    f.write(SETTINGS, "{\n  \"a#b\": \"opus&<sonnet>\"\n}\n");
    // henia-go hashes a unit by its value: `model`'s recorded hash of the
    // same "opus&<sonnet>".
    let units = json!({
        f.at(SETTINGS).to_string_lossy(): {
            "{\"path\":[\"a#b\"]}": "0b11aaaaafd320dbe3abfad36170d3d65b8f4eafc6fa9452214c77e62059551e",
        },
    });
    write_records(
        &f,
        &[
            ("claude.json".to_owned(), go_manifest(&active, &[], &[])),
            ("claude.units.json".to_owned(), units.to_string()),
        ],
    );
    let config = f.config(
        "artifacts = [\"skills\", \"config\"]\n[harness.claude]\n[harness.claude.config]\nmodel = \"sonnet\"\n",
    );
    let library = f.library(&["own"]);

    let outcome = f.install("claude", "p/.claude", &config, &library, Force::Off);
    let migration = migration_of(installed(&outcome), &f.at(SETTINGS));
    assert_eq!(
        (migration.adopted.len(), migration.user_owned.as_slice()),
        (1, [].as_slice()),
        "the unit at a key holding '#' is not adopted: {migration:?}"
    );
}
