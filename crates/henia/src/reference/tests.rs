use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use satz::Frontend as _;
use satz::{Position, Tree};

use super::{
    DocAddress, RefForm, RefKindTag, RefTarget, Reference, Resolution, ResolutionRecord, annotate,
    markdown, recognize, resolve,
};
use crate::artifact::Source;
use crate::component::{DocId, Includes};
use crate::config::ArtifactKinds;
use crate::library::{Library, Package, PackageSettings, SkillId, Tier, open};
use crate::name::Anchor;
use crate::profile::{HarnessConfig, ProfileLayers};

const FILE: &str = "/pkg/skills/demo/SKILL.md";

fn tree(body: &str) -> Tree {
    markdown().parse(&std::sync::Arc::new(satz::tree::Source::new(FILE, body)))
}

fn refs(body: &str) -> Vec<Reference> {
    recognize(&tree(body))
}

fn span(origin: &satz::Origin) -> std::ops::Range<usize> {
    origin
        .position()
        .map_or_else(|| panic!("{origin} has no position"), Position::span)
}

fn target(reference: &Reference) -> String {
    match reference.target() {
        RefTarget::Skill(address) => format!("skill:{address}"),
        RefTarget::Command(name) => format!("command:{name}"),
        RefTarget::Agent(name) => format!("agent:{name}"),
        RefTarget::Tool(name) => format!("tool:{name}"),
        RefTarget::File { path, anchor } => match anchor {
            Some(anchor) => format!("file:{path}#{anchor}"),
            None => format!("file:{path}"),
        },
    }
}

/// Each reference's target, form and the source text its origin spans.
fn described(body: &str) -> Vec<(String, RefForm, String)> {
    refs(body)
        .iter()
        .map(|reference| {
            (
                target(reference),
                reference.form(),
                body[span(reference.origin())].to_owned(),
            )
        })
        .collect()
}

fn deprecated(target: &str, raw: &str) -> (String, RefForm, String) {
    (target.to_owned(), RefForm::Deprecated, format!("`{raw}`"))
}

fn targets(body: &str) -> Vec<String> {
    refs(body).iter().map(target).collect()
}

#[test]
fn parse_address() {
    for (text, want) in [
        ("git", "skill:git"),
        ("$git#commits", "skill:git#commits"),
        ("skill:git#commits", "skill:git#commits"),
        (
            "tropos:git/reference/x.md#a",
            "skill:tropos:git/reference/x.md#a",
        ),
        ("git.reference.worktree", "skill:git.reference.worktree"),
        ("@reviewer#output", "agent:reviewer#output"),
        ("agent:reviewer", "agent:reviewer"),
        ("@tropos:reviewer", "agent:tropos:reviewer"),
        ("agent:tropos:reviewer", "agent:tropos:reviewer"),
        ("/plan#steps", "command:plan#steps"),
        ("tropos.io:git.reference", "skill:tropos.io:git.reference"),
    ] {
        let got = text
            .parse::<DocAddress>()
            .unwrap_or_else(|error| panic!("{text}: {error}"));
        assert_eq!(got.to_string(), want, "{text}");
    }
    for text in ["!bash", "#notes.md", "", "Git", "a:b:c:d", "@reviewer/x.md"] {
        assert!(
            text.parse::<DocAddress>().is_err(),
            "{text:?} parses as an address"
        );
    }
}

#[test]
fn parse_returns_empty_for_no_references() {
    assert_eq!(described("plain text with no references"), []);
}

#[test]
fn parse_skill_reference() {
    assert_eq!(
        described("Use `$my-skill` for this"),
        [deprecated("skill:my-skill", "$my-skill")]
    );
}

#[test]
fn parse_command_reference() {
    assert_eq!(
        described("Run `/deploy` now"),
        [deprecated("command:deploy", "/deploy")]
    );
}

#[test]
fn parse_agent_reference() {
    assert_eq!(
        described("Ask `@reviewer` for feedback"),
        [deprecated("agent:reviewer", "@reviewer")]
    );
}

#[test]
fn parse_file_reference() {
    assert_eq!(
        described("See `#config.yaml` for details"),
        [deprecated("file:config.yaml", "#config.yaml")]
    );
}

