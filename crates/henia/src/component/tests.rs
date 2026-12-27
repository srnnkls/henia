use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use satz::Frontend as _;
use satz::lint::Severity;
use satz::markdown::{Document, Item, Markdown};
use satz::query::{Capture, Environment, Hit, Query, Schema};
use serde_json::Value;

use super::{
    AttrName, AttrType, AttrValue, Attribute, Builtin, DeclOrigin, Declaration, Diagnostic, DocId,
    Expansion, Includes, ItemType, Presence, Targets, Unit, check, expand, load, typed,
};
use crate::artifact::Source;
use crate::build::ArtifactId;
use crate::host::wire::{Directories, PhoraOutput, Process};
use crate::host::{Host, HostError, System};
use crate::library::{Library, Package, PackageSettings, SkillId, Tier, open};
use crate::name::{Anchor, ComponentName, HarnessName, VarName};
use crate::reference::DocAddress;
use crate::template::{Binding, Scope};

const PROJECT: &str = "/proj";
const SKILL: &str = "/pkg/skills/demo/SKILL.md";
const INCLUDING: &str = "/pkg/skills/a/SKILL.md";
const INCLUDED: &str = "/pkg/skills/b/SKILL.md";

/// An in-memory host that records every path it is asked about.
#[derive(Default)]
struct Fake {
    files: BTreeMap<PathBuf, String>,
    asked: RefCell<Vec<PathBuf>>,
}

impl Fake {
    fn new<'a>(files: impl IntoIterator<Item = (String, &'a str)>) -> Self {
        Self {
            files: files
                .into_iter()
                .map(|(path, text)| (PathBuf::from(path), text.to_owned()))
                .collect(),
            asked: RefCell::default(),
        }
    }

    fn below(&self, root: &Path) -> Result<Vec<PathBuf>, HostError> {
        self.asked.borrow_mut().push(root.to_owned());
        let found: Vec<PathBuf> = self
            .files
            .keys()
            .filter(|path| path.starts_with(root))
            .cloned()
            .collect();
        if found.is_empty() {
            Err(missing(root))
        } else {
            Ok(found)
        }
    }
}

fn missing(path: &Path) -> HostError {
    HostError::Io {
        path: path.to_owned(),
        source: io::ErrorKind::NotFound.into(),
    }
}

impl Host for Fake {
    fn walk(&self, root: &Path) -> Result<Vec<PathBuf>, HostError> {
        self.below(root)
    }

    fn tree(&self, root: &Path) -> Result<Vec<PathBuf>, HostError> {
        self.below(root)
    }

    fn find_config(&self, project: &Path) -> Result<PathBuf, HostError> {
        panic!(
            "components read no henia.toml, asked for {}",
            project.display()
        )
    }

    fn read(&self, path: &Path) -> Result<Vec<u8>, HostError> {
        self.asked.borrow_mut().push(path.to_owned());
        self.files
            .get(path)
            .map(|text| text.as_bytes().to_vec())
            .ok_or_else(|| missing(path))
    }

    fn write(&self, path: &Path, _: &[u8]) -> Result<(), HostError> {
        panic!(
            "components write nothing, asked to write {}",
            path.display()
        )
    }

    fn remove(&self, path: &Path) -> Result<(), HostError> {
        panic!(
            "components remove nothing, asked to remove {}",
            path.display()
        )
    }

    fn is_link(&self, path: &Path) -> Result<bool, HostError> {
        self.asked.borrow_mut().push(path.to_owned());
        Ok(false)
    }

    fn directories(&self) -> Result<Directories, HostError> {
        panic!("components take their roots as arguments")
    }

    fn schema(&self, url: &str) -> Result<String, HostError> {
        panic!("components fetch no schema, asked for {url}")
    }

    fn processes(&self) -> Result<Vec<Process>, HostError> {
        panic!("components list no processes")
    }

    fn phora(&self, dir: &Path, _: &[String]) -> Result<PhoraOutput, HostError> {
        panic!("components run no phora, asked in {}", dir.display())
    }
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let temp = fs::canonicalize(std::env::temp_dir()).expect("a temporary directory");
        let dir = temp.join(format!("henia-component-{name}-{}", std::process::id()));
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

fn component_path(name: &str) -> String {
    format!("{PROJECT}/.henia/components/{name}.md")
}

/// The declarations of the project components `name = source`.
fn declare(components: &[(&str, &str)]) -> Vec<Declaration> {
    let host = Fake::new(
        components
            .iter()
            .map(|(name, source)| (component_path(name), *source)),
    );
    let (declarations, problems) = load(&host, Some(Path::new(PROJECT)), None);
    let problems: Vec<String> = problems.iter().map(ToString::to_string).collect();
    assert!(problems.is_empty(), "load problems = {problems:?}");
    declarations
}

fn name(text: &str) -> ComponentName {
    text.parse().unwrap_or_else(|error| panic!("{error}"))
}

fn var(text: &str) -> VarName {
    text.parse().unwrap_or_else(|error| panic!("{error}"))
}

fn harness(text: &str) -> HarnessName {
    text.parse().unwrap_or_else(|error| panic!("{error}"))
}

fn anchor(text: &str) -> Anchor {
    text.parse().unwrap_or_else(|error| panic!("{error}"))
}

fn skill_id(text: &str) -> SkillId {
    let (package, skill) = text
        .split_once(':')
        .unwrap_or_else(|| panic!("{text} names no package"));
    SkillId::new(
        package.parse().unwrap_or_else(|error| panic!("{error}")),
        skill.parse().unwrap_or_else(|error| panic!("{error}")),
    )
}

fn source(path: &str, text: &str) -> Source {
    Source::new(PathBuf::from(path), text.to_owned())
}

fn located<'a>(
    diagnostics: impl IntoIterator<Item = &'a Diagnostic>,
    keep: impl Fn(&Diagnostic) -> bool,
) -> Vec<String> {
    let mut got: Vec<String> = diagnostics
        .into_iter()
        .filter(|diagnostic| keep(diagnostic))
        .map(|diagnostic| {
            format!(
                "{} {} {}",
                diagnostic.id.as_str(),
                diagnostic.severity,
                diagnostic.origin
            )
        })
        .collect();
    got.sort();
    got
}

fn in_skill(diagnostic: &Diagnostic) -> bool {
    diagnostic.origin.file() == SKILL
}

