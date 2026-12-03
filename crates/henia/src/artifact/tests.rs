use std::path::{Path, PathBuf};

use serde_json::json;

use super::*;

fn parse(
    path: &str,
    text: &str,
    kind: ArtifactKind,
) -> Result<Artifact, Vec<Problem<ArtifactError>>> {
    parse_document(Source::new(PathBuf::from(path), text.to_owned()), kind)
}

fn command(path: &str, text: &str) -> Command {
    match parse(path, text, ArtifactKind::Commands) {
        Ok(Artifact::Command(command)) => command,
        Ok(_) => panic!("{path} did not parse as a command"),
        Err(problems) => panic!("{path} rejected: {problems:?}"),
    }
}

fn agent(path: &str, text: &str) -> Agent {
    match parse(path, text, ArtifactKind::Agents) {
        Ok(Artifact::Agent(agent)) => agent,
        Ok(_) => panic!("{path} did not parse as an agent"),
        Err(problems) => panic!("{path} rejected: {problems:?}"),
    }
}

fn frontmatter(value: Value) -> wire::Frontmatter {
    serde_json::from_value(value).expect("a mapping")
}

fn rel(text: &str) -> RelPath {
    text.parse().expect("a relative path")
}

fn artifact_name(text: &str) -> ArtifactName {
    text.parse().expect("an artifact name")
}

fn discovered(
    root: &Path,
    files: &[&str],
    kinds: &[ArtifactKind],
) -> Vec<(ArtifactKind, PathBuf, Vec<RelPath>)> {
    let files: Vec<PathBuf> = files.iter().map(|file| root.join(file)).collect();
    let mut found: Vec<_> = discover(root, &files, kinds)
        .into_iter()
        .map(|artifact| (artifact.kind, artifact.main, artifact.resources))
        .collect();
    found.sort_by(|a, b| a.1.cmp(&b.1));
    found
}

#[test]
fn parse_frontmatter() {
    let text = "---
name: code-test
description: TDD workflow
model: strong
allowed_tools:
  - read
  - write
user-invocable: true
---

# Code Test

Body content here.
";
    let command = command("/pkg/commands/code-test.md", text);

    assert_eq!(command.name.as_str(), "code-test");
    let attrs = &command.frontmatter.attrs;
    assert_eq!(attrs.get("name").map(String::as_str), Some("code-test"));
    assert_eq!(attrs.get("model").map(String::as_str), Some("strong"));
    assert_eq!(
        attrs.get("user-invocable").map(String::as_str),
        Some("true")
    );
    let tools: Vec<String> = command
        .frontmatter
        .entries()
        .into_iter()
        .filter(|entry| entry.key == "allowed_tools")
        .map(|entry| entry.value)
        .collect();
    assert_eq!(tools, ["read", "write"]);
    assert_eq!(
        command.body.to_string(),
        "# Code Test\n\nBody content here.\n"
    );
}

#[test]
fn frontmatter_boundaries() {
    let path = "/pkg/agents/tester/AGENT.md";
    for (case, text, body) in [
        (
            "CRLF",
            "---\r\nname: test\r\n---\r\n\r\n# Body\r\n",
            "# Body\r\n",
        ),
        ("empty", "---\n---\n\n# Body\n", "# Body\n"),
        ("closing fence at EOF", "---\nname: test\n---", ""),
    ] {
        let agent = agent(path, text);
        assert_eq!(agent.name.as_str(), "tester", "{case}");
        assert_eq!(agent.body.to_string(), body, "{case}");
    }

    match parse(path, "---\nname: test\n", ArtifactKind::Agents) {
        Ok(_) => panic!("unclosed frontmatter accepted"),
        Err(problems) => assert!(!problems.is_empty(), "unclosed frontmatter"),
    }
}

#[test]
fn parse_no_frontmatter() {
    let plain = "# Just Content\n\nNo frontmatter here.\n";
    let agent = agent("/pkg/agents/tester/AGENT.md", plain);
    assert!(agent.frontmatter.attrs.is_empty());
    assert_eq!(agent.body.to_string(), plain);
}

