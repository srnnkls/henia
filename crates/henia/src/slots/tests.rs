use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::*;
use crate::artifact::Source;
use crate::config::{ConfigError, Environment, Layer, LayerOrigin, merge};
use crate::library::{
    self, Address, Lookup, Package, PackageManifest, PackageSettings, Resolved, SkillId,
};
use crate::name::{NonEmpty, PackageName};
use crate::profile::Extensions;

const PROJECT_CONFIG: &str = "/p/henia.toml";

/// Packages of skills, each `SKILL.md` written from its `henia` table and body.
#[derive(Default)]
struct Fixture {
    packages: Vec<(PackageName, Tier, PackageSettings, Vec<Source>)>,
}

impl Fixture {
    fn skill(self, id: &str, tier: Tier, henia: &str) -> Self {
        self.skill_with(id, tier, henia, "", &[])
    }

    fn skill_with(
        mut self,
        id: &str,
        tier: Tier,
        henia: &str,
        body: &str,
        files: &[(&str, &str)],
    ) -> Self {
        let (package, name) = id.split_once(':').expect("package:skill");
        let package: PackageName = package.parse().expect("a package name");
        let dir = root(&package, tier).join("skills").join(name);
        let mut text = format!("---\nname: {name}\n");
        if !henia.is_empty() {
            text.push_str("henia:\n");
            for line in henia.lines() {
                text.push_str("  ");
                text.push_str(line);
                text.push('\n');
            }
        }
        text.push_str("---\n");
        text.push_str(body);
        let mut sources = vec![Source::new(dir.join("SKILL.md"), text)];
        sources.extend(
            files
                .iter()
                .map(|(path, text)| match path.strip_prefix("../../") {
                    Some(path) => Source::new(root(&package, tier).join(path), (*text).to_owned()),
                    None => Source::new(dir.join(path), (*text).to_owned()),
                }),
        );
        match self
            .packages
            .iter_mut()
            .find(|(known, ..)| *known == package)
        {
            Some((.., known)) => known.extend(sources),
            None => self
                .packages
                .push((package, tier, PackageSettings::Unconfigured, sources)),
        }
        self
    }

    fn settings(mut self, package: &str, settings: PackageSettings) -> Self {
        let entry = self
            .packages
            .iter_mut()
            .find(|(known, ..)| known.as_str() == package)
            .expect("a package of the fixture");
        entry.2 = settings;
        self
    }

    fn library(self) -> Library {
        library::open(
            self.packages
                .into_iter()
                .map(|(name, tier, settings, sources)| {
                    let root = root(&name, tier);
                    (Package::new(name, tier, root, settings), sources)
                })
                .collect(),
        )
    }
}

fn root(package: &PackageName, tier: Tier) -> PathBuf {
    match tier {
        Tier::Project => PathBuf::from("/p/.henia"),
        Tier::Dependency => PathBuf::from(format!("/deps/{package}")),
        Tier::Global => PathBuf::from(format!("/g/{package}")),
    }
}

fn env() -> Environment {
    Environment::new(PathBuf::from("/home/u"), BTreeMap::new())
}

fn merged(layers: &[Layer]) -> Config {
    merge(layers, &env(), &Extensions::embedded()).unwrap_or_else(|problems| {
        panic!(
            "layers merge: {:#?}",
            problems.iter().map(ToString::to_string).collect::<Vec<_>>()
        )
    })
}

fn project_layer(text: &str) -> Layer {
    Layer::parse(LayerOrigin::Project(PathBuf::from(PROJECT_CONFIG)), text)
        .unwrap_or_else(|problems| panic!("the project layer parses: {problems:#?}"))
}

fn user_layer(text: &str) -> Layer {
    Layer::parse(
        LayerOrigin::User(PathBuf::from("/home/u/.config/henia/henia.toml")),
        text,
    )
    .unwrap_or_else(|problems| panic!("the user layer parses: {problems:#?}"))
}

fn no_config() -> Config {
    merged(&[])
}

fn project_config(text: &str) -> Config {
    merged(&[project_layer(text)])
}

fn resolved(library: &Library, config: &Config) -> Resolution {
    resolve(library, config, Path::new(PROJECT_CONFIG))
}

fn slot(text: &str) -> SlotName {
    text.parse()
        .unwrap_or_else(|error| panic!("{text}: {error}"))
}

fn slots(texts: &[&str]) -> Vec<SlotName> {
    texts.iter().map(|text| slot(text)).collect()
}

fn id(library: &Library, text: &str) -> SkillId {
    let address: Address = text.parse().expect("a skill address");
    match library::lookup(library, &address) {
        Lookup::Found(Resolved::Skill(id)) => id,
        other => panic!("{text}: {other:?}"),
    }
}

/// The rows `henia slots` prints for `requested`, or `--check` without any.
fn lines(library: &Library, resolution: &Resolution, requested: &[&str]) -> String {
    select(resolution, &slots(requested))
        .iter()
        .map(|row| line(library, resolution, row))
        .collect::<Vec<_>>()
        .join("\n")
}

