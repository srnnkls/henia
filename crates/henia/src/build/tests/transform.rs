use std::path::Path;

use serde_json::json;

use super::{
    ArtifactId, INSTRUCTION, OutputOrigin, RelPath, TERM, body, built, declarations, document,
    file, frontmatter, harness, harness_config, library, output, parsed, projected, projected_text,
    skill, skill_id,
};
use crate::build::{RenderContext, build, expand_support};

fn command_frontmatter(table: &str, source: &str) -> serde_json::Value {
    let files = projected(
        &document("commands/code-test/COMMAND.md", source),
        &harness_config("t", &format!("artifacts = [\"commands\"]\n{table}")),
    );
    frontmatter(projected_text(&files, "commands/code-test/COMMAND.md"))
}

#[test]
fn apply_mappings() {
    assert_eq!(
        command_frontmatter(
            "[frontmatter.rename]\nallowed_tools = \"tools\"\nresources = \"files\"\n",
            "---\nname: code-test\nallowed_tools: [read, write]\nresources: [reference/]\n---\n# Code Test\n",
        ),
        json!({"name": "code-test", "tools": ["read", "write"], "files": ["reference/"]})
    );
}

#[test]
fn apply_mappings_empty() {
    assert_eq!(
        command_frontmatter("", "---\nname: test\nallowed_tools: [read]\n---\n# Test\n"),
        json!({"name": "test", "allowed_tools": ["read"]})
    );
}

#[test]
fn apply_value_mappings() {
    assert_eq!(
        command_frontmatter(
            "[frontmatter.values.model]\nopus = \"claude-opus-4-5-20251101\"\nhaiku = \"claude-3-5-haiku-latest\"\n",
            "---\nname: test-skill\nmodel: opus\n---\n# Test\n",
        ),
        json!({"name": "test-skill", "model": "claude-opus-4-5-20251101"})
    );
}

#[test]
fn apply_value_mappings_unmapped_value() {
    assert_eq!(
        command_frontmatter(
            "[frontmatter.values.model]\nopus = \"claude-opus-4-5-20251101\"\n",
            "---\nname: test-skill\nmodel: sonnet\n---\n# Test\n",
        ),
        json!({"name": "test-skill", "model": "sonnet"})
    );
}

#[test]
fn apply_value_mappings_nil() {
    assert_eq!(
        command_frontmatter("", "---\nname: test-skill\nmodel: opus\n---\n# Test\n"),
        json!({"name": "test-skill", "model": "opus"})
    );
}

#[test]
fn transform_artifact() {
    let builds = built(
        &harness(
            "t",
            "",
            &[
                ("variables", "model_strong = \"opus\"\n"),
                ("frontmatter.rename", "allowed_tools = \"tools\"\n"),
            ],
        ),
        &[skill(
            "code-test",
            "model: \"{{ model_strong }}\"\nallowed_tools: [read]\n",
            "Use the strong model.\n",
        )],
        &[],
    );
    let main = super::emitted(&builds, "t", "skills/code-test/SKILL.md");
    assert_eq!(
        frontmatter(main),
        json!({"name": "code-test", "description": "The code-test skill.", "model": "opus", "tools": ["read"]})
    );
    assert_eq!(body(main), "Use the strong model.\n");
}

#[test]
fn transform_preserves_metadata() {
    let builds = built(
        &harness("t", "", &[]),
        &[
            skill("test", "", "Content\n"),
            file("skills/test/ref/guide.md", "# Guide\n"),
        ],
        &[],
    );
    let id = ArtifactId::Skill(skill_id("test"));
    assert_eq!(
        output(&builds, "t", "skills/test/SKILL.md").origin,
        OutputOrigin::Main(id.clone())
    );
    let resource = output(&builds, "t", "skills/test/ref/guide.md");
    assert_eq!(
        resource.origin,
        OutputOrigin::Resource(id, parsed::<RelPath>("ref/guide.md"))
    );
    assert_eq!(
        super::copied_from(&builds, "t", "skills/test/ref/guide.md"),
        Path::new("skills/test/ref/guide.md")
    );
}

