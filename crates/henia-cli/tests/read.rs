//! The read commands against the built binary: `show`, `query`, `lint` and
//! help, each run in a fresh project under isolated XDG directories.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const MODEL: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/lint/semantic/model"
);

/// A scratch directory holding `home` (the XDG roots) and `project`.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("read")
            .join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("home")).unwrap_or_else(|err| panic!("home: {err}"));
        fs::create_dir_all(dir.join("project")).unwrap_or_else(|err| panic!("project: {err}"));
        Self(fs::canonicalize(&dir).unwrap_or_else(|err| panic!("{}: {err}", dir.display())))
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.0.join(relative)
    }

    fn project(&self) -> PathBuf {
        self.path("project")
    }

    fn data(&self) -> PathBuf {
        self.path("home/data")
    }

    fn put(&self, relative: &str, text: &str) -> PathBuf {
        let path = self.path(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap_or_else(|err| panic!("{}: {err}", parent.display()));
        }
        fs::write(&path, text).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
        path
    }

    /// `henia args` in `cwd` for `harness`, with nothing of the caller's
    /// environment but `PATH` and no git checkout above the scratch.
    fn run_as(&self, harness: &str, cwd: &Path, args: &[&str]) -> Output {
        let home = self.path("home");
        Command::new(env!("CARGO_BIN_EXE_henia"))
            .args(args)
            .current_dir(cwd)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", &home)
            .env("XDG_DATA_HOME", home.join("data"))
            .env("XDG_STATE_HOME", home.join("state"))
            .env("XDG_CACHE_HOME", home.join("cache"))
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("HENIA_HARNESS", harness)
            .env("GIT_CEILING_DIRECTORIES", &self.0)
            .output()
            .unwrap_or_else(|err| panic!("henia {args:?} did not start: {err}"))
    }

    fn run(&self, cwd: &Path, args: &[&str]) -> Output {
        self.run_as("none", cwd, args)
    }

    /// `henia query --project <project> --canonical args`, as henia-go's
    /// `runQuery` runs it; its stdout.
    fn canonical_query(&self, args: &[&str]) -> String {
        let project = self.project();
        let project = project.to_str().unwrap_or_else(|| panic!("a UTF-8 path"));
        let mut all = vec!["query", "--project", project, "--canonical"];
        all.extend_from_slice(args);
        stdout(&self.run(&self.project(), &all))
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn lines(text: &str) -> Vec<&str> {
    text.split('\n').collect()
}

/// The text after `@<capture>  ` of each row line.
fn capture_lines(output: &str, capture: &str) -> Vec<String> {
    let prefix = format!("@{capture}  ");
    output
        .split('\n')
        .filter_map(|line| line.strip_prefix(&prefix).map(str::to_owned))
        .collect()
}

/// The sorted addresses of a capture's rows.
fn addresses(output: &str, capture: &str) -> Vec<String> {
    let mut found: Vec<String> = capture_lines(output, capture)
        .iter()
        .filter_map(|line| line.split_whitespace().next().map(str::to_owned))
        .collect();
    found.sort();
    found
}

/// The top-level keys of each object in henia's two-space indented JSON
/// array, with their scalar values unquoted; henia-go prints no findings as
/// `null`.
fn records(json: &str) -> Vec<BTreeMap<String, String>> {
    let mut records = Vec::new();
    if json.trim() == "null" {
        return records;
    }
    for line in json.lines() {
        if line == "  {" {
            records.push(BTreeMap::new());
        } else if let Some(field) = line.strip_prefix("    \"")
            && let Some((key, value)) = field.split_once("\": ")
            && let Some(record) = records.last_mut()
        {
            let value = value.trim_end_matches(',');
            let value = value
                .strip_prefix('"')
                .and_then(|value| value.strip_suffix('"'))
                .unwrap_or(value);
            record.insert(key.to_owned(), value.to_owned());
        }
    }
    assert!(
        json.trim_start().starts_with('['),
        "want a JSON array, got:\n{json}"
    );
    records
}

fn field<'a>(records: &'a [BTreeMap<String, String>], key: &str) -> Vec<&'a str> {
    records
        .iter()
        .map(|record| record.get(key).map_or("", String::as_str))
        .collect()
}

/// henia-go's `sortFixture`: four project skills of distinct word counts and
/// code languages.
fn sort_fixture(name: &str) -> Scratch {
    let scratch = Scratch::new(name);
    for (id, body) in [
        (
            "a",
            "# A\n\none two three four five six seven eight nine ten eleven\n\n```go\nx\n```\n\n```bash\ny\n```\n",
        ),
        ("b", "# B\n\none\n\n```bash\ny\n```\n"),
        ("c", "# C\n\none two three four five six seven eight\n"),
        ("d", "# D\n\none two\n\n```bash\ny\n```\n\n```zsh\nz\n```\n"),
    ] {
        scratch.put(
            &format!("project/.henia/skills/{id}/SKILL.md"),
            &format!("---\nname: {id}\ndescription: {id}.\n---\n{body}"),
        );
    }
    scratch
}

#[test]
fn help_describes_compiler_boundary() {
    let scratch = Scratch::new("help");
    let output = scratch.run(&scratch.project(), &["--help"]);
    let help = stdout(&output);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    for word in ["build", "lint"] {
        assert!(help.contains(word), "help lacks {word}:\n{help}");
    }
    assert!(
        !help
            .lines()
            .any(|line| line.trim_start().starts_with("deploy")),
        "deployment command still registered:\n{help}"
    );
    assert!(
        !help.contains("--data-dir"),
        "compiler still exposes fetched-source cache:\n{help}"
    );
}

#[test]
fn query_group_output() {
    let scratch = Scratch::new("query-group-output");
    for (id, body) in [
        (
            "a",
            "# A\n\n```go\nx\n```\n\n```bash\ny\n```\n\n```bash\nz\n```\n",
        ),
        ("b", "# B\n\n```go\nw\n```\n\n```bash\nv\n```\n"),
    ] {
        scratch.put(
            &format!("project/.henia/skills/{id}/SKILL.md"),
            &format!("---\nname: {id}\ndescription: {id}.\n---\n{body}"),
        );
    }
    let grouped = "(code :lang ?l) @c (group ?l (count @c @n))";

    assert_eq!(
        scratch.canonical_query(&[grouped, "--count"]),
        "2\n",
        "--count counts groups"
    );

    let json = scratch.canonical_query(&[grouped, "--json"]);
    let groups = records(&json);
    let counts: BTreeMap<&str, &str> = groups
        .iter()
        .map(|record| (record["?l"].as_str(), record["n"].as_str()))
        .collect();
    assert_eq!(
        counts,
        BTreeMap::from([("bash", "3"), ("go", "2")]),
        "--json ?l -> n:\n{json}"
    );

    let text = scratch.canonical_query(&[grouped]);
    for line in [
        "?l=bash",
        "?l=go",
        "@n  3",
        "@n  2",
        "@c  3 nodes",
        "@c  2 nodes",
    ] {
        assert!(lines(&text).contains(&line), "text lacks {line:?}:\n{text}");
    }
    assert_eq!(
        text.matches("@c  ").count(),
        2,
        "one collected cell per group:\n{text}"
    );
    let whole = scratch.canonical_query(&[grouped, "--text"]);
    assert_eq!(
        whole.matches("@c  ").count(),
        5,
        "--text prints every collected node:\n{whole}"
    );

    let ungrouped = scratch.canonical_query(&["(code :lang ?l :lang ?l) @c", "--json"]);
    let langs = field(&records(&ungrouped), "?l")
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    assert_eq!(langs.len(), 5, "one record per code block:\n{ungrouped}");
    assert!(
        ungrouped.contains("\"?l\": \"") && !langs.iter().any(String::is_empty),
        "ungrouped --json records carry a string ?l:\n{ungrouped}"
    );
}