fn targets(target: &str) -> Targets {
    let preload = |value: &str| BTreeMap::from([(var("preload_context"), value.to_owned())]);
    Targets {
        target: harness(target),
        harnesses: BTreeMap::from([
            (harness("claude"), preload("true")),
            (harness("codex"), preload("false")),
        ]),
    }
}

/// The scope of a package whose skills know `context_commands` without a
/// value, plus `values`.
fn scope(values: &[(&str, &str)]) -> Scope {
    std::iter::once((var("context_commands"), Binding::Absent))
        .chain(
            values
                .iter()
                .map(|(key, value)| (var(key), Binding::Value(Value::String((*value).to_owned())))),
        )
        .collect()
}

fn unit(skill: &str, path: &str, text: &str, declarations: &[Declaration]) -> Unit {
    doc_unit(DocId::Skill(skill_id(skill)), path, text, declarations)
}

fn doc_unit(doc: DocId, path: &str, text: &str, declarations: &[Declaration]) -> Unit {
    let parsed = Document::parse(path, text);
    assert!(parsed.problems.is_empty(), "{path}: {:?}", parsed.problems);
    Unit {
        doc,
        document: parsed.value,
        declarations: declarations.to_vec(),
        scope: scope(&[]),
        variables: BTreeMap::new(),
    }
}

/// Includes that name no document.
struct NoIncludes;

impl Includes for NoIncludes {
    fn resolve(&self, _: &DocId, target: &DocAddress) -> Result<(DocId, Option<Anchor>), String> {
        Err(format!("no document {target}"))
    }
}

/// Includes resolved from a fixed table, recording each request.
struct Resolver {
    routes: Vec<(DocAddress, DocId, Option<Anchor>)>,
    asked: RefCell<Vec<String>>,
}

impl Resolver {
    fn new(routes: &[(&str, &str, Option<&str>)]) -> Self {
        Self {
            routes: routes
                .iter()
                .map(|(target, skill, section)| {
                    (
                        target.parse().unwrap_or_else(|error| panic!("{error}")),
                        DocId::Skill(skill_id(skill)),
                        section.map(anchor),
                    )
                })
                .collect(),
            asked: RefCell::default(),
        }
    }
}

impl Includes for Resolver {
    fn resolve(
        &self,
        from: &DocId,
        target: &DocAddress,
    ) -> Result<(DocId, Option<Anchor>), String> {
        self.asked.borrow_mut().push(format!("{from} {target}"));
        self.routes
            .iter()
            .find(|(route, _, _)| route == target)
            .map(|(_, skill, section)| (skill.clone(), section.clone()))
            .ok_or_else(|| format!("unknown {target}"))
    }
}

fn expansion_of(results: Vec<(DocId, Expansion)>, skill: &str) -> Expansion {
    let id = DocId::Skill(skill_id(skill));
    results.into_iter().find(|(of, _)| *of == id).map_or_else(
        || panic!("no expansion of {skill}"),
        |(_, expansion)| expansion,
    )
}

fn diagnostics_of(expansion: &Expansion) -> Vec<&Diagnostic> {
    match expansion {
        Expansion::Expanded(_) => Vec::new(),
        Expansion::Diagnostics(diagnostics) => diagnostics.iter().collect(),
    }
}

fn written(expansion: &Expansion) -> String {
    match expansion {
        Expansion::Expanded(document) => document.to_string(),
        Expansion::Diagnostics(diagnostics) => {
            panic!("diagnostics = {:?}", located(diagnostics.iter(), |_| true))
        }
    }
}

/// Every unit expands cleanly; the written document of `skill`.
fn written_clean(results: Vec<(DocId, Expansion)>, skill: &str) -> String {
    for (id, expansion) in &results {
        let diagnostics = located(diagnostics_of(expansion), |_| true);
        assert!(
            diagnostics.is_empty(),
            "{id}: diagnostics = {diagnostics:?}"
        );
    }
    written(&expansion_of(results, skill))
}

fn expand_one(declarations: &[Declaration], target: &str, text: &str) -> Expansion {
    let results = expand(
        &[unit("pkg:demo", SKILL, text, declarations)],
        &targets(target),
        &NoIncludes,
    );
    expansion_of(results, "pkg:demo")
}

fn attribute<'a>(declaration: &'a Declaration, key: &str) -> &'a Attribute {
    declaration
        .attributes
        .get(&AttrName(key.to_owned()))
        .unwrap_or_else(|| panic!("no attribute {key}"))
}

fn parsed(component: &str, text: &str) -> Declaration {
    Declaration::parse(
        name(component),
        DeclOrigin::Project(PathBuf::from(component_path(component))),
        text,
    )
    .unwrap_or_else(|problems| {
        panic!(
            "{:?}",
            problems.iter().map(ToString::to_string).collect::<Vec<_>>()
        )
    })
}

const NOTE: &str = "---
form: container
attributes:
  title:
    type: string
    required: true
  tone:
    type: enum
    values: [info, warn]
body:
  kind: markdown
  children: [paragraph]
  required: true
---
{{ title }}

::body
";

const BADGE: &str = "---
form: text
attributes:
  count:
    type: number
body:
  kind: text
---
{{ count }}
";

const TAGS: &str = "---
form: leaf
attributes:
  slots:
    type: list
    of: slot
    matches: '[a-z]+(\\.[a-z]+)*'
body:
  kind: none
---
{{ slots }}
";

const BOX: &str = "---
form: container
body:
  kind: markdown
  required: true
---
::body
";

const RULE: &str = "---
form: container
body:
  kind: none
---
rule
";

const ROUTES: &str = "---
form: container
doc: Routes the skill's arguments.
attributes:
  ordered:
    type: boolean
    doc: Rows apply in order; the first match wins.
  protocol:
    type: boolean
    doc: Links the dispatch protocol.
body:
  kind: markdown
  children: [table, paragraph]
---
## Routes

{% if ordered %}Apply the first row that matches `$ARGUMENTS`:

{% endif %}::body
{% if protocol %}
> **Protocol:** [../dispatch/protocol.md](../dispatch/protocol.md)
{% endif %}
";

const TITLE: &str = "---
form: leaf
attributes:
  title:
    type: string
body:
  kind: none
---
# {{ title }}
";

const WRAPPER: &str = "---
form: leaf
body:
  kind: none
