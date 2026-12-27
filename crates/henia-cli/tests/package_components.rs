//! The components the documents of the project and of its packages expand
//! with, through every command that expands them, against the built binary
//! under isolated HOME and XDG roots.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const HEAD: &str = ":::head\nBody.\n:::\n";
const NOTE: &str = "::note\n";

/// A scratch directory holding `home` (HOME and the XDG roots) and `project`.
struct Scratch(PathBuf);

impl Scratch {
    /// A project with the skill `own`, a dependency with the skill `dep` and
    /// a global package with the skill `shared`, each calling `call`, and a
    /// project skill `outer` that includes `dep`.
    fn new(name: &str, call: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("package_components")
            .join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("home")).unwrap_or_else(|err| panic!("home: {err}"));
        fs::create_dir_all(dir.join("project")).unwrap_or_else(|err| panic!("project: {err}"));
        let scratch =
            Self(fs::canonicalize(&dir).unwrap_or_else(|err| panic!("{}: {err}", dir.display())));
        scratch.put("project/henia.toml", "[harness.claude]\n");
        scratch.put(
            "home/config/henia/config.toml",
            &format!(
                "[install.claude]\npath = \"{}\"\n",
                scratch.0.join("global").display()
            ),
        );
        for (layer, skill) in [
            (Layer::Project, "own"),
            (Layer::Dependency, "dep"),
            (Layer::Global, "shared"),
        ] {
            scratch.skill(layer, skill, call);
        }
        scratch.skill(Layer::Project, "outer", "::include{ref=\"dep\"}\n");
        scratch
    }

    fn put(&self, relative: &str, text: &str) {
        let path = self.0.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap_or_else(|err| panic!("{}: {err}", parent.display()));
        }
        fs::write(&path, text).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    }

    fn skill(&self, layer: Layer, name: &str, body: &str) {
        let root = match layer {
            Layer::User => panic!("the user directory holds no skills"),
            Layer::Project => "project/.henia".to_owned(),
            Layer::Dependency => self.dependency(),
            Layer::Global => "home/data/henia/packages/global/shared".to_owned(),
        };
        self.put(
            &format!("{root}/skills/{name}/SKILL.md"),
            &format!("---\nname: {name}\ndescription: The {name} skill.\n---\n\n{body}"),
        );
    }

    /// Declares in `layer` the component of `call`, which prints the layer.
    fn component(&self, layer: Layer, call: &str) {
        let dir = match layer {
            Layer::User => "home/config/henia/components".to_owned(),
            Layer::Project => "project/.henia/components".to_owned(),
            Layer::Dependency => format!("{}/.henia/components", self.dependency()),
            Layer::Global => "home/data/henia/packages/global/shared/.henia/components".to_owned(),
        };
        let (name, text) = match call {
            HEAD => (
                "head",
                format!(
                    "---\nform: container\nbody:\n  kind: markdown\n---\n{layer:?} head.\n\n::body\n"
                ),
            ),
            NOTE => (
                "note",
                format!("---\nform: leaf\nbody:\n  kind: none\n---\n{layer:?} note.\n"),
            ),
            other => panic!("no component for {other:?}"),
        };
        self.put(&format!("{dir}/{name}.md"), &text);
    }

    /// The dependency's directory in the project's store.
    fn dependency(&self) -> String {
        format!(
            "home/data/henia/packages/{}/dep",
            henia::library::project_key(&self.0.join("project"))
        )
    }

    /// `henia args` in the project, with nothing of the caller's environment
    /// but `PATH` and no git checkout above the scratch.
    fn run(&self, args: &[&str]) -> Output {
        let home = self.0.join("home");
        Command::new(env!("CARGO_BIN_EXE_henia"))
            .args(args)
            .current_dir(self.0.join("project"))
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", &home)
            .env("XDG_DATA_HOME", home.join("data"))
            .env("XDG_STATE_HOME", home.join("state"))
            .env("XDG_CACHE_HOME", home.join("cache"))
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("HENIA_HARNESS", "none")
            .env("GIT_CEILING_DIRECTORIES", &self.0)
            .output()
            .unwrap_or_else(|err| panic!("henia {args:?} did not start: {err}"))
    }

    /// The body of the skill that `henia` wrote to `relative`.
    fn written(&self, relative: &str) -> String {
        let path = self.0.join(relative);
        let text =
            fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
        let (_, body) = text
            .split_once("\n---\n")
            .unwrap_or_else(|| panic!("no frontmatter in {text:?}"));
        body.trim_start().to_owned()
    }
}