#[test]
fn query_sort_reader() {
    let scratch = sort_fixture("query-sort-reader");
    for args in [
        ["(skill :words ?w) @s", "--sort", "?w"],
        ["(skill) @s", "--sort", "@s.words"],
    ] {
        let out = scratch.canonical_query(&args);
        assert_eq!(
            capture_lines(&out, "s").len(),
            4,
            "{args:?}: the sort name counts as used:\n{out}"
        );
    }
    for (args, name) in [
        (
            ["(skill :id ?i (frontmatter :name ?i)) @s", "--sort", "?zz"],
            "?zz",
        ),
        (["(skill) @s", "--sort", "@x.words"], "@x"),
        (
            [
                "(skill (code :lang ?l) @c) @s (group @s (count @c @n))",
                "--sort",
                "?l",
            ],
            "?l",
        ),
    ] {
        let out = scratch.canonical_query(&args);
        assert!(
            out.starts_with("henia query:")
                && out.contains(name)
                && capture_lines(&out, "s").is_empty(),
            "{args:?}: want a reader error naming {name}, got:\n{out}"
        );
    }
}

#[test]
fn query_sort_order() {
    let scratch = sort_fixture("query-sort-order");
    let order = |args: &[&str]| {
        capture_lines(&scratch.canonical_query(args), "s")
            .iter()
            .filter_map(|line| line.split_whitespace().next().map(str::to_owned))
            .collect::<Vec<_>>()
            .join(" ")
    };
    for (args, want) in [
        (&["(skill :words ?w) @s", "--sort", "-?w"][..], "a c d b"),
        (&["(skill :words ?w) @s", "--sort", "?w"], "b d c a"),
        (&["(skill) @s", "--sort", "-@s.words"], "a c d b"),
        (
            &["(skill (code :lang ?l)? @c) @s", "--sort", "?l"],
            "a b d a d c",
        ),
        (
            &["(skill (code :lang ?l)? @c) @s", "--sort", "-?l"],
            "d a a b d c",
        ),
        (
            &["(skill (code) @c) @s (group @s)", "--sort", "@c.lang"],
            "b d a",
        ),
        (
            &["(skill (code) @c) @s (group @s)", "--sort", "-@c.lang"],
            "a b d",
        ),
        (
            &["(skill :words ?w) @s", "--sort", "-?w", "--limit", "2"],
            "a c",
        ),
    ] {
        assert_eq!(order(args), want, "{args:?}: @s order");
    }

    let grouped = "(skill (code :lang ?l) @c) @s (group ?l (count @s @n))";
    let out = scratch.canonical_query(&[grouped, "--sort", "-@n"]);
    let langs: Vec<&str> = out
        .split('\n')
        .filter(|line| line.starts_with("?l=") || line.starts_with("@n"))
        .collect();
    assert_eq!(
        langs.join(" | "),
        "?l=bash | @n  3 | ?l=go | @n  1 | ?l=zsh | @n  1",
        "grouped --sort -@n:\n{out}"
    );
    let aggregate = scratch.canonical_query(&[grouped, "--sort", "-?n"]);
    assert!(
        aggregate.contains("aggregates are captures"),
        "--sort -?n on an aggregate points at -@n:\n{aggregate}"
    );

    let ungrouped = scratch.canonical_query(&[
        "(skill :id ?i :words ?w (frontmatter :name ?i)) @s",
        "--sort",
        "-?w",
    ]);
    let vars: Vec<&str> = ungrouped
        .split('\n')
        .filter(|line| line.starts_with('?'))
        .collect();
    assert_eq!(
        vars.join(" "),
        "?w=16 ?w=9 ?w=7 ?w=4",
        "ungrouped rows print the sorted variable only:\n{ungrouped}"
    );
}

#[test]
fn query_group_cell_labels() {
    let scratch = sort_fixture("query-group-cell-labels");
    let out = scratch.canonical_query(&["(code :lang ?l) @c (group ?l (count @c @n))"]);
    assert!(
        lines(&out).contains(&"@c  1 node") && !lines(&out).contains(&"@c  1 nodes"),
        "a single-node cell reads \"@c  1 node\":\n{out}"
    );
    let out = scratch.canonical_query(&["(code :lang ?l) (group ?l)"]);
    assert!(
        lines(&out).contains(&"3 matches")
            && lines(&out).contains(&"1 match")
            && !lines(&out).contains(&"3 nodes"),
        "an implicit collected cell reads \"N matches\":\n{out}"
    );
}

#[test]
fn query_sort_keeps_rows_differing_in_sort_variable() {
    let scratch = sort_fixture("query-sort-keeps-rows");
    let out = scratch.canonical_query(&["(skill :id \"a\" (code :lang ?l)) @s", "--sort", "?l"]);
    let vars: Vec<&str> = out
        .split('\n')
        .filter(|line| line.starts_with("?l="))
        .collect();
    assert_eq!(vars.join(" "), "?l=bash ?l=go", "--sort ?l rows:\n{out}");
}