/// The body `t` renders for `test-skill`, with `code-test` and `review` in
/// the library.
fn rendered_body(tables: &[(&str, &str)], source: &str) -> String {
    let builds = built(
        &harness("t", "", tables),
        &[
            skill("test-skill", "", source),
            skill("code-test", "", "# Code Test\n"),
            skill("review", "", "# Review\n"),
        ],
        &[],
    );
    body(super::emitted(&builds, "t", "skills/test-skill/SKILL.md")).to_owned()
}

#[test]
fn transform_references_in_body() {
    assert_eq!(
        rendered_body(
            &[(
                "references",
                "skill = \"/{{ name }}\"\ncommand = \"/{{ name }}\"\n"
            )],
            "Use `$code-test` for TDD.\nRun `/commit` when done.\n",
        ),
        "Use `/code-test` for TDD.\nRun `/commit` when done.\n"
    );
}

#[test]
fn transform_tool_references() {
    assert_eq!(
        rendered_body(
            &[("tools", "bash = \"Bash\"\nread = \"Read\"\n")],
            "Use `!bash` for shell commands and `!read` to view files.\n",
        ),
        "Use `Bash` for shell commands and `Read` to view files.\n"
    );
}

#[test]
fn transform_mixed_references() {
    assert_eq!(
        rendered_body(
            &[
                ("references", "skill = \"/{{ name }}\"\n"),
                ("tools", "bash = \"Bash\"\n"),
            ],
            "Use `$code-test` and `!bash` for development.\n",
        ),
        "Use `/code-test` and `Bash` for development.\n"
    );
}

#[test]
fn transform_reference_with_template() {
    assert_eq!(
        rendered_body(
            &[("references", "agent = \"**{{ name }}** (agent)\"\n")],
            "Reference `@my-agent` to delegate work.\n",
        ),
        "Reference **my-agent** (agent) to delegate work.\n"
    );
}

#[test]
fn transform_unmapped_reference_passes_through() {
    assert_eq!(
        rendered_body(&[], "Use `$code-test` skill.\n"),
        "Use `$code-test` skill.\n"
    );
}

#[test]
fn transform_with_value_mappings() {
    let builds = built(
        &harness(
            "t",
            "",
            &[(
                "frontmatter.values.model",
                "opus = \"claude-opus-4-5-20251101\"\n",
            )],
        ),
        &[skill("test-skill", "model: opus\n", "Content\n")],
        &[],
    );
    assert_eq!(
        frontmatter(super::emitted(&builds, "t", "skills/test-skill/SKILL.md"))["model"],
        "claude-opus-4-5-20251101"
    );
}

#[test]
fn transform_key_then_value_mapping() {
    let builds = built(
        &harness(
            "t",
            "",
            &[
                ("frontmatter.rename", "allowed_tools = \"tools\"\n"),
                ("frontmatter.values.tools", "bash = \"Bash\"\n"),
            ],
        ),
        &[skill("test-skill", "allowed_tools: bash\n", "Content\n")],
        &[],
    );
    let fields = frontmatter(super::emitted(&builds, "t", "skills/test-skill/SKILL.md"));
    assert_eq!(fields.get("allowed_tools"), None, "{fields}");
    assert_eq!(fields["tools"], "Bash", "{fields}");
}

#[test]
fn nested_frontmatter_templates() {
    let tools = ("tools", "read = \"Read\"\n");
    let builds = built(
        &format!(
            "{}{}",
            harness(
                "with",
                "directives = \"xml\"\n",
                &[("variables", "audience = \"reviewer\"\n"), tools]
            ),
            harness("without", "directives = \"xml\"\n", &[tools]),
        ),
        &[skill(
            "review",
            "metadata:\n  audience: \"{{ audience }}\"\nhenia:\n  variables:\n    audience: author\n",
            ":::instruction{audience=reviewer}\n- correctness\n- coverage\nUse `!read`.\n:::\n",
        )],
        &[("instruction", INSTRUCTION)],
    );
    let main = super::emitted(&builds, "with", "skills/review/SKILL.md");
    assert_eq!(
        body(main),
        "<instruction audience=\"reviewer\">\n- correctness\n- coverage\nUse `Read`.\n</instruction>\n"
    );
    assert_eq!(frontmatter(main)["metadata"]["audience"], "reviewer");
    assert_eq!(
        frontmatter(super::emitted(&builds, "without", "skills/review/SKILL.md"))["metadata"]["audience"],
        "author",
        "henia.variables fill a name the harness leaves unset"
    );
}

