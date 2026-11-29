//! The `henia` command line: usage exits and argument checks that run before
//! any workflow.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn henia(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_henia"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap_or_else(|err| panic!("henia {args:?} did not start: {err}"))
}

fn workspace(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("notes")).unwrap_or_else(|err| panic!("notes: {err}"));
    fs::create_dir_all(dir.join("project")).unwrap_or_else(|err| panic!("project: {err}"));
    fs::write(dir.join("notes").join("a.md"), "# Alpha\n")
        .unwrap_or_else(|err| panic!("a.md: {err}"));
    dir
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn usage_errors_exit_2() {
    let dir = workspace("usage");
    let usage_errors: [&[&str]; 5] = [
        &["frobnicate"],
        &["show"],
        &["show", "git", "extra"],
        &["context"],
        &["preload", "--", "true"],
    ];
    let wrong: Vec<String> = usage_errors
        .iter()
        .filter_map(|args| {
            let code = henia(&dir, args).status.code();
            (code != Some(2)).then(|| format!("henia {}: exit {code:?}", args.join(" ")))
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "usage errors must exit 2:\n{}",
        wrong.join("\n")
    );
}

#[test]
fn query_path_replaces_the_library() {
    let dir = workspace("query-path");
    let library_flags: [(&[&str], &str); 4] = [
        (&["--project", "project"], "project"),
        (&["--package", "project"], "package"),
        (&["--harness", "claude"], "harness"),
        (&["--canonical"], "canonical"),
    ];
    for (flag_args, name) in library_flags {
        let mut args = vec!["query", "(heading) @h", "--path", "notes"];
        args.extend_from_slice(flag_args);
        let output = henia(&dir, &args);
        let printed = text(&output);
        let want = format!("henia query: --path replaces the library; drop --{name}");
        assert!(
            printed
                .lines()
                .any(|line| line.trim_start_matches("henia: ") == want),
            "henia {}: want {want:?}, got:\n{printed}",
            args.join(" ")
        );
        assert!(
            !printed.contains("@h"),
            "henia {}: rejected queries print no rows, got:\n{printed}",
            args.join(" ")
        );
        assert!(
            output.status.code() == Some(2),
            "henia {}: exit {:?}",
            args.join(" "),
            output.status.code()
        );
    }
}

#[test]
fn project_install_needs_project() {
    let dir = workspace("install-needs-project");
    let home = dir.join("home");
    let output = Command::new(env!("CARGO_BIN_EXE_henia"))
        .arg("install")
        .current_dir(dir.join("project"))
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", &home)
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_STATE_HOME", home.join("state"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env("XDG_CONFIG_HOME", home.join("config"))
        .output()
        .unwrap_or_else(|err| panic!("henia install did not start: {err}"));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.starts_with("Error: ") && stderr.contains("--global"),
        "install outside a project points at --global:\n{}",
        text(&output)
    );
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
}

#[test]
fn an_unparsable_preload_skill_is_not_a_usage_error() {
    let dir = workspace("preload-skill");
    let output = henia(&dir, &["preload", "--skill", "Bad Name", "--", "date"]);
    assert_ne!(
        output.status.code(),
        Some(2),
        "a preload of an unparsable skill is blocked, not rejected:\n{}",
        text(&output)
    );
}