#[test]
fn parse_tool_reference() {
    assert_eq!(
        described("Use `!grep` to search"),
        [deprecated("tool:grep", "!grep")]
    );
}

#[test]
fn parse_ignores_references_outside_backticks() {
    for body in [
        "Use $my-skill directly",
        "Run /deploy now",
        "Ask @reviewer for help",
        "See #config.yaml",
        "Use !grep to search",
    ] {
        assert_eq!(described(body), [], "{body:?}");
    }
}

#[test]
fn parse_ignores_variables_and_paths() {
    for body in [
        "`$ARGUMENTS`",
        "`$HOME`",
        "`/etc/nixos/idle-suspend.nix`",
        "`/usr/local/bin/wake-nix`",
        "`@Team/member`",
    ] {
        assert_eq!(described(body), [], "{body:?}");
    }
}

#[test]
fn parse_multiple_references() {
    assert_eq!(
        targets("Use `$skill-a` and `$skill-b` together with `/command`"),
        ["skill:skill-a", "skill:skill-b", "command:command"]
    );
}

#[test]
fn parse_mixed_content() {
    assert_eq!(
        targets("Start with `$setup`, outside $ignore this, then `/run` and @skip-this too"),
        ["skill:setup", "command:run"]
    );
}

#[test]
fn parse_reference_with_dashes() {
    assert_eq!(
        targets("`$my-complex-skill-name`"),
        ["skill:my-complex-skill-name"]
    );
}

#[test]
fn parse_reference_with_underscores() {
    assert_eq!(targets("`$my_skill_name`"), ["skill:my_skill_name"]);
}

#[test]
fn parse_reference_with_numbers() {
    assert_eq!(targets("`$skill123`"), ["skill:skill123"]);
}

#[test]
fn parse_malformed_reference_empty_sigil() {
    assert_eq!(described("Use `$` here"), []);
}

#[test]
fn parse_malformed_reference_sigil_with_space() {
    assert_eq!(described("Use `$ skill` here"), []);
}

#[test]
fn parse_backtick_with_non_reference() {
    assert_eq!(described("Regular `code block` here"), []);
}

#[test]
fn parse_all_sigil_types() {
    assert_eq!(
        targets("`$skill` `/command` `@agent` `#file.md` `!tool`"),
        [
            "skill:skill",
            "command:command",
            "agent:agent",
            "file:file.md",
            "tool:tool"
        ]
    );
}

#[test]
fn parse_nested_backticks() {
    assert_eq!(
        described("Use `$skill` in ``code`` blocks"),
        [deprecated("skill:skill", "$skill")]
    );
}

#[test]
fn parse_file_reference_with_path() {
    assert_eq!(
        targets("See `#internal/config/config.go` for details"),
        ["file:internal/config/config.go"]
    );
}

#[test]
fn parse_command_with_subcommand() {
    assert_eq!(
        targets("Run `/config.edit` to modify"),
        ["command:config.edit"]
    );
}

#[test]
fn reference_type_string() {
    for (tag, want) in [
        (RefKindTag::Skill, "skill"),
        (RefKindTag::Command, "command"),
        (RefKindTag::Agent, "agent"),
        (RefKindTag::File, "file"),
        (RefKindTag::Tool, "tool"),
    ] {
        assert_eq!(tag.to_string(), want);
    }
}

#[test]
fn parse_hash_needs_a_path() {
    assert_eq!(
        targets("Issue `#172`, PR `#N`, file `#notes.md`, dir `#reference/guide`"),
        ["file:notes.md", "file:reference/guide"]
    );
}

#[test]
fn parse_table_cell_bounds_code_spans() {
    let body = "| a | b |\n|---|---|\n| x `y | z |\n| `/cmd` | w |\n";

    assert_eq!(
        described(body),
        [deprecated("command:cmd", "/cmd")],
        "a stray backtick in one cell must not pair across rows"
    );
}

#[test]
fn recognize_leaves_html_blocks_raw() {
    assert_eq!(
        targets("<details>\nUse `$inside`.\n</details>\n\nUse `$outside`.\n"),
        ["skill:outside"]
    );
}