#[test]
fn markup_pipeline() {
    let tables = [
        ("variables", "priority = \"high\"\n"),
        ("tools", "read = \"Read\"\n"),
        ("references", "skill = \"/{{ name }}\"\n"),
    ];
    let builds = built(
        &format!(
            "{}{}",
            harness("xml", "directives = \"xml\"\n", &tables),
            harness("keep", "directives = \"keep\"\n", &tables),
        ),
        &[
            skill(
                "pipeline",
                "priority: \"{{ priority }}\"\n",
                ":::instruction{priority=high}\n- one\n- two\nUse `!read` and `$review`.\n:::\n",
            ),
            skill("review", "", "# Review\n"),
        ],
        &[("instruction", INSTRUCTION)],
    );
    let main = super::emitted(&builds, "xml", "skills/pipeline/SKILL.md");
    assert_eq!(
        body(main),
        "<instruction priority=\"high\">\n- one\n- two\nUse `Read` and `/review`.\n</instruction>\n"
    );
    assert_eq!(frontmatter(main)["priority"], "high");
    let kept = body(super::emitted(&builds, "keep", "skills/pipeline/SKILL.md"));
    assert!(
        kept.starts_with(":::instruction{priority=\"high\"}"),
        "{kept}"
    );
}

#[test]
fn unknown_format() {
    let library = library(&[skill("a", "", "ordinary markdown\n")]);
    let layer = crate::config::Layer::parse(
        crate::config::LayerOrigin::Project(super::PROJECT_CONFIG.into()),
        "[harness.t]\ndirectives = \"html\"\n",
    );
    let rejection = match layer
        .map(|layer| crate::config::merge(&[layer], &super::env(), &super::Extensions::embedded()))
    {
        Err(problems) | Ok(Err(problems)) => problems
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n"),
        Ok(Ok(config)) => {
            match build(
                &library,
                &config,
                &crate::profile::ProfileLayers::default(),
                &declarations(&[]),
                RenderContext::Build,
            ) {
                Ok(_) => panic!("built with the directive format html"),
                Err(error) => error.to_string(),
            }
        }
    };
    assert!(rejection.contains("html"), "{rejection}");
}

#[test]
fn references_after_code_blocks() {
    let prefix = "```bash\nprintf '`$review`'\n```\n\n";
    let suffix = "\n~~~md\n`$review`\n~~~\n\n    `$review`\n\nAfter `$review`.\n\nLiteral `` `$review` `` and \\`$review\\`.\n";
    let tables = [
        ("references", "skill = \"/skill:{{ name }}\"\n"),
        ("tools", "read = \"read_file\"\n"),
    ];
    let builds = built(
        &format!(
            "{}{}",
            harness("xml", "directives = \"xml\"\n", &tables),
            harness("keep", "directives = \"keep\"\n", &tables),
        ),
        &[
            skill(
                "code",
                "",
                &format!("{prefix}:::instruction\nUse `$review` with `!read`.\n:::\n{suffix}"),
            ),
            skill("review", "", "# Review\n"),
        ],
        &[("instruction", INSTRUCTION)],
    );
    let after = suffix.replace("After `$review`.", "After `/skill:review`.");
    for (harness, instruction) in [
        (
            "xml",
            "<instruction>\nUse `/skill:review` with `read_file`.\n</instruction>\n",
        ),
        (
            "keep",
            ":::instruction\nUse `/skill:review` with `read_file`.\n:::\n",
        ),
    ] {
        assert_eq!(
            body(super::emitted(&builds, harness, "skills/code/SKILL.md")),
            format!("{prefix}{instruction}{after}"),
            "{harness}"
        );
    }
}