#[test]
fn canonical_rejects_incorrect_types() {
    let parsed = SkillFrontmatter::try_from(frontmatter(json!({
        "name": "example",
        "description": "Example",
        "enabled": false,
        "model_tier": "strong",
        "tools": [],
        "tools_policy": {"write": "deny"},
        "custom": "extra",
    })));
    let Ok(parsed) = parsed else {
        panic!("well-typed canonical fields rejected");
    };
    assert_eq!(parsed.canonical.name.0, "example");
    assert_eq!(
        parsed.canonical.description.as_ref().map(|d| d.0.as_str()),
        Some("Example")
    );
    assert_eq!(parsed.canonical.enabled, Some(Enabled::No));
    assert_eq!(
        parsed.canonical.model_tier.as_ref().map(|t| t.0.as_str()),
        Some("strong")
    );
    assert_eq!(parsed.canonical.tools.as_deref(), Some(&[][..]));
    assert_eq!(
        parsed
            .canonical
            .tools_policy
            .as_ref()
            .map(|policy| &policy.0),
        Some(&frontmatter(json!({"write": "deny"})))
    );
    assert_eq!(
        parsed.rest.attrs.get("custom").map(String::as_str),
        Some("extra")
    );

    for (key, value) in [
        ("name", json!(42)),
        ("enabled", json!("false")),
        ("tools", json!("read")),
        ("tools_policy", json!(true)),
    ] {
        let mut input = frontmatter(json!({"name": "example"}));
        input.insert(key.to_owned(), value.clone());
        assert!(
            SkillFrontmatter::try_from(input).is_err(),
            "accepted {key}: {value}"
        );
    }
}

#[test]
fn round_trip_keeps_false_empty_and_extra() {
    let input = frontmatter(json!({
        "name": "example",
        "description": "Example",
        "enabled": false,
        "user_invocable": false,
        "model_tier": "strong",
        "tools": [],
        "tools_policy": {"write": "deny"},
        "custom": "extra",
    }));
    let Ok(parsed) = SkillFrontmatter::try_from(input.clone()) else {
        panic!("well-typed canonical fields rejected");
    };
    assert_eq!(wire::Frontmatter::from(parsed), input);
}

#[test]
fn package_resources() {
    let declare = |table: Value| {
        frontmatter(json!({
            "name": "example",
            "henia": {"resources": {"package": table}},
        }))
    };
    let Ok(parsed) = SkillFrontmatter::try_from(declare(json!({
        "languages/": "languages/",
        "principles.md": "shared/principles.md",
    }))) else {
        panic!("package resources rejected");
    };
    let resources = &parsed.henia.resources;
    assert_eq!(
        resources.package,
        BTreeMap::from([
            (
                rel("languages"),
                PackageResource::Directory(rel("languages"))
            ),
            (
                rel("principles.md"),
                PackageResource::File(rel("shared/principles.md"))
            ),
        ])
    );
    for (path, source) in [
        (
            "languages/python/README.md",
            Some("languages/python/README.md"),
        ),
        ("languages", Some("languages")),
        ("principles.md", Some("shared/principles.md")),
        ("languagesx/a.md", None),
    ] {
        assert_eq!(
            resources.package_source(&rel(path)),
            source.map(rel),
            "{path}"
        );
    }

    for (case, table) in [
        ("escaping source", json!({"languages/": "../languages/"})),
        ("absolute path", json!({"/languages/": "languages/"})),
        ("directory mix", json!({"languages/": "languages"})),
        ("the skill itself", json!({"SKILL.md": "README.md"})),
        ("hidden", json!({".cache/": "cache/"})),
        ("nested", json!({"a/": "a/", "a/b/": "b/"})),
        ("package root", json!({"all/": "./"})),
        ("not a table", json!(["languages/"])),
        ("not a string", json!({"languages/": true})),
    ] {
        assert!(
            SkillFrontmatter::try_from(declare(table.clone())).is_err(),
            "{case}: accepted {table}"
        );
    }
}

