//! Domain model: kernel grammars, wire records and layered configuration.

use std::any::type_name;
use std::collections::BTreeMap;
use std::error::Error;
use std::fmt::{Debug, Display};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;

use serde_json::{Value, json};

use henia::config::{
    self, ArtifactKind, Clean, Config, ConfigError, Disclosure, Environment, Layer, LayerOrigin,
    ResourceLinks, RuntimeSettings, RuntimeSources, Selection,
};
use henia::deps::{Contents, Delivery, Dependency, DepsError, Forge, Pin, SkillFilter, Source};
use henia::install::TargetKey;
use henia::library::{Address, Part, Tier};
use henia::lint::{HubRevision, LintError, ModelSource, SemanticLint, SemanticSettings};
use henia::name::HarnessName;
use henia::name::{Anchor, CommitId, PackageName, RelPath, Revision12, Sha256, SkillName};
use henia::preload::RefuseRule;
use henia::problem::Problem;
use henia::reference::DocAddress;
use henia::slots::{
    AuthoredPriority, Composer, Offer, OfferPriority, Payload, Priority, SlotName, SlotType,
    SlotsError, ValueKind,
};

fn accepts<T>(text: &str) -> T
where
    T: FromStr + Display,
    T::Err: Debug,
{
    let value = text
        .parse::<T>()
        .unwrap_or_else(|err| panic!("{} rejected {text:?}: {err:?}", type_name::<T>()));
    assert_eq!(
        value.to_string(),
        text,
        "{} displays its text",
        type_name::<T>()
    );
    value
}

fn rejects<T: FromStr>(text: &str) -> String
where
    T::Err: Display,
{
    match text.parse::<T>() {
        Ok(_) => panic!("{} accepted {text:?}", type_name::<T>()),
        Err(err) => err.to_string(),
    }
}

fn wire<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value)
        .unwrap_or_else(|err| panic!("the wire type mirrors the format: {err}"))
}

fn reports(problems: &[impl Display], message: &str) {
    let texts: Vec<String> = problems.iter().map(ToString::to_string).collect();
    assert!(
        texts.iter().any(|text| text.contains(message)),
        "expected {message:?} among {texts:#?}"
    );
}

fn segments(address: &Address) -> (Vec<String>, Option<String>) {
    match address.part() {
        Part::Module { path, section } => (
            path.iter()
                .map(|segment| segment.as_str().to_owned())
                .collect(),
            section.as_ref().map(|anchor| anchor.as_str().to_owned()),
        ),
        other => panic!("expected a module part, got {other:?}"),
    }
}

fn dependency(value: Value) -> Result<Dependency, Vec<DepsError>> {
    dependency_named("tools", value)
}

fn dependency_named(name: &str, value: Value) -> Result<Dependency, Vec<DepsError>> {
    Dependency::try_from((
        accepts::<PackageName>(name),
        wire::<henia::deps::wire::Dependency>(value),
    ))
}

fn offer(value: Value) -> Result<Offer, Vec<SlotsError>> {
    Offer::try_from((
        accepts::<SlotName>("code.style"),
        wire::<Option<henia::slots::wire::Offer>>(value),
    ))
}

fn semantic(value: Value) -> Result<SemanticSettings, Vec<LintError>> {
    SemanticSettings::try_from(wire::<henia::lint::wire::SemanticToml>(value))
}

fn chain(error: &dyn Error) -> String {
    let mut text = error.to_string();
    let mut cause = error.source();
    while let Some(next) = cause {
        text.push_str(": ");
        text.push_str(&next.to_string());
        cause = next.source();
    }
    text
}

fn env() -> Environment {
    Environment::new(
        PathBuf::from("/home/u"),
        BTreeMap::from([("HENIA_MODELS".to_owned(), "/opt/models".to_owned())]),
    )
}

fn merged(layers: &[Layer]) -> Config {
    config::merge(layers, &env(), &henia::profile::Extensions::embedded()).unwrap_or_else(
        |problems| {
            panic!(
                "layers merge: {:#?}",
                problems.iter().map(ToString::to_string).collect::<Vec<_>>()
            )
        },
    )
}