#[test]
fn render_document() {
    let source = "# Skill\n\n:::head\n## Routes\n\nSee [review](reference/review.md), [up](#routes) and :term[TTL]{abbr=\"time to live\"}.\n\n:::instruction{priority=high}\nUse `$review` with `!read`.\n:::\n:::\n\n## Detail\n\nMore in [the protocol](../dispatch/protocol.md), `$review` and [site](https://example.test/x).\n\n```md\n:::head\n[x](reference/x.md) `$review`\n:::\n```\n";
    let tables = [
        ("references", "skill = \"/skill:{{ name }}\"\n"),
        ("tools", "read = \"read_file\"\n"),
    ];
    let builds = built(
        &format!(
            "{}{}{}{}",
            harness("xml", "directives = \"xml\"\n", &tables),
            harness("keep", "directives = \"keep\"\n", &tables),
            harness(
                "markdown",
                "directives = \"markdown\"\n",
                &[tables[0], tables[1], ("skills", "hybrid = [\"scope\"]\n")]
            ),
            harness(
                "native",
                "profile = \"claude\"\n",
                &[("skills", "hybrid = [\"scope\"]\n")]
            ),
        ),
        &[
            skill("scope", "", source),
            skill("review", "", "# Review\n"),
            file("skills/scope/reference/review.md", "# Review notes\n"),
        ],
        &[("instruction", INSTRUCTION), ("term", TERM)],
    );
    assert_eq!(
        body(super::emitted(&builds, "markdown", "skills/scope/SKILL.md")),
        "## Routes\n\nSee review (`henia show scope.reference.review`), up (`henia show 'scope#routes'`) and **term abbr=\"time to live\":** TTL.\n\n**instruction priority=\"high\"**\nUse `henia show review` with `read_file`.\n\nrun first: `henia show scope --toc`\n\nrun first: `henia context scope`\n",
        "a hybrid skill renders its head with library links and its listings"
    );
    let native = super::emitted(&builds, "native", "skills/scope/SKILL.md");
    assert_eq!(body(native), "!`henia show scope --head`\n");
    assert_eq!(frontmatter(native)["allowed-tools"], "Bash(henia show *)");
    for (harness, kept) in [("xml", true), ("markdown", false), ("native", false)] {
        assert_eq!(
            super::harness_build(&builds, harness)
                .files
                .contains_key(&parsed::<RelPath>("skills/scope/reference/review.md")),
            kept,
            "{harness}: a hybrid head leaves its resources to henia show"
        );
    }
    let detail = "## Detail\n\nMore in [the protocol](../dispatch/protocol.md), `/skill:review` and [site](https://example.test/x).\n\n```md\n:::head\n[x](reference/x.md) `$review`\n:::\n```\n";
    for (harness, routes) in [
        (
            "xml",
            "See [review](reference/review.md), [up](#routes) and <term abbr=\"time to live\">TTL</term>.\n\n<instruction priority=\"high\">\nUse `/skill:review` with `read_file`.\n</instruction>\n",
        ),
        (
            "keep",
            "See [review](reference/review.md), [up](#routes) and :term[TTL]{abbr=\"time to live\"}.\n\n:::instruction{priority=\"high\"}\nUse `/skill:review` with `read_file`.\n:::\n",
        ),
    ] {
        assert_eq!(
            body(super::emitted(&builds, harness, "skills/scope/SKILL.md")),
            format!("# Skill\n\n## Routes\n\n{routes}\n{detail}"),
            "{harness}"
        );
    }
}