---
::include{component=\"title\" title=\"X\"}
";

const CONTEXT: &str = "---
form: leaf
body:
  kind: none
---
before{% for command in context_commands %}[{{ command }}]{% endfor %}|{{ context_commands }}|after
";

const HEAD: &str = "---
form: container
attributes:
  title:
    type: string
body:
  kind: markdown
---
# {{ title }}
";

const SIG: &str = "---\nform: leaf\nbody:\n  kind: none\n---\nsigned\n";

const INCLUDED_SKILL: &str = "# B

## Usage

:::when{target=\"codex\"}
codex only
:::

:::when{target=\"claude\"}
claude only
:::

::sig

## Other

other text
";

const TYPED_ROUTES: &str = "---\nform: container\nattributes:\n  ordered: {type: boolean}\n  limit: {type: number}\n  tags: {type: list}\n---\nroutes\n";

#[test]
fn list_of_slot_coerces_whitespace_separated_items() {
    let declaration = parsed(
        "context",
        "---\nform: container\nattributes:\n  slots:\n    type: list\n    of: slot\n---\n::body\n",
    );
    let slots = attribute(&declaration, "slots");
    assert!(
        matches!(
            slots,
            Attribute {
                ty: AttrType::List(ItemType::Slot),
                presence: Presence::Optional { default: None },
                matches: None
            }
        ),
        "slots attribute = {slots:?}, want an optional list of slot"
    );

    assert_eq!(
        slots.coerce("git.commits  nope"),
        Ok(AttrValue::List(vec![
            "git.commits".to_owned(),
            "nope".to_owned()
        ]))
    );
}

#[test]
fn scalar_coercion_applies_matches() {
    let with_default = "---\nform: leaf\nattributes:\n  count:\n    type: number\n    matches: '[1-9][0-9]*'\n    default: 0\n---\n";
    assert!(
        Declaration::parse(
            name("counter"),
            DeclOrigin::Project(PathBuf::from(component_path("counter"))),
            with_default,
        )
        .is_err(),
        "parse accepted default 0 that does not match [1-9][0-9]*"
    );

    let declaration = parsed(
        "counter",
        "---\nform: leaf\nattributes:\n  count:\n    type: number\n    matches: '[1-9][0-9]*'\n---\n",
    );
    let count = attribute(&declaration, "count");
    assert!(
        count.coerce("0").is_err(),
        "coerce(\"0\") accepted a number that does not match [1-9][0-9]*"
    );
    assert_eq!(count.coerce("7"), Ok(AttrValue::Number(7.0)));
}

#[test]
fn load_keeps_each_layer_and_reserves_builtin_names() {
    let project_head = component_path("head");
    let include = component_path("include");
    let host = Fake::new([
        (
            project_head.clone(),
            "---\nform: container\n---\nproject head\n",
        ),
        (
            "/user/components/head.md".to_owned(),
            "---\nform: container\n---\nuser head\n",
        ),
        (include.clone(), "---\nform: leaf\n---\nshadowed include\n"),
    ]);

    let (declarations, problems) = load(&host, Some(Path::new(PROJECT)), Some(Path::new("/user")));

    let heads: Vec<&DeclOrigin> = declarations
        .iter()
        .filter(|declaration| declaration.name.as_str() == "head")
        .map(|declaration| &declaration.origin)
        .collect();
    assert_eq!(
        heads,
        [
            &DeclOrigin::Builtin(Builtin::Head),
            &DeclOrigin::User(PathBuf::from("/user/components/head.md")),
            &DeclOrigin::Project(PathBuf::from(&project_head)),
        ],
        "head declarations, a later one shadowing an earlier"
    );
    let includes: Vec<&DeclOrigin> = declarations
        .iter()
        .filter(|declaration| declaration.name.as_str() == "include")
        .map(|declaration| &declaration.origin)
        .filter(|origin| **origin != DeclOrigin::Builtin(Builtin::Include))
        .collect();
    assert!(includes.is_empty(), "include declared from {includes:?}");
    let problems: Vec<String> = problems.iter().map(ToString::to_string).collect();
    assert!(
        problems
            .iter()
            .any(|problem| problem.starts_with(include.as_str())
                && problem.contains("include is a built-in component")),
        "problems = {problems:?}, want include reserved at {include}"
    );
}

#[test]
fn load_skips_empty_roots() {
    let host = Fake::new([
        (
            "components/stray.md".to_owned(),
            "---\nform: leaf\n---\nstray\n",
        ),
        (
            ".henia/components/other.md".to_owned(),
            "---\nform: leaf\n---\nother\n",
        ),
    ]);

    let (declarations, problems) = load(&host, None, None);

    assert_eq!(host.asked.borrow().as_slice(), [] as [PathBuf; 0]);
    for skipped in ["stray", "other"] {
        assert!(
            declarations
                .iter()
                .all(|declaration| declaration.name.as_str() != skipped),
            "load(None, None) loaded {skipped}"
        );
    }
    let problems: Vec<String> = problems.iter().map(ToString::to_string).collect();
    assert!(problems.is_empty(), "problems = {problems:?}");
}

#[test]
fn load_reports_removed_templates() {
    let host = Fake::new([(
        format!("{PROJECT}/.henia/templates/head.md.tmpl"),
        "Project context.\n",
    )]);

    let (_, problems) = load(&host, Some(Path::new(PROJECT)), None);

    let problems: Vec<String> = problems.iter().map(ToString::to_string).collect();
    assert_eq!(
        problems,
        [format!(
            "{PROJECT}/.henia/templates: shared templates are removed; declare components in .henia/components"
        )]
    );
}

#[test]
fn load_reads_root_containing_glob_meta() {
    let scratch = Scratch::new("glob-meta");
    let project = scratch.0.join("a[b");
    let components = project.join(".henia").join("components");
    fs::create_dir_all(&components).expect("the components directory");
    fs::write(components.join("note.md"), "---\nform: leaf\n---\nnote\n").expect("the component");

    let (declarations, problems) = load(&System, Some(&project), None);

    let problems: Vec<String> = problems.iter().map(ToString::to_string).collect();
    assert!(
        declarations.iter().any(|declaration| {
            declaration.name.as_str() == "note"
                && matches!(&declaration.origin, DeclOrigin::Project(path) if path.ends_with("note.md"))
        }),
        "load skipped note under {}; problems = {problems:?}",
        project.display()
    );
}

#[test]
fn check_calls() {
    let declarations = declare(&[("note", NOTE), ("badge", BADGE), ("tags", TAGS)]);
    let at = |id: &str, place: &str| vec![format!("{id} error {SKILL}:{place}")];
    let cases: Vec<(&str, &str, Vec<String>, &str)> = vec![
        (
            "unknown component",
            "intro\n\n:::rotues\ntext\n:::\n",
            at("unknown-component", "3:1"),
            "rotues",
        ),
        (
            "missing attribute",
            "intro\n\n:::note\ntext\n:::\n",
            at("missing-attribute", "3:1"),
            "title",
        ),
        (
            "unknown attribute",
            "intro\n\n:::note{title=a bogus=1}\ntext\n:::\n",
            at("unknown-attribute", "3:1"),
            "bogus",
        ),
        (
            "id on a component without id",
            "intro\n\n:::note{title=a #main}\ntext\n:::\n",
            at("unknown-attribute", "3:1"),
            "id",
        ),
        (
            "class on a component without class",
            "intro\n\n:::note{title=a .wide}\ntext\n:::\n",
            at("unknown-attribute", "3:1"),
            "class",
        ),
        (
            "enum outside its values",
            "intro\n\n:::note{title=a tone=loud}\ntext\n:::\n",
            at("invalid-attribute", "3:1"),
            "loud",
        ),
        (
            "number that is not one",
            "See :badge[x]{count=many} now.\n",
            at("invalid-attribute", "1:5"),
            "many",
        ),
        (
            "list item breaking matches",
            "intro\n\n::tags{slots=\"git.commits Nope\"}\n",
            at("invalid-attribute", "3:1"),
            "Nope",
        ),
        (
            "list items pass through to later resolution",
            "intro\n\n::tags{slots=\"git.commits nope\"}\n",
            Vec::new(),
            "",
        ),
        (
            "required body left empty",
            "intro\n\n:::note{title=a}\n:::\n",
            at("invalid-body", "3:1"),
            "",
        ),
        (
            "child outside the allow-list",
            "intro\n\n:::note{title=a}\n```\nx\n```\n:::\n",
            at("disallowed-child", "4:1"),
            "code",
        ),
        (
            "container called as leaf",
            "intro\n\n::note{title=a}\n",
            at("wrong-form", "3:1"),
            "leaf",
        ),
        (
            "valid call",
            "intro\n\n:::note{title=a tone=warn}\ntext\n:::\n",
            Vec::new(),
            "",
        ),
    ];
    for (case, text, want, mention) in cases {
        let diagnostics = check(&[source(SKILL, text)], &declarations, &BTreeSet::new());
        assert_eq!(located(&diagnostics, in_skill), want, "{case}");
        for diagnostic in diagnostics.iter().filter(|diagnostic| in_skill(diagnostic)) {
            assert!(
                diagnostic.message.contains(mention),
                "{case}: {} message {:?} does not name {mention:?}",
                diagnostic.id.as_str(),
                diagnostic.message
            );
        }
    }
}

#[test]
fn check_templates() {
    let rows = "---
form: leaf
attributes:
  items:
    type: list
  title:
    type: string
body:
  kind: none
---
{% for item in items %}{{ item.label }}{% endfor %}
{% if title %}{{ title.whatever }}{% endif %}
{{ items }} {{ description }} {{ title }}
x {{ nope }}
{{ missing }}
";
    let broken = "---
form: leaf
body:
  kind: none
---
ok
{% endif %}
";
    let (rows_path, broken_path) = (component_path("rows"), component_path("broken"));
    let host = Fake::new([(rows_path.clone(), rows), (broken_path.clone(), broken)]);

    let (declarations, problems) = load(&host, Some(Path::new(PROJECT)), None);

    let problems: Vec<String> = problems
        .iter()
        .map(|problem| problem.origin().to_string())
        .collect();
    assert_eq!(problems, [format!("{broken_path}:7:1")], "load problems");
    let diagnostics = check(&[], &declarations, &BTreeSet::from([var("description")]));
    assert_eq!(
        located(&diagnostics, |diagnostic| diagnostic.id.as_str()
            != "unused-component"),
        [
            format!("unknown-field error {rows_path}:14:6"),
            format!("unknown-field error {rows_path}:15:4"),
        ]
    );
    for diagnostic in diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.id.as_str() == "unknown-field")
    {
        assert!(
            diagnostic.message.contains("nope") || diagnostic.message.contains("missing"),
            "unknown-field message {:?} names neither nope nor missing",
            diagnostic.message
        );
    }
}

#[test]
fn check_reports_unused_components() {
    let declarations = declare(&[("note", NOTE), ("tags", TAGS)]);

    let diagnostics = check(
        &[source(SKILL, ":::note{title=a}\ntext\n:::\n")],
        &declarations,
        &BTreeSet::new(),
    );

    assert_eq!(
        located(&diagnostics, |_| true),
        [format!(
            "unused-component warning {}",
            component_path("tags")
        )]
    );
}

#[test]
fn check_bodies() {
    let declarations = declare(&[("box", BOX), ("bare", RULE)]);
    let cases: Vec<(&str, &str, Vec<String>)> = vec![
        (
            "inline code holds template text",
            "Write `{{ name }}` in a component.\n",
            Vec::new(),
        ),
        (
            "text body leaves later calls checked",
            ":slot[code.validation]\n\n:::rotues\ntext\n:::\n",
            vec![format!("unknown-component error {SKILL}:3:1")],
        ),
        (
            "thematic break fills a required body",
            ":::box\n---\n:::\n",
            Vec::new(),
        ),
        (
            "thematic break breaks an empty body",
            ":::bare\n---\n:::\n",
            vec![format!("invalid-body error {SKILL}:1:1")],
        ),
    ];
    for (case, text, want) in cases {
        let diagnostics = check(&[source(SKILL, text)], &declarations, &BTreeSet::new());
        assert_eq!(located(&diagnostics, in_skill), want, "{case}");
    }
}

#[test]
fn check_removed_layout() {
    let frontmatter = "---\nname: demo\nhenia:\n  modes: [hybrid]\n  layout: frame\n---\nBody.\n";
    for (case, text) in [
        ("LF", frontmatter.to_owned()),
        ("CRLF", frontmatter.replace('\n', "\r\n")),
    ] {
        let diagnostics = check(&[source(SKILL, &text)], &[], &BTreeSet::new());
        assert_eq!(
            located(&diagnostics, in_skill),
            [format!("removed-composition error {SKILL}:5:3")],
            "{case}"
        );
    }
}

/// A case name, target, source, and the texts the output holds and lacks.
type Case<'a> = (&'a str, &'a str, &'a str, Vec<&'a str>, Vec<&'a str>);

#[test]
fn expand_document() {
    let declarations = declare(&[
        ("routes", ROUTES),
        ("title", TITLE),
        ("wrapper", WRAPPER),
        ("context", CONTEXT),
        ("head", HEAD),
    ]);
    let table = "| Arg | Route |\n|---|---|\n| a | b |\n";
    let routes_call = format!("intro\n\n:::routes{{ordered}}\n{table}:::\n");
    let conditions = ":::when{target=\"claude\"}\nkept\n:::\n\n:::when{preload_context=true}\npreloaded\n:::\n\n:::unless{target=\"claude\"}\nother\n:::\n";
    let cases: Vec<Case<'_>> = vec![
        (
            "routes grafts its body",
            "claude",
            &routes_call,
            vec![
                "intro\n",
                "## Routes\n",
                "Apply the first row that matches `$ARGUMENTS`:\n",
                table,
            ],
            vec!["Protocol", "protocol.md", ":::", "::body"],
        ),
        (
            "generated include resolves in the next round",
            "claude",
            "::wrapper\n",
            vec!["# X\n"],
            vec!["::include", "::wrapper"],
        ),
        (
            "absent skill value is none and prints blank",
            "claude",
            "::context\n",
            vec!["before||after\n"],
            vec!["none", "::context", "["],
        ),
        (
            "when keeps body for listed target",
            "claude",
            conditions,
            vec!["kept\n", "preloaded\n"],
            vec!["other", ":::", "when", "unless"],
        ),
        (
            "when drops body for other target",
            "codex",
            conditions,
            vec!["other\n"],
            vec!["kept", "preloaded", ":::", "when", "unless"],
        ),
        (
            "head output stays inside head fences",
            "claude",
            ":::head{title=\"X\"}\nold\n:::\n\nrest\n",
            vec![":::head{title=\"X\"}\n# X\n:::\n\nrest\n"],
            vec!["old"],
        ),
    ];
    for (case, target, text, contains, absent) in cases {
        let got = written(&expand_one(&declarations, target, text));
        for want in contains {
            assert!(got.contains(want), "{case}: output lacks {want:?}:\n{got}");
        }
        for unwanted in absent {
            assert!(
                !got.contains(unwanted),
                "{case}: output holds {unwanted:?}:\n{got}"
            );
        }
    }

    let expansion = expand_one(&declarations, "claude", &routes_call);
    let Expansion::Expanded(document) = &expansion else {
        panic!(
            "diagnostics = {:?}",
            located(diagnostics_of(&expansion), |_| true)
        );
    };
    let mut tables = Vec::new();
    collect(&document.children, "table", &mut tables);
    assert_eq!(tables.len(), 1, "tables");
    let origin = &tables[0].origin;
    assert_eq!(
        (
            origin.file(),
            origin.position().map(|at| (at.line(), at.column()))
        ),
        (SKILL, Some((4, 1))),
        "grafted table origin"
    );
}