fn problems(layers: &[Layer]) -> Vec<Problem<ConfigError>> {
    config::merge(layers, &env(), &henia::profile::Extensions::embedded())
        .err()
        .unwrap_or_else(|| panic!("the layers do not merge"))
}

fn user(table: Value) -> Layer {
    Layer::new(
        LayerOrigin::User(PathBuf::from("/home/u/.config/henia/henia.toml")),
        wire(table),
    )
}

fn project(table: Value) -> Layer {
    Layer::new(
        LayerOrigin::Project(PathBuf::from("/work/p/henia.toml")),
        wire(table),
    )
}

fn runtime(user: Value, project: Value, local: Value) -> RuntimeSettings {
    let layer = |value: Value| (!value.is_null()).then(|| wire::<config::wire::RuntimeToml>(value));
    config::runtime(RuntimeSources::new(
        layer(user),
        layer(project),
        layer(local),
    ))
}

#[test]
fn kernel_names_parse_their_grammar_and_reject_what_it_excludes() {
    assert_eq!(accepts::<PackageName>("tropos.io").as_str(), "tropos.io");
    accepts::<PackageName>("my_pkg-2");
    assert_eq!(accepts::<PackageName>("project").as_str(), "project");
    for reserved in ["skill", "agent", "command", "Tropos", "-x", ""] {
        rejects::<PackageName>(reserved);
    }
    assert_eq!(
        accepts::<SkillName>("code_style-2").as_str(),
        "code_style-2"
    );
    rejects::<SkillName>("code.style");
    assert_eq!(accepts::<RelPath>("docs/a.md").as_str(), "docs/a.md");
    for escape in ["../a", "a/../b", "a\\b", "/abs", ".", "a/./b"] {
        rejects::<RelPath>(escape);
    }
    accepts::<Revision12>("0123456789ab");
    for bad in [
        "0123456789a",
        "0123456789abc",
        "0123456789AB",
        "0123456789ag",
    ] {
        rejects::<Revision12>(bad);
    }
    accepts::<Sha256>(&"ab".repeat(32));
    rejects::<Sha256>(&"ab".repeat(20));
    accepts::<CommitId>(&"0f".repeat(20));
    rejects::<CommitId>(&"0f".repeat(32));
    rejects::<CommitId>(&"0F".repeat(20));
}

#[test]
fn library_addresses_split_package_skill_and_part() {
    let whole: Address = "git".parse().unwrap();
    assert_eq!(whole.skill().package(), None);
    assert_eq!(whole.skill().name().as_str(), "git");
    assert!(matches!(whole.part(), Part::Whole));
    assert!(matches!(
        "skill:git".parse::<Address>().unwrap().part(),
        Part::Whole
    ));
    match "git#usage".parse::<Address>().unwrap().part() {
        Part::Section(anchor) => assert_eq!(anchor.as_str(), "usage"),
        other => panic!("git#usage is a section, got {other:?}"),
    }
    let module: Address = "tropos.io:code.style.rust#intro".parse().unwrap();
    assert_eq!(
        module.skill().package().map(PackageName::as_str),
        Some("tropos.io")
    );
    assert_eq!(module.skill().name().as_str(), "code");
    assert_eq!(
        segments(&module),
        (
            vec!["style".to_owned(), "rust".to_owned()],
            Some("intro".to_owned())
        )
    );
    match "code/docs/a.md#top".parse::<Address>().unwrap().part() {
        Part::File { path, section } => {
            assert_eq!(path.as_str(), "docs/a.md");
            assert_eq!(section.as_ref().map(Anchor::as_str), Some("top"));
        }
        other => panic!("code/docs/a.md is a file, got {other:?}"),
    }
    assert!(
        rejects::<Address>("agent:reviewer")
            .contains("agent:reviewer: the library serves skills, not agents"),
        "agent addresses name the library's refusal"
    );
    assert!(rejects::<Address>("command:plan").contains("the library serves skills, not commands"));
    for invalid in [":git", "git#", "Git", "code/../x", ""] {
        rejects::<Address>(invalid);
    }
}