#[test]
fn render_links() {
    let source = "See [reference/review.md](reference/review.md), [the protocol](../dispatch/protocol.md), [`worktree`](../git/reference/worktree.md#steps), [slots](../git/SKILL.md#slots), [up](#routes), [site](https://example.test/x), ![img](reference/a.png) and `[code](reference/x.md)`.\n";
    let builds = built(
        &format!(
            "{}{}",
            harness("t", "", &[("skills", "dynamic = [\"dispatch\"]\n")]),
            harness(
                "head",
                "",
                &[("skills", "hybrid = [\"links\"]\nstatic = [\"dispatch\"]\n")]
            ),
        ),
        &[
            skill("scope", "", source),
            skill(
                "links",
                "",
                &format!("# Links\n\n:::head\n## Routes\n\n{source}:::\n"),
            ),
            skill("dispatch", "", "# Dispatch\n"),
            file("skills/dispatch/protocol.md", "# Protocol\n"),
        ],
        &[],
    );
    assert_eq!(
        body(super::emitted(&builds, "head", "skills/links/SKILL.md")),
        "## Routes\n\nSee `henia show links.reference.review`, the protocol (`henia show dispatch.protocol`), `worktree` (`henia show 'git.reference.worktree#steps'`), slots (`henia show 'git#slots'`), up (`henia show 'links#routes'`), [site](https://example.test/x), ![img](reference/a.png) and `[code](reference/x.md)`.\n\nrun first: `henia show links --toc`\n\nrun first: `henia context links`\n",
        "a hybrid head renders every relative link as its library address"
    );
    assert_eq!(
        body(super::emitted(&builds, "t", "skills/scope/SKILL.md")),
        "See [reference/review.md](reference/review.md), the protocol (`henia show dispatch.protocol`), [`worktree`](../git/reference/worktree.md#steps), [slots](../git/SKILL.md#slots), [up](#routes), [site](https://example.test/x), ![img](reference/a.png) and `[code](reference/x.md)`.\n",
        "a link into a served skill renders as its henia show command"
    );
}

#[test]
fn transform_related_forms() {
    let source = "# Skill\n\nSee :related[git] first.\n\n:::related\n- `git`: version control\n- `pr`: review threads\n:::\n";
    let builds = built(
        &format!(
            "{}{}{}",
            harness("keep", "profile = \"claude\"\ndirectives = \"keep\"\n", &[]),
            harness(
                "markdown",
                "profile = \"claude\"\ndirectives = \"markdown\"\n",
                &[]
            ),
            harness("xml", "profile = \"claude\"\ndirectives = \"xml\"\n", &[]),
        ),
        &[skill("code", "", source)],
        &[],
    );
    let section =
        regex::Regex::new("(?m)^## Related\n+- `git`: version control\n- `pr`: review threads\n")
            .unwrap_or_else(|error| panic!("{error}"));
    for harness in ["keep", "markdown", "xml"] {
        let rendered = body(super::emitted(&builds, harness, "skills/code/SKILL.md"));
        assert!(
            rendered.contains("See !`henia context git` first."),
            "{harness}: text :related not expanded:\n{rendered}"
        );
        assert!(
            section.is_match(rendered),
            "{harness}: container :::related lacks its Related heading and list:\n{rendered}"
        );
        assert!(
            !rendered.contains(":::") && !rendered.contains("<related"),
            "{harness}: :::related left directive syntax:\n{rendered}"
        );
    }
}

#[test]
fn transform_listings_byte_identical() {
    let source = "# Route\n\n:slot[code.style code.check]\n\nUse :slot[code.check]{.inline} now.\n\nSections:\n\n:contents[]\n\nChecks: :contents[checks]\n\nRelated:\n\n:related[]\n\n- see :related[git]\n\nLiteral `:related[git]` stays.\n";
    let builds = built(
        &harness("t", "profile = \"claude\"\ndirectives = \"keep\"\n", &[]),
        &[skill("route", "", source)],
        &[],
    );
    assert_eq!(
        body(super::emitted(&builds, "t", "skills/route/SKILL.md")),
        "# Route\n\n!`henia slots --markdown code.style code.check`\n\nUse !`henia slots --inline code.check` now.\n\nSections:\n\n!`henia show route --toc`\n\nChecks: !`henia show checks --toc`\n\nRelated:\n\n!`henia context route`\n\n- see !`henia context git`\n\nLiteral `:related[git]` stays.\n"
    );
}

#[test]
fn expand_file_lists_named_skills_only() {
    let body =
        "Style: :slot[code.style]{.inline}\n\n:contents[git]\n\n:related[git]\n\n:contents[]\n";
    assert_eq!(
        String::from_utf8_lossy(&expand_support(
            Path::new("AGENTS.md"),
            body.as_bytes(),
            &[],
            &harness_config("t", ""),
            &library(&[])
        )),
        "Style: !`henia slots --inline code.style`\n\n!`henia show git --toc`\n\n!`henia context git`\n\n:contents[]\n"
    );
}