fn provider_of<'a>(resolution: &'a Resolution, skill: &SkillId, slot_name: &str) -> &'a Provider {
    resolution
        .providers
        .iter()
        .find(|provider| provider.skill == *skill && provider.slot.as_str() == slot_name)
        .unwrap_or_else(|| panic!("{skill} provides {slot_name}"))
}

fn json_value(library: &Library, resolution: &Resolution, requested: &[&str]) -> Value {
    serde_json::to_value(json(library, resolution, &slots(requested))).expect("JSON")
}

#[test]
fn parse_type() {
    for (source, composer, value) in [
        ("list", Composer::List, ValueKind::Skill),
        ("unique", Composer::Unique, ValueKind::Skill),
        ("keyed(list)", Composer::KeyedList, ValueKind::Skill),
        ("keyed(unique)", Composer::KeyedUnique, ValueKind::Skill),
        (
            "keyed(list(command))",
            Composer::KeyedList,
            ValueKind::Command,
        ),
        ("unique(path)", Composer::Unique, ValueKind::Path),
        ("list(text)", Composer::List, ValueKind::Text),
        ("list(skill)", Composer::List, ValueKind::Skill),
        (
            "keyed(unique(command))",
            Composer::KeyedUnique,
            ValueKind::Command,
        ),
    ] {
        let got: SlotType = source
            .parse()
            .unwrap_or_else(|error| panic!("{source}: {error}"));
        assert_eq!(got, SlotType { composer, value }, "{source}");
        assert_eq!(
            got.to_string().parse::<SlotType>().ok(),
            Some(got),
            "round trip of {source} via {got}"
        );
    }
    for source in [
        "",
        "map",
        "keyed(list",
        "keyed(keyed(list))",
        "list(shell)",
        "list(command",
        "keyed(list(command)",
    ] {
        assert!(
            source.parse::<SlotType>().is_err(),
            "{source:?} parses as a type"
        );
    }
}

#[test]
fn read() {
    let library = Fixture::default()
        .skill_with(
            "project:code",
            Tier::Project,
            "slots:\n  code.style:\n  code.check: keyed(list(command))\n  bad: map\n  bad..name:\n\
             provides:\n  code.style.go:\n  code.style.python: {section: python, priority: fallback}\n  \
             code.check.go: {command: go vet ./...}\n  code.check.rust: {command: cargo check, text: x}\n  \
             code.check.zig: {priority: urgent}\n",
            "# Code\n\n:slot[code.style code.check]\n\n```md\n:slot[ignored]\n```\n\nUse :slot[code.style] again.\n",
            &[],
        )
        .library();
    let resolution = resolved(&library, &no_config());
    let code = id(&library, "project:code");

    assert_eq!(
        resolution.typing,
        Typing::Typed(BTreeMap::from([
            (
                slot("code.check"),
                Owner {
                    ty: "keyed(list(command))".parse().expect("a type"),
                    by: code.clone(),
                },
            ),
            (
                slot("code.style"),
                Owner {
                    ty: SlotType::default(),
                    by: code.clone(),
                },
            ),
        ]))
    );

    let offered: Vec<(&str, &Payload, OfferPriority)> = resolution
        .providers
        .iter()
        .map(|provider| {
            (
                provider.slot.as_str(),
                provider.offer.payload(),
                provider.offer.priority(),
            )
        })
        .collect();
    assert_eq!(
        offered,
        [
            (
                "code.check.go",
                &Payload::Command("go vet ./...".parse().expect("a command")),
                OfferPriority::Implied,
            ),
            ("code.style.go", &Payload::Skill, OfferPriority::Implied),
            (
                "code.style.python",
                &Payload::Section("python".parse().expect("an anchor")),
                OfferPriority::Authored(AuthoredPriority::Fallback),
            ),
        ]
    );

    let applied: Vec<(&str, &SkillId, Tier)> = resolution
        .consumers
        .iter()
        .map(|consumer| (consumer.slot.as_str(), &consumer.skill, consumer.tier))
        .collect();
    assert_eq!(
        applied,
        [
            ("code.style", &code, Tier::Project),
            ("code.check", &code, Tier::Project),
        ]
    );

    let problems: Vec<(&SlotKey, &ProblemSite)> = resolution
        .problems
        .iter()
        .map(|problem| match problem {
            SlotProblem::Invalid { slot, at, .. } => (slot, at),
            other => panic!("not an invalid entry: {other:?}"),
        })
        .collect();
    let at = ProblemSite::Skill(code);
    assert_eq!(
        problems,
        [
            (&SlotKey::Named(slot("bad")), &at),
            (&SlotKey::Malformed("bad..name".to_owned()), &at),
            (&SlotKey::Named(slot("code.check.rust")), &at),
            (&SlotKey::Named(slot("code.check.zig")), &at),
        ]
    );
    let path = "/p/.henia/skills/code/SKILL.md";
    assert_eq!(
        lines(&library, &resolution, &[]),
        format!(
            "bad\tinvalid\t{path}\nbad..name\tinvalid\t{path}\n\
             code.check.rust\tinvalid\t{path}\ncode.check.zig\tinvalid\t{path}"
        )
    );
}