fn collect<'a>(items: &'a [Item], kind: &str, found: &mut Vec<&'a Item>) {
    for item in items {
        if item.kind == kind {
            found.push(item);
        }
        collect(&item.children, kind, found);
    }
}

#[test]
fn expand_diagnostics() {
    let bad = "---\nform: leaf\nbody:\n  kind: none\n---\n::include{component=\"title\" title=\"X\" nope=1}\n";
    let looped = "---\nform: leaf\nbody:\n  kind: none\n---\n::loop\n";
    let declarations = declare(&[
        ("title", TITLE),
        ("bad", bad),
        ("loop", looped),
        (
            "ping",
            "---\nform: leaf\nbody:\n  kind: none\n---\n::pong\n",
        ),
        (
            "pong",
            "---\nform: leaf\nbody:\n  kind: none\n---\n::ping\n",
        ),
    ]);
    let bad_line = format!("{}:6", component_path("bad"));
    let cases: Vec<(&str, &str, String, &str)> = vec![
        (
            "unknown target",
            "intro\n\n:::when{target=\"clod\"}\nx\n:::\n",
            format!("unknown-target error {SKILL}:3:1"),
            "",
        ),
        (
            "unknown variable",
            ":::when{nope=true}\nx\n:::\n",
            format!("unknown-variable error {SKILL}:1:1"),
            "",
        ),
        (
            "generated call points at the skill",
            "intro\n\n::bad\n",
            format!("unknown-attribute error {SKILL}:3:1"),
            &bad_line,
        ),
        (
            "direct component cycle",
            "::loop\n",
            format!("component-cycle error {SKILL}:1:1"),
            "",
        ),
        (
            "indirect component cycle",
            "intro\n\n::ping\n",
            format!("component-cycle error {SKILL}:3:1"),
            "",
        ),
    ];
    for (case, text, want, note) in cases {
        let expansion = expand_one(&declarations, "claude", text);
        let diagnostics = diagnostics_of(&expansion);
        let got = located(diagnostics.iter().copied(), |_| true);
        assert!(
            got.contains(&want),
            "{case}: diagnostics = {got:?}, want {want:?} among them"
        );
        if note.is_empty() {
            continue;
        }
        for diagnostic in diagnostics {
            if located([diagnostic], |_| true) != [want.clone()] {
                continue;
            }
            assert!(
                diagnostic.notes.iter().any(|line| line.contains(note)),
                "{case}: notes = {:?}, want one naming {note:?}",
                diagnostic.notes
            );
        }
    }
}