/// The kind, attributes and text of the one directive node of `body`.
fn directive(body: &str) -> (String, Vec<(String, String)>, String) {
    let tree = tree(body);
    let found: Vec<_> = tree
        .root()
        .descendants()
        .filter(|node| node.node().kind == "directive")
        .map(|node| {
            let node = node.node();
            (
                node.kind.clone(),
                node.attrs
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect(),
                node.text.clone(),
            )
        })
        .collect();
    match <[_; 1]>::try_from(found) {
        Ok([one]) => one,
        Err(found) => panic!("{body:?} has directives {found:?}"),
    }
}

fn directive_count(body: &str) -> usize {
    tree(body)
        .root()
        .descendants()
        .filter(|node| node.node().kind == "directive")
        .count()
}

#[test]
fn sugar_yields_the_long_form_directive_node() {
    for (sugar, long, name) in [
        ("See :$git now.", "See :skill[git] now.", "skill"),
        (
            "See :$git#commits now.",
            "See :skill[git]{anchor=commits} now.",
            "skill",
        ),
        ("See :/deploy now.", "See :command[deploy] now.", "command"),
        ("See :@reviewer now.", "See :agent[reviewer] now.", "agent"),
        ("See :!Bash now.", "See :tool[Bash] now.", "tool"),
        (
            "See :#reference/guide.md now.",
            "See :file[reference/guide.md] now.",
            "file",
        ),
    ] {
        let (kind, attrs, text) = directive(sugar);
        let (long_kind, long_attrs, _) = directive(long);
        assert_eq!((&kind, &attrs), (&long_kind, &long_attrs), "{sugar:?}");
        assert!(
            attrs.contains(&("name".to_owned(), name.to_owned())),
            "{sugar:?} names {name}: {attrs:?}"
        );
        assert!(
            attrs.iter().any(|(key, _)| key == "label"),
            "{sugar:?} carries a label: {attrs:?}"
        );
        let token = sugar
            .strip_prefix("See ")
            .and_then(|rest| rest.strip_suffix(" now."))
            .unwrap_or_else(|| panic!("{sugar:?} frames one token"));
        assert_eq!(text, token, "{sugar:?} spans its own bytes");
    }
}

#[test]
fn sugar_triggers_outside_code_and_escapes() {
    assert_eq!(directive_count("*:$git*"), 1, "sugar inside emphasis");
    assert_eq!(directive_count("(:$git)"), 1, "sugar after a parenthesis");
    for body in ["costs :$5", "(:$5)", ":$5"] {
        assert_eq!(directive_count(body), 1, "{body:?}");
    }
    for body in [
        "https://x.io/a",
        "`:$git`",
        "\\:$git",
        "ratio:$5",
        "env:$HOME",
    ] {
        assert_eq!(directive_count(body), 0, "{body:?}");
    }
}

#[test]
fn sugar_name_and_anchor_end_before_trailing_punctuation() {
    for (body, sugar, label, anchor) in [
        (
            "See :$loqui.languages.go.",
            ":$loqui.languages.go",
            "loqui.languages.go",
            None,
        ),
        (
            "See :$git#commits.",
            ":$git#commits",
            "git",
            Some("commits"),
        ),
        (
            "See :#src/__init__.py, then",
            ":#src/__init__.py",
            "src/__init__.py",
            None,
        ),
    ] {
        let [reference] = <[_; 1]>::try_from(refs(body))
            .unwrap_or_else(|found| panic!("{body:?} has references {found:?}"));
        assert_eq!(&body[span(reference.origin())], sugar, "{body:?} span");
        assert_eq!(reference.label().as_bytes(), label.as_bytes(), "{body:?}");
        let got_anchor = match reference.target() {
            RefTarget::Skill(address) => address
                .to_string()
                .split_once('#')
                .map(|(_, a)| a.to_owned()),
            _ => None,
        };
        assert_eq!(got_anchor.as_deref(), anchor, "{body:?} anchor");
    }
}