#[test]
fn malformed_slot_tables() {
    let library = Fixture::default()
        .skill("acme:a", Tier::Global, "slots: code.style\n")
        .skill("acme:b", Tier::Global, "provides:\n  - code.style\n")
        .skill(
            "acme:c",
            Tier::Global,
            "slots:\n  code.style: 3\nprovides:\n  code.style: 3\n  code.style.go: {section: [a]}\n  \
             code.style.py: {colour: red}\n",
        )
        .library();
    let resolution = resolved(&library, &no_config());
    assert_eq!(
        lines(&library, &resolution, &[]),
        "\tinvalid\t/g/acme/skills/a/SKILL.md\n\
         \tinvalid\t/g/acme/skills/b/SKILL.md\n\
         code.style\tinvalid\t/g/acme/skills/c/SKILL.md\n\
         code.style.go\tinvalid\t/g/acme/skills/c/SKILL.md\n\
         code.style.py\tinvalid\t/g/acme/skills/c/SKILL.md"
    );
}

#[test]
fn expand() {
    assert_eq!(
        super::expand("Providers:\n\n:slot[code.style code.check]\n\n`:slot[literal]`\n"),
        "Providers:\n\n!`henia slots --markdown code.style code.check`\n\n`:slot[literal]`\n"
    );
}

#[test]
fn within() {
    for (name, of, want) in [
        ("code.style", "code.style", true),
        ("code.style.python", "code.style", true),
        ("code.styles", "code.style", false),
        ("code.style-guide", "code.style", false),
        ("code", "code.style", false),
    ] {
        assert_eq!(
            super::within(&slot(name), &slot(of)),
            want,
            "{name} within {of}"
        );
    }
}

#[test]
fn tiers_rank() {
    let fixture = || {
        Fixture::default()
            .skill(
                "acme:theirs",
                Tier::Dependency,
                "provides:\n  git.commits:\n",
            )
            .skill("tropos:git", Tier::Global, "provides:\n  git.commits:\n")
    };
    let library = fixture()
        .skill("project:mine", Tier::Project, "provides:\n  git.commits:\n")
        .library();
    let resolution = resolved(&library, &no_config());
    assert_eq!(
        lines(&library, &resolution, &["git.commits"]),
        "git.commits\tproject\thenia show project:mine"
    );

    let library = fixture().library();
    let resolution = resolved(&library, &no_config());
    assert_eq!(
        lines(&library, &resolution, &["git.commits"]),
        "git.commits\tdependency\thenia show acme:theirs",
        "dependency over global"
    );
}

#[test]
fn explicit_priority_beats_tier() {
    let library = Fixture::default()
        .skill("project:mine", Tier::Project, "provides:\n  git.commits:\n")
        .skill(
            "tropos:git",
            Tier::Global,
            "provides:\n  git.commits: {priority: force}\n",
        )
        .library();
    let resolution = resolved(&library, &no_config());
    assert_eq!(
        lines(&library, &resolution, &["git.commits"]),
        "git.commits\tglobal\thenia show tropos:git"
    );
}

#[test]
fn disabled_providers() {
    let library = Fixture::default()
        .skill(
            "tropos:loqui",
            Tier::Global,
            "provides:\n  code.style.go:\n  code.style.python: {section: python}\n",
        )
        .skill(
            "tropos:other",
            Tier::Global,
            "provides:\n  code.style.go:\n",
        )
        .library();
    let config = project_config("[slots.\"code.style.go\"]\ndisable = [\"tropos:loqui\"]\n");
    let resolution = resolved(&library, &config);
    assert_eq!(
        lines(&library, &resolution, &["code.style"]),
        "code.style.python\tglobal\thenia show 'tropos:loqui#python'\n\
         code.style.go\tglobal\thenia show tropos:other"
    );
}

#[test]
fn resolve_unique_per_key() {
    let library = Fixture::default()
        .skill(
            "tropos:owner",
            Tier::Global,
            "slots:\n  code.style: keyed(unique)\n",
        )
        .skill("a:go", Tier::Global, "provides:\n  code.style.go:\n")
        .skill(
            "a:python",
            Tier::Global,
            "provides:\n  code.style.python:\n",
        )
        .skill(
            "b:python",
            Tier::Global,
            "provides:\n  code.style.python:\n",
        )
        .library();
    let resolution = resolved(&library, &no_config());
    assert_eq!(
        lines(&library, &resolution, &[]),
        "code.style.python\tconflict\t-"
    );
}