#[test]
fn doc_addresses_name_skills_agents_and_commands() {
    for skill in ["$git", "skill:git", "git"] {
        match skill.parse::<DocAddress>().unwrap() {
            DocAddress::Skill(address) => assert_eq!(address.skill().name().as_str(), "git"),
            other => panic!("{skill} names a skill, got {other:?}"),
        }
    }
    match "@reviewer.v2".parse::<DocAddress>().unwrap() {
        DocAddress::Agent(agent) => {
            assert_eq!(agent.name().as_str(), "reviewer.v2");
            assert_eq!(agent.package(), None);
        }
        other => panic!("@reviewer.v2 names an agent, got {other:?}"),
    }
    match "agent:tropos:reviewer#notes".parse::<DocAddress>().unwrap() {
        DocAddress::Agent(agent) => {
            assert_eq!(agent.package().map(PackageName::as_str), Some("tropos"));
            assert_eq!(agent.name().as_str(), "reviewer");
            assert_eq!(agent.anchor().map(Anchor::as_str), Some("notes"));
        }
        other => panic!("agent:tropos:reviewer#notes names an agent, got {other:?}"),
    }
    for command in ["/plan", "command:plan"] {
        match command.parse::<DocAddress>().unwrap() {
            DocAddress::Command(plan) => assert_eq!(plan.name().as_str(), "plan"),
            other => panic!("{command} names a command, got {other:?}"),
        }
    }
    assert!(rejects::<DocAddress>("!bash").contains("!bash names a tool, which has no document"));
    rejects::<DocAddress>("#docs/a.md");
    rejects::<DocAddress>("@reviewer/x.md");
}

#[test]
fn slot_types_parse_their_composer_and_value() {
    for (text, composer, value) in [
        ("list", Composer::List, ValueKind::Skill),
        ("list(skill)", Composer::List, ValueKind::Skill),
        ("unique(text)", Composer::Unique, ValueKind::Text),
        (
            "keyed(list(command))",
            Composer::KeyedList,
            ValueKind::Command,
        ),
        (
            "keyed(unique(path))",
            Composer::KeyedUnique,
            ValueKind::Path,
        ),
    ] {
        let ty: SlotType = text.parse().unwrap();
        assert_eq!((ty.composer(), ty.value()), (composer, value), "{text}");
    }
    assert_eq!(
        SlotType::default(),
        "keyed(list)".parse::<SlotType>().unwrap()
    );
    assert_eq!(SlotType::default().value(), ValueKind::Skill);
    assert_eq!(
        rejects::<SlotType>("keyed(list"),
        r#"unclosed type "keyed(list""#
    );
    assert_eq!(
        rejects::<SlotType>("list(widget)"),
        r#"unknown value "widget" in type "list(widget)" (use skill, command, text or path)"#
    );
    assert_eq!(
        rejects::<SlotType>("set"),
        r#"unknown type "set" (use list, unique or keyed(...), each optionally of command, text or path)"#
    );
}

#[test]
fn target_keys_are_the_lowercase_hex_digest_prefix_of_the_target() {
    accepts::<TargetKey>("99b1807e2191");
    rejects::<TargetKey>("99B1807E2191");
    rejects::<TargetKey>("99b1807e219");
    assert_eq!(
        TargetKey::of(Path::new("/home/u/.claude")).as_str(),
        "99b1807e2191"
    );
}

