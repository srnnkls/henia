use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use meros::{Cause, Force, ValueCause};
use serde_json::Value;

use super::{
    Fixture, abs, conflicted, file_outcome, go_manifest, harness_build, harness_config, installed,
    parked_key, parsed, sha256, unit_outcomes,
};
use crate::host::{Host, HostError, System, wire};
use crate::install::{FileOutcome, InstallRecord, Request, Trigger, install};
use crate::name::{FileMode, NonEmpty};
use crate::profile::Schemas;

#[test]
fn record_sets_round_trip_in_henia_go_schema() {
    let f = Fixture::global();
    let first = f.at("home/.claude");
    let other = f.at("elsewhere/claude");
    let key = parked_key(&other);
    let hash = |text: &str| sha256(text.as_bytes());
    let files = [
        (
            "claude.json".to_owned(),
            go_manifest(
                &first,
                &[("skills/a/SKILL.md", &hash("a"))],
                &[("a", "0123456789ab")],
            ),
        ),
        (
            "claude.project.json".to_owned(),
            go_manifest(&f.at("p"), &[(".mcp.json", &hash("mcp"))], &[]),
        ),
        (
            "claude.home.json".to_owned(),
            go_manifest(&f.home(), &[], &[]),
        ),
        (
            format!("claude@{key}.json"),
            go_manifest(&other, &[("skills/b/SKILL.md", &hash("b"))], &[]),
        ),
        (
            format!("claude@{key}.project.json"),
            go_manifest(&f.at("p"), &[], &[]),
        ),
    ];
    let dir = f.record("");
    for (name, text) in &files {
        std::fs::create_dir_all(&dir).unwrap_or_else(|error| panic!("{dir:?}: {error}"));
        std::fs::write(dir.join(name), text).unwrap_or_else(|error| panic!("{name}: {error}"));
    }

    let record = InstallRecord::read(&System, parsed("claude"), f.location())
        .unwrap_or_else(|error| panic!("henia-go's records read: {error}"));
    assert_eq!(
        record.active().map(|set| set.target().as_path().to_owned()),
        Some(first),
        "the manifest is the active set"
    );
    assert_eq!(
        record
            .parked()
            .keys()
            .map(|key| key.as_str().to_owned())
            .collect::<Vec<_>>(),
        [key],
        "the parked set is filed under its target's key"
    );

    std::fs::remove_dir_all(&dir).unwrap_or_else(|error| panic!("{dir:?}: {error}"));
    record
        .write(&System)
        .unwrap_or_else(|error| panic!("the records write: {error}"));
    let written: BTreeMap<String, String> = std::fs::read_dir(&dir)
        .unwrap_or_else(|error| panic!("{dir:?}: {error}"))
        .map(|entry| {
            let entry = entry.unwrap_or_else(|error| panic!("{dir:?}: {error}"));
            let text = std::fs::read_to_string(entry.path())
                .unwrap_or_else(|error| panic!("{:?}: {error}", entry.path()));
            (entry.file_name().to_string_lossy().into_owned(), text)
        })
        .collect();
    assert_eq!(written, BTreeMap::from(files), "henia-go's bytes");
}