#[test]
fn unique_most_specific_wins() {
    for ty in ["keyed(unique)", "keyed(list)"] {
        let library = Fixture::default()
            .skill(
                "tropos:test",
                Tier::Global,
                &format!("slots:\n  test.approach: {ty}\n"),
            )
            .skill("tropos:root", Tier::Global, "provides:\n  test.approach:\n")
            .skill(
                "tropos:frontend",
                Tier::Global,
                "provides:\n  test.approach.frontend:\n",
            )
            .library();
        let resolution = resolved(&library, &no_config());
        let root = "test.approach\tglobal\thenia show tropos:root";
        let frontend = "test.approach.frontend\tglobal\thenia show tropos:frontend";
        let both = format!("{frontend}\n{root}");
        let for_frontend = if ty == "keyed(unique)" {
            frontend.to_owned()
        } else {
            both.clone()
        };
        for (request, want) in [
            ("test.approach.frontend", for_frontend.as_str()),
            ("test.approach.backend", root),
            ("test.approach", both.as_str()),
        ] {
            assert_eq!(
                lines(&library, &resolution, &[request]),
                want,
                "{ty}: {request}"
            );
        }
        assert_eq!(lines(&library, &resolution, &[]), "", "{ty}: problems");
    }
}

#[test]
fn unique_superseded_explained() {
    let library = Fixture::default()
        .skill(
            "tropos:test",
            Tier::Global,
            "slots:\n  test.approach: keyed(unique)\n",
        )
        .skill("tropos:root", Tier::Global, "provides:\n  test.approach:\n")
        .skill(
            "tropos:frontend",
            Tier::Global,
            "provides:\n  test.approach.frontend:\n",
        )
        .library();
    let resolution = resolved(&library, &no_config());

    let explained = explain(&library, &resolution, &slots(&["test.approach.frontend"]));
    assert!(
        explained.contains(
            "shadowed root [global, fallback from tier] /g/tropos/skills/root/SKILL.md\n      \
             by frontend [global, fallback from tier] for test.approach.frontend, more specific,"
        ),
        "explain:\n{explained}"
    );

    let selected = json(&library, &resolution, &slots(&["test.approach.frontend"]));
    let mut statuses: Vec<String> = selected
        .providers
        .iter()
        .map(|provider| match &provider.shadowed_by {
            Some(by) => format!(
                "{} {} by {}",
                provider.reference, provider.status, by.reference
            ),
            None => format!("{} {}", provider.reference, provider.status),
        })
        .collect();
    statuses.sort();
    assert_eq!(
        statuses,
        [
            "tropos:frontend selected",
            "tropos:root shadowed by tropos:frontend"
        ]
    );

    let root = id(&library, "tropos:root");
    assert_eq!(
        provider_of(&resolution, &root, "test.approach").status,
        Status::Selected,
        "the resolution keeps the enclosing provider selected"
    );
    let both = json(
        &library,
        &resolution,
        &slots(&["test.approach.frontend", "test.approach"]),
    );
    let root_status = both
        .providers
        .iter()
        .find(|provider| provider.reference == "tropos:root")
        .map(|provider| provider.status.as_str());
    assert_eq!(root_status, Some("selected"), "root requested too");
}

#[test]
fn provide() {
    let library = Fixture::default()
        .skill(
            "tropos:implement",
            Tier::Global,
            "slots:\n  implement.approach:\n",
        )
        .skill("ponytail:ponytail", Tier::Dependency, "")
        .skill("tropos:loqui", Tier::Global, "")
        .library();
    let provides = "[slots.\"implement.approach\"]\n\
                    provide = [\"ponytail:ponytail\", \"tropos:loqui#tdd\", \"ghost:skill\"]\n";
    let resolution = resolved(&library, &project_config(provides));
    assert_eq!(
        lines(&library, &resolution, &["implement.approach"]),
        "implement.approach\tdependency\thenia show ponytail:ponytail\n\
         implement.approach\tinvalid\t/p/henia.toml"
    );
    assert!(
        resolution.problems.contains(&SlotProblem::Invalid {
            slot: SlotKey::Named(slot("implement.approach")),
            at: ProblemSite::Config(PathBuf::from(PROJECT_CONFIG)),
            cause: InvalidCause::NoSkill("ghost:skill".parse().expect("a skill reference")),
        }),
        "problems: {:#?}",
        resolution.problems
    );

    let loqui = provider_of(
        &resolution,
        &id(&library, "tropos:loqui"),
        "implement.approach",
    );
    assert_eq!(
        loqui.offer.payload(),
        &Payload::Section("tdd".parse().expect("an anchor"))
    );
    assert_eq!(loqui.offer.priority(), OfferPriority::Implied);
    assert_eq!(loqui.offer.priority_at(loqui.tier), Priority::Fallback);
    assert!(
        matches!(loqui.status, Status::Shadowed { .. }),
        "loqui = {loqui:?}"
    );

    let disabled = project_config(&format!(
        "{provides}[slots.implement]\ndisable = [\"ponytail:ponytail\"]\n"
    ));
    let resolution = resolved(&library, &disabled);
    let rows = lines(&library, &resolution, &["implement.approach"]);
    assert!(
        rows.starts_with("implement.approach\tglobal\thenia show 'tropos:loqui#tdd'"),
        "disabled ponytail:\n{rows}"
    );

    let malformed = Layer::parse(
        LayerOrigin::Project(PathBuf::from(PROJECT_CONFIG)),
        "[slots.\"bad..slot\"]\nprovide = [\"tropos:loqui\"]\n",
    )
    .and_then(|layer| merge(&[layer], &env(), &Extensions::embedded()));
    let keys: Vec<String> = match malformed {
        Ok(_) => panic!("a malformed slot name loads"),
        Err(problems) => problems
            .iter()
            .filter_map(|problem| match problem.kind() {
                ConfigError::Name { key, .. } => Some(key.clone()),
                _ => None,
            })
            .collect(),
    };
    assert_eq!(keys, ["slots.bad..slot"]);
}