#[test]
fn expand_keeps_inline_content() {
    let text = |template: &str| format!("---\nform: text\nbody:\n  kind: text\n---\n{template}");
    let (strong, empty) = (text("**{{ body }}**\n"), text(""));
    let declarations = declare(&[
        ("strong", &strong),
        ("empty", &empty),
        ("inner", "---\nform: text\nbody:\n  kind: none\n---\nX\n"),
        (
            "wrap",
            "---\nform: leaf\nbody:\n  kind: markdown\n---\n::body\n",
        ),
    ]);
    let cases = [
        (
            "replaced siblings keep the text between them",
            "See :strong[a] and *x* :strong[b] end.\n",
            "See **a** and *x* **b** end.\n",
        ),
        (
            "removed child keeps the text before it",
            "A :empty[] Z\n",
            "A  Z\n",
        ),
        (
            "label body keeps its expanded children",
            "::wrap[before :inner[] after]\n",
            "before X after\n",
        ),
        (
            "replacement after a removed child keeps its position",
            "A :empty[] B :strong[c] C :empty[] D\n",
            "A  B **c** C  D\n",
        ),
        (
            "replacement after a removed child in a quote keeps its position",
            "> A :empty[]\n> Z :strong[q] w\n",
            "> A \n> Z **q** w\n",
        ),
    ];
    for (case, source, want) in cases {
        assert_eq!(
            written(&expand_one(&declarations, "claude", source)),
            want,
            "{case}"
        );
    }
}

