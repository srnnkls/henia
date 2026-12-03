use std::collections::BTreeSet;

use super::{
    ArtifactId, DocumentOutcome, ROOT, file, harness, output_to, project_at, ran, refused, skill,
    skill_id,
};

#[test]
fn exists() {
    let (library, fake) = project_at(ROOT, &[skill("code-test", "", "# Code Test\n")]);
    let path = "/out/t/skills/code-test/SKILL.md";
    assert!(!fake.exists(path), "{path} exists before the publish");
    ran(
        &fake,
        &library,
        ROOT,
        &format!("{}{}", output_to("/out", false), harness("t", "", &[])),
    );
    assert!(fake.exists(path), "{path} exists after the publish");
}

#[test]
fn generated_files_cannot_escape_root() {
    let (library, fake) = project_at(
        ROOT,
        &[skill("example", "", "# Example\n"), file("notes.txt", "no")],
    );
    fake.dir("/outside");
    fake.link("/out/t/escape", "/outside");
    let error = refused(
        &fake,
        &library,
        ROOT,
        &format!(
            "{}{}",
            output_to("/out", false),
            harness(
                "t",
                "",
                &[(
                    "files",
                    "\"escape/file.yaml\" = { source = \"notes.txt\" }\n"
                )]
            )
        ),
    );
    assert!(error.contains("escapes build output"), "{error}");
    assert!(
        !fake.exists("/outside/file.yaml"),
        "wrote outside output root"
    );
}

#[test]
fn keep_writes_into_the_output_and_clean_replaces_it() {
    let (library, fake) = project_at(ROOT, &[skill("a", "", "# A\n")]);
    fake.put("/out/t/stale.txt", "stale");
    fake.put("/out/other/kept.txt", "kept");
    let build = |clean: bool| {
        ran(
            &fake,
            &library,
            ROOT,
            &format!("{}{}", output_to("/out", clean), harness("t", "", &[])),
        )
    };
    build(false);
    assert!(fake.exists("/out/t/skills/a/SKILL.md"));
    assert_eq!(fake.text("/out/t/stale.txt").as_deref(), Some("stale"));
    assert_eq!(fake.text("/out/other/kept.txt").as_deref(), Some("kept"));

    build(true);
    assert!(fake.exists("/out/t/skills/a/SKILL.md"));
    assert_eq!(
        fake.children("/out"),
        BTreeSet::from(["t".to_owned()]),
        "a clean build replaces the whole output"
    );
    assert!(!fake.exists("/out/t/stale.txt"), "a clean build prunes");
    assert_eq!(
        fake.children("/"),
        BTreeSet::from(["out".to_owned(), "p".to_owned()]),
        "staging directories are removed"
    );
}

#[test]
fn failed_documents_are_reported_and_the_rest_publishes() {
    let (library, fake) = project_at(
        ROOT,
        &[
            skill("a", "", "# A\n\n::include{ref=\"missing\"}\n"),
            skill("c", "", "# C\n\nFine.\n"),
        ],
    );
    let published = ran(
        &fake,
        &library,
        ROOT,
        &format!("{}{}", output_to("/out", false), harness("t", "", &[])),
    );
    let failures: Vec<(&str, &ArtifactId, Vec<&str>)> = published
        .failures
        .iter()
        .map(|(harness, id, outcome)| match outcome {
            DocumentOutcome::Stopped(diagnostics) => (
                harness.as_str(),
                id,
                diagnostics
                    .iter()
                    .map(|diagnostic| diagnostic.id().as_str())
                    .collect(),
            ),
            other => panic!("{id:?} stops on its diagnostics: {other:?}"),
        })
        .collect();
    assert_eq!(
        failures,
        [(
            "t",
            &ArtifactId::Skill(skill_id("a")),
            vec!["missing-include"]
        )]
    );
    assert_eq!(
        published
            .written
            .get(&super::parsed::<super::HarnessName>("t")),
        Some(&1)
    );
    assert!(fake.exists("/out/t/skills/c/SKILL.md"));
    assert!(
        !fake.exists("/out/t/skills/a/SKILL.md"),
        "a failed skill is published"
    );
}

#[test]
fn clean_output_must_be_a_real_directory() {
    let (library, fake) = project_at(ROOT, &[skill("a", "", "# A\n")]);
    fake.dir("/elsewhere");
    fake.link("/out", "/elsewhere");
    let error = refused(
        &fake,
        &library,
        ROOT,
        &format!("{}{}", output_to("/out", true), harness("t", "", &[])),
    );
    assert!(
        error.contains("clean output must be a real directory"),
        "{error}"
    );
    assert!(
        fake.children("/elsewhere").is_empty(),
        "wrote through the link"
    );
}

#[test]
fn a_failed_write_is_recorded_and_the_rest_is_written() {
    let (library, fake) = project_at(ROOT, &[skill("a", "", "# A\n"), skill("b", "", "# B\n")]);
    fake.fail_writes_to("t/skills/a/SKILL.md");
    let published = ran(
        &fake,
        &library,
        ROOT,
        &format!("{}{}", output_to("/out", false), harness("t", "", &[])),
    );
    let failed: Vec<&std::path::Path> = published
        .write_errors
        .iter()
        .map(|(path, _)| path.as_path())
        .collect();
    assert_eq!(
        failed,
        [std::path::Path::new("/out/t/skills/a/SKILL.md")],
        "{:?}",
        published.write_errors
    );
    assert!(fake.exists("/out/t/skills/b/SKILL.md"), "b is written");
    assert_eq!(
        published
            .written
            .get(&super::parsed::<super::HarnessName>("t")),
        Some(&1)
    );
}

#[test]
fn a_clean_output_cannot_hold_a_broken_skill() {
    let (library, fake) = project_at(
        ROOT,
        &[
            skill("a", "", "# A\n"),
            (
                "skills/bad/SKILL.md".to_owned(),
                "---\nname: [\n---\n".to_owned(),
            ),
        ],
    );
    assert_eq!(library.broken().len(), 1, "skills/bad is broken");
    let error = refused(
        &fake,
        &library,
        ROOT,
        &format!(
            "{}{}",
            output_to("/p/skills/bad", true),
            harness("t", "", &[])
        ),
    );
    assert!(
        error.contains("clean output") && error.contains("contains canonical source"),
        "{error}"
    );
    assert!(
        fake.exists("/p/skills/bad/SKILL.md"),
        "the broken skill survives"
    );
}