#[test]
fn provide_once_across_config_layers() {
    let library = Fixture::default()
        .skill("tropos:code", Tier::Global, "slots:\n  code.orientation:\n")
        .skill("gestalt:gestalt", Tier::Dependency, "")
        .library();
    let entry = "[slots.\"code.orientation\"]\nprovide = [\"gestalt:gestalt#orient\"]\n";
    let config = merged(&[user_layer(entry), project_layer(entry)]);
    let resolution = resolved(&library, &config);
    assert_eq!(
        lines(&library, &resolution, &["code.orientation"]),
        "code.orientation\tdependency\thenia show 'gestalt:gestalt#orient'"
    );
}

#[test]
fn dependency_package_config() {
    let acme_config = PathBuf::from("/deps/acme/henia.toml");
    let acme: PackageName = "acme".parse().expect("a package name");
    let layer = Layer::parse(
        LayerOrigin::Package(acme, acme_config.clone()),
        "[package.slots.\"test.approach.mobile\"]\nprovide = [\"acme:lazy\", \"acme:absent\"]\n",
    )
    .unwrap_or_else(|problems| panic!("the package layer parses: {problems:#?}"));
    let configured = PackageSettings::Manifest(Box::new(
        PackageManifest::parse(acme_config, &layer)
            .unwrap_or_else(|problems| panic!("the package manifest parses: {problems:#?}")),
    ));

    let gestalt_config = PathBuf::from("/deps/gestalt/henia.toml");
    let gestalt: PackageName = "gestalt".parse().expect("a package name");
    let problems = Layer::parse(
        LayerOrigin::Package(gestalt, gestalt_config.clone()),
        "not toml [",
    )
    .expect_err("the package layer does not parse");
    let broken = PackageSettings::Broken {
        path: gestalt_config,
        problems: NonEmpty::new(problems).expect("a problem"),
    };

    let library = Fixture::default()
        .skill("tropos:owner", Tier::Global, "slots:\n  test.approach:\n")
        .skill("acme:lazy", Tier::Dependency, "")
        .skill("gestalt:gestalt", Tier::Dependency, "")
        .settings("acme", configured)
        .settings("gestalt", broken)
        .library();
    let config = project_config("[slots.\"test.approach.mobile\"]\nprovide = [\"acme:lazy\"]\n");
    let resolution = resolved(&library, &config);

    assert_eq!(
        lines(&library, &resolution, &["test.approach.mobile"]),
        "test.approach.mobile\tdependency\thenia show acme:lazy\n\
         test.approach.mobile\tinvalid\t/deps/acme/henia.toml"
    );
    assert_eq!(
        lines(&library, &resolution, &[]),
        "test.approach.mobile\tinvalid\t/deps/acme/henia.toml\n\
         \tinvalid\t/deps/gestalt/henia.toml"
    );
    let lazy = id(&library, "acme:lazy");
    assert_eq!(
        resolution
            .providers
            .iter()
            .filter(|provider| provider.skill == lazy)
            .count(),
        1,
        "a provide the project repeats from a package counts once"
    );
}

#[test]
fn value_offers() {
    let library = Fixture::default()
        .skill(
            "tropos:code",
            Tier::Global,
            "slots:\n  code.check: keyed(list(command))\n  code.style:\n",
        )
        .skill(
            "tropos:loqui",
            Tier::Global,
            "provides:\n  code.check.go: {command: go vet ./...}\n",
        )
        .skill(
            "tropos:bad",
            Tier::Global,
            "provides:\n  code.check.rust:\n  code.style.go: {text: x}\n",
        )
        .library();
    let resolution = resolved(&library, &no_config());
    let rows = lines(&library, &resolution, &["code.check"]);
    assert!(
        rows.starts_with("code.check.go\tglobal\thenia show tropos:loqui\tgo vet ./...\n")
            || rows == "code.check.go\tglobal\thenia show tropos:loqui\tgo vet ./...",
        "rows:\n{rows}"
    );

    let all = json(&library, &resolution, &[]);
    let invalid: Vec<String> = all
        .providers
        .iter()
        .filter(|provider| provider.status == "invalid")
        .map(|provider| {
            format!(
                "{}: {}",
                provider.slot,
                provider.reason.as_deref().unwrap_or_default()
            )
        })
        .collect();
    assert_eq!(
        invalid.join("; "),
        "code.check.rust: code.check needs a command; code.style.go: code.style takes a skill, not a text"
    );
}

