use std::path::Path;

use serde_json::json;

use super::{
    ArtifactId, OutputOrigin, RelPath, body, built, compiled, copied_from, document, emitted, file,
    frontmatter, harness, harness_build, harness_config, library, output, parsed, projected, skill,
    skill_id,
};
use crate::name::ArtifactName;

/// The main file path each artifact kind renders to under `table`.
fn main_paths(table: &str) -> Vec<(ArtifactId, String)> {
    let harness = harness_config(
        "t",
        &format!("artifacts = [\"skills\", \"commands\", \"agents\"]\n{table}"),
    );
    let library = library(&[skill("code-test", "", "# Code Test\n")]);
    let artifacts = [
        compiled(&library, "code-test", &harness),
        document(
            "commands/spec.create/COMMAND.md",
            "---\nname: spec.create\n---\n# Create\n",
        ),
        document(
            "agents/tester/AGENT.md",
            "---\nname: tester\n---\n# Tester\n",
        ),
    ];
    artifacts
        .iter()
        .flat_map(|artifact| projected(artifact, &harness))
        .filter_map(|(path, file)| match file.origin {
            OutputOrigin::Main(id) => Some((id, path.as_str().to_owned())),
            _ => None,
        })
        .collect()
}

fn expected(paths: [&str; 3]) -> Vec<(ArtifactId, String)> {
    let [skill_path, command_path, agent_path] = paths;
    vec![
        (
            ArtifactId::Skill(skill_id("code-test")),
            skill_path.to_owned(),
        ),
        (
            ArtifactId::Command(parsed::<ArtifactName>("spec.create")),
            command_path.to_owned(),
        ),
        (
            ArtifactId::Agent(parsed::<ArtifactName>("tester")),
            agent_path.to_owned(),
        ),
    ]
}

#[test]
fn target_path() {
    assert_eq!(
        main_paths(""),
        expected([
            "skills/code-test/SKILL.md",
            "commands/spec.create/COMMAND.md",
            "agents/tester/AGENT.md",
        ])
    );
}

#[test]
fn flat_target_path() {
    assert_eq!(
        main_paths("layout = \"flat\"\n"),
        expected([
            "skills/code-test.md",
            "commands/spec.create.md",
            "agents/tester.md",
        ])
    );
}

#[test]
fn write() {
    let builds = built(
        &harness("t", "", &[]),
        &[file(
            "skills/code-test/SKILL.md",
            "---\nname: code-test\ndescription: TDD workflow\n---\n# Code Test\n\nContent.\n",
        )],
        &[],
    );
    let main = emitted(&builds, "t", "skills/code-test/SKILL.md");
    assert_eq!(
        frontmatter(main),
        json!({"name": "code-test", "description": "TDD workflow"})
    );
    assert_eq!(body(main), "# Code Test\n\nContent.\n");
}

#[test]
fn write_with_resources() {
    let builds = built(
        &harness("t", "", &[]),
        &[
            skill("code-test", "", "# Skill\n"),
            file("skills/code-test/reference/guide.md", "# Guide"),
            file("skills/code-test/script.sh", "#!/bin/bash"),
        ],
        &[],
    );
    for path in [
        "skills/code-test/reference/guide.md",
        "skills/code-test/script.sh",
    ] {
        assert_eq!(copied_from(&builds, "t", path), Path::new(path));
    }
}

#[test]
fn new_from_config() {
    let builds = built(
        &format!(
            "{}{}",
            harness("one", "", &[]),
            harness("two", "layout = \"flat\"\n", &[])
        ),
        &[skill("x", "", "# X\n")],
        &[],
    );
    let names: Vec<&str> = builds.iter().map(|build| build.harness.as_str()).collect();
    assert_eq!(names, ["one", "two"]);
    let has = |harness: &str, path: &str| {
        harness_build(&builds, harness)
            .files
            .contains_key(&parsed::<RelPath>(path))
    };
    assert!(has("one", "skills/x/SKILL.md") && !has("one", "skills/x.md"));
    assert!(has("two", "skills/x.md") && !has("two", "skills/x/SKILL.md"));
}

#[test]
fn flat_write_with_resources() {
    let builds = built(
        &harness("t", "layout = \"flat\"\n", &[]),
        &[
            skill("code-test", "", "# Skill\n"),
            file("skills/code-test/reference/guide.md", "# Guide"),
        ],
        &[],
    );
    assert_eq!(
        body(emitted(&builds, "t", "skills/code-test.md")),
        "# Skill\n"
    );
    assert_eq!(
        copied_from(&builds, "t", "skills/code-test/reference/guide.md"),
        Path::new("skills/code-test/reference/guide.md"),
        "resources sit in the sibling directory"
    );
    assert!(
        !harness_build(&builds, "t")
            .files
            .contains_key(&parsed::<RelPath>("skills/code-test/SKILL.md")),
        "a flat skill has no nested main file"
    );
}

#[test]
fn write_carries_package_resources_into_the_skill() {
    let builds = built(
        &harness("t", "", &[]),
        &[
            skill(
                "loqui",
                "henia:\n  resources:\n    package:\n      languages/: languages/\n      principles.md: shared/principles.md\n",
                "# Skill\n",
            ),
            file("languages/python/README.md", "# Python"),
            file("shared/principles.md", "# Principles"),
            file("shared/unmapped.md", "# Unmapped"),
        ],
        &[],
    );
    for (path, resource, want) in [
        (
            "skills/loqui/languages/python/README.md",
            "languages/python/README.md",
            "languages/python/README.md",
        ),
        (
            "skills/loqui/principles.md",
            "principles.md",
            "shared/principles.md",
        ),
    ] {
        let carried = output(&builds, "t", path);
        assert_eq!(
            carried.origin,
            OutputOrigin::Resource(
                ArtifactId::Skill(skill_id("loqui")),
                parsed::<RelPath>(resource)
            ),
            "{path}"
        );
        assert_eq!(copied_from(&builds, "t", path), Path::new(want), "{path}");
    }
    let unmapped: Vec<&RelPath> = harness_build(&builds, "t")
        .files
        .keys()
        .filter(|path| path.as_str().contains("unmapped"))
        .collect();
    assert!(
        unmapped.is_empty(),
        "a package file no mapping names stays out: {unmapped:?}"
    );
}

#[test]
fn generated_file_conflicts_with_resource() {
    let outcome = crate::build::build(
        &library(&[
            skill("example", "henia:\n  auto_invoke: false\n", "# Example\n"),
            file("skills/example/agents/openai.yaml", "source"),
        ]),
        &super::config("[harness.codex]\nprofile = \"codex\"\n"),
        &crate::profile::ProfileLayers::default(),
        &super::declarations(&[]),
        crate::build::RenderContext::Build,
    );
    match outcome {
        Ok(_) => panic!("accepted a sidecar colliding with a resource"),
        Err(error) => assert!(
            error
                .to_string()
                .contains("skills/example/agents/openai.yaml"),
            "{error}"
        ),
    }
}
