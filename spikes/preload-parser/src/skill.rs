//! Port of henia-go `skillFile` and the part of `Runner.Run` that `TestRunSkillScript` covers.

use std::fs;
use std::path::Path;
use std::process::Command;

use crate::ir::Candidate;
use crate::policy::{self, Refusal};

fn is_local(path: &str) -> bool {
    if path.is_empty() || path.starts_with('/') {
        return false;
    }
    let mut depth = 0_i32;
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => depth += 1,
        }
    }
    true
}

pub fn skill_file(
    command: &str,
    skill_dir: Option<&Path>,
    candidate: &Candidate,
) -> Result<String, Refusal> {
    let unchanged = Ok(command.to_owned());
    let Some(skill_dir) = skill_dir else {
        return unchanged;
    };
    let Some((name, span)) = (candidate.first_word)(command) else {
        return unchanged;
    };
    if !name.literal || !name.text.contains('/') || name.text.starts_with('/') {
        return unchanged;
    }
    let escapes = || Refusal {
        rule: "henia/skill-path".into(),
        reason: format!("{} leaves the skill directory", name.text),
    };
    if !is_local(&name.text) {
        return Err(escapes());
    }
    let Ok(root) = fs::canonicalize(skill_dir) else {
        return unchanged;
    };
    let Ok(target) = fs::canonicalize(root.join(&name.text)) else {
        return unchanged;
    };
    if !target.starts_with(&root) {
        return Err(escapes());
    }
    if !fs::metadata(&target).is_ok_and(|m| m.is_file()) {
        return unchanged;
    }
    let Some(Ok(quoted)) = target.to_str().map(candidate.quote) else {
        return unchanged;
    };
    Ok(format!(
        "{}{quoted}{}",
        &command[..span.start],
        &command[span.end..]
    ))
}

pub fn run(command: &str, dir: &Path, skill_dir: Option<&Path>, candidate: &Candidate) -> String {
    if let Some(refusal) = policy::check(command, dir, &[], candidate.parse) {
        return format!("henia: {refusal}");
    }
    let command = match skill_file(command, skill_dir, candidate) {
        Ok(command) => command,
        Err(refusal) => return format!("henia: {refusal}"),
    };
    let output = match Command::new("bash")
        .arg("-c")
        .arg(&command)
        .current_dir(dir)
        .output()
    {
        Ok(output) => output,
        Err(err) => return format!("henia: not run: {err}"),
    };
    let mut got = String::from_utf8_lossy(&output.stdout).into_owned();
    got.push_str(&String::from_utf8_lossy(&output.stderr));
    if let Some(code) = output.status.code().filter(|code| *code != 0) {
        got.push_str(&format!("henia: exit status {code}"));
    }
    got
}