#[test]
fn path_offers() {
    let fixture = |offer: &str| {
        Fixture::default()
            .skill(
                "acme:owner",
                Tier::Global,
                "slots:\n  docs.template: unique(path)\n",
            )
            .skill_with(
                "acme:tpl",
                Tier::Global,
                &format!("provides:\n  docs.template: {{path: {offer}}}\n"),
                "",
                &[("template.md", "# Template\n")],
            )
            .library()
    };

    let library = fixture("template.md");
    let resolution = resolved(&library, &no_config());
    assert_eq!(
        lines(&library, &resolution, &["docs.template"]),
        "docs.template\tglobal\thenia show acme:tpl\t/g/acme/skills/tpl/template.md"
    );
    assert_eq!(
        super::markdown(&library, &resolution, &slots(&["docs.template"])),
        "- `docs.template`: `henia show acme:tpl.template`\n"
    );

    for offer in ["missing.md", "../owner/SKILL.md"] {
        let library = fixture(offer);
        let resolution = resolved(&library, &no_config());
        assert_eq!(
            lines(&library, &resolution, &["docs.template"]),
            "docs.template\tnone\t-\ndocs.template\tinvalid\t/g/acme/skills/tpl/SKILL.md",
            "{offer}"
        );
    }
}

#[test]
fn path_offers_from_mapped_package_files() {
    let fixture = |offer: &str| {
        Fixture::default()
            .skill(
                "acme:owner",
                Tier::Global,
                "slots:\n  docs.template: unique(path)\n",
            )
            .skill_with(
                "acme:tpl",
                Tier::Global,
                &format!(
                    "resources:\n  package:\n    guides/: shared/\nprovides:\n  docs.template: {{path: {offer}}}\n"
                ),
                "",
                &[("../../shared/go/template.md", "# Template\n")],
            )
            .library()
    };
    for (offer, want) in [
        (
            "guides/go/template.md",
            "docs.template\tglobal\thenia show acme:tpl\t/g/acme/shared/go/template.md",
        ),
        (
            "guides/go",
            "docs.template\tglobal\thenia show acme:tpl\t/g/acme/shared/go",
        ),
        (
            "guides/missing.md",
            "docs.template\tnone\t-\ndocs.template\tinvalid\t/g/acme/skills/tpl/SKILL.md",
        ),
        (
            "shared/go/template.md",
            "docs.template\tnone\t-\ndocs.template\tinvalid\t/g/acme/skills/tpl/SKILL.md",
        ),
    ] {
        let library = fixture(offer);
        let resolution = resolved(&library, &no_config());
        assert_eq!(
            lines(&library, &resolution, &["docs.template"]),
            want,
            "{offer}"
        );
    }
}

/// A library exercising every `--explain` and `--json` branch.
fn lineage() -> (Library, Config) {
    let library = Fixture::default()
        .skill(
            "acme:style",
            Tier::Global,
            "slots:\n  lint.rules: list\nprovides:\n  review.criteria:\n  code.style:\n",
        )
        .skill(
            "tropos:owner",
            Tier::Global,
            "slots:\n  code.style:\n  code.check: keyed(list(command))\n  review.criteria: unique\n  \
             git.commits: list\n  lint.rules: unique\n",
        )
        .skill(
            "tropos:loqui",
            Tier::Global,
            "provides:\n  code.style.go:\n  code.style.python: {section: python}\n  \
             code.check.go: {command: go vet ./...}\n",
        )
        .skill(
            "tropos:bad",
            Tier::Global,
            "provides:\n  code.check.rust:\n  git.commits.extra:\n  code.style: {priority: urgent}\n",
        )
        .skill("tropos:criteria", Tier::Global, "provides:\n  review.criteria:\n")
        .skill_with(
            "project:effect",
            Tier::Project,
            "provides:\n  code.style.python: {priority: fallback}\n",
            "\n:slot[code.style]\n",
            &[],
        )
        .skill("project:commits", Tier::Project, "provides:\n  git.commits:\n")
        .library();
    let config = project_config("[slots.\"code.style\"]\ndisable = [\"acme:style\"]\n");
    (library, config)
}

