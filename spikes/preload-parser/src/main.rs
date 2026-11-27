//! AD-19 preload parser spike (HRS-034): henia-go's preload policy cases against each
//! candidate parser in order, stopping at the first that passes every case.

mod brush;
mod cases;
mod graphql;
mod ir;
mod policy;
mod skill;

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use ir::Candidate;

const CANDIDATES: &[Candidate] = &[brush::CANDIDATE];

struct Report {
    passed: usize,
    failed: usize,
}

impl Report {
    fn record(&mut self, suite: &str, case: &str, want: &str, got: &str, pass: bool) {
        if pass {
            self.passed += 1;
        } else {
            self.failed += 1;
        }
        let result = if pass { "pass" } else { "FAIL" };
        println!(
            "| {suite} | {} | {} | {} | {result} |",
            cell(case),
            cell(want),
            cell(got)
        );
    }
}

fn cell(text: &str) -> String {
    if text.is_empty() {
        return "allowed".into();
    }
    let text = text.replace('|', "\\|").replace('\n', "\\n");
    if text.contains('`') {
        format!("`` {text} ``")
    } else {
        format!("`{text}`")
    }
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("preload-spike-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch directory");
    dir
}

fn check_suite(candidate: &Candidate, report: &mut Report) {
    let dir = scratch("check");
    for (name, content) in cases::CHECK_FILES {
        fs::write(dir.join(name), content).expect("fixture");
    }
    for (command, want) in cases::CHECK {
        let got = policy::check(command, &dir, &[], candidate.parse);
        let rule = got.as_ref().map_or("", |r| r.rule.as_str());
        let detail = got.as_ref().map(ToString::to_string).unwrap_or_default();
        report.record("TestCheck", command, want, &detail, rule == *want);
    }
    let _ = fs::remove_dir_all(dir);
}

fn configured_suite(candidate: &Candidate, report: &mut Report) {
    for (command, want) in cases::CONFIGURED {
        let got = policy::check(
            command,
            Path::new(""),
            cases::CONFIGURED_RULES,
            candidate.parse,
        );
        let reason = got.as_ref().map_or("", |r| r.reason.as_str());
        report.record(
            "TestCheckConfiguredRules",
            command,
            want,
            reason,
            reason == *want,
        );
    }
    for (label, rule) in cases::BAD_RULES {
        let got = policy::check("ls", Path::new(""), &[*rule], candidate.parse);
        let rule = got.as_ref().map_or("", |r| r.rule.as_str());
        report.record(
            "TestCheckConfiguredRules",
            &format!("ls with {label}"),
            "henia.toml",
            rule,
            rule == "henia.toml",
        );
    }
}

fn graphql_suite(report: &mut Report) {
    for (document, mutation, invalid) in cases::GRAPHQL {
        let got = graphql::mutation(document);
        let pass =
            got.as_ref().is_ok_and(|m| m == mutation && !invalid) || (got.is_err() && *invalid);
        let want = format!("mutation={mutation} invalid={invalid}");
        report.record(
            "TestGraphQLMutation",
            document,
            &want,
            &format!("{got:?}"),
            pass,
        );
    }
}

fn fields_suite(candidate: &Candidate, report: &mut Report) {
    for (policy, want) in cases::FIELDS {
        let got = (candidate.fields)(policy)
            .ok()
            .filter(|words| !words.is_empty());
        let pass = got
            .as_deref()
            .map(|w| w.iter().map(String::as_str).collect::<Vec<_>>())
            == want.map(<[&str]>::to_vec);
        let want = want.map_or_else(|| "is not a command".to_owned(), |w| format!("{w:?}"));
        let got = got.map_or_else(|| "is not a command".to_owned(), |w| format!("{w:?}"));
        report.record("shell.Fields", policy, &want, &got, pass);
    }
}

fn quote_suite(candidate: &Candidate, report: &mut Report) {
    for text in cases::QUOTE {
        let got = (candidate.quote)(text).and_then(|quoted| {
            let stmts = (candidate.parse)(&quoted)?;
            match stmts.as_slice() {
                [stmt]
                    if stmt.redirects.is_empty()
                        && stmt.args.len() == 1
                        && stmt.args[0].literal =>
                {
                    Ok((quoted, stmt.args[0].text.clone()))
                }
                _ => Err(format!("{quoted} does not parse to one literal word")),
            }
        });
        let pass = got.as_ref().is_ok_and(|(_, back)| back == text);
        let detail = got.map_or_else(|err| err, |(quoted, _)| quoted);
        report.record("syntax.Quote round trip", text, text, &detail, pass);
    }
}

fn skill_suite(candidate: &Candidate, report: &mut Report) {
    let parent = scratch("skill");
    let (skill_dir, project) = (parent.join("skill"), parent.join("project"));
    fs::create_dir_all(skill_dir.join("scripts")).expect("skill directory");
    fs::create_dir_all(&project).expect("project directory");
    let executable = |path: &Path, body: &str| {
        fs::write(path, body).expect("script");
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod");
    };
    executable(
        &skill_dir.join("scripts/x"),
        "#!/bin/sh\necho \"argv: $*\"\npwd -P\n",
    );
    executable(&parent.join("outside"), "#!/bin/sh\necho outside\n");
    symlink(parent.join("outside"), skill_dir.join("scripts/link")).expect("symlink");
    let cwd = fs::canonicalize(&project).expect("project path");
    let cwd = cwd.to_str().expect("utf-8 path");
    for (name, command, want) in cases::SKILL_SCRIPT {
        let want = want.replace("{cwd}", cwd);
        let got = skill::run(command, &project, Some(&skill_dir), candidate);
        report.record(
            "TestRunSkillScript",
            &format!("{name}: {command}"),
            &want,
            &got,
            got.contains(&want),
        );
    }
    let got = skill::run("scripts/x", &project, None, candidate);
    report.record(
        "TestRunSkillScript",
        "without a skill directory: scripts/x",
        "exit status 127",
        &got,
        got.contains("exit status 127"),
    );
    let _ = fs::remove_dir_all(parent);
}

fn main() -> ExitCode {
    let mut graphql = Report {
        passed: 0,
        failed: 0,
    };
    println!(
        "## parser-independent\n\n| suite | case | want | got | result |\n|---|---|---|---|---|"
    );
    graphql_suite(&mut graphql);
    println!("\n{} passed, {} failed\n", graphql.passed, graphql.failed);
    for candidate in CANDIDATES {
        let mut report = Report {
            passed: 0,
            failed: 0,
        };
        println!(
            "## {} {}\n\n| suite | case | want | got | result |\n|---|---|---|---|---|",
            candidate.name, candidate.version
        );
        check_suite(candidate, &mut report);
        configured_suite(candidate, &mut report);
        fields_suite(candidate, &mut report);
        quote_suite(candidate, &mut report);
        skill_suite(candidate, &mut report);
        println!(
            "\n{} {}: {} passed, {} failed\n",
            candidate.name, candidate.version, report.passed, report.failed
        );
        if report.failed == 0 && graphql.failed == 0 {
            println!("adopt {} {}", candidate.name, candidate.version);
            return ExitCode::SUCCESS;
        }
    }
    println!("no candidate passes every case");
    ExitCode::FAILURE
}
