use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use satz::query::Query;

use super::*;
use crate::artifact::Source;
use crate::config::ArtifactKind;
use crate::deps::{ProjectKey, StoreKey};
use crate::host::{Host, System};
use crate::name::RelPath;

fn package(
    name: &str,
    tier: Tier,
    root: impl Into<PathBuf>,
    files: Vec<(String, String)>,
) -> (Package, Vec<Source>) {
    let root = root.into();
    let sources = files
        .into_iter()
        .map(|(path, text)| Source::new(root.join(path), text))
        .collect();
    let package = Package {
        name: name.parse().expect("a package name"),
        tier,
        root: PackageRoot(root),
        settings: PackageSettings::Unconfigured,
        components: Vec::new(),
    };
    (package, sources)
}

fn file(path: &str, text: &str) -> (String, String) {
    (path.to_owned(), text.to_owned())
}

fn skill(name: &str, description: &str) -> (String, String) {
    file(
        &format!("skills/{name}/SKILL.md"),
        &format!("---\nname: {name}\ndescription: {description}\n---\n\n# {name}\n"),
    )
}

fn address(text: &str) -> Address {
    text.parse()
        .unwrap_or_else(|error| panic!("{text}: {error}"))
}

fn rel(text: &str) -> RelPath {
    text.parse().expect("a relative path")
}

fn find(library: &Library, text: &str) -> Result<SkillId, Miss> {
    match lookup(library, &address(text)) {
        Lookup::Found(Resolved::Skill(id)) => Ok(id),
        Lookup::Found(other) => panic!("{text} resolved to {other:?}, not a skill"),
        Lookup::Missing(miss) => Err(miss),
    }
}

fn id(library: &Library, text: &str) -> SkillId {
    find(library, text).unwrap_or_else(|miss| panic!("{text}: {miss:?}"))
}

fn tier_of(library: &Library, id: &SkillId) -> String {
    entries(library)
        .into_iter()
        .find(|entry| entry.id == id.to_string())
        .unwrap_or_else(|| panic!("no entry {id}"))
        .tier
}

fn rows(corpus: &CorpusTree, source: &str) -> usize {
    let query = Query::read(source, corpus.schema(), None)
        .unwrap_or_else(|error| panic!("read {source}: {error}"));
    query
        .run(corpus.tree(), &corpus.environment(SystemTime::UNIX_EPOCH))
        .unwrap_or_else(|error| panic!("run {source}: {error}"))
        .len()
}

fn assert_rows(corpus: &CorpusTree, expected: &[(&str, usize)]) {
    for (source, want) in expected {
        assert_eq!(rows(corpus, source), *want, "{source}");
    }
}

fn skill_document(path: &str, text: &str) -> Document {
    Document::new(
        Source::new(PathBuf::from(path), text.to_owned()),
        ArtifactKind::Skills,
    )
}