#[test]
fn query_path_collects() {
    let scratch = Scratch::new("query-path-collects");
    let dir = scratch.project();
    scratch.put("project/notes/a.md", "# Alpha\n");
    scratch.put("project/notes/.hidden/b.md", "# Beta\n");
    scratch.put(
        "project/.henia/skills/lib/SKILL.md",
        "---\nname: lib\ndescription: lib.\n---\n# Library\n",
    );
    scratch.put(
        "project/docs/guide.md",
        "# Guide\n\n## Usage\n\n```bash\nrun\n```\n",
    );
    scratch.put(
        "project/misc/log.txt",
        "first paragraph\n\nsecond paragraph\n",
    );
    let big = format!("# Big\n\n{}\n", "a".repeat(1 << 20));
    scratch.put("project/big.md", &big);
    let query = |args: &[&str]| {
        let mut all = vec!["query"];
        all.extend_from_slice(args);
        stdout(&scratch.run(&dir, &all))
    };

    let out = query(&["(heading) @h", "--path", "notes"]);
    assert!(
        addresses(&out, "h") == ["notes/a.md#alpha"] && out.contains("Alpha"),
        "--path notes: one Alpha row at notes/a.md#alpha, got:\n{out}"
    );
    let out = query(&["(heading :level 1) @h", "--path", "."]);
    assert!(
        out.contains("Alpha") && !out.contains("Beta") && !out.contains("Library"),
        "--path .: Alpha without dot entries or library skills, got:\n{out}"
    );
    let out = query(&["(code :lang \"bash\") @c", "--path", "./docs"]);
    assert_eq!(
        addresses(&out, "c"),
        ["docs/guide.md#usage"],
        "--path ./docs:\n{out}"
    );
    let out = query(&["(paragraph) @p", "--path", "misc/log.txt"]);
    assert_eq!(
        capture_lines(&out, "p").len(),
        2,
        "a named file is read whatever its extension:\n{out}"
    );
    let out = query(&["(heading) @h", "--path", "big.md", "--path", "notes"]);
    assert!(
        out.contains("henia query: big.md: omitted: over 1 MiB, invalid UTF-8 or contains NUL")
            && addresses(&out, "h") == ["notes/a.md#alpha"],
        "an oversized named file is omitted beside the notes row:\n{out}"
    );
    let out = query(&["(file) @f", "--path", "./docs", "--path", "docs/guide.md"]);
    assert_eq!(
        addresses(&out, "f"),
        ["docs/guide.md"],
        "overlapping paths:\n{out}"
    );

    scratch.put("project/heavy/a.md", "# Light\n");
    scratch.put(
        "project/heavy/big.md",
        &format!("# Heavy\n\n{}\n", "a".repeat(1 << 20)),
    );
    let out = query(&["(heading) @h", "--path", "heavy", "--path", "heavy/big.md"]);
    assert!(
        out.contains(
            "henia query: heavy/big.md: omitted: over 1 MiB, invalid UTF-8 or contains NUL"
        ) && addresses(&out, "h") == ["heavy/a.md#light"],
        "an oversized file named after its directory:\n{out}"
    );
}

#[test]
fn query_path_skill_grouping() {
    let scratch = Scratch::new("query-path-skill-grouping");
    let dir = scratch.project();
    let skill = "---\nname: tool\ndescription: tool.\n---\n# Tool\n";
    scratch.put("project/tree/tool/SKILL.md", skill);
    scratch.put("project/tree/tool/ref/x.md", "# X\n");
    scratch.put("project/twin/a/tool/SKILL.md", skill);
    scratch.put("project/twin/b/tool/SKILL.md", skill);
    let query = |cwd: &Path, args: &[&str]| {
        let mut all = vec!["query"];
        all.extend_from_slice(args);
        stdout(&scratch.run(cwd, &all))
    };

    let owned = "(skill :id \"tool\" (file :path \"ref/x.md\")) @s";
    let out = query(&dir, &[owned, "--path", "tree"]);
    assert_eq!(
        capture_lines(&out, "s").len(),
        1,
        "--path tree: the skill owning ref/x.md:\n{out}"
    );
    let out = query(&dir, &["(skill) @s", "--path", "twin"]);
    assert_eq!(
        addresses(&out, "s"),
        ["twin/a/tool", "twin/b/tool"],
        "colliding skills are referenced by path:\n{out}"
    );
    let out = query(&dir, &["(skill :id \"twin/a/tool\") @s", "--path", "twin"]);
    assert_eq!(
        capture_lines(&out, "s").len(),
        1,
        "colliding skills: id twin/a/tool:\n{out}"
    );
    let out = query(&dir, &["(skill :id \"tool\") @s", "--path", "twin"]);
    assert!(
        capture_lines(&out, "s").is_empty(),
        "colliding skills: a bare id matches nothing:\n{out}"
    );

    let out = query(&scratch.path("project/tree/tool"), &[owned, "--path", "."]);
    assert_eq!(
        capture_lines(&out, "s").len(),
        1,
        "--path . inside the skill names it after the root:\n{out}"
    );

    scratch.put(
        "project/bench/tool/SKILL.md",
        "---\nname: hammer\ndescription: hammer.\n---\n# Hammer\n",
    );
    scratch.put(
        "project/bench/other/SKILL.md",
        "---\nname: other\ndescription: other.\n---\n# Other\n\nUse `$hammer`.\n",
    );
    let out = query(
        &scratch.path("project/bench/tool"),
        &[
            "(skill :id \"other\" (reaches (skill) @t))",
            "--path",
            ".",
            "--path",
            "../other",
        ],
    );
    assert_eq!(
        capture_lines(&out, "t").len(),
        1,
        "the root skill's frontmatter name hammer resolves the link from other:\n{out}"
    );
}

#[test]
fn query_path_messages() {
    let scratch = Scratch::new("query-path-messages");
    let dir = scratch.project();
    scratch.put("project/notes/a.md", "# Alpha\n");
    fs::create_dir_all(dir.join("project")).unwrap_or_else(|err| panic!("project: {err}"));
    for (args, want, code) in [
        (
            &["--path", "notes", "--path", "missing"][..],
            "henia query: missing: no such file or directory",
            2,
        ),
        (
            &["--path", "notes", "--project", "project"],
            "henia query: --path replaces the library; drop --project",
            2,
        ),
        (
            &["--path", "notes", "--package", "project"],
            "henia query: --path replaces the library; drop --package",
            2,
        ),
        (
            &["--path", "notes", "--harness", "claude"],
            "henia query: --path replaces the library; drop --harness",
            2,
        ),
        (
            &["--path", "notes", "--canonical"],
            "henia query: --path replaces the library; drop --canonical",
            2,
        ),
    ] {
        let mut all = vec!["query", "(heading) @h"];
        all.extend_from_slice(args);
        let output = scratch.run(&dir, &all);
        let out = stdout(&output);
        assert!(
            out.contains(want) && capture_lines(&out, "h").is_empty(),
            "{args:?}: want {want:?} on stdout and no rows, got:\n{out}"
        );
        assert_eq!(output.status.code(), Some(code), "{args:?}: exit");
    }
}

/// henia-go's `runQuery` view switch: the library renders for the caller
/// unless `--canonical` reads the sources as authored.
#[test]
fn query_renders_the_library_for_the_caller() {
    let scratch = show_fixture("query-rendered");
    let dir = scratch.project();
    let rendered = scratch.run_as(
        "xml",
        &dir,
        &["query", "(paragraph :contains \"read_file\") @p"],
    );
    assert_eq!(
        stdout(&rendered),
        "@p  scope#routes  L7  paragraph  Use `/skill:review` with `read_file`.\n",
        "the xml caller reads its rendered tools and references: {}",
        stderr(&rendered)
    );
    assert_eq!(rendered.status.code(), Some(0));
    let canonical = scratch.run_as(
        "xml",
        &dir,
        &[
            "query",
            "(paragraph :contains \"read_file\") @p",
            "--canonical",
        ],
    );
    assert_eq!(stdout(&canonical), "henia query: no matches\n");
    assert_eq!(canonical.status.code(), Some(0));
    let authored = scratch.run_as(
        "xml",
        &dir,
        &["query", "(paragraph :contains \"!read\") @p", "--canonical"],
    );
    assert_eq!(
        stdout(&authored),
        "@p  scope#routes  L12  paragraph  Use `$review` with `!read`.\n"
    );
    let neutral = scratch.run(
        &dir,
        &["query", "(paragraph :contains \"henia show review\") @p"],
    );
    assert_eq!(
        stdout(&neutral),
        "@p  scope#routes  L7  paragraph  Use `henia show review` with `!read`.\n@p  scope#detail  L11  paragraph  More `henia show review` and [site](https://example.test/x).\n",
        "a neutral caller reads served skills as their henia show commands"
    );
}