#[test]
fn explain_lineage() {
    let (library, config) = lineage();
    let resolution = resolved(&library, &config);
    let requested = slots(&["code.style", "review.criteria", "git.commits", "code.check"]);
    assert_eq!(
        explain(&library, &resolution, &requested),
        "\
code.style
  code.style (keyed(list), declared by /g/tropos/skills/owner/SKILL.md)
    applied by effect
    disabled style [global, fallback from tier] /g/acme/skills/style/SKILL.md
  code.style.go (keyed(list) of code.style, declared by /g/tropos/skills/owner/SKILL.md)
    selected loqui [global, fallback from tier] /g/tropos/skills/loqui/SKILL.md
  code.style.python (keyed(list) of code.style, declared by /g/tropos/skills/owner/SKILL.md)
    selected effect [project, fallback from entry] /p/.henia/skills/effect/SKILL.md
    selected loqui [global, fallback from tier] /g/tropos/skills/loqui/SKILL.md
review.criteria
  review.criteria (unique, declared by /g/tropos/skills/owner/SKILL.md)
    selected style [global, fallback from tier] /g/acme/skills/style/SKILL.md
    selected criteria [global, fallback from tier] /g/tropos/skills/criteria/SKILL.md
    conflict: unique admits one provider, 2 are selected
git.commits
  git.commits (list, declared by /g/tropos/skills/owner/SKILL.md)
    selected commits [project, normal from tier] /p/.henia/skills/commits/SKILL.md
  git.commits.extra (list of git.commits, declared by /g/tropos/skills/owner/SKILL.md)
    unknown  bad [global, fallback from tier] /g/tropos/skills/bad/SKILL.md
      git.commits is list, not keyed
code.check
  code.check (keyed(list(command)), declared by /g/tropos/skills/owner/SKILL.md)
    no providers
  code.check.go (keyed(list(command)) of code.check, declared by /g/tropos/skills/owner/SKILL.md)
    selected loqui [global, fallback from tier] /g/tropos/skills/loqui/SKILL.md
      = go vet ./...
  code.check.rust (keyed(list(command)) of code.check, declared by /g/tropos/skills/owner/SKILL.md)
    invalid  bad [global, fallback from tier] /g/tropos/skills/bad/SKILL.md
      code.check needs a command
invalid code.style /g/tropos/skills/bad/SKILL.md
conflict lint.rules /g/acme/skills/style/SKILL.md
conflict lint.rules /g/tropos/skills/owner/SKILL.md
"
    );
    assert_eq!(
        lines(&library, &resolution, &[]),
        "code.style\tinvalid\t/g/tropos/skills/bad/SKILL.md\n\
         lint.rules\tconflict\t/g/acme/skills/style/SKILL.md\n\
         lint.rules\tconflict\t/g/tropos/skills/owner/SKILL.md\n\
         code.check.rust\tinvalid\t/g/tropos/skills/bad/SKILL.md\n\
         git.commits.extra\tunknown\t/g/tropos/skills/bad/SKILL.md\n\
         review.criteria\tconflict\t-"
    );

    let library = Fixture::default()
        .skill("tropos:git", Tier::Global, "provides:\n  git.commits:\n")
        .skill("project:mine", Tier::Project, "provides:\n  git.commits:\n")
        .library();
    let resolution = resolved(&library, &no_config());
    assert_eq!(
        explain(&library, &resolution, &slots(&["git.commits"])),
        "\
git.commits
  git.commits (keyed(list), untyped: no declarations installed)
    selected mine [project, normal from tier] /p/.henia/skills/mine/SKILL.md
    shadowed git [global, fallback from tier] /g/tropos/skills/git/SKILL.md
      by mine [project, normal from tier] for git.commits, /p/.henia/skills/mine/SKILL.md
"
    );
}

#[test]
fn json_wire() {
    let (library, config) = lineage();
    let resolution = resolved(&library, &config);
    let want: Value = serde_json::from_str(
        r#"{
  "declarations": [
    {"slot": "code.check", "type": "keyed(list(command))", "path": "/g/tropos/skills/owner/SKILL.md"},
    {"slot": "git.commits", "type": "list", "path": "/g/tropos/skills/owner/SKILL.md"},
    {"slot": "review.criteria", "type": "unique", "path": "/g/tropos/skills/owner/SKILL.md"}
  ],
  "providers": [
    {"slot": "git.commits", "skill": "commits", "path": "/p/.henia/skills/commits/SKILL.md",
     "tier": "project", "priority": "normal", "explicit": false, "status": "selected",
     "ref": "project:commits"},
    {"slot": "review.criteria", "skill": "style", "path": "/g/acme/skills/style/SKILL.md",
     "tier": "global", "priority": "fallback", "explicit": false, "status": "selected",
     "ref": "acme:style"},
    {"slot": "code.check.rust", "skill": "bad", "path": "/g/tropos/skills/bad/SKILL.md",
     "tier": "global", "priority": "fallback", "explicit": false, "status": "invalid",
     "ref": "tropos:bad", "reason": "code.check needs a command"},
    {"slot": "git.commits.extra", "skill": "bad", "path": "/g/tropos/skills/bad/SKILL.md",
     "tier": "global", "priority": "fallback", "explicit": false, "status": "unknown",
     "ref": "tropos:bad"},
    {"slot": "review.criteria", "skill": "criteria", "path": "/g/tropos/skills/criteria/SKILL.md",
     "tier": "global", "priority": "fallback", "explicit": false, "status": "selected",
     "ref": "tropos:criteria"},
    {"slot": "code.check.go", "skill": "loqui", "path": "/g/tropos/skills/loqui/SKILL.md",
     "tier": "global", "priority": "fallback", "explicit": false, "status": "selected",
     "value": "go vet ./...", "ref": "tropos:loqui"}
  ],
  "consumers": [],
  "problems": [
    {"slot": "code.style", "kind": "invalid", "path": "/g/tropos/skills/bad/SKILL.md"},
    {"slot": "lint.rules", "kind": "conflict", "path": "/g/acme/skills/style/SKILL.md"},
    {"slot": "lint.rules", "kind": "conflict", "path": "/g/tropos/skills/owner/SKILL.md"},
    {"slot": "code.check.rust", "kind": "invalid", "path": "/g/tropos/skills/bad/SKILL.md"},
    {"slot": "git.commits.extra", "kind": "unknown", "path": "/g/tropos/skills/bad/SKILL.md"},
    {"slot": "review.criteria", "kind": "conflict", "path": "-"}
  ]
}"#,
    )
    .expect("the expected JSON");
    assert_eq!(
        json_value(
            &library,
            &resolution,
            &["review.criteria", "code.check", "git.commits"]
        ),
        want
    );

    let library = Fixture::default()
        .skill("tropos:git", Tier::Global, "provides:\n  git.commits:\n")
        .skill("project:mine", Tier::Project, "provides:\n  git.commits:\n")
        .library();
    let resolution = resolved(&library, &no_config());
    let mine = r#"{"slot": "git.commits", "skill": "mine", "path": "/p/.henia/skills/mine/SKILL.md",
       "tier": "project", "priority": "normal", "explicit": false, "status": "selected",
       "ref": "project:mine"}"#;
    let want: Value = serde_json::from_str(&format!(
        r#"{{
  "declarations": [],
  "providers": [
    {mine},
    {{"slot": "git.commits", "skill": "git", "path": "/g/tropos/skills/git/SKILL.md",
     "tier": "global", "priority": "fallback", "explicit": false, "status": "shadowed",
     "ref": "tropos:git", "shadowed_by": {mine}}}
  ],
  "consumers": [],
  "problems": []
}}"#
    ))
    .expect("the expected JSON");
    assert_eq!(json_value(&library, &resolution, &["git.commits"]), want);
}