#[test]
fn install_updates_removes_and_reports_henia_go_files() {
    let f = Fixture::project();
    let target = f.at("p/.claude");
    let installed_text = |rel: &str, text: &str| {
        f.write(&format!("p/.claude/{rel}"), text);
        (rel.to_owned(), sha256(text.as_bytes()))
    };
    let kept = installed_text("skills/kept/SKILL.md", "kept as henia-go wrote it\n");
    let stale = installed_text("skills/stale/SKILL.md", "stale\n");
    let edited = (
        "skills/edited/SKILL.md".to_owned(),
        sha256(b"edited as henia-go wrote it\n"),
    );
    f.write("p/.claude/skills/edited/SKILL.md", "edited by the user\n");
    f.write("p/.mcp.json", "{}\n");
    let entries = [&kept, &stale, &edited];
    let files: Vec<(&str, &str)> = entries
        .iter()
        .map(|(rel, hash)| (rel.as_str(), hash.as_str()))
        .collect();
    let mcp = sha256(b"{}\n");
    f.write(
        "p/.henia/state/install/claude.json",
        &go_manifest(&target, &files, &[]),
    );
    f.write(
        "p/.henia/state/install/claude.project.json",
        &go_manifest(&f.root(), &[(".mcp.json", &mcp)], &[]),
    );

    let config = f.config("[harness.claude]\n");
    let library = f.library(&["kept"]);
    let outcome = f.install("claude", "p/.claude", &config, &library, Force::Off);
    let report = installed(&outcome);
    for (rel, want) in [
        ("p/.claude/skills/kept/SKILL.md", FileOutcome::Written),
        ("p/.claude/skills/stale/SKILL.md", FileOutcome::Removed),
        ("p/.claude/skills/edited/SKILL.md", FileOutcome::KeptEdited),
        ("p/.mcp.json", FileOutcome::Removed),
    ] {
        assert_eq!(file_outcome(report, &f.at(rel)), Some(want), "{rel}");
    }
    assert_ne!(
        f.read("p/.claude/skills/kept/SKILL.md"),
        "kept as henia-go wrote it\n",
        "an unchanged file was not updated"
    );
    assert!(!f.exists("p/.claude/skills/stale"), "a stale file remains");
    assert!(
        !f.exists("p/.mcp.json"),
        "a stale project-root file remains"
    );
    assert_eq!(
        f.read("p/.claude/skills/edited/SKILL.md"),
        "edited by the user\n",
        "an edited file was removed"
    );

    let build = harness_build(&library, &config, "claude", f.context(&target));
    let manifest = f.json("p/.henia/state/install/claude.json");
    let recorded: BTreeMap<String, String> = manifest["files"]
        .as_object()
        .unwrap_or_else(|| panic!("the manifest records files: {manifest}"))
        .iter()
        .map(|(rel, hash)| (rel.clone(), hash.as_str().unwrap_or_default().to_owned()))
        .collect();
    let expected: BTreeMap<String, String> = build
        .files()
        .keys()
        .map(|rel| {
            let text = f.read(&format!("p/.claude/{}", rel.as_str()));
            (rel.as_str().to_owned(), sha256(text.as_bytes()))
        })
        .collect();
    assert_eq!(
        recorded, expected,
        "the manifest records what this install wrote"
    );
    assert_eq!(
        manifest["target"],
        target.to_string_lossy().as_ref(),
        "{manifest}"
    );
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Effect {
    Write(PathBuf),
    Rename(PathBuf, PathBuf),
}

/// The real host, logging its writes and renames.
#[derive(Default)]
struct Logged(RefCell<Vec<Effect>>);

impl Host for Logged {
    fn walk(&self, root: &Path) -> Result<Vec<PathBuf>, HostError> {
        System.walk(root)
    }

    fn tree(&self, root: &Path) -> Result<Vec<PathBuf>, HostError> {
        System.tree(root)
    }

    fn find_config(&self, project: &Path) -> Result<PathBuf, HostError> {
        System.find_config(project)
    }

    fn read(&self, path: &Path) -> Result<Vec<u8>, HostError> {
        System.read(path)
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> Result<(), HostError> {
        self.0.borrow_mut().push(Effect::Write(path.to_owned()));
        System.write(path, bytes)
    }

    fn remove(&self, path: &Path) -> Result<(), HostError> {
        System.remove(path)
    }

    fn is_link(&self, path: &Path) -> Result<bool, HostError> {
        System.is_link(path)
    }

    fn directories(&self) -> Result<wire::Directories, HostError> {
        System.directories()
    }

    fn schema(&self, url: &str) -> Result<String, HostError> {
        System.schema(url)
    }

    fn processes(&self) -> Result<Vec<wire::Process>, HostError> {
        System.processes()
    }

    fn phora(&self, dir: &Path, args: &[String]) -> Result<wire::PhoraOutput, HostError> {
        System.phora(dir, args)
    }

    fn canonicalize(&self, path: &Path) -> Result<PathBuf, HostError> {
        System.canonicalize(path)
    }

    fn is_dir(&self, path: &Path) -> Result<bool, HostError> {
        System.is_dir(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<(), HostError> {
        self.0
            .borrow_mut()
            .push(Effect::Rename(from.to_owned(), to.to_owned()));
        System.rename(from, to)
    }

    fn mode(&self, path: &Path) -> Result<FileMode, HostError> {
        System.mode(path)
    }

    fn set_mode(&self, path: &Path, mode: FileMode) -> Result<(), HostError> {
        System.set_mode(path, mode)
    }

    fn now(&self) -> SystemTime {
        System.now()
    }

    fn policy(
        &self,
        cwd: &Path,
        argv: &NonEmpty<String>,
        request: &[u8],
        timeout: Duration,
    ) -> Result<Vec<u8>, HostError> {
        System.policy(cwd, argv, request, timeout)
    }
}

#[test]
fn records_are_written_after_the_targets() {
    let f = Fixture::project();
    let config = f.config(
        "artifacts = [\"skills\", \"config\"]\n[harness.claude.config]\nmodel = \"opus\"\n",
    );
    let library = f.library(&["own"]);
    let target = f.at("p/.claude");
    let harness = harness_config(&config, "claude");
    let build = harness_build(&library, &config, "claude", f.context(&target));
    let host = Logged::default();
    let outcome = install(
        &host,
        &Request {
            config: &harness,
            build: &build,
            library: &library,
            location: f.location(),
            target: abs(&target),
            roots: f.roots(),
            force: Force::Off,
            trigger: Trigger::Explicit,
            schemas: &Schemas::pinned(),
        },
    )
    .unwrap_or_else(|error| panic!("claude installs: {error}"));
    installed(&outcome);

    let effects = host.0.into_inner();
    let manifest = f.record("claude.json");
    let meros = f.record("claude.meros.json");
    let renamed_to = |path: &Path| {
        effects
            .iter()
            .position(|effect| matches!(effect, Effect::Rename(_, to) if to == path))
            .unwrap_or_else(|| panic!("{path:?} is placed by a rename: {effects:?}"))
    };
    assert!(
        !effects.iter().any(
            |effect| matches!(effect, Effect::Write(path) if *path == manifest || *path == meros)
        ),
        "a record is written in place: {effects:?}"
    );
    let manifest_at = renamed_to(&manifest);
    assert!(
        renamed_to(&meros) < manifest_at,
        "the meros records are placed before the manifest: {effects:?}"
    );
    let last_target = effects
        .iter()
        .rposition(|effect| match effect {
            Effect::Write(path) | Effect::Rename(_, path) => path.starts_with(&target),
        })
        .unwrap_or_else(|| panic!("the whole files are written through the host: {effects:?}"));
    assert!(
        last_target < manifest_at,
        "a target is written after the manifest: {effects:?}"
    );

    let records: Value = f.json("p/.henia/state/install/claude.meros.json");
    let files: BTreeSet<&str> = records
        .as_object()
        .unwrap_or_else(|| panic!("the meros records are a map: {records}"))
        .keys()
        .map(String::as_str)
        .collect();
    let settings = target.join("settings.json");
    assert_eq!(
        files,
        BTreeSet::from([settings.to_str().unwrap_or_default()])
    );
    assert!(
        !f.record("claude.units.json").exists(),
        "a henia-go units record was written"
    );
}

#[test]
fn refused_yaml_target_is_a_per_file_conflict() {
    let f = Fixture::project();
    let anchored = "base: &b 1\nother: *b\n";
    f.write("p/.omp/config.yml", anchored);
    let config = f.config(
        "artifacts = [\"skills\", \"config\"]\n[shared.mcp.github]\ncommand = \"gh-mcp\"\n[harness.omp.config]\nretry = { maxRetries = 3 }\n",
    );
    let library = f.library(&["own"]);
    let yaml = f.at("p/.omp/config.yml");
    for force in [Force::Off, Force::On] {
        let outcome = f.install("omp", "p/.omp", &config, &library, force.clone());
        let report = conflicted(&outcome);
        assert!(
            report.refused().keys().any(|file| file.as_path() == yaml),
            "{force:?}: the anchored file is not reported refused: {report:?}"
        );
        assert_eq!(
            f.read("p/.omp/config.yml"),
            anchored,
            "{force:?}: a refused file was written"
        );
        assert!(
            f.exists("p/.omp/skills/own/SKILL.md"),
            "{force:?}: a refused file blocked the whole files"
        );
        assert_eq!(
            f.json("p/.omp/mcp.json")["mcpServers"]["github"]["command"],
            "gh-mcp",
            "{force:?}: a refused file blocked the other config targets"
        );
    }
}

const CODEX: &str = "artifacts = [\"skills\", \"config\"]\n[harness.codex.config.mcp_servers.gh]\ncommand = \"gh-mcp\"\n";

/// Installs codex's `mcp_servers.gh`, then edits it as a user would.
fn edited_codex() -> (Fixture, crate::config::Config, crate::library::Library) {
    let f = Fixture::project();
    let config = f.config(CODEX);
    let library = f.library(&["own"]);
    installed(&f.install("codex", "p/.codex", &config, &library, Force::Off));
    let text = f.read("p/.codex/config.toml");
    assert!(text.contains("command = \"gh-mcp\""), "{text}");
    f.write(
        "p/.codex/config.toml",
        &text.replace("command = \"gh-mcp\"", "command = \"my-mcp\""),
    );
    (f, config, library)
}

#[test]
fn edited_value_is_kept_and_reported() {
    let (f, config, library) = edited_codex();
    let outcome = f.install("codex", "p/.codex", &config, &library, Force::Off);
    let units = unit_outcomes(conflicted(&outcome), &f.at("p/.codex/config.toml"));
    assert!(
        matches!(
            units.get("mcp_servers.gh"),
            Some(meros::Outcome::Conflict(conflict))
                if conflict.cause == Cause::Value(ValueCause::ForeignEdit)
        ),
        "the edited unit is reported user-owned: {units:?}"
    );
    let text = f.read("p/.codex/config.toml");
    assert!(
        text.contains("my-mcp") && !text.contains("gh-mcp"),
        "an install without --force replaced an edited value: {text}"
    );
}

#[test]
fn forced_value_is_replaced_and_reported() {
    let (f, config, library) = edited_codex();
    let outcome = f.install("codex", "p/.codex", &config, &library, Force::On);
    let units = unit_outcomes(installed(&outcome), &f.at("p/.codex/config.toml"));
    assert_eq!(
        units.get("mcp_servers.gh"),
        Some(&meros::Outcome::Forced(ValueCause::ForeignEdit)),
        "the forced unit is reported: {units:?}"
    );
    let text = f.read("p/.codex/config.toml");
    assert!(
        text.contains("gh-mcp") && !text.contains("my-mcp"),
        "--force kept an edited value: {text}"
    );
}

#[test]
fn switching_targets_parks_the_old_set_before_the_manifest() {
    let f = Fixture::project();
    let old = f.at("p/.old-claude");
    f.write(
        "p/.henia/state/install/claude.json",
        &go_manifest(&old, &[("skills/own/SKILL.md", &sha256(b"own"))], &[]),
    );
    let config = f.config("[harness.claude]\n");
    let library = f.library(&["own"]);
    let target = f.at("p/.claude");
    let harness = harness_config(&config, "claude");
    let build = harness_build(&library, &config, "claude", f.context(&target));
    let host = Logged::default();
    let outcome = install(
        &host,
        &Request {
            config: &harness,
            build: &build,
            library: &library,
            location: f.location(),
            target: abs(&target),
            roots: f.roots(),
            force: Force::Off,
            trigger: Trigger::Explicit,
            schemas: &Schemas::pinned(),
        },
    )
    .unwrap_or_else(|error| panic!("claude installs: {error}"));
    installed(&outcome);

    let effects = host.0.into_inner();
    let renamed_to = |path: &Path| {
        effects
            .iter()
            .position(|effect| matches!(effect, Effect::Rename(_, to) if to == path))
            .unwrap_or_else(|| panic!("{path:?} is placed by a rename: {effects:?}"))
    };
    let parked = f.record(&format!("claude@{}.json", parked_key(&old)));
    assert!(
        renamed_to(&parked) < renamed_to(&f.record("claude.json")),
        "the old target's set is parked before the manifest switches: {effects:?}"
    );
}