#[test]
fn expand_validates_final_children() {
    let container = |render: &str| {
        format!(
            "---\nform: container\nbody:\n  kind: markdown\n  children: [bridge, paragraph]\n{render}---\n::body\n"
        )
    };
    let leaf = |template: &str| format!("---\nform: leaf\nbody:\n  kind: none\n---\n{template}");

    let (kept, bridge, heading) = (
        container("render: keep\n"),
        leaf("::next\n"),
        leaf("# Heading\n"),
    );
    let declarations = declare(&[("box", &kept), ("bridge", &bridge), ("next", &heading)]);
    let expansion = expand_one(&declarations, "claude", ":::box\n::bridge\n:::\n");
    assert_eq!(
        located(diagnostics_of(&expansion), |diagnostic| {
            diagnostic.id.as_str() == "disallowed-child"
        }),
        [format!("disallowed-child error {SKILL}:2:1")],
        "kept container reports a disallowed final child"
    );

    let (expanding, done) = (container(""), leaf("done\n"));
    let declarations = declare(&[("box", &expanding), ("bridge", &bridge), ("next", &done)]);
    assert_eq!(
        written(&expand_one(
            &declarations,
            "claude",
            ":::box\n::bridge\n:::\n"
        )),
        "done\n",
        "expanding container accepts an allowed final child"
    );
}

#[test]
fn source_and_expanded_stages_validate_a_call_alike() {
    let note = "---\nform: leaf\nbody:\n  kind: markdown\n  children: [paragraph]\n---\n::body\n";
    let declarations = declare(&[("note", note)]);
    let text = "::note[*x* and `y`]\n";

    let source_stage = check(&[source(SKILL, text)], &declarations, &BTreeSet::new());
    let expanded_stage = expand_one(&declarations, "claude", text);

    let want = [format!("disallowed-child error {SKILL}:1:16")];
    assert_eq!(located(&source_stage, in_skill), want, "source stage");
    assert_eq!(
        located(diagnostics_of(&expanded_stage), in_skill),
        want,
        "expanded stage"
    );
}

fn including_units(declarations: &[Declaration], a: &str, b: &str) -> Vec<Unit> {
    vec![
        unit("pkg:a", INCLUDING, a, declarations),
        unit("pkg:b", INCLUDED, b, declarations),
    ]
}

fn sections() -> Resolver {
    Resolver::new(&[
        ("b#usage", "pkg:b", Some("usage")),
        ("b#nope", "pkg:b", Some("nope")),
        ("a", "pkg:a", None),
    ])
}

#[test]
fn expand_documents_grafts_included_section() {
    let declarations = declare(&[("sig", SIG)]);
    let units = including_units(
        &declarations,
        "# A\n\nintro\n\n::include{ref=\"b#usage\"}\n\ntail\n",
        INCLUDED_SKILL,
    );

    let got = written_clean(expand(&units, &targets("codex"), &sections()), "pkg:a");

    for want in [
        "# A\n",
        "intro\n",
        "## Usage\n",
        "codex only\n",
        "signed\n",
        "tail\n",
    ] {
        assert!(got.contains(want), "output lacks {want:?}:\n{got}");
    }
    for unwanted in [
        "claude only",
        "# B",
        "## Other",
        "other text",
        "::include",
        ":::when",
        "::sig",
    ] {
        assert!(!got.contains(unwanted), "output holds {unwanted:?}:\n{got}");
    }
    let at = |text: &str| got.find(text).unwrap_or_else(|| panic!("no {text:?}"));
    assert!(
        at("intro") < at("## Usage") && at("signed") < at("tail"),
        "included section is not at the call site:\n{got}"
    );
}

#[test]
fn expand_documents_reports_include_cycle() {
    let declarations = declare(&[("sig", SIG)]);
    let units = including_units(
        &declarations,
        "# A\n\nintro\n\n::include{ref=\"b#usage\"}\n",
        "# B\n\n## Usage\n\n::include{ref=\"a\"}\n",
    );

    let results = expand(&units, &targets("codex"), &sections());

    let mut sites = Vec::new();
    for (_, expansion) in &results {
        for diagnostic in diagnostics_of(expansion) {
            if diagnostic.id.as_str() != "include-cycle" {
                continue;
            }
            assert_eq!(
                diagnostic.severity,
                Severity::Error,
                "include-cycle severity"
            );
            sites.push(diagnostic.origin.to_string());
            sites.extend(diagnostic.notes.iter().cloned());
        }
    }
    for call in [format!("{INCLUDING}:5"), format!("{INCLUDED}:5")] {
        assert!(
            sites.iter().any(|site| site.contains(&call)),
            "include-cycle reports {sites:?}, want call site {call} among them"
        );
    }
}

#[test]
fn expand_documents_include_diagnostics() {
    let declarations = declare(&[("title", TITLE), ("sig", SIG)]);
    let want = |id: &str| format!("{id} error {INCLUDING}:3:1");
    let cases = [
        (
            "unknown skill",
            "::include{ref=\"nope#usage\"}",
            want("missing-include"),
        ),
        (
            "unknown section anchor",
            "::include{ref=\"b#nope\"}",
            want("missing-include"),
        ),
        (
            "ref and component",
            "::include{ref=\"b#usage\" component=\"title\" title=\"X\"}",
            want("invalid-include"),
        ),
        (
            "neither ref nor component",
            "::include",
            want("invalid-include"),
        ),
    ];
    for (case, call, want) in cases {
        let units = including_units(&declarations, &format!("intro\n\n{call}\n"), INCLUDED_SKILL);
        let results = expand(&units, &targets("codex"), &sections());
        let got = located(
            results
                .iter()
                .flat_map(|(_, expansion)| diagnostics_of(expansion)),
            |_| true,
        );
        assert!(
            got.contains(&want),
            "{case}: diagnostics = {got:?}, want {want:?} among them"
        );
    }
}