fn listed_path(resource: &Resource) -> String {
    match resource {
        Resource::File { path, .. } => path.to_string(),
        Resource::Directory { path, .. } => format!("{path}/"),
    }
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let temp = fs::canonicalize(std::env::temp_dir()).expect("a temporary directory");
        let dir = temp.join(format!("henia-library-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("a scratch directory");
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().expect("a parent")).expect("the parent directory");
    fs::write(path, text).expect("the file");
}

fn read_package(name: &str, tier: Tier, root: &Path) -> (Package, Vec<Source>) {
    let files = System
        .tree(root)
        .unwrap_or_else(|error| panic!("tree {}: {error}", root.display()))
        .into_iter()
        .map(|path| {
            let bytes = System.read(&path).expect("a readable file");
            let relative = path
                .strip_prefix(root)
                .expect("below the root")
                .to_string_lossy()
                .into_owned();
            (relative, String::from_utf8(bytes).expect("UTF-8"))
        })
        .collect();
    package(name, tier, root, files)
}

#[test]
fn addresses() {
    let parsed = |text: &str| {
        let address = address(text);
        let (modules, path) = match address.part() {
            Part::Whole => (Vec::new(), String::new()),
            Part::Module { path, .. } => (
                path.iter().map(ToString::to_string).collect(),
                String::new(),
            ),
            Part::File { path, .. } => (Vec::new(), path.to_string()),
            Part::Section(_) => panic!("{text} parsed a section"),
        };
        (address.skill().to_string(), modules, path)
    };
    assert_eq!(parsed("git"), ("git".to_owned(), vec![], String::new()));
    assert_eq!(
        parsed("git.reference.worktree"),
        (
            "git".to_owned(),
            vec!["reference".to_owned(), "worktree".to_owned()],
            String::new()
        )
    );
    assert_eq!(
        parsed("tropos:git.reference"),
        (
            "tropos:git".to_owned(),
            vec!["reference".to_owned()],
            String::new()
        )
    );
    assert_eq!(
        parsed("pr/scripts/pr-context"),
        ("pr".to_owned(), vec![], "scripts/pr-context".to_owned())
    );
    assert_eq!(
        parsed("tropos.io:git.reference.x"),
        (
            "tropos.io:git".to_owned(),
            vec!["reference".to_owned(), "x".to_owned()],
            String::new()
        )
    );

    let skill_dir = Path::new("/work/p/.henia/skills/git");
    let library = open(vec![package(
        "project",
        Tier::Project,
        "/work/p/.henia",
        vec![
            file("skills/git/SKILL.md", "---\nname: git\n---\n# x\n"),
            file("skills/git/reference/worktree.md", "# x\n"),
            file("skills/git/reference/notes/a.md", "# x\n"),
            file("skills/git/scripts/run.sh", "# x\n"),
            file("skills/git/v1.2.md", "# x\n"),
        ],
    )]);
    match lookup(&library, &address("git.reference.worktree")) {
        Lookup::Found(Resolved::Module(_, module)) => {
            assert_eq!(module.as_path(), skill_dir.join("reference/worktree.md"));
        }
        other => panic!("git.reference.worktree = {other:?}; want the module file"),
    }
    for (text, want) in [
        ("git.reference", "reference"),
        ("git.reference.notes", "reference/notes"),
    ] {
        match lookup(&library, &address(text)) {
            Lookup::Found(Resolved::Directory(_, dir)) => {
                assert_eq!(dir.as_path(), skill_dir.join(want), "{text}");
            }
            other => panic!("{text} = {other:?}; want the module directory"),
        }
    }
    assert!(
        matches!(
            lookup(&library, &address("git.nope")),
            Lookup::Missing(Miss::NoModule { .. })
        ),
        "missing module resolved"
    );

    let git: SkillRef = "git".parse().expect("a skill ref");
    for (path, want) in [
        ("reference/worktree.md", "git.reference.worktree"),
        ("reference/", "git.reference"),
        ("scripts/run.sh", "git/scripts/run.sh"),
        ("v1.2.md", "git/v1.2.md"),
        ("", "git"),
    ] {
        assert_eq!(Address::for_path(&git, path).to_string(), want, "{path:?}");
    }
}

#[test]
fn resolve() {
    let library = open(vec![
        package(
            "project",
            Tier::Project,
            "/work/repo/.henia",
            vec![skill("shared", "repo")],
        ),
        package(
            "a",
            Tier::Global,
            "/data/henia/sources/a",
            vec![skill("shared", "a"), skill("twice", "a")],
        ),
        package(
            "b",
            Tier::Global,
            "/data/henia/sources/b",
            vec![skill("twice", "b"), skill("only", "b")],
        ),
    ]);

    for (text, want) in [
        ("shared", "project:shared"),
        ("a:shared", "a:shared"),
        ("only", "b:only"),
        ("b:twice", "b:twice"),
    ] {
        assert_eq!(id(&library, text).to_string(), want, "{text}");
    }
    match find(&library, "twice") {
        Err(Miss::Ambiguous { candidates, .. }) => {
            let ids: Vec<String> = candidates.iter().map(ToString::to_string).collect();
            assert_eq!(ids, ["a:twice", "b:twice"]);
        }
        other => panic!("twice = {other:?}; want an ambiguity listing a:twice, b:twice"),
    }
    assert!(
        find(&library, "c:only").is_err(),
        "c:only resolved a skill from a package that does not exist"
    );

    let listed = entries(&library);
    assert_eq!(listed.len(), 5, "{listed:?}");
    for entry in listed {
        let want = if entry.name == "twice" || entry.id == "a:shared" {
            entry.id.clone()
        } else {
            entry.name.clone()
        };
        let skill = id(&library, &entry.id);
        assert_eq!(
            reference(&library, &skill).to_string(),
            want,
            "{}",
            entry.id
        );
    }
}

#[test]
fn dependency_packages() {
    let library = open(vec![
        package("project", Tier::Project, "/work/dotfiles/.henia", vec![]),
        package(
            "tropos",
            Tier::Dependency,
            "/data/henia/packages/dotfiles-0123456789ab/tropos",
            vec![
                skill("review", "tropos"),
                skill("shared", "tropos"),
                file("henia.toml", "[harness.claude]\n"),
            ],
        ),
        package(
            "gestalt",
            Tier::Dependency,
            "/data/henia/packages/dotfiles-0123456789ab/gestalt",
            vec![skill("gestalt", "gestalt")],
        ),
        package(
            "global",
            Tier::Global,
            "/data/henia/packages/global/global",
            vec![skill("shared", "global")],
        ),
    ]);

    for (text, want, tier) in [
        ("review", "tropos:review", "dependency"),
        ("gestalt", "gestalt:gestalt", "dependency"),
        ("shared", "tropos:shared", "dependency"),
        ("global:shared", "global:shared", "global"),
    ] {
        let skill = id(&library, text);
        assert_eq!(skill.to_string(), want, "{text}");
        assert_eq!(tier_of(&library, &skill), tier, "{text}");
    }
}

#[test]
fn global_package_shadowed_by_dependency() {
    let library = open(vec![
        package(
            "tropos",
            Tier::Dependency,
            "/data/henia/packages/notes-0123456789ab/tropos",
            vec![skill("review", "dependency")],
        ),
        package(
            "tropos",
            Tier::Global,
            "/data/henia/packages/global/tropos",
            vec![skill("review", "global"), skill("scope", "global")],
        ),
    ]);

    let ids: Vec<String> = entries(&library)
        .into_iter()
        .map(|entry| format!("{} {}", entry.id, entry.tier))
        .collect();
    assert_eq!(ids, ["tropos:review dependency"]);

    let corpus = super::corpus(&library, &Rendering::Canonical);
    let skills: Vec<_> = corpus.tree().root().children().collect();
    assert_eq!(skills.len(), 1, "corpus skills");
    assert!(
        skills[0].children().next().is_some(),
        "the corpus skill holds no files"
    );
}

#[test]
fn entries_carry_digest_and_sections() {
    let library = open(vec![package(
        "project",
        Tier::Project,
        "/work/p/.henia",
        vec![
            file(
                "skills/a/SKILL.md",
                "---\nname: a\ndescription: \"  Alpha skill.  \"\n---\n\n# Alpha\n\nIntro.\n\n## Use it\n\nText.\n",
            ),
            file("skills/a/ops/run.sh", "echo\n"),
        ],
    )]);

    let listed = entries(&library);
    assert_eq!(listed.len(), 1, "{listed:?}");
    let entry = &listed[0];
    assert_eq!(
        (
            entry.id.as_str(),
            entry.name.as_str(),
            entry.package.as_str(),
            entry.tier.as_str(),
            entry.path.as_str(),
            entry.description.as_str(),
        ),
        (
            "project:a",
            "a",
            "project",
            "project",
            "/work/p/.henia/skills/a/SKILL.md",
            "Alpha skill.",
        )
    );
    assert_eq!(
        entry.digest,
        "0819c1e142e5ef50efff8e445ec6a22f5d4f300c007d408d5dedf481784b4937"
    );
    let sections: Vec<(&str, &str, u32)> = entry
        .sections
        .iter()
        .map(|section| {
            (
                section.anchor.as_str(),
                section.title.as_str(),
                section.level,
            )
        })
        .collect();
    assert_eq!(sections, [("alpha", "Alpha", 1), ("use-it", "Use it", 2)]);
}

#[test]
fn corpus() {
    let library = open(vec![package(
        "project",
        Tier::Project,
        "/work/p/.henia",
        vec![
            file(
                "skills/a/SKILL.md",
                "---\nname: a\ndescription: A.\n---\n\n# A\n\nUse `$b` and `henia show c#x`.\n",
            ),
            file(
                "skills/a/ops/run.md",
                "# Run\n\nSee [b](../../b/SKILL.md), [self](../SKILL.md#run) and [up](#top).\n",
            ),
            file("skills/a/run.sh", "echo one\n\necho two\n"),
            file("skills/a/blob.bin", "\u{0}\u{1}"),
            file("skills/b/SKILL.md", "# B\n"),
            file("skills/c/SKILL.md", "# C\n"),
        ],
    )]);
    let corpus = super::corpus(&library, &Rendering::Canonical);
    let a = corpus.skill("a").expect("skill a in the corpus");

    let attr =
        |node: &satz::tree::Node, key: &str| node.attrs.get(key).cloned().unwrap_or_default();
    let files: Vec<String> = a
        .descendants()
        .filter(|node| node.node().kind == "file")
        .map(|node| {
            format!(
                "{}:{}",
                attr(node.node(), "path"),
                attr(node.node(), "main")
            )
        })
        .collect();
    assert_eq!(files, ["SKILL.md:true", "ops/run.md:false", "run.sh:false"]);

    let targets: Vec<String> = a
        .descendants()
        .filter(|node| node.node().kind == "link")
        .map(|node| {
            let node = node.node();
            format!(
                "{}/{}#{}",
                attr(node, "target"),
                attr(node, "path"),
                attr(node, "anchor")
            )
        })
        .collect();
    assert_eq!(
        targets,
        ["b/SKILL.md#", "a/SKILL.md#run", "a/ops/run.md#top"]
    );

    let main = a
        .children()
        .find(|node| node.node().attrs.get("path").map(String::as_str) == Some("SKILL.md"))
        .expect("the SKILL.md file node");
    let head = main.children().next().expect("a first child");
    assert_eq!(head.node().kind, "frontmatter");
    let description = head
        .children()
        .find(|entry| entry.node().attrs.get("key").map(String::as_str) == Some("description"))
        .expect("a description entry");
    assert_eq!(description.node().attrs["value"], "A.");
    let heading = main
        .descendants()
        .find(|node| node.node().kind == "heading")
        .expect("a heading");
    assert_eq!(
        heading.node().origin.line(),
        Some(6),
        "heading line after frontmatter"
    );

    let script = a
        .children()
        .find(|node| node.node().attrs.get("path").map(String::as_str) == Some("run.sh"))
        .expect("the run.sh file node");
    assert_eq!(script.children().count(), 2, "run.sh paragraphs");
}

fn count_library() -> Library {
    open(vec![package(
        "project",
        Tier::Project,
        "/work/p/.henia",
        vec![
            file(
                "skills/a/SKILL.md",
                "---\nname: a\ndescription: Alpha beta gamma.\n---\n# Title\n\nOne two three",
            ),
            file("skills/a/run.sh", "echo one\n\necho two"),
        ],
    )])
}

#[test]
fn counts_authored() {
    let corpus = super::corpus(&count_library(), &Rendering::Canonical);
    assert_rows(
        &corpus,
        &[
            (r#"(skill :id "a" (file :path "SKILL.md" :words 4))"#, 1),
            (r#"(skill :id "a" (file :path "SKILL.md" :chars 22))"#, 1),
            (r#"(skill :id "a" (file :path "SKILL.md" :lines 3))"#, 1),
            (r#"(skill :id "a" (file :path "run.sh" :words 4))"#, 1),
            (r#"(skill :id "a" (file :path "run.sh" :chars 18))"#, 1),
            (r#"(skill :id "a" (file :path "run.sh" :lines 3))"#, 1),
            (r#"(skill :id "a" :words 8)"#, 1),
            (r#"(skill :id "a" :chars 40)"#, 1),
            (r#"(skill :id "a" :lines 6)"#, 1),
            (r#"(skill :id "a" (file :contains "one"))"#, 0),
            (r#"(skill :id "a" :contains "one")"#, 0),
        ],
    );
}

#[test]
fn rendered_body_lines_start_at_its_first_line() {
    let library = count_library();
    let a = id(&library, "a");
    let rendering = Rendering::Rendered(BTreeMap::from([(
        a,
        "# Title\n\nOne two three four five\n".to_owned(),
    )]));
    let corpus = super::corpus(&library, &rendering);
    let main = corpus
        .skill("a")
        .expect("skill a in the corpus")
        .children()
        .find(|node| node.node().attrs.get("path").map(String::as_str) == Some("SKILL.md"))
        .expect("the SKILL.md file node");

    let head = main.children().next().expect("a first child");
    assert_eq!(head.node().kind, "frontmatter");
    let description = head
        .children()
        .find(|entry| entry.node().attrs.get("key").map(String::as_str) == Some("description"))
        .expect("a description entry");
    assert_eq!(description.node().origin.line(), Some(3));
    let heading = main
        .descendants()
        .find(|node| node.node().kind == "heading")
        .expect("a heading");
    assert_eq!(
        heading.node().origin.line(),
        Some(1),
        "a rendered body shifted by the frontmatter"
    );
}

#[test]
fn counts_rendered() {
    let library = count_library();
    let a = id(&library, "a");
    let rendering = Rendering::Rendered(BTreeMap::from([(
        a,
        "# Title\n\nOne two three four five\n\nsix".to_owned(),
    )]));
    let corpus = super::corpus(&library, &rendering);
    assert_rows(
        &corpus,
        &[
            (r#"(skill :id "a" (file :path "SKILL.md" :words 7))"#, 1),
            (r#"(skill :id "a" (file :path "SKILL.md" :chars 37))"#, 1),
            (r#"(skill :id "a" (file :path "SKILL.md" :lines 5))"#, 1),
            (r#"(skill :id "a" :words 11)"#, 1),
            (r#"(skill :id "a" :chars 55)"#, 1),
            (r#"(skill :id "a" :lines 8)"#, 1),
        ],
    );
}

#[test]
fn counts_dependency_stub() {
    let corpus = documents(vec![
        skill_document(
            "/t/a/SKILL.md",
            "---\nname: a\ndescription: Alpha beta gamma.\n---\n# Title\n\nOne two three",
        )
        .dependency(),
    ]);
    assert_rows(
        &corpus,
        &[
            (r#"(skill :id "a" (file :path "SKILL.md" :lines 3))"#, 1),
            (r#"(skill :id "a" (file :path "SKILL.md" :words 4))"#, 1),
            (r#"(skill :id "a" :lines 3)"#, 1),
            (r#"(skill :id "a" :words 4)"#, 1),
        ],
    );
}

#[test]
fn counts_malformed_frontmatter() {
    let corpus = documents(vec![skill_document(
        "/t/a/SKILL.md",
        "---\nbroken: [\n---\none two\n",
    )]);
    assert_rows(
        &corpus,
        &[
            (r#"(skill :id "a" (file :path "SKILL.md" :words 2))"#, 1),
            (r#"(skill :id "a" (file :path "SKILL.md" :chars 8))"#, 1),
            (r#"(skill :id "a" (file :path "SKILL.md" :lines 1))"#, 1),
            (r#"(skill :id "a" (file (problem :kind "frontmatter")))"#, 1),
        ],
    );
}

#[test]
fn counts_empty_body() {
    let corpus = documents(vec![skill_document(
        "/t/a/SKILL.md",
        "---\nname: a\ndescription: Alpha.\n---\n",
    )]);
    assert_rows(
        &corpus,
        &[(r#"(skill :id "a" (file :path "SKILL.md" :lines 0))"#, 1)],
    );
}

#[test]
fn counts_malformed_frontmatter_crlf() {
    let corpus = documents(vec![skill_document(
        "/t/a/SKILL.md",
        "---\r\nbroken: [\r\n---\r\none\r\n",
    )]);
    assert_rows(
        &corpus,
        &[
            (r#"(skill :id "a" (file :path "SKILL.md" :words 1))"#, 1),
            (r#"(skill :id "a" (file :path "SKILL.md" :chars 5))"#, 1),
            (r#"(skill :id "a" (file :path "SKILL.md" :lines 1))"#, 1),
            (r#"(skill :id "a" (file (problem :kind "frontmatter")))"#, 1),
        ],
    );
}

#[test]
fn counts_malformed_frontmatter_closed_at_eof() {
    let corpus = documents(vec![skill_document("/t/a/SKILL.md", "---\nbroken: [\n---")]);
    assert_rows(
        &corpus,
        &[
            (r#"(skill :id "a" (file :path "SKILL.md" :words 0))"#, 1),
            (r#"(skill :id "a" (file :path "SKILL.md" :lines 0))"#, 1),
            (r#"(skill :id "a" (file (problem :kind "frontmatter")))"#, 1),
        ],
    );
}

#[test]
fn documents_id_keys_skill_only_by_id() {
    let corpus = documents(vec![
        skill_document(
            "/t/tool/SKILL.md",
            "---\nname: hammer\ndescription: h.\n---\n# Tool\n",
        )
        .with_id("tree/tool"),
    ]);
    let skill = corpus.skill("tree/tool").expect("Skill(tree/tool)");
    assert_eq!(
        skill.node().attrs.get("id").map(String::as_str),
        Some("tree/tool")
    );
    assert_eq!(
        skill.node().attrs.get("ref").map(String::as_str),
        Some("tree/tool")
    );
    for key in ["tool", "hammer"] {
        assert!(
            corpus.skill(key).is_none(),
            "Skill({key}) resolved; a set id keys the skill only by it"
        );
    }
}

#[test]
fn documents_name_replaces_directory_key() {
    let corpus = documents(vec![
        skill_document(
            "/t/tool/SKILL.md",
            "---\nname: hammer\ndescription: h.\n---\n# Tool\n",
        )
        .with_name("workbench"),
    ]);
    let skill = corpus.skill("workbench").expect("Skill(workbench)");
    assert_eq!(
        skill.node().attrs.get("id").map(String::as_str),
        Some("workbench")
    );
    assert_eq!(
        skill.node().attrs.get("ref").map(String::as_str),
        Some("workbench")
    );
    assert_eq!(
        corpus.skill("hammer").map(satz::NodeRef::id),
        Some(skill.id()),
        "the name keeps the frontmatter-name key"
    );
    assert!(
        corpus.skill("tool").is_none(),
        "the name replaces the directory-name key"
    );
}

#[test]
fn resources() {
    let library = open(vec![package(
        "project",
        Tier::Project,
        "/work/p/.henia",
        vec![
            file("skills/s/SKILL.md", "---\nname: s\n---\n"),
            file(
                "skills/s/reference/config.md",
                "---\ndescription: Configuration keys\n  and defaults.\n---\n\n# Ignored\n",
            ),
            file("skills/s/reference/flow.md", "Intro.\n\n# Flow of a task\n"),
            file("skills/s/scripts/run.sh", "echo\n"),
            file("skills/s/.hidden/x.md", "# Hidden\n"),
        ],
    )]);
    let s = id(&library, "s");

    assert_eq!(
        super::resources(&library, &s, None),
        [
            Resource::File {
                path: rel("reference/config.md"),
                description: Some("Configuration keys and defaults.".to_owned()),
            },
            Resource::File {
                path: rel("reference/flow.md"),
                description: Some("Flow of a task".to_owned()),
            },
            Resource::File {
                path: rel("scripts/run.sh"),
                description: None,
            },
        ]
    );
}

#[test]
fn resources_collapse() {
    let mut files = vec![
        file("skills/s/SKILL.md", "---\nname: s\n---\n"),
        file("skills/s/guide.md", "# Guide\n"),
        file(
            "skills/s/refs/lang/go/README.md",
            "---\ndescription: Go guidance.\n---\n",
        ),
    ];
    for i in 0..20 {
        files.push(file(&format!("skills/s/refs/lang/go/{i:02}.md"), "# Go\n"));
        files.push(file(&format!("skills/s/refs/lang/py/{i:02}.md"), "# Py\n"));
    }
    let library = open(vec![package(
        "project",
        Tier::Project,
        "/work/p/.henia",
        files,
    )]);
    let s = id(&library, "s");

    assert_eq!(
        super::resources(&library, &s, None),
        [
            Resource::File {
                path: rel("guide.md"),
                description: Some("Guide".to_owned()),
            },
            Resource::Directory {
                path: rel("refs"),
                description: None,
                files: 41,
            },
        ]
    );
    assert_eq!(
        super::resources(&library, &s, Some(&rel("refs"))),
        [
            Resource::Directory {
                path: rel("refs/lang/go"),
                description: Some("Go guidance.".to_owned()),
                files: 21,
            },
            Resource::Directory {
                path: rel("refs/lang/py"),
                description: None,
                files: 20,
            },
        ]
    );
}

#[cfg(unix)]
#[test]
fn resource_path() {
    use std::os::unix::fs::symlink;

    let scratch = Scratch::new("resource-path");
    let root = &scratch.0;
    let checkout = root.join("checkout/skills/s");
    write(&checkout.join("SKILL.md"), "---\nname: s\n---\n");
    write(
        &checkout.join("reference/a.md"),
        "---\ndescription: A.\n---\nBody\n",
    );
    write(&root.join("secret"), "secret\n");
    let installed = root.join("installed/skills/s");
    fs::create_dir_all(installed.join("reference")).expect("the installed skill");
    for (target, link) in [
        (checkout.join("SKILL.md"), installed.join("SKILL.md")),
        (
            checkout.join("reference/a.md"),
            installed.join("reference/a.md"),
        ),
        (root.join("secret"), installed.join("reference/leak.md")),
    ] {
        symlink(target, link).expect("a link");
    }

    let full = System
        .resource_file(&installed, &rel("reference/a.md"))
        .unwrap_or_else(|error| panic!("reference/a.md: {error}"));
    let text =
        String::from_utf8(System.read(full.as_path()).expect("the resource")).expect("UTF-8");
    assert_eq!(
        resource_body(&Source::new(full.as_path().to_owned(), text)),
        "Body\n"
    );
    for path in ["../../../secret", "/etc/passwd", "reference/../../s2/x"] {
        assert!(path.parse::<RelPath>().is_err(), "{path}: allowed");
    }
    assert!(
        System
            .resource_file(&installed, &rel("reference/leak.md"))
            .is_err(),
        "reference/leak.md: a link out of the skill allowed"
    );
}

#[cfg(unix)]
#[test]
fn package_resources_resolve_through_their_links() {
    use std::os::unix::fs::symlink;

    let scratch = Scratch::new("package-resources");
    let root = &scratch.0;
    let skill_dir = root.join("skills/loqui");
    write(
        &skill_dir.join("SKILL.md"),
        "---\nname: loqui\nhenia:\n  resources:\n    package:\n      languages/: languages/\n---\n",
    );
    write(&root.join("languages/python/README.md"), "# Python\n");
    write(&root.join("unrelated/secret.md"), "secret\n");
    for (target, link) in [
        ("../../languages", "languages"),
        ("../../unrelated", "other"),
    ] {
        symlink(target, skill_dir.join(link)).expect("a link");
    }

    assert!(
        System
            .resource_file(&skill_dir, &rel("languages/python/README.md"))
            .is_ok(),
        "the declared resource does not resolve"
    );
    assert!(
        System
            .resource_file(&skill_dir, &rel("other/secret.md"))
            .is_err(),
        "an undeclared link out of the skill resolves"
    );

    let library = open(vec![read_package("loqui", Tier::Dependency, root)]);
    let loqui = id(&library, "loqui");
    let paths: Vec<String> = super::resources(&library, &loqui, Some(&rel("languages")))
        .iter()
        .map(listed_path)
        .collect();
    assert_eq!(paths, ["languages/python/README.md"]);
}

#[test]
fn package_file_maps_a_missing_resource_to_its_source() {
    let library = open(vec![package(
        "loqui",
        Tier::Dependency,
        "/work/loqui",
        vec![file(
            "skills/loqui/SKILL.md",
            "---\nname: loqui\nhenia:\n  resources:\n    package:\n      guides/: languages/\n---\n",
        )],
    )]);
    let loqui = id(&library, "loqui");

    assert_eq!(
        package_file(&library, &loqui, &rel("guides/python/README.md")),
        Some(PathBuf::from("/work/loqui/languages/python/README.md"))
    );
    assert_eq!(
        package_file(&library, &loqui, &rel("reference/a.md")),
        None,
        "an undeclared path maps"
    );
}

const GIT_MANIFEST: &str =
    "[dependencies.pkg]\ngit = \"https://example.com/pkg.git\"\nbranch = \"main\"\n";
const LOCK_A: &str = "version = 1\n\n[[sources]]\nname = \"pkg\"\ncommit = \"aaaa\"\n";
const LOCK_B: &str = "version = 1\n\n[[sources]]\nname = \"pkg\"\ncommit = \"bbbb\"\n";

fn store_files(manifest: &str, lock: Option<&str>) -> wire::StoreFiles {
    wire::StoreFiles {
        manifest: manifest.to_owned(),
        local_manifest: None,
        lock: lock.map(str::to_owned),
        local_lock: None,
    }
}

fn project(text: &str) -> ProjectKey {
    text.parse().expect("a project key")
}

#[test]
fn store_key_is_shared_by_checkouts_of_one_lock() {
    let first = store_key(
        project("first-0123456789ab"),
        &store_files(GIT_MANIFEST, Some(LOCK_A)),
    );
    let second = store_key(
        project("second-ba9876543210"),
        &store_files(GIT_MANIFEST, Some(LOCK_A)),
    );

    assert_eq!(first, second, "two checkouts of one lock");
    match first {
        StoreKey::Locked(key) => assert!(key.as_str().starts_with("lock-"), "{key}"),
        StoreKey::Project(key) => panic!("a lock-keyed store is named lock-<digest>, got {key}"),
    }
}

#[test]
fn store_key_follows_the_lock() {
    let checkout = project("repo-0123456789ab");
    let before = store_key(checkout.clone(), &store_files(GIT_MANIFEST, Some(LOCK_A)));
    let after = store_key(checkout, &store_files(GIT_MANIFEST, Some(LOCK_B)));

    assert_ne!(after, before, "a moved lock keeps the store");
}

#[test]
fn store_key_of_a_path_dependency_stays_with_the_checkout() {
    let checkout = project("repo-0123456789ab");
    assert_eq!(
        store_key(
            checkout.clone(),
            &store_files("[dependencies.pkg]\npath = \"../pkg\"\n", None)
        ),
        StoreKey::Project(checkout),
        "a path dependency deploys a working copy no lock records"
    );
}

#[test]
fn store_key_of_a_project_without_dependencies_stays_with_the_checkout() {
    let checkout = project("repo-0123456789ab");
    assert_eq!(
        store_key(checkout.clone(), &store_files("[harness.codex]\n", None)),
        StoreKey::Project(checkout),
        "a project without dependencies shares nothing"
    );
}

#[test]
fn store_keys_match_henia_go() {
    let checkout = project_key(Path::new("/work/dotfiles"));
    assert_eq!(checkout.as_str(), "dotfiles-d36e85f3b19b");

    let locked = |text: &str| StoreKey::Locked(text.parse().expect("a lock key"));
    assert_eq!(
        store_key(checkout.clone(), &store_files(GIT_MANIFEST, Some(LOCK_A))),
        locked("lock-3274da25aa5f5c2a")
    );
    let manifest = "[dependencies.tropos]\nrepo = \"srnnkls/tropos\"\ntag = \"v1.0.0\"\nroot = \"pkg\"\nskills = [\"review\", \"git\"]\n";
    let local = "[dependencies.loqui]\nhost = \"codeberg.org\"\nrepo = \"srnnkls/loqui\"\ntransitive = true\n";
    let with_local = |lock: Option<&str>| wire::StoreFiles {
        local_manifest: Some(local.to_owned()),
        ..store_files(manifest, lock)
    };
    assert_eq!(
        store_key(checkout.clone(), &with_local(Some(LOCK_A))),
        locked("lock-ec4c1a5188fd5d51")
    );
    assert_eq!(
        store_key(checkout, &with_local(None)),
        locked("lock-6287d8c637c6a816")
    );
}

#[test]
fn compile_applies_the_canonical_name_and_description_rules() {
    use std::collections::BTreeSet;

    use crate::config::ArtifactKinds;
    use crate::profile::{HarnessConfig, ProfileLayers};

    let table: profile::wire::HarnessTable =
        toml::from_str("profile = \"claude\"\n").expect("a harness table");
    let harness = HarnessConfig::try_from((
        "claude".parse().expect("a harness name"),
        table,
        &ProfileLayers::default(),
        &BTreeSet::new(),
        &ArtifactKinds::default(),
    ))
    .unwrap_or_else(|errors| panic!("the harness parses: {errors:?}"));
    let library = open(vec![package(
        "project",
        Tier::Project,
        "/work/p/.henia",
        vec![
            skill("good", "Does good."),
            file(
                "skills/mismatch/SKILL.md",
                "---\nname: other\ndescription: D.\n---\n",
            ),
            file(
                "skills/long/SKILL.md",
                &format!("---\nname: long\ndescription: {}\n---\n", "x".repeat(1025)),
            ),
        ],
    )]);
    let compile = |name: &str| artifact::compile(&library.skills[&id(&library, name)], &harness);
    let messages = |name: &str| match compile(name) {
        Ok(_) => panic!("{name} compiles"),
        Err(problems) => problems
            .iter()
            .map(|problem| problem.kind().to_string())
            .collect::<Vec<_>>(),
    };

    if let Err(problems) = compile("good") {
        panic!("a valid skill is rejected: {problems:?}");
    }
    assert_eq!(
        messages("mismatch"),
        [
            "skill name must match directory \"mismatch\" and contain 1–64 lowercase letters, digits or single hyphens"
        ]
    );
    assert_eq!(
        messages("long"),
        ["skill description must be a nonempty string of at most 1024 characters"]
    );
}

#[test]
fn corpus_holds_sugar_reference_directives() {
    let library = open(vec![package(
        "project",
        Tier::Project,
        "/work/p/.henia",
        vec![file(
            "skills/a/SKILL.md",
            "---\nname: a\ndescription: A.\n---\n\n# A\n\nUse :$git.\n",
        )],
    )]);
    let corpus = super::corpus(&library, &Rendering::Canonical);

    assert_rows(&corpus, &[(r#"(directive :name "skill" :label "git")"#, 1)]);
}

#[test]
fn corpus_schema_reads_annotated_reference_nodes() {
    let corpus = documents(Vec::new());
    let source = r#"(reference :kind "skill")"#;
    let query = Query::read(source, corpus.schema(), None)
        .unwrap_or_else(|error| panic!("read {source}: {error}"));
    let mut tree = crate::reference::markdown().parse(&Arc::new(satz::tree::Source::new(
        "/t/a/SKILL.md",
        "Use :$git.\n",
    )));
    crate::reference::annotate(&mut tree);

    let rows = query
        .run(
            &tree,
            &satz::query::Environment::new(SystemTime::UNIX_EPOCH),
        )
        .unwrap_or_else(|error| panic!("run {source}: {error}"));

    assert_eq!(rows.len(), 1, "{source}");
}