/// A project whose `xml` harness renders XML directives, `/skill:` skill
/// references and the `read_file` tool; `scope` links into its own
/// resource and three other project skills.
fn show_fixture(name: &str) -> Scratch {
    let scratch = Scratch::new(name);
    scratch.put(
        "project/henia.toml",
        "[harness.xml]\ndirectives = \"xml\"\n[harness.xml.references]\nskill = \"/skill:{{ name }}\"\n[harness.xml.tools]\nread = \"read_file\"\n",
    );
    scratch.put(
        "project/.henia/skills/scope/SKILL.md",
        "---\nname: scope\ndescription: Scope.\n---\n# Skill\n\n:::head\n## Routes\n\nSee [review](reference/review.md), [up](#routes), [the protocol](../dispatch/protocol.md), [`worktree`](../git/reference/worktree.md#steps) and [slots](../git/SKILL.md#slots).\n\nUse `$review` with `!read`.\n:::\n\n## Detail\n\nMore `$review` and [site](https://example.test/x).\n",
    );
    scratch.put(
        "project/.henia/skills/scope/reference/review.md",
        "# Review notes\n",
    );
    scratch.put(
        "project/.henia/skills/review/SKILL.md",
        "---\nname: review\ndescription: Review.\n---\n# Review\n",
    );
    scratch.put(
        "project/.henia/skills/dispatch/SKILL.md",
        "---\nname: dispatch\ndescription: Dispatch.\n---\n# Dispatch\n",
    );
    scratch.put("project/.henia/skills/dispatch/protocol.md", "# Protocol\n");
    scratch.put(
        "project/.henia/skills/git/SKILL.md",
        "---\nname: git\ndescription: Git.\n---\n# Git\n\n## Slots\n",
    );
    scratch.put(
        "project/.henia/skills/git/reference/worktree.md",
        "# Worktree\n\n## Steps\n",
    );
    scratch
}

/// The full-body cases of henia-go's `TestRenderDocument` and
/// `TestRenderLinks` (library links on, no head) as `henia show` prints
/// them, with `--head`, `--toc` and a section.
#[test]
fn show_renders_for_the_caller() {
    let scratch = show_fixture("show");
    let dir = scratch.project();
    let routes = "See review (`henia show scope.reference.review`), [up](#routes), the protocol (`henia show dispatch.protocol`), `worktree` (`henia show 'git.reference.worktree#steps'`) and slots (`henia show 'git#slots'`).\n\n";
    let resources = "## Resources\n\nRead one with `henia show <address>`:\n\n- `scope.reference.review`: Review notes\n";
    let contents = "Read the sections of scope as the task needs them:\n\n- Skill: `henia show 'scope#skill'`\n  - Routes: `henia show 'scope#routes'`\n  - Detail: `henia show 'scope#detail'`\n\n";
    let show = |harness: &str, args: &[&str]| {
        let mut all = vec!["show"];
        all.extend_from_slice(args);
        let output = scratch.run_as(harness, &dir, &all);
        assert_eq!(
            output.status.code(),
            Some(0),
            "show {args:?}: {}",
            stderr(&output)
        );
        stdout(&output)
    };

    assert_eq!(
        show("xml", &["scope"]),
        format!(
            "# Skill\n\n## Routes\n\n{routes}Use `/skill:review` with `read_file`.\n\n## Detail\n\nMore `/skill:review` and [site](https://example.test/x).\n\n{resources}"
        ),
        "the xml caller: its directives, tools and references; a skill it projects renders as its reference"
    );
    assert_eq!(
        show("none", &["scope"]),
        format!(
            "# Skill\n\n## Routes\n\n{routes}Use `henia show review` with `!read`.\n\n## Detail\n\nMore `henia show review` and [site](https://example.test/x).\n\n{resources}"
        ),
        "a neutral caller: served skills render as their henia show commands"
    );
    assert_eq!(
        show("xml", &["scope#routes"]),
        format!("## Routes\n\n{routes}Use `/skill:review` with `read_file`.\n\n")
    );
    assert_eq!(
        show("xml", &["scope", "--head"]),
        format!(
            "## Routes\n\nSee review (`henia show scope.reference.review`), up (`henia show 'scope#routes'`), the protocol (`henia show dispatch.protocol`), `worktree` (`henia show 'git.reference.worktree#steps'`) and slots (`henia show 'git#slots'`).\n\nUse `/skill:review` with `read_file`.\n\n{contents}{resources}\nSkill review: Review.\n- Review: `henia show 'review#review'`\n"
        ),
        "--head: the head with in-page links as addresses, contents and related contents"
    );
    assert_eq!(
        show("xml", &["scope", "--toc"]),
        format!("{contents}{resources}")
    );
}

