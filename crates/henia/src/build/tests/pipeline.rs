use serde_json::json;

use super::{
    body, compiled, document, frontmatter, harness_config, library, projected, projected_text,
    skill,
};

#[test]
fn transformer_profiles() {
    let harness = harness_config(
        "claude",
        "profile = \"claude\"\nartifacts = [\"skills\", \"commands\", \"agents\"]\n[tools]\nread = \"Read\"\n",
    );
    let library = library(&[skill("example", "tools: [read]\n", "# Example\n")]);
    let files = projected(&compiled(&library, "example", &harness), &harness);
    let fields = frontmatter(projected_text(&files, "skills/example/SKILL.md"));
    assert_eq!(
        fields["allowed-tools"], "Read",
        "the skill compiles through claude: {fields}"
    );
    assert_eq!(fields.get("tools"), None, "{fields}");

    for (path, name) in [
        ("agents/reviewer/AGENT.md", "reviewer"),
        ("commands/reviewer/COMMAND.md", "reviewer"),
    ] {
        let source = format!(
            "---\nname: {name}\ndescription: Reviews.\ntools: [read]\n---\n:::note\nCheck.\n:::\n"
        );
        let files = projected(&document(path, &source), &harness);
        let main = projected_text(&files, path);
        assert_eq!(
            frontmatter(main),
            json!({"name": name, "description": "Reviews.", "tools": ["read"]}),
            "{path} keeps its frontmatter without a profile section"
        );
        assert_eq!(
            body(main),
            "<note>\nCheck.\n</note>\n",
            "{path} takes the profile's xml directives"
        );
    }
}