#[test]
fn recognize_reads_directives_sugar_and_deprecated_spans() {
    let body = "Use :skill[git]{anchor=commits}, :$tropos:loqui, :/deploy, \
                :agent[reviewer], :!Bash, :#docs/guide.md and `$old`.";

    let got: Vec<_> = refs(body)
        .iter()
        .map(|reference| {
            (
                target(reference),
                reference.form(),
                String::from_utf8_lossy(reference.label().as_bytes()).into_owned(),
                body[span(reference.origin())].to_owned(),
            )
        })
        .collect();

    let row = |target: &str, form, label: &str, source: &str| {
        (target.to_owned(), form, label.to_owned(), source.to_owned())
    };
    assert_eq!(
        got,
        [
            row(
                "skill:git#commits",
                RefForm::Directive,
                "git",
                ":skill[git]{anchor=commits}"
            ),
            row(
                "skill:tropos:loqui",
                RefForm::Sugar,
                "tropos:loqui",
                ":$tropos:loqui"
            ),
            row("command:deploy", RefForm::Sugar, "deploy", ":/deploy"),
            row(
                "agent:reviewer",
                RefForm::Directive,
                "reviewer",
                ":agent[reviewer]"
            ),
            row("tool:Bash", RefForm::Sugar, "Bash", ":!Bash"),
            row(
                "file:docs/guide.md",
                RefForm::Sugar,
                "docs/guide.md",
                ":#docs/guide.md"
            ),
            row("skill:old", RefForm::Deprecated, "old", "`$old`"),
        ]
    );
}

#[test]
fn annotate_emits_one_reference_node_per_reference() {
    let body = "Use :$git#commits, :command[deploy] and `@reviewer`.\n";
    let mut tree = tree(body);

    annotate(&mut tree);

    let attr = |node: &satz::Node, key: &str| node.attrs.get(key).cloned().unwrap_or_default();
    let got: Vec<_> = tree
        .root()
        .descendants()
        .filter(|node| node.node().kind == "reference")
        .map(|node| {
            let node = node.node();
            let source = node
                .position
                .as_ref()
                .map(|position| body[position.span()].to_owned());
            (
                attr(node, "kind"),
                attr(node, "name"),
                attr(node, "anchor"),
                attr(node, "label"),
                source,
            )
        })
        .collect();

    let row = |kind: &str, name: &str, anchor: &str, label: &str, source: &str| {
        (
            kind.to_owned(),
            name.to_owned(),
            anchor.to_owned(),
            label.to_owned(),
            Some(source.to_owned()),
        )
    };
    assert_eq!(
        got,
        [
            row("skill", "git", "commits", "git", ":$git#commits"),
            row("command", "deploy", "", "deploy", ":command[deploy]"),
            row("agent", "reviewer", "", "reviewer", "`@reviewer`"),
        ]
    );
}

fn library(packages: &[(&str, Tier, &[&str])]) -> Library {
    open(
        packages
            .iter()
            .map(|(name, tier, skills)| {
                let root = PathBuf::from(format!("/{name}"));
                let sources = skills
                    .iter()
                    .map(|skill| {
                        Source::new(
                            root.join(format!("skills/{skill}/SKILL.md")),
                            format!("---\nname: {skill}\n---\n\n# {skill}\n"),
                        )
                    })
                    .collect();
                let package = Package::new(
                    name.parse().unwrap_or_else(|error| panic!("{error}")),
                    *tier,
                    root,
                    PackageSettings::Unconfigured,
                );
                (package, sources)
            })
            .collect(),
    )
}

fn harness() -> HarnessConfig {
    let layers = ProfileLayers::new(BTreeMap::new(), BTreeMap::new());
    HarnessConfig::try_from((
        "claude".parse().unwrap_or_else(|error| panic!("{error}")),
        toml::from_str("").unwrap_or_else(|error| panic!("{error}")),
        &layers,
        &BTreeSet::new(),
        &ArtifactKinds::default(),
    ))
    .unwrap_or_else(|errors| panic!("claude parses: {errors:?}"))
}

#[test]
fn unresolved_references_render_their_label() {
    let library = library(&[("pkg", Tier::Project, &["git"])]);
    let harness = harness();
    let [git, missing] = <[_; 2]>::try_from(refs("Use :$git and :skill[missing]."))
        .unwrap_or_else(|found| panic!("references {found:?}"));

    match resolve(&git, &library, &harness) {
        Resolution::Resolved { target, .. } => assert_eq!(&target, git.target()),
        unresolved @ Resolution::Unresolved { .. } => {
            panic!(":$git resolves to {unresolved:?}")
        }
    }
    match resolve(&missing, &library, &harness) {
        Resolution::Unresolved { label } => assert_eq!(label.as_bytes(), b"missing"),
        resolved @ Resolution::Resolved { .. } => {
            panic!(":skill[missing] resolves to {resolved:?}")
        }
    }
}