fn include_of(declarations: &[Declaration], b: &str) -> String {
    let units = including_units(declarations, "# A\n\n::include{ref=\"b#usage\"}\n", b);
    written_clean(expand(&units, &targets("codex"), &sections()), "pkg:a")
}

#[test]
fn expand_documents_include_anchor_after_directive_and_rule() {
    let declarations = declare(&[("note", NOTE)]);

    let got = include_of(
        &declarations,
        "# B\n\n:::note{title=\"T\"}\nDo X.\n:::\n---\n\n## Usage\n\nusage text\n\n## Other\n\nother text\n",
    );

    assert!(
        got.contains("## Usage\n") && got.contains("usage text"),
        "include lacks the Usage section:\n{got}"
    );
    for unwanted in ["## Other", "other text", "Do X."] {
        assert!(
            !got.contains(unwanted),
            "include holds {unwanted:?}:\n{got}"
        );
    }
}

#[test]
fn expand_documents_include_section_spans_expanded_wrapper() {
    let declarations = declare(&[]);

    let got = include_of(
        &declarations,
        "# B\n\n:::when{target=\"codex\"}\n## Usage\ninside\n:::\n\noutside\n\n## Next\n\nnext text\n",
    );

    for want in ["## Usage\n", "inside", "outside"] {
        assert!(got.contains(want), "include lacks {want:?}:\n{got}");
    }
    for unwanted in ["## Next", "next text", ":::when"] {
        assert!(
            !got.contains(unwanted),
            "include holds {unwanted:?}:\n{got}"
        );
    }
}

#[test]
fn expand_documents_expands_each_unit_with_its_own_values() {
    let declarations = declare(&[(
        "who",
        "---\nform: leaf\nbody:\n  kind: none\n---\nname is {{ name }}\n",
    )]);
    let mut units = including_units(
        &declarations,
        "# A\n\n::who\n\n::include{ref=\"b#usage\"}\n",
        "# B\n\n## Usage\n\n::who\n",
    );
    for (unit, value) in units.iter_mut().zip(["a", "b"]) {
        unit.scope = scope(&[("name", value)]);
    }

    let got = written_clean(expand(&units, &targets("codex"), &sections()), "pkg:a");

    assert_eq!(got, "# A\n\nname is a\n\n## Usage\n\nname is b\n");
}

fn dependency_units(a: &str) -> Vec<Unit> {
    let declarations = declare(&[]);
    vec![
        unit("pkg:a", INCLUDING, a, &declarations),
        unit(
            "dep:git",
            "/dep/skills/git/SKILL.md",
            "# Git\n\n## Commits\n\ncommit text\n",
            &declarations,
        ),
    ]
}

#[test]
fn expand_documents_includes_unique_cross_package_skill() {
    let units = dependency_units("# A\n\n::include{ref=\"git#commits\"}\n");
    let resolver = Resolver::new(&[("git#commits", "dep:git", Some("commits"))]);

    let got = written_clean(expand(&units, &targets("codex"), &resolver), "pkg:a");

    assert_eq!(got, "# A\n\n## Commits\n\ncommit text\n");
}

#[test]
fn expand_documents_includes_through_supplied_resolver() {
    let units = dependency_units("# A\n\n::include{ref=\"commits-of-git\"}\n");
    let resolver = Resolver::new(&[("commits-of-git", "dep:git", Some("commits"))]);

    let got = written_clean(expand(&units, &targets("codex"), &resolver), "pkg:a");

    assert_eq!(got, "# A\n\n## Commits\n\ncommit text\n");
    assert_eq!(
        resolver.asked.borrow().as_slice(),
        ["pkg:a skill:commits-of-git"],
        "resolver calls"
    );
}

/// The lines of the directives `pattern` captures as `@d` in `body`, typed
/// by the `routes` declaration.
fn directive_lines(body: &str, pattern: &str) -> Vec<u32> {
    let declarations = declare(&[("routes", TYPED_ROUTES)]);
    let tree = Markdown::new().parse(SKILL, body);
    let mut environment = Environment::new(SystemTime::UNIX_EPOCH);
    environment.typed = typed(&tree, &declarations);
    let query = Query::read(pattern, &Schema::default(), None)
        .unwrap_or_else(|error| panic!("read {pattern}: {error}"));
    let rows = query
        .run(&tree, &environment)
        .unwrap_or_else(|error| panic!("run {pattern}: {error}"));
    rows.iter()
        .flat_map(|row| match row.captures.get("d") {
            Some(Capture::Nodes(hits)) => hits.clone(),
            other => panic!("capture d = {other:?}"),
        })
        .map(|hit| match hit {
            Hit::Node(id) => tree
                .get(id)
                .and_then(|node| node.node().origin.line())
                .unwrap_or_else(|| panic!("no line for {id:?}")),
            other => panic!("hit = {other:?}"),
        })
        .collect()
}

#[test]
fn directive_boolean_attribute_typed_by_declaration() {
    let body = ":::routes{ordered}\none\n:::\n\n:::routes\ntwo\n:::\n\n:::routes{ordered=1}\nthree\n:::\n\n:::routes{ordered=false}\nfour\n:::\n";

    assert_eq!(
        directive_lines(body, "(directive :name \"routes\" :ordered true) @d"),
        [1, 9],
        ":ordered true"
    );
    assert_eq!(
        directive_lines(body, "(directive :name \"routes\" :ordered false) @d"),
        [13],
        ":ordered false"
    );
}

#[test]
fn directive_number_and_list_attributes_typed_by_declaration() {
    let body = ":::routes{limit=3.0 tags=\"alpha beta\"}\none\n:::\n\n:::routes{limit=4 tags=gamma}\ntwo\n:::\n\n:::other{limit=3.0 tags=\"alpha beta\"}\nthree\n:::\n";

    assert_eq!(
        directive_lines(body, "(directive :limit 3) @d"),
        [1],
        "the declared number matches by value, the undeclared other stays a string"
    );
    assert_eq!(
        directive_lines(body, "(directive :tags \"beta\") @d"),
        [1],
        "a declared list matches by element, the undeclared other stays a string"
    );
}