fn house() -> Library {
    Fixture::default()
        .skill(
            "project:house",
            Tier::Project,
            "slots:\n  code.validation: keyed(list(command))\n  git.commits: list\n  review.criteria: list\n\
             provides:\n  code.validation.go: {command: go test ./...}\n  git.commits: {section: commits}\n",
        )
        .library()
}

#[test]
fn markdown() {
    let library = house();
    let resolution = resolved(&library, &no_config());
    assert_eq!(
        super::markdown(
            &library,
            &resolution,
            &slots(&[
                "code.validation",
                "git.commits",
                "review.criteria",
                "lint.rules"
            ])
        ),
        "- `code.validation.go`: `go test ./...`\n- `git.commits`: `henia show 'project:house#commits'`\n\
         - `review.criteria`: no provider\n- `lint.rules`: undeclared\n"
    );

    let inlined = inline(
        &library,
        &resolution,
        &slots(&["git.commits", "code.validation", "review.criteria"]),
        |provider: &Provider, kind: ValueKind| {
            let kind = match kind {
                ValueKind::Skill => String::new(),
                other => other.to_string(),
            };
            let (section, value) = match provider.offer.payload() {
                Payload::Section(anchor) => (format!("#{}", anchor.as_str()), String::new()),
                Payload::Command(line) => (String::new(), line.as_str().to_owned()),
                Payload::Text(text) => (String::new(), text.clone()),
                Payload::Skill | Payload::Path(_) => (String::new(), String::new()),
            };
            format!("{kind}:{}{section}:{value}", provider.skill)
        },
    );
    assert_eq!(
        inlined,
        ":project:house#commits:\n\ncommand:project:house:go test ./...\n"
    );
}

#[test]
fn applications_inline() {
    let body = "A :slot[a b]\n\n:slot[c]{.inline}\n";
    assert_eq!(
        super::expand(body),
        "A !`henia slots --markdown a b`\n\n!`henia slots --inline c`\n"
    );
    assert_eq!(
        applications(body),
        [
            Application {
                slots: NonEmpty::new(slots(&["a", "b"])).expect("slots"),
                presentation: Presentation::Markdown,
            },
            Application {
                slots: NonEmpty::new(slots(&["c"])).expect("slots"),
                presentation: Presentation::Inline,
            },
        ]
    );
}

#[test]
fn expand_nested_application() {
    assert_eq!(
        super::expand(":note[:slot[a]] :slot[b]\n"),
        ":note[!`henia slots --markdown a`] !`henia slots --markdown b`\n"
    );
}

#[test]
fn inline_dedupes_providers() {
    let library = Fixture::default()
        .skill(
            "tropos:code",
            Tier::Global,
            "slots:\n  code.style: keyed(list)\n",
        )
        .skill(
            "loqui:loqui",
            Tier::Dependency,
            "provides:\n  code.style.go:\n  code.style.python:\n  code.style.rust:\n",
        )
        .skill(
            "project:effect",
            Tier::Project,
            "provides:\n  code.style.typescript:\n",
        )
        .library();
    let resolution = resolved(&library, &no_config());
    assert_eq!(
        inline(
            &library,
            &resolution,
            &slots(&["code.style"]),
            |provider, _| { format!("# {}\n", provider.skill) }
        ),
        "# project:effect\n\n`code.style.go`, `code.style.python`, `code.style.rust`:\n\n# loqui:loqui\n"
    );
}