#[test]
fn dependency_records_parse_into_their_source_and_contents() {
    let forge = dependency(json!({"host": "gitlab", "repo": "o/r", "tag": "v1"})).unwrap();
    assert_eq!(forge.name().as_str(), "tools");
    match forge.source() {
        Source::Forge {
            forge,
            repo,
            pin: Pin::Tag(tag),
        } => {
            assert_eq!(*forge, Forge::GitLab);
            assert_eq!(repo.as_str(), "o/r");
            assert_eq!(tag.as_str(), "v1");
        }
        other => panic!("a gitlab repo at a tag, got {other:?}"),
    }
    assert!(matches!(
        forge.contents(),
        Contents::Subtree {
            root: None,
            skills: SkillFilter::All
        }
    ));
    match dependency(json!({"host": "forgejo.example", "repo": "o/r"}))
        .unwrap()
        .source()
    {
        Source::Forge {
            forge: Forge::Other(host),
            pin: Pin::Default,
            ..
        } => assert_eq!(host.as_str(), "forgejo.example"),
        other => panic!("an unknown host is another forge, got {other:?}"),
    }
    assert!(matches!(
        dependency(json!({"path": "/src/tools", "link": true}))
            .unwrap()
            .source(),
        Source::Path {
            delivery: Delivery::Link,
            ..
        }
    ));
    match dependency(json!({"repo": "o/r", "root": "pkg", "skills": ["git", "rust"]}))
        .unwrap()
        .contents()
    {
        Contents::Subtree {
            root: Some(root),
            skills: SkillFilter::Only(skills),
        } => {
            assert_eq!(root.as_str(), "pkg");
            assert_eq!(
                skills.iter().map(SkillName::as_str).collect::<Vec<_>>(),
                ["git", "rust"]
            );
        }
        other => panic!("a filtered subtree, got {other:?}"),
    }
    assert!(matches!(
        dependency(json!({"git": "https://example.com/t.git", "transitive": true}))
            .unwrap()
            .contents(),
        Contents::Transitive
    ));
}

#[test]
fn dependency_records_report_every_broken_rule_with_its_henia_go_message() {
    for (value, message) in [
        (
            json!({}),
            "dependency tools needs exactly one of repo, git and path",
        ),
        (
            json!({"repo": "o/r", "path": "/p"}),
            "dependency tools needs exactly one of repo, git and path",
        ),
        (
            json!({"host": "gitlab", "git": "https://example.com/t.git"}),
            "dependency tools: host names the forge of a repo; it needs repo",
        ),
        (
            json!({"repo": "o/r", "branch": "b", "rev": "abc"}),
            "dependency tools takes at most one of branch, tag and rev",
        ),
        (
            json!({"path": "/p", "tag": "v1"}),
            "dependency tools: a path dependency has no branch, tag or rev",
        ),
        (
            json!({"repo": "o/r", "link": true}),
            "dependency tools: link deploys a path dependency live; it needs path",
        ),
        (
            json!({"repo": "o/r", "transitive": true, "root": "pkg"}),
            "dependency tools: a transitive package ships what its phora.toml publishes; it takes no root or skills",
        ),
        (
            json!({"repo": "o/r", "transitive": true, "skills": ["git"]}),
            "dependency tools: a transitive package ships what its phora.toml publishes; it takes no root or skills",
        ),
    ] {
        reports(&dependency(value).unwrap_err(), message);
    }
    let both = dependency(
        json!({"repo": "o/r", "git": "https://example.com/t.git", "branch": "b", "tag": "v1"}),
    )
    .unwrap_err();
    reports(
        &both,
        "dependency tools needs exactly one of repo, git and path",
    );
    reports(
        &both,
        "dependency tools takes at most one of branch, tag and rev",
    );
    let reserved = dependency_named("project", json!({"repo": "o/r"})).unwrap_err();
    reports(&reserved, "dependency project");
    reports(&reserved, "the project package");
}

#[test]
fn forge_shorthand_parses_host_repo_and_root_and_refuses_urls() {
    let (forge, repo, root) = Forge::shorthand("o/r").unwrap();
    assert_eq!((forge, repo.as_str(), root), (Forge::GitHub, "o/r", None));
    let (forge, repo, _) = Forge::shorthand("gitlab:o/r").unwrap();
    assert_eq!((forge, repo.as_str()), (Forge::GitLab, "o/r"));
    let (forge, repo, root) = Forge::shorthand("codeberg.org/o/r/skills/x").unwrap();
    assert_eq!((forge, repo.as_str()), (Forge::Codeberg, "o/r"));
    assert_eq!(root.as_ref().map(RelPath::as_str), Some("skills/x"));
    for (text, message) in [
        (
            "https://github.com/o/r",
            "https://github.com/o/r is a URL, not a forge shorthand; pass it as git",
        ),
        (
            "git@github.com:o/r",
            "git@github.com:o/r is a URL, not a forge shorthand; pass it as git",
        ),
        (":o/r", ":o/r names no forge before the colon"),
        (
            "o",
            "o is not <owner>/<repo>, <host>:<owner>/<repo> or <domain>/<owner>/<repo>",
        ),
    ] {
        assert!(
            Forge::shorthand(text)
                .unwrap_err()
                .to_string()
                .contains(message),
            "{text}"
        );
    }
}

