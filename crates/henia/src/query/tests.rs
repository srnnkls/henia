use std::fs;
use std::path::{Path, PathBuf};

use satz::query::{Query, RunError, Value};

use super::*;
use crate::artifact::Source;
use crate::host::System;
use crate::library::{self, Package, PackageSettings, Tier};
use crate::lint::wire::SemanticToml;
use crate::lint::{ModelSource, SemanticSettings};

const MODEL: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/lint/semantic/model"
);

fn skill(name: &str, body: &str) -> (String, String) {
    (
        format!("skills/{name}/SKILL.md"),
        format!("---\nname: {name}\ndescription: The {name} skill.\n---\n\n# {name}\n\n{body}\n"),
    )
}

fn package(
    name: &str,
    tier: Tier,
    root: &str,
    files: Vec<(String, String)>,
) -> (Package, Vec<Source>) {
    let root = PathBuf::from(root);
    let sources = files
        .into_iter()
        .map(|(path, text)| Source::new(root.join(path), text))
        .collect();
    let package = Package::new(
        name.parse().expect("a package name"),
        tier,
        root,
        PackageSettings::Unconfigured,
    );
    (package, sources)
}

fn local_model(path: &str) -> ModelDir {
    let settings = SemanticSettings::try_from(SemanticToml {
        model_path: Some(path.to_owned()),
        ..SemanticToml::default()
    })
    .expect("a local model path");
    match settings.model() {
        Some(ModelSource::Local(dir)) => dir.clone(),
        other => panic!("{path} parsed as {other:?}"),
    }
}

fn input(source: &str, model: Option<ModelDir>, output: Output) -> QueryInput {
    let query = Query::read(source, &schema(), None)
        .unwrap_or_else(|error| panic!("read {source}: {error}"));
    QueryInput::new(query, model, output, Limit::Unlimited)
}

fn rows(answer: &Answer) -> &[satz::query::Row] {
    match answer.outcome() {
        QueryOutcome::Rows(rows) => rows.as_slice(),
        other => panic!("expected rows, got {other:?}"),
    }
}

fn canonical() -> Corpus {
    Corpus::Library {
        view: View::Canonical,
        harness: Caller::Neutral,
        layers: PackageLayers::default(),
    }
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let temp = fs::canonicalize(std::env::temp_dir()).expect("a temporary directory");
        let dir = temp.join(format!("henia-query-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("a scratch directory");
        Self(dir)
    }

    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("a scratch directory");
        }
        fs::write(&path, bytes).expect("a scratch file");
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn cosine_query_scores_with_a_local_model() {
    let library = library::open(vec![package(
        "project",
        Tier::Project,
        "/work/p/.henia",
        vec![
            skill("fix", "Fix faulty code."),
            skill("repair", "Repair broken program."),
            skill("soup", "Simmer vegetable soup."),
        ],
    )]);
    let source = r#"(skill :id "repair" (paragraph :text ?t)) (skill :id (not "repair") :id ?s @s (paragraph :text (similar ?t 0.85 @score)))"#;
    let output = Output::Rows {
        text: NodeText::FirstLine,
    };

    let answer = query(
        &System,
        &input(source, Some(local_model(MODEL)), output),
        &canonical(),
        &library,
        &[],
    );

    let found: Vec<_> = rows(&answer)
        .iter()
        .map(|row| (row.value("s").cloned(), row.value("score").cloned()))
        .collect();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, Some(Value::Text("fix".to_owned())), "{found:?}");
    match found[0].1 {
        Some(Value::Number(score)) => assert!((score - 1.0).abs() < 1e-9, "cosine {score}"),
        ref other => panic!("score {other:?}"),
    }
    assert!(answer.problems().is_empty(), "{:?}", answer.problems());

    let unmodelled = query(
        &System,
        &input(source, None, output),
        &canonical(),
        &library,
        &[],
    );
    assert!(
        matches!(
            unmodelled.outcome(),
            QueryOutcome::RunFailed(RunError::NoModel)
        ),
        "{:?}",
        unmodelled.outcome()
    );
}