/// A project package `pkg` at `/pkg` holding `skills`.
fn skill_library(skills: &[&str]) -> Library {
    let sources = skills
        .iter()
        .map(|skill| {
            source(
                &format!("/pkg/skills/{skill}/SKILL.md"),
                &format!("---\nname: {skill}\n---\n\n# {skill}\n"),
            )
        })
        .collect();
    let package = Package::new(
        "pkg".parse().unwrap_or_else(|error| panic!("{error}")),
        Tier::Project,
        PathBuf::from("/pkg"),
        PackageSettings::Unconfigured,
    );
    open(vec![(package, sources)])
}

fn resource_unit(skill: &str, path: &str, text: &str, declarations: &[Declaration]) -> Unit {
    let file = format!("/pkg/skills/{}/{path}", skill_id(skill).name());
    let doc = DocId::Resource(
        skill_id(skill),
        path.parse().unwrap_or_else(|error| panic!("{error}")),
    );
    doc_unit(doc, &file, text, declarations)
}

fn skill_unit(name: &str, text: &str, declarations: &[Declaration]) -> Unit {
    unit(
        &format!("pkg:{name}"),
        &format!("/pkg/skills/{name}/SKILL.md"),
        text,
        declarations,
    )
}

fn nonblank(text: &str) -> Vec<&str> {
    text.lines().filter(|line| !line.is_empty()).collect()
}

#[test]
fn library_include_grafts_module_and_path_resources() {
    let declarations = declare(&[]);
    let units = vec![
        skill_unit(
            "a",
            "# A\n\n::include{ref=\"b/reference/steps.md#run\"}\n\n::include{ref=\"b.reference.steps#other\"}\n",
            &declarations,
        ),
        skill_unit("b", "# B\n", &declarations),
        resource_unit(
            "pkg:b",
            "reference/steps.md",
            "# Steps\n\n## Run\n\n:::when{target=\"claude\"}\nRun make.\n:::\n\n## Other\n\nOther.\n",
            &declarations,
        ),
    ];

    let got = written_clean(
        expand(&units, &targets("claude"), &skill_library(&["a", "b"])),
        "pkg:a",
    );

    assert_eq!(
        nonblank(&got),
        ["# A", "## Run", "Run make.", "## Other", "Other."]
    );
}

#[test]
fn library_include_detects_cycle_through_resource() {
    let declarations = declare(&[]);
    let units = vec![
        skill_unit(
            "c",
            "# C\n\n::include{ref=\"b.reference.loop\"}\n",
            &declarations,
        ),
        skill_unit(
            "d",
            "# D\n\n::include{ref=\"b/reference/nope.md\"}\n",
            &declarations,
        ),
        skill_unit("b", "# B\n", &declarations),
        resource_unit(
            "pkg:b",
            "reference/loop.md",
            "# Loop\n\n::include{ref=\"c\"}\n",
            &declarations,
        ),
    ];

    let results = expand(&units, &targets("claude"), &skill_library(&["b", "c", "d"]));

    let diagnostics: Vec<&Diagnostic> = results
        .iter()
        .flat_map(|(_, expansion)| diagnostics_of(expansion))
        .collect();
    let got = located(diagnostics.iter().copied(), |_| true);
    for want in [
        "include-cycle error /pkg/skills/b/reference/loop.md:3:1",
        "missing-include error /pkg/skills/d/SKILL.md:3:1",
    ] {
        assert!(
            got.iter().any(|line| line == want),
            "diagnostics = {got:?}, want {want:?} among them"
        );
    }
    let notes: Vec<&String> = diagnostics
        .iter()
        .flat_map(|diagnostic| &diagnostic.notes)
        .collect();
    assert!(
        notes
            .iter()
            .any(|note| note.as_str() == "included from /pkg/skills/c/SKILL.md:3:1"),
        "notes = {notes:?}"
    );
}

#[test]
fn library_include_grafts_agent_section() {
    let declarations = declare(&[]);
    let reviewer = doc_unit(
        DocId::Agent(ArtifactId::Agent(
            "reviewer".parse().unwrap_or_else(|error| panic!("{error}")),
        )),
        "/pkg/agents/reviewer/AGENT.md",
        "# Reviewer\n\n## Output\n\nReport findings.\n",
        &declarations,
    );
    let units = vec![
        skill_unit(
            "a",
            "# A\n\n::include{ref=\"@reviewer#output\"}\n",
            &declarations,
        ),
        skill_unit(
            "b",
            "# B\n\n::include{ref=\"agent:reviewer#output\"}\n",
            &declarations,
        ),
        reviewer.clone(),
    ];
    let library = skill_library(&["a", "b", "c"]);

    for (skill, title) in [("pkg:a", "# A"), ("pkg:b", "# B")] {
        let got = written_clean(expand(&units, &targets("claude"), &library), skill);
        assert_eq!(nonblank(&got), [title, "## Output", "Report findings."]);
    }

    let units = vec![
        skill_unit(
            "c",
            "# C\n\n::include{ref=\"!bash\"}\n\n::include{ref=\"@ghost\"}\n",
            &declarations,
        ),
        reviewer,
    ];
    let got = located(
        diagnostics_of(&expansion_of(
            expand(&units, &targets("claude"), &library),
            "pkg:c",
        )),
        |_| true,
    );
    assert_eq!(
        got,
        [
            "invalid-attribute error /pkg/skills/c/SKILL.md:3:1",
            "missing-include error /pkg/skills/c/SKILL.md:5:1",
        ]
    );
}

#[test]
fn expansion_reads_sugar_references_in_component_output() {
    let declarations = declare(&[(
        "sig",
        "---\nform: leaf\nbody:\n  kind: none\n---\nSigned with :$git.\n",
    )]);

    let expansion = expand_one(&declarations, "codex", "# Demo\n\n::sig\n");

    let Expansion::Expanded(document) = &expansion else {
        panic!(
            "diagnostics = {:?}",
            located(diagnostics_of(&expansion), |_| true)
        );
    };
    let mut pending: Vec<&Item> = document.children.iter().collect();
    let mut references = Vec::new();
    while let Some(item) = pending.pop() {
        if item.kind == "directive" {
            references.push((item.attrs.get("name").cloned(), item.text.clone()));
        }
        pending.extend(&item.children);
    }
    assert_eq!(references, [(Some("skill".to_owned()), "git".to_owned())]);
}

#[test]
fn check_accepts_reference_directives() {
    let declarations = declare(&[]);

    let diagnostics = check(
        &[source(SKILL, "Use :$git, :skill[git] and :@reviewer.\n")],
        &declarations,
        &BTreeSet::new(),
    );

    assert_eq!(located(&diagnostics, |_| true), Vec::<String>::new());
}