#[test]
fn offers_take_one_payload_and_a_priority_the_tier_implies_unless_authored() {
    let whole = offer(Value::Null).unwrap();
    assert!(matches!(whole.payload(), Payload::Skill));
    assert_eq!(whole.priority(), OfferPriority::Implied);
    assert!(
        matches!(offer(json!({"section": "rust"})).unwrap().payload(), Payload::Section(anchor) if anchor.as_str() == "rust")
    );
    let forced = offer(json!({"command": "henia slots x", "priority": "force"})).unwrap();
    assert!(matches!(forced.payload(), Payload::Command(line) if line.as_str() == "henia slots x"));
    assert_eq!(
        forced.priority(),
        OfferPriority::Authored(AuthoredPriority::Force)
    );
    let text = offer(json!({"text": "hi", "priority": "fallback"})).unwrap();
    assert!(matches!(text.payload(), Payload::Text(t) if t == "hi"));
    assert_eq!(
        text.priority(),
        OfferPriority::Authored(AuthoredPriority::Fallback)
    );
    let path = offer(json!({"path": "refs/a.md", "priority": "normal"})).unwrap();
    assert!(matches!(path.payload(), Payload::Path(p) if p.as_str() == "refs/a.md"));
    assert_eq!(
        path.priority(),
        OfferPriority::Authored(AuthoredPriority::Normal)
    );
    for (value, message) in [
        (
            json!({"command": "a", "text": "b"}),
            "slot code.style: an offer takes one of command, text and path",
        ),
        (
            json!({"priority": "dependency"}),
            r#"slot code.style: unknown priority "dependency" (use force, normal or fallback)"#,
        ),
        (
            json!({"section": "rust", "command": "a"}),
            "slot code.style: a section offers the skill, not a command",
        ),
    ] {
        reports(&offer(value).unwrap_err(), message);
    }
    assert_eq!(whole.priority_at(Tier::Project), Priority::Normal);
    assert_eq!(whole.priority_at(Tier::Dependency), Priority::Dependency);
    assert_eq!(whole.priority_at(Tier::Global), Priority::Fallback);
    assert_eq!(forced.priority_at(Tier::Global), Priority::Force);
    assert_eq!(text.priority_at(Tier::Project), Priority::Fallback);
    assert!(
        Priority::Force < Priority::Normal
            && Priority::Normal < Priority::Dependency
            && Priority::Dependency < Priority::Fallback
    );
}

#[test]
fn semantic_settings_keep_their_model_and_enforce_its_rules() {
    let disabled =
        semantic(json!({"enabled": false, "model": "org/name", "revision": "abc123"})).unwrap();
    assert_eq!(disabled.lint(), SemanticLint::Disabled);
    match disabled.model() {
        Some(ModelSource::Hub {
            repo,
            revision: HubRevision::Ref(revision),
        }) => {
            assert_eq!(repo.as_str(), "org/name");
            assert_eq!(revision, "abc123");
        }
        other => panic!("a disabled lint keeps its model, got {other:?}"),
    }
    let enabled = semantic(json!({"enabled": true, "model": "org/name"})).unwrap();
    assert_eq!(enabled.lint(), SemanticLint::Enabled);
    assert!(matches!(
        enabled.model(),
        Some(ModelSource::Hub {
            revision: HubRevision::Main,
            ..
        })
    ));
    assert!(
        matches!(semantic(json!({"model_path": "/models/m"})).unwrap().model(), Some(ModelSource::Local(dir)) if dir.as_path() == Path::new("/models/m"))
    );
    for (value, message) in [
        (
            json!({"model": "org/name", "model_path": "/models/m"}),
            "semantic.model and semantic.model_path are mutually exclusive",
        ),
        (
            json!({"revision": "abc123"}),
            "semantic.revision requires semantic.model",
        ),
        (
            json!({"enabled": true}),
            "semantic.model or semantic.model_path is required when semantic checks are enabled",
        ),
        (
            json!({"model": "nope"}),
            r#"semantic.model "nope" is not a Hugging Face repo id (org/name)"#,
        ),
    ] {
        reports(&semantic(value).unwrap_err(), message);
    }
}