/// A render cache entry cut short, as an interrupted or concurrent `show`
/// leaves it, is a miss.
#[test]
fn show_renders_again_over_a_cut_cache_entry() {
    let scratch = show_fixture("show-cut-cache-entry");
    let dir = scratch.project();
    let first = scratch.run_as("xml", &dir, &["show", "scope"]);
    assert_eq!(first.status.code(), Some(0), "{}", stderr(&first));
    let mut entries = vec![scratch.path("home/cache/henia/render")];
    let mut cut = 0;
    while let Some(path) = entries.pop() {
        if path.is_dir() {
            let listed =
                fs::read_dir(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
            entries.extend(listed.filter_map(|entry| Some(entry.ok()?.path())));
        } else {
            let bytes = fs::read(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
            fs::write(&path, &bytes[..12.min(bytes.len())])
                .unwrap_or_else(|err| panic!("{}: {err}", path.display()));
            cut += 1;
        }
    }
    assert!(cut > 0, "show keeps its render in the cache");
    let second = scratch.run_as("xml", &dir, &["show", "scope"]);
    assert_eq!(stdout(&second), stdout(&first), "{}", stderr(&second));
}

/// henia-go stops a skill whose included skill's frontmatter does not
/// transform, noting the include.
#[test]
fn show_stops_over_an_untransformed_include() {
    let scratch = Scratch::new("show-untransformed-include");
    scratch.put(
        "project/henia.toml",
        "[harness.claude]\nartifacts = [\"skills\"]\n",
    );
    let a = scratch.put(
        "project/.henia/skills/a/SKILL.md",
        "---\nname: a\ndescription: The a skill.\n---\n# A\n\n::include{ref=\"b#usage\"}\n",
    );
    let b = scratch.put(
        "project/.henia/skills/b/SKILL.md",
        "---\nname: b\ndescription: \"{{\"\n---\n# B\n\n## Usage\n\nB.\n",
    );
    let output = scratch.run_as("claude", &scratch.project(), &["show", "a"]);
    let shown = stdout(&output);
    let shown = lines(&shown);
    assert_eq!(
        shown.first().copied(),
        Some("henia: rendering project:a for \"claude\" stopped:"),
        "{shown:?}"
    );
    let error = format!(
        "{}: error transform frontmatter \"description\": parse template: ",
        b.display()
    );
    assert!(
        shown.get(1).is_some_and(|line| line.starts_with(&error)),
        "{shown:?}"
    );
    assert_eq!(
        shown.get(2).copied(),
        Some(format!("  note: included from {}:7:1", a.display()).as_str()),
        "{shown:?}"
    );
    assert_eq!(output.status.code(), Some(0));
}

/// A harness whose profile only a user or project `transform.toml` layer
/// defines renders `show` for its caller, as henia-go's `profile.Load`
/// over the package's project root and the user's config directory does.
#[test]
fn show_renders_through_the_profile_layers() {
    for (name, layer) in [
        (
            "show-project-profile-layer",
            "project/.henia/harnesses/custom/transform.toml",
        ),
        (
            "show-user-profile-layer",
            "home/config/henia/harnesses/custom/transform.toml",
        ),
    ] {
        let scratch = Scratch::new(name);
        scratch.put(
            "project/henia.toml",
            "[harness.mine]\nprofile = \"custom\"\n[harness.mine.tools]\nread = \"read_file\"\n",
        );
        scratch.put(
            layer,
            "directives = \"xml\"\n\n[skill]\nfields = [\"name\", \"description\"]\n",
        );
        scratch.put(
            "project/.henia/skills/scope/SKILL.md",
            "---\nname: scope\ndescription: Scope.\n---\n# Scope\n\nUse `!read`.\n",
        );
        let output = scratch.run_as("mine", &scratch.project(), &["show", "scope"]);
        assert_eq!(
            stdout(&output),
            "# Scope\n\nUse `read_file`.\n",
            "{layer}: {}",
            stderr(&output)
        );
        assert_eq!(output.status.code(), Some(0), "{layer}");
    }
}

/// A skill with one broken link, linted with an empty `--config`.
#[test]
fn lint_json_and_exit_status() {
    let scratch = Scratch::new("lint-json-and-exit-status");
    scratch.put(
        "root/SKILL.md",
        "---\nname: example\ndescription: Example\n---\n\n[Guide](missing.txt)\n",
    );
    let config = scratch.put("henia.toml", "");
    let config = config.to_str().unwrap_or_else(|| panic!("a UTF-8 path"));
    let root = scratch.path("root");
    let root = root.to_str().unwrap_or_else(|| panic!("a UTF-8 path"));
    for (strict, code) in [(false, 0), (true, 1)] {
        let mut args = vec!["--config", config, "lint", root, "--format", "json"];
        if strict {
            args.push("--strict");
        }
        let output = scratch.run(&scratch.project(), &args);
        let found = records(&stdout(&output));
        assert_eq!(
            field(&found, "rule"),
            ["broken-link"],
            "strict={strict}: {found:?}"
        );
        assert_eq!(
            output.status.code(),
            Some(code),
            "strict={strict}: a warning fails only under --strict"
        );
    }
}

#[test]
fn lint_rules_from_config() {
    let scratch = Scratch::new("lint-rules-from-config");
    let path = scratch.put(
        "root/SKILL.md",
        "---\nname: example\ndescription: Example\n---\n\n:::instruction\nText.\n:::\n",
    );
    let config = scratch.put(
        "henia.toml",
        "[[lint.rules]]\nid = \"instruction-priority\"\nquery = '(directive :priority (not \"high\")) @d'\nmessage = \"Set priority\"\nseverity = \"error\"\n",
    );
    let output = scratch.run(
        &scratch.project(),
        &[
            "--config",
            config.to_str().unwrap_or_default(),
            "lint",
            path.to_str().unwrap_or_default(),
            "--format",
            "json",
        ],
    );
    let found = records(&stdout(&output));
    assert_eq!(field(&found, "rule"), ["instruction-priority"], "{found:?}");
    assert_eq!(field(&found, "line"), ["6"], "{found:?}");
    assert_eq!(
        output.status.code(),
        Some(1),
        "a custom error rule fails lint"
    );
}

#[test]
fn lint_similarity_config_and_json() {
    let scratch = Scratch::new("lint-similarity-config-and-json");
    let paragraph = "Inspect every changed function and report concrete failures with enough context to reproduce the problem.";
    scratch.put(
        "root/SKILL.md",
        "---\nname: similar\ndescription: Similar paragraphs\n---\n",
    );
    scratch.put("root/a.md", &format!("{paragraph}\n"));
    scratch.put(
        "root/b.md",
        &format!("{}\n", paragraph.replacen("every", "each", 1)),
    );
    let config = scratch.put(
        "henia.toml",
        "[lint.config.similar-content]\nsimilarity = 0.7\n",
    );
    let output = scratch.run(
        &scratch.project(),
        &[
            "--config",
            config.to_str().unwrap_or_default(),
            "lint",
            scratch.path("root").to_str().unwrap_or_default(),
            "--format",
            "json",
            "--strict",
        ],
    );
    let json = stdout(&output);
    let found = records(&json);
    assert_eq!(field(&found, "rule"), ["similar-content"], "{json}");
    assert_eq!(field(&found, "method"), ["jaccard"], "{json}");
    assert!(
        found[0]
            .get("similarity")
            .is_some_and(|score| score.parse::<f64>().is_ok()),
        "a similarity score: {json}"
    );
    assert!(
        json.contains("\"shared_phrases\": [\n      \"")
            && json.contains("\"related\": [\n      {"),
        "shared phrases and one related place: {json}"
    );
    assert_eq!(
        json.matches("\"path\":").count(),
        2,
        "one related place: {json}"
    );
    assert_eq!(
        output.status.code(),
        Some(1),
        "a strict similarity warning fails lint"
    );
}

#[test]
fn lint_semantic_config_and_json() {
    let scratch = Scratch::new("lint-semantic-config-and-json");
    scratch.put(
        "root/SKILL.md",
        "---\nname: semantic\ndescription: Semantic paragraphs\n---\n",
    );
    scratch.put("root/a.md", "Repair broken program.\n");
    scratch.put("root/b.md", "Fix faulty code.\n");
    let model = fs::canonicalize(MODEL).unwrap_or_else(|err| panic!("{MODEL}: {err}"));
    let model = model.to_str().unwrap_or_else(|| panic!("a UTF-8 path"));
    let config = scratch.put(
        "henia.toml",
        &format!("[lint.semantic]\nenabled=true\nmodel_path='{model}'\n[lint.config.semantic-content]\nmin-words=1\nthreshold=0.8\n"),
    );
    let output = scratch.run(
        &scratch.project(),
        &[
            "--config",
            config.to_str().unwrap_or_default(),
            "lint",
            scratch.path("root").to_str().unwrap_or_default(),
            "--format",
            "json",
            "--strict",
        ],
    );
    let json = stdout(&output);
    let found = records(&json);
    assert_eq!(field(&found, "rule"), ["semantic-content"], "{json}");
    assert_eq!(field(&found, "method"), ["cosine"], "{json}");
    assert_eq!(
        field(&found, "model"),
        [model],
        "the model as configured: {json}"
    );
    assert!(
        found[0]
            .get("similarity")
            .is_some_and(|score| score.parse::<f64>().is_ok()),
        "a similarity score: {json}"
    );
    assert_eq!(
        output.status.code(),
        Some(1),
        "a strict semantic warning fails lint"
    );
}

#[test]
fn lint_loads_dependency_modules() {
    let scratch = Scratch::new("lint-loads-dependency-modules");
    let project = scratch.project();
    let key = henia::library::project_key(&project).to_string();
    let store = scratch.data().join("henia/packages").join(key);
    scratch.put(
        "project/skills/own/SKILL.md",
        "---\nname: own\ndescription: Own skill for tests.\n---\n\n# Own\n\nTODO: finish.\n",
    );
    let dep = |relative: &str, text: &str| {
        let path = store.join(relative);
        fs::create_dir_all(path.parent().unwrap_or(&store))
            .unwrap_or_else(|err| panic!("{}: {err}", path.display()));
        fs::write(&path, text).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    };
    dep(
        "dep/skills/dep/SKILL.md",
        "---\nname: dep\ndescription: Dependency skill.\n---\n\n# Dep\n\nTODO: never linted here.\n",
    );
    dep(
        "dep/.henia/lint/todo.md",
        "## no-todo\n\n```hq\n(rule no-todo :message \"resolve the TODO\" (paragraph :matches /TODO/) @p)\n```\n",
    );
    let output = scratch.run(&project, &["lint", "skills", "--format", "json"]);
    let found = records(&stdout(&output));
    assert_eq!(
        field(&found, "rule"),
        ["no-todo"],
        "a dependency's module lints the project: {found:?}"
    );
    assert!(
        field(&found, "path")[0].ends_with("own/SKILL.md"),
        "only the project's skill is linted: {found:?}"
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
}

#[test]
fn lint_defaults_to_package_contents() {
    let scratch = Scratch::new("lint-defaults-to-package-contents");
    let project = scratch.project();
    scratch.put(
        "project/skills/own/SKILL.md",
        "---\nname: own\ndescription: Own skill for tests.\n---\n\n[broken](absent.txt)\n",
    );
    scratch.put("project/instructions/AGENTS.md", "[broken](absent.md)\n");
    scratch.put("project/docs/guide.md", "[broken](absent.md)\n");
    scratch.put(
        "project/henia.toml",
        "artifacts = [\"skills\"]\n[harness.claude.files]\n\"CLAUDE.md\" = { source = \"instructions/AGENTS.md\" }\n",
    );
    let output = scratch.run(&project, &["lint", "--format", "json"]);
    let found = records(&stdout(&output));
    let names: Vec<&str> = field(&found, "path")
        .into_iter()
        .map(|path| path.rsplit('/').next().unwrap_or(path))
        .collect();
    assert_eq!(
        names.join(" "),
        "AGENTS.md SKILL.md",
        "the package's skills and harness files, not its other documents: {found:?}"
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
}

#[test]
fn deprecated_reference_skips_plain_documents() {
    let scratch = Scratch::new("deprecated-reference-skips-plain-documents");
    let project = scratch.project();
    let skill = "---\nname: own\ndescription: Own skill for tests.\n---\n\nUse `$name`.\n";
    let reported = [
        ("project/skills/own/SKILL.md", skill),
        ("project/skills/own/reference/guide.md", "Use `$name`.\n"),
        ("project/extras/own/SKILL.md", skill),
        ("project/extras/own/reference/guide.md", "Use `$name`.\n"),
        (
            "project/commands/run.md",
            "---\ndescription: Run.\n---\n\nUse `$name`.\n",
        ),
        (
            "project/agents/helper.md",
            "---\nname: helper\ndescription: Help.\n---\n\nUse `$name`.\n",
        ),
        ("project/instructions/AGENTS.md", "Use `$name`.\n"),
        ("outside/skills/own/SKILL.md", skill),
        ("outside/skills/own/reference/guide.md", "Use `$name`.\n"),
    ];
    let plain = [
        ("project/guides/shell.md", "Quote `$name`.\n"),
        ("project/README.md", "Decorate with `@dataclass`.\n"),
        ("outside/notes.md", "Quote `$name`.\n"),
    ];
    scratch.put(
        "project/henia.toml",
        "[harness.claude.files]\n\"CLAUDE.md\" = { source = \"instructions/AGENTS.md\" }\n",
    );
    for (relative, text) in reported.iter().chain(&plain) {
        scratch.put(relative, text);
    }
    let deprecated = |named: &[&str]| -> BTreeSet<PathBuf> {
        let paths: Vec<String> = named
            .iter()
            .map(|relative| scratch.path(relative).display().to_string())
            .collect();
        let mut args = vec!["lint", "--format", "json"];
        args.extend(paths.iter().map(String::as_str));
        let output = scratch.run(&project, &args);
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        records(&stdout(&output))
            .iter()
            .filter(|record| record["rule"] == "deprecated-reference")
            .map(|record| project.join(&record["path"]))
            .collect()
    };
    let paths = |named: &[&str]| -> BTreeSet<PathBuf> {
        named
            .iter()
            .map(|relative| scratch.path(relative))
            .collect()
    };

    let artifacts = reported.map(|(relative, _)| relative);
    let mut all = artifacts.to_vec();
    all.extend(plain.map(|(relative, _)| relative));
    assert_eq!(
        deprecated(&all),
        paths(&artifacts),
        "artifacts, their files and harness files, no plain document"
    );
    let resources: Vec<&str> = artifacts
        .into_iter()
        .filter(|relative| relative.contains("/reference/"))
        .collect();
    assert_eq!(
        deprecated(&resources),
        paths(&resources),
        "a skill's files named without their SKILL.md"
    );
}

#[test]
fn lint_reports_slots_resolution_leaves_unprovided() {
    let scratch = Scratch::new("lint-reports-slots-resolution");
    let project = scratch.project();
    scratch.put(
        "project/skills/review/SKILL.md",
        "---\nname: review\ndescription: Review skill for tests.\nhenia:\n  slots:\n    review.lenses:\n---\n\n# Review\n\n:slot[review.lenses]\n",
    );
    scratch.put(
        "home/data/henia/packages/global/lenses/skills/go-lens/SKILL.md",
        "---\nname: go-lens\ndescription: A global provider.\nhenia:\n  provides:\n    review.lenses.go:\n---\n\n# Go lens\n",
    );
    let lint = || {
        let output = scratch.run(&project, &["lint", "skills", "--format", "json"]);
        let found = records(&stdout(&output));
        let rules: Vec<String> = found
            .iter()
            .map(|record| format!("{} {}", record["severity"], record["rule"]))
            .collect();
        (rules, output.status.code())
    };

    assert_eq!(
        lint(),
        (Vec::new(), Some(0)),
        "a global provider provides the slot"
    );

    scratch.put(
        "project/henia.toml",
        "[slots.\"review.lenses\"]\ndisable = [\"lenses:go-lens\"]\n",
    );
    assert_eq!(
        lint(),
        (vec!["warning unprovided-slot".to_owned()], Some(0)),
        "with the provider disabled: a warning that does not fail lint"
    );
}

/// The explicit-document half of henia-go's
/// `TestWalkLintsArtifactsAndSkillResources`: a path argument names a
/// document outside every artifact directory.
#[test]
fn walk_lints_artifacts_and_skill_resources() {
    let scratch = Scratch::new("walk-explicit-document");
    scratch.put(
        "root/skills/one/SKILL.md",
        "---\nname: one\ndescription: First skill\n---\n\n[broken](absent.md)\n",
    );
    scratch.put("root/commands/run.md", "[broken](absent.md)\n");
    let notes = scratch.put("root/docs/notes.md", "[broken](absent.md)\n");
    let output = scratch.run(
        &scratch.project(),
        &[
            "lint",
            notes.to_str().unwrap_or_default(),
            "--format",
            "json",
        ],
    );
    let found = records(&stdout(&output));
    assert_eq!(
        field(&found, "rule"),
        ["broken-link"],
        "explicit document: {found:?}"
    );
    assert!(
        field(&found, "path")[0].ends_with("docs/notes.md"),
        "{found:?}"
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
}

/// The missing-path case of henia-go's `TestConfigurationAndFailures`,
/// exiting 2 under AD-12.
#[test]
fn configuration_and_failures() {
    let scratch = Scratch::new("lint-missing-path");
    scratch.put("root/SKILL.md", "---\nname: one\n---\n\n:::broken\n");
    let missing = scratch.path("root/missing");
    let output = scratch.run(
        &scratch.project(),
        &["lint", missing.to_str().unwrap_or_default()],
    );
    assert_eq!(output.status.code(), Some(2), "a missing path is an error");
    assert_eq!(stdout(&output), "", "an error prints no findings");
    assert!(
        stderr(&output).starts_with("Error: ") && stderr(&output).contains("missing"),
        "the error names the path: {}",
        stderr(&output)
    );
}

/// `path` made unreadable to its owner.
fn unreadable(path: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(path, fs::Permissions::from_mode(0o000))
        .unwrap_or_else(|err| panic!("{}: {err}", path.display()));
}

/// A document lint collects but cannot read is a read error (AC-23).
#[test]
fn lint_unreadable_document_exits_2() {
    let scratch = Scratch::new("lint-unreadable-document");
    scratch.put(
        "root/SKILL.md",
        "---\nname: one\ndescription: One.\n---\n\n# One\n",
    );
    let guide = scratch.put("root/guide.md", "# Guide\n");
    unreadable(&guide);
    let root = scratch.path("root");
    let output = scratch.run(
        &scratch.project(),
        &["lint", root.to_str().unwrap_or_default()],
    );
    let err = stderr(&output);
    assert_eq!(output.status.code(), Some(2), "{err}");
    assert_eq!(stdout(&output), "", "an error prints no findings");
    assert!(
        err.starts_with(&format!("Error: {}: ", guide.display())),
        "the error names the path and its cause: {err}"
    );
}

/// A `--path` file the host cannot read, and a semantic query whose model
/// cannot be read, are read errors (AC-23).
#[test]
fn query_read_errors_exit_2() {
    let scratch = Scratch::new("query-read-errors");
    let dir = scratch.project();
    scratch.put("project/notes/a.md", "# Alpha\n");
    let locked = scratch.put("project/notes/b.md", "# Beta\n");
    unreadable(&locked);
    let output = scratch.run(
        &dir,
        &[
            "query",
            "(heading) @h",
            "--path",
            "notes/a.md",
            "--path",
            "notes/b.md",
        ],
    );
    let out = stdout(&output);
    assert!(
        out.contains("henia query: notes/b.md: ") && capture_lines(&out, "h").is_empty(),
        "the unreadable file is named on stdout and no rows print: {out}"
    );
    assert_eq!(output.status.code(), Some(2), "an unreadable --path file");

    for file in ["config.json", "tokenizer.json", "model.safetensors"] {
        let source = Path::new(MODEL).join(file);
        let copy = scratch.path(&format!("model/{file}"));
        fs::create_dir_all(scratch.path("model")).unwrap_or_else(|err| panic!("model: {err}"));
        fs::copy(&source, &copy).unwrap_or_else(|err| panic!("{}: {err}", source.display()));
        unreadable(&copy);
    }
    let model = scratch.path("model");
    let output = scratch.run(
        &dir,
        &[
            "query",
            "(paragraph :text ?a) @a (paragraph :text (similar ?a 0.5)) @b",
            "--path",
            "notes/a.md",
            "--model",
            model.to_str().unwrap_or_default(),
        ],
    );
    assert!(
        stdout(&output).starts_with("henia query: "),
        "{}",
        stdout(&output)
    );
    assert_eq!(output.status.code(), Some(2), "an unreadable model");
}

#[test]
fn show_templates_skill_bodies() {
    let scratch = Scratch::new("show-templates-skill-bodies");
    scratch.put(
        "project/.henia/skills/valued/SKILL.md",
        "---\nname: valued\ndescription: Valued.\nhenia:\n  variables:\n    x: Valued.\n---\n\n# Valued\n\nValue {{ x }} in `{{ x }}`.\n",
    );
    let project = scratch.project();
    let shown = scratch.run(&project, &["show", "valued"]);
    assert_eq!(shown.status.code(), Some(0), "{}", stderr(&shown));
    assert!(
        stdout(&shown).contains("Value Valued. in `{{ x }}`."),
        "show leaves the body untemplated:\n{}",
        stdout(&shown)
    );
    let queried = stdout(&scratch.run(&project, &["query", "(paragraph :matches /Value/)"]));
    assert!(
        queried.contains("Value Valued."),
        "the rendered query view leaves the body untemplated:\n{queried}"
    );
}

#[test]
fn lint_loads_profiles_a_dependency_offers() {
    let scratch = Scratch::new("lint-loads-profiles-a-dependency-offers");
    let project = scratch.project();
    let dep = format!(
        "home/data/henia/packages/{}/dep",
        henia::library::project_key(&project)
    );
    scratch.put(
        &format!("{dep}/henia.toml"),
        "[package]\nprofiles = ['terse']\n",
    );
    scratch.put(
        &format!("{dep}/.henia/harnesses/terse/transform.toml"),
        "fields = ['name', 'description']\n",
    );
    scratch.put(
        "project/skills/own/SKILL.md",
        "---\nname: own\ndescription: Own skill for tests.\n---\n\n# Own\n",
    );
    let run = |profile: &str| {
        scratch.put(
            "project/henia.toml",
            &format!("[harness.claude]\nprofile = \"{profile}\"\n"),
        );
        let built = scratch.run(&project, &["build", "--output", "out"]);
        let linted = scratch.run(&project, &["lint", "skills"]);
        (built, linted)
    };

    let (built, linted) = run("dep:terse");
    assert_eq!(built.status.code(), Some(0), "build: {}", stderr(&built));
    assert_eq!(
        linted.status.code(),
        Some(0),
        "lint misses the dependency's offered profile: {}{}",
        stdout(&linted),
        stderr(&linted)
    );

    let (built, linted) = run("terse");
    for (command, output) in [("build", built), ("lint", linted)] {
        assert!(
            matches!(output.status.code(), Some(1 | 2)),
            "{command} resolved an unqualified profile to the dependency's: {}{}",
            stdout(&output),
            stderr(&output)
        );
    }
}

fn package_tables_fixture(name: &str, dependency: bool) -> Scratch {
    let scratch = Scratch::new(name);
    let tropos = if dependency {
        format!(
            "home/data/henia/packages/{}/tropos",
            henia::library::project_key(&scratch.project())
        )
    } else {
        "home/data/henia/packages/global/tropos".to_owned()
    };
    scratch.put(
        &format!("{tropos}/henia.toml"),
        "[harness.pi.tools]\nread = \"tropos_read\"\n[harness.pi.variables]\nteam = \"tropos\"\n[shared]\nteam = \"shared\"\n",
    );
    scratch.put(
        &format!("{tropos}/skills/guide/SKILL.md"),
        "---\nname: guide\ndescription: Guide.\n---\n\n# Guide\n\nUse `!read`. Team: {% if team is defined %}{{ team }}{% else %}none{% endif %}.\n",
    );
    scratch.put(
        "project/henia.toml",
        "[harness.pi.tools]\nread = \"project_read\"\n",
    );
    scratch
}

#[test]
fn show_renders_package_skills_under_the_project_harness() {
    for (name, dependency) in [
        ("show-global-package-under-the-project-harness", false),
        ("show-dependency-under-the-project-harness", true),
    ] {
        let scratch = package_tables_fixture(name, dependency);
        let output = scratch.run_as("pi", &scratch.project(), &["show", "guide"]);
        assert_eq!(output.status.code(), Some(0), "{name}: {}", stderr(&output));
        assert_eq!(
            stdout(&output),
            "# Guide\n\nUse `project_read`. Team: none.\n",
            "{name}: the package's own pi table or [shared] reached show"
        );
    }
}

#[test]
fn preload_declares_package_preloads_under_the_project_harness() {
    let scratch = package_tables_fixture("preload-package-under-the-project-harness", false);
    let tropos = "home/data/henia/packages/global/tropos";
    scratch.put(
        &format!("{tropos}/skills/team/SKILL.md"),
        "---\nname: team\ndescription: Team.\n---\n\nTeam: :team-preload[]\n",
    );
    scratch.put(
        &format!("{tropos}/.henia/components/team-preload.md"),
        "---\nform: text\nbody:\n  kind: none\n---\n!`echo {% if team is defined %}{{ team }}{% else %}none{% endif %}`\n",
    );
    scratch.put(
        "project/henia.toml",
        "[harness.pi.tools]\nread = \"project_read\"\n[harness.pi.variables]\nteam = \"project\"\n",
    );
    let preload = |command: &str| {
        let output = scratch.run(
            &scratch.project(),
            &["preload", "--skill", "team", "--", command],
        );
        stdout(&output)
    };
    assert_eq!(
        (preload("echo project"), preload("echo tropos")),
        (
            "```text\n$ echo project\nproject\n```\n".to_owned(),
            "```text\n$ echo tropos\nhenia: blocked by henia/not-a-preload: team declares no such preload\n```\n"
                .to_owned()
        ),
        "the package's own variables declared its preload"
    );
}

#[test]
fn slots_join_package_slot_provides_only() {
    let scratch = Scratch::new("slots-join-package-slot-provides-only");
    scratch.put(
        "home/data/henia/packages/global/acme/skills/lazy/SKILL.md",
        "---\nname: lazy\ndescription: Lazy.\n---\n\n# Lazy\n",
    );
    scratch.put(
        "project/.henia/skills/review/SKILL.md",
        "---\nname: review\ndescription: Review.\nhenia:\n  slots:\n    review.lenses:\n---\n\n# Review\n\n:slot[review.lenses]\n",
    );
    for (table, want) in [
        (
            "[package.slots.\"review.lenses\"]",
            "review.lenses\tglobal\thenia show acme:lazy\n",
        ),
        ("[slots.\"review.lenses\"]", "review.lenses\tnone\t-\n"),
    ] {
        scratch.put(
            "home/data/henia/packages/global/acme/henia.toml",
            &format!("{table}\nprovide = [\"acme:lazy\"]\n"),
        );
        let output = scratch.run(&scratch.project(), &["slots", "review.lenses"]);
        assert_eq!(
            (stdout(&output).as_str(), output.status.code()),
            (want, Some(0)),
            "{table}: {}",
            stderr(&output)
        );
    }
}

#[test]
fn lint_checks_the_package_manifest() {
    let scratch = Scratch::new("lint-checks-the-package-manifest");
    let project = scratch.project();
    scratch.put(
        "project/skills/own/SKILL.md",
        "---\nname: own\ndescription: Own skill for tests.\n---\n\n# Own\n",
    );
    scratch.put("project/instructions/AGENTS.md", "# Agents\n");
    scratch.put(
        "project/.henia/harnesses/terse/transform.toml",
        "[skill]\nfields = [\"name\", \"description\"]\n",
    );
    scratch.put(
        "project/.henia/harnesses/configured/transform.toml",
        "[skill]\nfields = [\"name\", \"description\"]\n\n[config.files.main]\npath = \"settings.json\"\nformat = \"json\"\n",
    );
    let lint = |manifest: &str| {
        scratch.put("project/henia.toml", manifest);
        let output = scratch.run(&project, &["lint"]);
        (
            format!("{}{}", stdout(&output), stderr(&output)),
            output.status.code(),
        )
    };

    let (report, code) = lint(
        "[package]\nartifacts = [\"skills\"]\nprofiles = [\"terse\"]\nfiles = [\"instructions/AGENTS.md\", \"instructions/\"]\nlint = true\nrequires = []\n\n[package.slots.\"review.lenses\"]\nprovide = []\n",
    );
    assert_eq!(code, Some(0), "a valid manifest: {report}");

    for (manifest, named) in [
        (
            "[package]\nfiles = [\"instructions/missing.md\"]\n",
            "instructions/missing.md",
        ),
        ("[package]\nprofiles = [\"ghost\"]\n", "ghost"),
        ("[package]\nrequires = [\"absent\"]\n", "absent"),
        ("[package]\nprofiles = [\"configured\"]\n", "configured"),
    ] {
        let (report, code) = lint(manifest);
        assert!(
            matches!(code, Some(1 | 2)) && report.contains(named),
            "lint passed {manifest:?}: {code:?}\n{report}"
        );
    }
}

#[test]
fn vendor_root_yields_nothing() {
    let scratch = Scratch::new("vendor-root-yields-nothing");
    scratch.put(
        "vendor/skills/one/SKILL.md",
        "---\nname: one\ndescription: First skill\n---\n\n[broken](absent.md)\n",
    );
    let config = scratch.put("henia.toml", "");
    let config = config.to_str().unwrap_or_else(|| panic!("a UTF-8 path"));
    let vendor = scratch.path("vendor");
    let vendor = vendor.to_str().unwrap_or_else(|| panic!("a UTF-8 path"));
    let output = scratch.run(&scratch.project(), &["--config", config, "lint", vendor]);
    assert_eq!(
        (
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
            output.status.code(),
        ),
        (
            String::new(),
            "Error: no skills, commands, agents or skill resources found\n".to_owned(),
            Some(2),
        ),
        "lint of a vendor root"
    );
}