/// Where a component is declared.
#[derive(Debug, Clone, Copy)]
enum Layer {
    User,
    Project,
    Dependency,
    Global,
}

/// What each skill renders to with the component of `call` declared in
/// `layers`.
struct Case {
    name: &'static str,
    call: &'static str,
    layers: &'static [Layer],
    own: &'static str,
    dep: &'static str,
    shared: &'static str,
}

const CASES: [Case; 5] = [
    Case {
        name: "project-head",
        call: HEAD,
        layers: &[Layer::Project],
        own: "Project head.\n\nBody.\n",
        dep: "Body.\n",
        shared: "Body.\n",
    },
    Case {
        name: "user-head",
        call: HEAD,
        layers: &[Layer::User],
        own: "User head.\n\nBody.\n",
        dep: "User head.\n\nBody.\n",
        shared: "User head.\n\nBody.\n",
    },
    Case {
        name: "user-and-project-head",
        call: HEAD,
        layers: &[Layer::User, Layer::Project],
        own: "Project head.\n\nBody.\n",
        dep: "User head.\n\nBody.\n",
        shared: "User head.\n\nBody.\n",
    },
    Case {
        name: "a-head-in-each-layer",
        call: HEAD,
        layers: &[
            Layer::User,
            Layer::Project,
            Layer::Dependency,
            Layer::Global,
        ],
        own: "Project head.\n\nBody.\n",
        dep: "Dependency head.\n\nBody.\n",
        shared: "Global head.\n\nBody.\n",
    },
    Case {
        name: "user-and-project-note",
        call: NOTE,
        layers: &[Layer::User, Layer::Project],
        own: "Project note.\n",
        dep: "User note.\n",
        shared: "User note.\n",
    },
];

/// The scratch of `command`'s run of `case`.
fn laid_out(command: &str, case: &Case) -> Scratch {
    let scratch = Scratch::new(&format!("{command}-{}", case.name), case.call);
    for layer in case.layers {
        scratch.component(*layer, case.call);
    }
    scratch
}

fn succeeds(output: &Output, case: &str) {
    assert_eq!(
        output.status.code(),
        Some(0),
        "{case}: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn show_expands_a_package_without_the_project_components() {
    for case in &CASES {
        let scratch = laid_out("show", case);
        for (skill, want) in [
            ("own", case.own),
            ("dep", case.dep),
            ("shared", case.shared),
            ("outer", case.dep),
        ] {
            let output = scratch.run(&["show", skill]);
            succeeds(&output, case.name);
            assert_eq!(
                String::from_utf8_lossy(&output.stdout),
                want,
                "{}: show {skill}",
                case.name
            );
        }
    }
}

#[test]
fn build_and_install_expand_a_package_without_the_project_components() {
    for case in &CASES {
        let scratch = laid_out("build", case);
        succeeds(&scratch.run(&["build", "--output", "../out"]), case.name);
        succeeds(&scratch.run(&["install"]), case.name);
        succeeds(&scratch.run(&["install", "--global"]), case.name);
        for (file, want) in [
            ("out/claude/skills/own/SKILL.md", case.own),
            ("out/claude/skills/dep/SKILL.md", case.dep),
            ("project/.claude/skills/own/SKILL.md", case.own),
            ("project/.claude/skills/dep/SKILL.md", case.dep),
            ("global/skills/shared/SKILL.md", case.shared),
        ] {
            assert_eq!(scratch.written(file), want, "{}: {file}", case.name);
        }
    }
}

#[test]
fn lint_expands_a_package_without_the_project_components() {
    for case in &CASES {
        let scratch = laid_out("lint", case);
        let output = scratch.run(&["lint"]);
        succeeds(&output, case.name);
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "",
            "{}: lint findings",
            case.name
        );
    }
}

#[test]
fn a_component_of_the_project_alone_is_unknown_in_a_package() {
    let scratch = Scratch::new("project-note", NOTE);
    scratch.component(Layer::Project, NOTE);
    let output = scratch.run(&["show", "dep"]);
    let shown = String::from_utf8_lossy(&output.stdout);
    assert!(
        shown.contains("error [unknown-component] unknown component note"),
        "show dep: {shown}"
    );
}