#[test]
fn resolution_record_maps_output_spans_to_source_references() {
    let [git, deploy] = <[_; 2]>::try_from(refs("Use :$git and :/deploy."))
        .unwrap_or_else(|found| panic!("references {found:?}"));
    let record = ResolutionRecord::new(vec![(4..8, git.clone()), (13..20, deploy.clone())]);

    assert_eq!(record.source_at(4), Some(&git));
    assert_eq!(record.source_at(7), Some(&git));
    assert_eq!(
        record.source_at(8),
        None,
        "a span ends before its end offset"
    );
    assert_eq!(record.source_at(15), Some(&deploy));
    assert_eq!(record.source_at(2), None);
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

fn include(
    library: &Library,
    from: &str,
    target: &str,
) -> Result<(String, Option<String>), String> {
    let target: DocAddress = target.parse().unwrap_or_else(|error| panic!("{error}"));
    library
        .resolve(&DocId::Skill(skill_id(from)), &target)
        .map(|(id, anchor)| (id.to_string(), anchor.as_ref().map(Anchor::to_string)))
}

#[test]
fn library_includes_resolve_across_packages_as_henia_go() {
    let library = library(&[
        ("pkg", Tier::Project, &["a"]),
        ("dep", Tier::Dependency, &["git", "x"]),
        ("other", Tier::Dependency, &["git", "y"]),
        ("solo", Tier::Dependency, &["lint"]),
    ]);
    let found = |id: &str, anchor: Option<&str>| Ok((id.to_owned(), anchor.map(str::to_owned)));

    assert_eq!(
        include(&library, "pkg:a", "lint#rules"),
        found("solo:lint", Some("rules")),
        "a name unique across packages"
    );
    assert_eq!(
        include(&library, "dep:x", "git"),
        found("dep:git", None),
        "the including skill's package first"
    );
    assert_eq!(
        include(&library, "pkg:a", "other:git#commits"),
        found("other:git", Some("commits")),
        "a named package"
    );
    assert_eq!(
        include(&library, "pkg:a", "git"),
        Err("skill git is ambiguous across packages dep, other".to_owned())
    );
    assert_eq!(
        include(&library, "pkg:a", "nope"),
        Err("unknown skill nope".to_owned())
    );
}

#[test]
fn parse_address_rejects_kinds_without_documents() {
    for (text, want) in [
        ("!bash", "!bash names a tool, which has no document"),
        ("tool:grep", "tool:grep names a tool, which has no document"),
        (
            "file:docs/a.md",
            "file:docs/a.md names a file, which has no document",
        ),
    ] {
        match text.parse::<DocAddress>() {
            Ok(address) => panic!("{text} parses as {address}"),
            Err(error) => assert_eq!(error.to_string(), want, "{text}"),
        }
    }
}

#[test]
fn file_references_keep_their_anchor() {
    let body = "See :#docs/guide.md#setup and :file[docs/guide.md]{anchor=setup}.\n";

    assert_eq!(
        targets(body),
        ["file:docs/guide.md#setup", "file:docs/guide.md#setup"]
    );

    let library = library(&[("pkg", Tier::Project, &["git"])]);
    let harness = harness();
    for reference in refs(body) {
        match resolve(&reference, &library, &harness) {
            Resolution::Resolved { rendered, .. } => {
                assert_eq!(rendered, "`#docs/guide.md#setup`");
            }
            unresolved @ Resolution::Unresolved { .. } => {
                panic!("{reference:?} resolves to {unresolved:?}")
            }
        }
    }

    let mut tree = tree(body);
    annotate(&mut tree);
    let anchors: Vec<_> = tree
        .root()
        .descendants()
        .filter(|node| node.node().kind == "reference")
        .map(|node| node.node().attrs.get("anchor").cloned())
        .collect();
    assert_eq!(
        anchors,
        [Some("setup".to_owned()), Some("setup".to_owned())]
    );
}