#[test]
fn library_schema_qualifies_skills_by_package_and_carries_reference_nodes() {
    let library = library::open(vec![
        package(
            "project",
            Tier::Project,
            "/work/p/.henia",
            vec![skill("alpha", "See :skill[beta] first.")],
        ),
        package(
            "tools",
            Tier::Dependency,
            "/work/tools",
            vec![skill("beta", "Beta body.")],
        ),
    ]);
    let output = Output::Rows {
        text: NodeText::FirstLine,
    };

    let qualified = query(
        &System,
        &input(r#"(skill :id "tools:beta" :name ?n @n)"#, None, output),
        &canonical(),
        &library,
        &[],
    );
    let names: Vec<_> = rows(&qualified)
        .iter()
        .map(|row| row.value("n").cloned())
        .collect();
    assert_eq!(names, [Some(Value::Text("beta".to_owned()))]);

    let references = query(
        &System,
        &input(r#"(reference :kind "skill" :name ?r @r)"#, None, output),
        &canonical(),
        &library,
        &[],
    );
    let targets: Vec<_> = rows(&references)
        .iter()
        .map(|row| row.value("r").cloned())
        .collect();
    assert_eq!(targets, [Some(Value::Text("beta".to_owned()))]);
}

#[test]
fn path_corpus_omits_large_binary_and_non_utf8_files() {
    let scratch = Scratch::new("omissions");
    let kept = scratch.file("kept.md", b"# Kept\n\nOne paragraph.\n");
    let mut large = b"# Large\n\n".to_vec();
    large.extend(b"word ".repeat(220_000));
    large.extend(b"\n");
    let large = scratch.file("large.md", &large);
    let binary = scratch.file("binary.md", b"# Binary\n\nA\0B paragraph.\n");
    let invalid = scratch.file("invalid.md", b"# Invalid\n\n\xff\xfe paragraph.\n");
    let corpus = Corpus::Paths(
        NonEmpty::new(vec![kept, large.clone(), binary.clone(), invalid.clone()])
            .expect("four paths"),
    );

    let answer = query(
        &System,
        &input("(paragraph) @p", None, Output::Count),
        &corpus,
        &library::open(vec![]),
        &[],
    );

    assert!(
        matches!(answer.outcome(), QueryOutcome::Count(1)),
        "{:?}",
        answer.outcome()
    );
    let omitted = |path: &Path, cause| CorpusProblem::Omitted {
        path: path.to_owned(),
        cause,
    };
    let problems = answer.problems();
    assert_eq!(problems.len(), 3, "{problems:?}");
    for expected in [
        omitted(&large, OmitCause::TooLarge),
        omitted(&binary, OmitCause::Binary),
        omitted(&invalid, OmitCause::NotUtf8),
    ] {
        assert!(
            problems.contains(&expected),
            "{expected:?} not in {problems:?}"
        );
    }
}

#[test]
fn directive_attributes_match_typed_by_their_declaration() {
    let library = library::open(vec![package(
        "project",
        Tier::Project,
        "/work/p/.henia",
        vec![skill(
            "routes-user",
            ":::routes{limit=3.0 tags=\"alpha beta\"}\none\n:::\n\n:::routes{limit=4 tags=gamma}\ntwo\n:::\n\n:::other{limit=3.0 tags=\"alpha beta\"}\nthree\n:::\n",
        )],
    )]);
    let routes = Declaration::parse(
        "routes".parse().expect("a component name"),
        component::DeclOrigin::Project(PathBuf::from(
            "/work/p/.henia/components/routes.md",
        )),
        "---\nform: container\nattributes:\n  limit: {type: number}\n  tags: {type: list}\n---\nroutes\n",
    )
    .unwrap_or_else(|problems| panic!("routes parses: {problems:?}"));
    for source in [r"(directive :limit 3) @d", r#"(directive :tags "beta") @d"#] {
        let answer = query(
            &System,
            &input(source, None, Output::Count),
            &canonical(),
            &library,
            std::slice::from_ref(&routes),
        );
        assert!(
            matches!(answer.outcome(), QueryOutcome::Count(1)),
            "{source}: {:?}",
            answer.outcome()
        );
    }
}

#[test]
fn path_corpus_nests_resources_under_their_skill() {
    let scratch = Scratch::new("grouping");
    scratch.file(
        "tree/tool/SKILL.md",
        b"---\nname: tool\ndescription: tool.\n---\n# Tool\n",
    );
    scratch.file("tree/tool/ref/x.md", b"# X\n");
    scratch.file("notes/a.md", b"# Alpha\n");
    let count = |source: &str, root: &str| {
        let corpus = Corpus::Paths(NonEmpty::new(vec![scratch.0.join(root)]).expect("one path"));
        let answer = query(
            &System,
            &input(source, None, Output::Count),
            &corpus,
            &library::open(vec![]),
            &[],
        );
        match answer.outcome() {
            QueryOutcome::Count(count) => *count,
            other => panic!("{source}: {other:?}"),
        }
    };
    assert_eq!(
        count(r#"(skill :id "tool" (file :path "ref/x.md")) @s"#, "tree"),
        1,
        "the skill owns ref/x.md"
    );
    assert_eq!(count(r#"(file :kind "resource") @f"#, "tree"), 1);
    assert_eq!(count(r#"(file :kind "document") @f"#, "notes"), 1);
}