#[test]
fn install_manifests_round_trip_their_written_form() {
    for written in [
        "{\n  \"target\": \"/home/u/.claude\",\n  \"files\": {\n    \"skills/git/SKILL.md\": \""
            .to_owned()
            + &"ab".repeat(32)
            + "\"\n  },\n  \"revisions\": {\n    \"git\": \"0123456789ab\"\n  }\n}",
        "{\n  \"target\": \"/home/u/.claude\",\n  \"files\": {}\n}".to_owned(),
    ] {
        let manifest: henia::install::wire::Manifest = serde_json::from_str(&written).unwrap();
        assert_eq!(serde_json::to_string_pretty(&manifest).unwrap(), written);
    }
}

#[test]
fn layers_merge_later_values_over_earlier_ones_against_their_own_root() {
    let merged = merged(&[
        user(json!({
            "artifacts": ["skills", "commands"],
            "build": {"output": "out", "clean": true},
            "slots": {"code.style": {"provide": ["tropos:code#rust"]}},
            "lint": {"semantic": {"model": "org/name", "revision": "abc123"}}
        })),
        project(json!({
            "artifacts": ["agents"],
            "build": {"clean": false},
            "slots": {"code.style": {"provide": ["loqui:rust"]}},
            "lint": {"semantic": {"model_path": "models/m"}}
        })),
    ]);
    assert!(merged.artifacts().contains(ArtifactKind::Agents));
    assert!(
        !merged.artifacts().contains(ArtifactKind::Skills),
        "artifacts replace whole"
    );
    assert!(
        !merged.artifacts().contains(ArtifactKind::Commands),
        "artifacts replace whole"
    );
    assert_eq!(
        merged.build().clean(),
        Clean::Keep,
        "a later false replaces true"
    );
    assert_eq!(
        merged.build().output().as_path(),
        Path::new("/home/u/.config/henia/out")
    );
    let provided: Vec<(Option<&str>, &str, Option<&str>)> = merged.slots()
        [&"code.style".parse::<SlotName>().unwrap()]
        .provide()
        .iter()
        .map(|provision| {
            (
                provision.skill().package().map(PackageName::as_str),
                provision.skill().name().as_str(),
                provision.section().map(Anchor::as_str),
            )
        })
        .collect();
    assert_eq!(
        provided,
        [
            (Some("tropos"), "code", Some("rust")),
            (Some("loqui"), "rust", None)
        ]
    );
    assert!(matches!(
        merged.lint().semantic().model(),
        Some(ModelSource::Local(dir)) if dir.as_path() == Path::new("/work/p/models/m")
    ));
}

#[test]
fn layers_reject_unknown_keys_and_artifacts() {
    let unknown = problems(&[project(json!({"bogus": 1, "build": {"extra": true}}))]);
    reports(&unknown, "unknown henia.toml keys: bogus, build.extra");
    reports(
        &problems(&[project(json!({"artifacts": ["skills", "widgets"]}))]),
        "widgets",
    );
}

fn harness<'a>(config: &'a Config, name: &str) -> &'a henia::profile::wire::HarnessTable {
    &config.harnesses().tables()[&accepts::<HarnessName>(name)]
}