#[test]
fn type_from_path() {
    for (path, kind) in [
        ("skills/code-test/SKILL.md", Some(ArtifactKind::Skills)),
        ("skills/code-test.md", Some(ArtifactKind::Skills)),
        (
            "commands/spec.create/COMMAND.md",
            Some(ArtifactKind::Commands),
        ),
        ("commands/spec.create.md", Some(ArtifactKind::Commands)),
        ("agents/tester/AGENT.md", Some(ArtifactKind::Agents)),
        ("agents/tester.md", Some(ArtifactKind::Agents)),
        ("other/file.md", None),
    ] {
        assert_eq!(kind_from_path(Path::new(path)), kind, "{path}");
    }
}

#[test]
fn main_file_name() {
    for (kind, file) in [
        (ArtifactKind::Skills, Some("SKILL.md")),
        (ArtifactKind::Commands, Some("COMMAND.md")),
        (ArtifactKind::Agents, Some("AGENT.md")),
        (ArtifactKind::Config, None),
    ] {
        assert_eq!(super::main_file_name(kind), file, "{kind}");
    }
}

#[test]
fn artifact_full_name() {
    for (case, namespace, name, full) in [
        (
            "with namespace",
            Some("company"),
            "code-test",
            "company.code-test",
        ),
        ("empty namespace", None, "code-test", "code-test"),
        (
            "different namespace",
            Some("myorg"),
            "deploy",
            "myorg.deploy",
        ),
    ] {
        let namespace = namespace.map(artifact_name);
        assert_eq!(
            full_name(namespace.as_ref(), &artifact_name(name)).as_str(),
            full,
            "{case}"
        );
    }
}

#[test]
fn artifact_namespace_field() {
    let name = artifact_name("test-skill");
    let mycompany = full_name(Some(&artifact_name("mycompany")), &name);
    let other = full_name(Some(&artifact_name("other")), &name);

    assert_eq!(mycompany.as_str(), "mycompany.test-skill");
    assert_ne!(mycompany, other);
    assert_ne!(mycompany, name);
}

#[test]
fn discover_artifacts() {
    let root = Path::new("/pkg");
    let found = discovered(
        root,
        &[
            "skills/code-test/SKILL.md",
            "skills/code-test/reference/guide.md",
            "skills/draft/notes.md",
            "agents/tester.md",
            "commands/spec.create/COMMAND.md",
        ],
        &[
            ArtifactKind::Skills,
            ArtifactKind::Commands,
            ArtifactKind::Agents,
        ],
    );

    assert_eq!(
        found,
        [
            (
                ArtifactKind::Agents,
                root.join("agents/tester.md"),
                Vec::new()
            ),
            (
                ArtifactKind::Commands,
                root.join("commands/spec.create/COMMAND.md"),
                Vec::new()
            ),
            (
                ArtifactKind::Skills,
                root.join("skills/code-test/SKILL.md"),
                vec![rel("reference")]
            ),
        ]
    );
}

#[test]
fn discover_linked_artifact_directory() {
    let root = Path::new("/work/source");
    let found = discovered(
        root,
        &["skills/code/SKILL.md", "commands/deploy.md"],
        &[ArtifactKind::Skills],
    );

    assert_eq!(
        found,
        [(
            ArtifactKind::Skills,
            root.join("skills/code/SKILL.md"),
            Vec::new()
        )]
    );
}

#[test]
fn discover_keeps_vendored_skill_resources() {
    use crate::host::{Host, System};

    let root = std::env::temp_dir().join(format!("henia-artifact-vendor-{}", std::process::id()));
    let skill = root.join("skills/code");
    std::fs::create_dir_all(skill.join("vendor")).expect("the skill directory");
    std::fs::write(skill.join("SKILL.md"), "---\nname: code\n---\n").expect("SKILL.md");
    std::fs::write(skill.join("vendor/lib.md"), "# lib\n").expect("the vendored file");

    let files = System.tree(&root);
    let _ = std::fs::remove_dir_all(&root);
    let files = files.expect("the package tree");
    let found: Vec<_> = discover(&root, &files, &[ArtifactKind::Skills])
        .into_iter()
        .map(|artifact| artifact.resources)
        .collect();

    assert_eq!(found, [vec![rel("vendor")]]);
}