#[test]
fn harness_tables_merge_over_the_defaults_as_wire_tables() {
    let defaults = Layer::new(
        LayerOrigin::Defaults,
        wire(json!({
            "shared": {"mcp": {"github": {"command": "gh-mcp", "args": ["user"]}}},
            "harness": {
                "claude": {
                    "artifacts": ["skills", "agents"],
                    "statusline": {"command": "a", "padding": 1},
                    "config": {"settings.json": {"permissions": {"allow": ["a"], "deny": ["x"]}}}
                },
                "codex": {"profile": "codex"}
            }
        })),
    );
    let presets = merged(std::slice::from_ref(&defaults));
    assert_eq!(presets.harnesses().selection(), Selection::AllPresets);
    assert_eq!(presets.harnesses().tables().len(), 2);
    let config = merged(&[
        defaults,
        user(json!({
            "shared": {"mcp": {"github": {"args": ["project"]}}},
            "harness": {"claude": {
                "statusline": {"command": "b", "file": "~/bin/line.sh"},
                "config": {"settings.json": {"permissions": {"allow": ["b"]}}}
            }}
        })),
        project(json!({"harness": {"claude": {"artifacts": ["commands"], "strict": true}}})),
    ]);
    assert_eq!(config.harnesses().selection(), Selection::Named);
    assert_eq!(
        config
            .harnesses()
            .tables()
            .keys()
            .map(HarnessName::as_str)
            .collect::<Vec<_>>(),
        ["claude"],
        "named harnesses select themselves"
    );
    let claude = harness(&config, "claude");
    assert_eq!(
        claude.artifacts.as_deref(),
        Some(&["commands".to_owned()][..])
    );
    assert_eq!(claude.strict, Some(true));
    assert_eq!(
        serde_json::to_value(&claude.statusline).unwrap(),
        json!({"command": "b", "file": "/home/u/bin/line.sh"}),
        "statusline replaces whole"
    );
    assert_eq!(
        serde_json::to_value(&claude.config).unwrap(),
        json!({"settings.json": {"permissions": {"allow": ["b"], "deny": ["x"]}}}),
        "config tables merge, later arrays replacing"
    );
    assert_eq!(
        serde_json::to_value(config.shared().as_map()).unwrap(),
        json!({"mcp": {"github": {"command": "gh-mcp", "args": ["project"]}}}),
        "shared tables merge, later arrays replacing"
    );
}

#[test]
fn layer_problems_carry_the_origin_of_the_file_that_holds_them() {
    let found = problems(&[
        user(json!({
            "lint": {"semantic": {"revision": "v1"}},
            "slots": {"code.style": {"provide": ["Bad!"]}}
        })),
        project(json!({
            "lint": {"disable": ["x"]},
            "slots": {"code.style": {"provide": ["git"]}, "other": {"provide": ["git"]}}
        })),
    ]);
    assert_eq!(found.len(), 2, "{found:#?}");
    for problem in &found {
        assert_eq!(
            problem.origin().to_string(),
            "/home/u/.config/henia/henia.toml",
            "{problem}"
        );
    }
}

#[test]
fn semantic_model_paths_expand_home_and_variables_before_their_layer_root() {
    for (path, want) in [
        ("~/models/potion", "/home/u/models/potion"),
        ("$HENIA_MODELS/potion", "/opt/models/potion"),
        ("${HENIA_MODELS}/x", "/opt/models/x"),
        ("/abs/potion", "/abs/potion"),
        ("$HENIA_UNSET/potion", "/potion"),
        ("rel/$HENIA_MODELS_DIR", "/home/u/.config/henia/rel"),
    ] {
        let config = merged(&[user(json!({"lint": {"semantic": {"model_path": path}}}))]);
        match config.lint().semantic().model() {
            Some(ModelSource::Local(dir)) => assert_eq!(dir.as_path(), Path::new(want), "{path}"),
            other => panic!("{path} is a local model, got {other:?}"),
        }
    }
}

#[test]
fn problem_chains_print_each_cause_once() {
    let disabled = problems(&[project(
        json!({"slots": {"code.style": {"disable": ["Bad!"]}}}),
    )]);
    let texts: Vec<String> = disabled.iter().map(|problem| chain(problem)).collect();
    assert_eq!(
        texts,
        [r#"/work/p/henia.toml: slots.code.style: disable entry "Bad!": Bad! is not an address"#]
    );
    let pattern = runtime(
        json!({"preload": {"refuse": [{"pattern": "("}]}}),
        Value::Null,
        Value::Null,
    );
    let err = pattern
        .preload()
        .as_ref()
        .err()
        .unwrap_or_else(|| panic!("an invalid pattern is a configuration error"));
    let text = chain(err);
    assert!(
        text.starts_with(r#"invalid preload.refuse pattern "(": "#),
        "{text}"
    );
    assert_eq!(text.matches("regex parse error").count(), 1, "{text}");
}
#[test]
fn runtime_settings_follow_their_sources() {
    let layered = runtime(
        json!({
            "preload": {
                "timeout": "5s", "policy_timeout": "20s", "policy": "my-policy", "unsandboxed": "run",
                "refuse": [{"command": "curl", "reason": "network"}]
            },
            "resources": {"disclosure": false, "link": true},
            "bogus": {"ignored": true}
        }),
        json!({
            "preload": {"policy_timeout": "3s", "refuse": [{"pattern": "rm -rf"}]},
            "resources": {"disclosure": true}
        }),
        json!({
            "preload": {"policy_timeout": "1s", "policy": "local-policy"},
            "resources": {"disclosure": false, "link": true}
        }),
    );
    let settings = layered
        .preload()
        .as_ref()
        .unwrap_or_else(|err| panic!("user policy and unsandboxed run are honoured: {err}"));
    assert_eq!(settings.timeout(), Duration::from_secs(5));
    assert_eq!(settings.policy_timeout(), Duration::from_secs(3));
    match settings.refuse() {
        [
            RefuseRule::Command { name, reason, .. },
            RefuseRule::Pattern { regex, .. },
        ] => {
            assert_eq!(name, "curl");
            assert_eq!(reason.as_deref(), Some("network"));
            assert_eq!(regex.as_str(), "rm -rf");
        }
        other => panic!("user then project refuse rules, got {other:?}"),
    }
    assert_eq!(layered.disclosure(), Disclosure::Listed);
    assert_eq!(layered.links(), ResourceLinks::Linked);
}

#[test]
fn runtime_resource_links_never_come_from_the_user_file() {
    let user_only = runtime(
        json!({"resources": {"disclosure": false, "link": true}}),
        Value::Null,
        Value::Null,
    );
    assert_eq!(user_only.disclosure(), Disclosure::Hidden);
    assert_eq!(
        user_only.links(),
        ResourceLinks::Copied,
        "resources.link never comes from the user file"
    );
}

#[test]
fn runtime_preload_durations_reject_a_second_decimal_point() {
    let delivered = runtime(
        json!({"preload": {"timeout": "1..2s"}}),
        Value::Null,
        Value::Null,
    );
    let err = delivered
        .preload()
        .as_ref()
        .err()
        .unwrap_or_else(|| panic!("1..2s is a configuration error"));
    assert_eq!(
        err.to_string(),
        r#"preload.timeout "1..2s" is not a positive duration"#
    );
}

#[test]
fn runtime_preload_errors_leave_the_other_settings() {
    for (user, project, message) in [
        (
            Value::Null,
            json!({"preload": {"policy": "my-policy"}}),
            "preload.policy is honoured only in the user config.toml",
        ),
        (
            Value::Null,
            json!({"preload": {"unsandboxed": "run"}}),
            r#"preload.unsandboxed = "run" is honoured only in the user config.toml"#,
        ),
        (
            json!({"preload": {"refuse": [{"pattern": "("}]}}),
            Value::Null,
            r#"invalid preload.refuse pattern "(""#,
        ),
        (
            json!({"preload": {"refuse": [{"reason": "x"}]}}),
            Value::Null,
            "a preload.refuse rule needs either a command or a pattern",
        ),
        (
            Value::Null,
            json!({"preload": {"refuse": [{"command": "a", "pattern": "b"}]}}),
            "a preload.refuse rule needs either a command or a pattern",
        ),
    ] {
        let delivered = runtime(user, project.clone(), Value::Null);
        let err = delivered
            .preload()
            .as_ref()
            .err()
            .unwrap_or_else(|| panic!("{project} is a configuration error"));
        assert!(
            err.to_string().contains(message),
            "expected {message:?}, got {err}"
        );
        assert_eq!(
            delivered.disclosure(),
            Disclosure::Listed,
            "a preload error leaves the other settings"
        );
    }
}
