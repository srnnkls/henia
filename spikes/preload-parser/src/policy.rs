//! Port of henia-go `internal/preload/policy.go` and `builtin.go` over [`crate::ir`].

use std::fmt;
use std::fs;
use std::path::Path;

use regex::Regex;

use crate::cases::Rule;
use crate::graphql;
use crate::ir::{Redirect, Stmt, Word};

pub type Parse = fn(&str) -> Result<Vec<Stmt>, String>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub rule: String,
    pub reason: String,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "blocked by {}: {}", self.rule, self.reason)
    }
}

pub fn refuse(rule: &str, reason: impl Into<String>) -> Option<Refusal> {
    Some(Refusal {
        rule: format!("henia/{rule}"),
        reason: reason.into(),
    })
}

fn configured(reason: impl Into<String>) -> Refusal {
    Refusal {
        rule: "henia.toml".into(),
        reason: reason.into(),
    }
}

macro_rules! bail {
    ($refusal:expr) => {
        if let refusal @ Some(_) = $refusal {
            return refusal;
        }
    };
}

pub fn check(command: &str, dir: &Path, rules: &[Rule], parse: Parse) -> Option<Refusal> {
    let mut checker = Checker {
        dir,
        rules: Vec::new(),
        parse,
        depth: 0,
    };
    let mut patterns = Vec::new();
    for rule in rules {
        if rule.pattern.is_empty() == rule.command.is_empty() {
            return Some(configured(
                "a preload.refuse rule needs either a command or a pattern",
            ));
        }
        if rule.pattern.is_empty() {
            checker.rules.push(*rule);
            continue;
        }
        match Regex::new(rule.pattern) {
            Ok(re) => patterns.push((
                re,
                if rule.reason.is_empty() {
                    format!("matches {}", rule.pattern)
                } else {
                    rule.reason.to_owned()
                },
            )),
            Err(err) => {
                return Some(configured(format!(
                    "invalid preload.refuse pattern {:?}: {err}",
                    rule.pattern
                )));
            }
        }
    }
    if let Some((_, reason)) = patterns.iter().find(|(re, _)| re.is_match(command)) {
        return Some(configured(reason.clone()));
    }
    checker.script(command)
}

struct Checker<'a> {
    dir: &'a Path,
    rules: Vec<Rule>,
    parse: Parse,
    depth: usize,
}

const HARMLESS_TARGETS: &[&str] = &["/dev/null", "/dev/stdout", "/dev/stderr"];

fn redirect(r: &Redirect) -> Option<Refusal> {
    let target = match r {
        Redirect::Write(target) => target,
        Redirect::DuplicateOutput(target) => {
            if target.literal
                && (target.text == "-"
                    || target
                        .text
                        .trim_matches(|c: char| c.is_ascii_digit())
                        .is_empty())
            {
                return None;
            }
            target
        }
        _ => return None,
    };
    if !target.literal {
        return refuse(
            "redirect",
            "redirects output to a target that is not literal",
        );
    }
    if HARMLESS_TARGETS.contains(&target.text.as_str()) {
        return None;
    }
    refuse("redirect", format!("redirects output into {}", target.text))
}

fn base(path: &str) -> &str {
    if path.is_empty() {
        return ".";
    }
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return "/";
    }
    trimmed.rsplit_once('/').map_or(trimmed, |(_, name)| name)
}

fn is_operand(a: &Word) -> bool {
    !a.literal || !a.text.starts_with('-') || a.text == "-"
}

fn subcommand<'w>(args: &'w [Word], valued: &[&str]) -> (&'w str, bool) {
    positionals(args, valued)
        .first()
        .map_or(("", true), |w| (w.text.as_str(), w.literal))
}

fn after_subcommand<'w>(args: &'w [Word], valued: &[&str]) -> &'w [Word] {
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if is_operand(a) {
            return &args[i + 1..];
        }
        if a.text == "--" {
            return &args[(i + 2).min(args.len())..];
        }
        if valued.contains(&a.text.as_str()) {
            i += 1;
        }
        i += 1;
    }
    &[]
}

fn positionals<'w>(args: &'w [Word], valued: &[&str]) -> Vec<&'w Word> {
    let mut rest = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if is_operand(a) {
            rest.push(a);
        } else if a.text == "--" {
            rest.extend(&args[i + 1..]);
            return rest;
        } else if valued.contains(&a.text.as_str()) {
            i += 1;
        }
        i += 1;
    }
    rest
}

fn skip_options<'w>(args: &'w [Word], valued: &[&str]) -> &'w [Word] {
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if is_operand(a) {
            return &args[i..];
        }
        if a.text == "--" {
            return &args[i + 1..];
        }
        if valued.contains(&a.text.as_str()) {
            i += 1;
        }
        i += 1;
    }
    &[]
}

fn next(args: &[Word], i: &mut usize) -> Word {
    if *i + 1 < args.len() {
        *i += 1;
        args[*i].clone()
    } else {
        Word::literal("")
    }
}

impl Checker<'_> {
    fn script(&mut self, source: &str) -> Option<Refusal> {
        if self.depth > 8 {
            return refuse("uninspectable", "commands nest too deeply to inspect");
        }
        self.depth += 1;
        let refusal = self.statements(source);
        self.depth -= 1;
        refusal
    }

    fn statements(&mut self, source: &str) -> Option<Refusal> {
        let stmts = match (self.parse)(source) {
            Ok(stmts) => stmts,
            Err(err) => return refuse("unparseable", format!("cannot parse the command: {err}")),
        };
        for stmt in &stmts {
            for r in &stmt.redirects {
                bail!(redirect(r));
            }
            if !stmt.args.is_empty() {
                bail!(self.command(&stmt.args, &stmt.redirects));
            }
        }
        None
    }

    fn stdin(&self, redirects: &[Redirect]) -> Option<String> {
        for r in redirects.iter().rev() {
            match r {
                Redirect::HereDoc(None) => return Some(String::new()),
                Redirect::HereDoc(Some(body)) => return body.literal.then(|| body.text.clone()),
                Redirect::HereString(word) => {
                    return word.literal.then(|| format!("{}\n", word.text));
                }
                Redirect::Read(name) => return name.literal.then(|| self.read(&name.text))?,
                _ => {}
            }
        }
        None
    }

    fn read(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.dir.join(name)).ok()
    }

    fn command(&mut self, words: &[Word], redirects: &[Redirect]) -> Option<Refusal> {
        if !words[0].literal || words[0].text.contains(['*', '?', '[']) {
            return refuse("dynamic-command", "the command name is not literal");
        }
        let name = base(&words[0].text);
        let args = &words[1..];
        for rule in &self.rules {
            if rule.command != name {
                continue;
            }
            let (sub, ok) = subcommand(args, &[]);
            if rule.subcommands.is_empty() || !ok || rule.subcommands.contains(&sub) {
                let reason = if rule.reason.is_empty() {
                    format!(
                        "{} is refused by preload.refuse",
                        format!("{name} {sub}").trim()
                    )
                } else {
                    rule.reason.to_owned()
                };
                return Some(configured(reason));
            }
        }
        if PRIVILEGED.contains(&name) {
            return refuse(
                "privilege",
                format!("{name} runs a command with other privileges"),
            );
        }
        if let Some(wrapper) = wrapper(name) {
            return self.wrapped(name, &wrapper, args, redirects);
        }
        if SHELLS.contains(&name) {
            return self.shell(name, args, redirects);
        }
        match name {
            "eval" => {
                let mut parts = Vec::new();
                for a in args {
                    if !a.literal {
                        return refuse("uninspectable", "eval runs a command that is not literal");
                    }
                    parts.push(a.text.as_str());
                }
                return self.script(&parts.join(" "));
            }
            "source" | "." => {
                return refuse(
                    "uninspectable",
                    format!("{name} runs a script Henia cannot inspect"),
                );
            }
            "find" => return self.find(args),
            _ if FILE_WRITERS.contains(&name) => {
                return refuse("file-write", format!("{name} changes files"));
            }
            "sed" | "gsed" | "perl" => return in_place(name, args),
            "gh" => return self.gh(args, redirects),
            "curl" => return curl(args),
            "wget" => return wget(args),
            _ if HTTPIE.contains(&name) => return httpie(name, args),
            _ if REMOTE_SHELLS.contains(&name) => {
                return refuse(
                    "remote",
                    format!("{name} runs commands on or copies files to another host"),
                );
            }
            _ if PROCESS_CONTROL.contains(&name) => {
                return refuse(
                    "process-control",
                    format!("{name} signals or stops processes"),
                );
            }
            "osascript" => return refuse("daemon", "osascript drives other applications"),
            "emacsclient" => {
                if args
                    .iter()
                    .any(|a| a.text == "-e" || a.text == "--eval" || a.text.starts_with("--eval="))
                {
                    return refuse("daemon", "emacsclient --eval changes the running Emacs");
                }
                return None;
            }
            "security" => {
                let (sub, ok) = subcommand(args, &[]);
                if !ok {
                    return refuse("dynamic-command", "the security subcommand is not literal");
                }
                if SECURITY_WRITES.iter().any(|prefix| sub.starts_with(prefix)) {
                    return refuse("daemon", format!("security {sub} changes the keychain"));
                }
                return None;
            }
            _ => {}
        }
        let family = family(name)?;
        if family.always {
            return refuse(family.rule, format!("{name} {}", family.effect));
        }
        let (sub, ok) = subcommand(args, family.valued);
        if !ok {
            return refuse(
                "dynamic-command",
                format!("the {name} subcommand is not literal"),
            );
        }
        if family.subcommands.contains(&sub) {
            return refuse(family.rule, format!("{name} {sub} {}", family.effect));
        }
        if let Some((_, allowed)) = family.nested.iter().find(|(nested, _)| *nested == sub) {
            let (next, ok) = subcommand(after_subcommand(args, family.valued), &[]);
            if !ok || !allowed.contains(&next) {
                let next = if next.is_empty() { "(default)" } else { next };
                return refuse(
                    family.rule,
                    format!("{name} {sub} {next} {}", family.effect),
                );
            }
        }
        None
    }

    fn wrapped(
        &mut self,
        name: &str,
        w: &Wrapper,
        args: &[Word],
        redirects: &[Redirect],
    ) -> Option<Refusal> {
        for a in args {
            if w.inspect_nothing.contains(&a.text.as_str()) {
                return None;
            }
            if w.uninspectable.iter().any(|flag| {
                a.text == *flag
                    || a.text
                        .strip_prefix(flag)
                        .is_some_and(|r| r.starts_with('='))
            }) {
                return refuse(
                    "uninspectable",
                    format!("{name} {} runs a command Henia cannot inspect", a.text),
                );
            }
        }
        let mut inner = skip_options(args, w.valued);
        if name == "env" {
            while let Some(first) = inner.first()
                && first.literal
                && first.text.contains('=')
                && !first.text.starts_with('=')
            {
                inner = skip_options(&inner[1..], w.valued);
            }
        }
        if w.positional && !inner.is_empty() {
            inner = &inner[1..];
        }
        if inner.is_empty() {
            return None;
        }
        if name == "xargs" {
            let mut with_stdin = inner.to_vec();
            with_stdin.push(Word {
                text: "<stdin>".into(),
                literal: false,
            });
            return self.command(&with_stdin, redirects);
        }
        self.command(inner, redirects)
    }

    fn shell(&mut self, name: &str, args: &[Word], redirects: &[Redirect]) -> Option<Refusal> {
        let mut command = false;
        let mut i = 0;
        while i < args.len() {
            let a = &args[i];
            if !a.literal {
                return refuse(
                    "uninspectable",
                    format!("{name} runs a script Henia cannot inspect"),
                );
            }
            let text = a.text.as_str();
            if text == "--" {
                break;
            } else if matches!(text, "-o" | "+o" | "-O" | "+O" | "--rcfile" | "--init-file") {
                i += 1;
            } else if (text.starts_with('-') || text.starts_with('+')) && text.len() > 1 {
                if !text.starts_with("--") && text.contains('c') {
                    command = true;
                }
            } else if command {
                return self.script(text);
            } else {
                return refuse(
                    "uninspectable",
                    format!("{name} runs the script {text}, which Henia does not inspect"),
                );
            }
            i += 1;
        }
        if command {
            return refuse("uninspectable", format!("{name} -c has no command"));
        }
        match self.stdin(redirects) {
            Some(script) => self.script(&script),
            None => refuse(
                "uninspectable",
                format!("{name} reads commands Henia cannot inspect"),
            ),
        }
    }

    fn find(&mut self, args: &[Word]) -> Option<Refusal> {
        let mut i = 0;
        while i < args.len() {
            match args[i].text.as_str() {
                "-delete" => return refuse("file-write", "find -delete deletes files"),
                flag @ ("-fprint" | "-fprint0" | "-fprintf" | "-fls") => {
                    return refuse("file-write", format!("find {flag} writes a file"));
                }
                "-exec" | "-execdir" | "-ok" | "-okdir" => {
                    let mut end = i + 1;
                    while end < args.len() && args[end].text != ";" && args[end].text != "+" {
                        end += 1;
                    }
                    if end > i + 1 {
                        bail!(self.command(&args[i + 1..end], &[]));
                    }
                    i = end;
                }
                _ => {}
            }
            i += 1;
        }
        None
    }

    fn gh(&mut self, args: &[Word], redirects: &[Redirect]) -> Option<Refusal> {
        let rest = positionals(args, GH_VALUED);
        let first = rest.first()?;
        if !first.literal {
            return refuse("dynamic-command", "the gh command is not literal");
        }
        let group = first.text.as_str();
        if group == "api" {
            return self.gh_api(after_subcommand(args, GH_VALUED), redirects);
        }
        let subs = gh_mutations(group)?;
        if subs.is_empty() {
            return refuse("gh", format!("gh {group} changes GitHub state"));
        }
        let second = rest.get(1)?;
        if !second.literal {
            return refuse(
                "dynamic-command",
                format!("the gh {group} subcommand is not literal"),
            );
        }
        if subs.contains(&second.text.as_str()) {
            return refuse(
                "gh",
                format!("gh {group} {} changes GitHub state", second.text),
            );
        }
        None
    }

    fn gh_api(&self, args: &[Word], redirects: &[Redirect]) -> Option<Refusal> {
        struct Field {
            key: String,
            value: String,
            typed: bool,
            literal: bool,
        }
        let field = |w: &Word, typed: bool| {
            let (key, value) = w.text.split_once('=').unwrap_or((&w.text, ""));
            Field {
                key: key.to_owned(),
                value: value.to_owned(),
                typed,
                literal: w.literal,
            }
        };
        let mut fields = Vec::new();
        let mut endpoint: Option<&Word> = None;
        let mut input: Option<Word> = None;
        let mut i = 0;
        while i < args.len() {
            let a = &args[i];
            let (name, value, attached) = match a.text.split_once('=') {
                Some((name, value)) => (name, value, true),
                None => (a.text.as_str(), "", false),
            };
            if !a.literal && endpoint.is_none() {
                return refuse("dynamic-command", "the gh api endpoint is not literal");
            } else if is_operand(a) {
                endpoint.get_or_insert(a);
            } else if name == "-X" || name == "--method" {
                let v = if attached {
                    Word {
                        text: value.into(),
                        literal: a.literal,
                    }
                } else {
                    next(args, &mut i)
                };
                bail!(method("gh api", &v.text, v.literal));
            } else if let Some(m) = a.text.strip_prefix("-X") {
                bail!(method("gh api", m, true));
            } else if matches!(name, "-f" | "--raw-field" | "-F" | "--field") {
                let typed = name == "-F" || name == "--field";
                if attached {
                    fields.push(field(
                        &Word {
                            text: value.into(),
                            literal: a.literal,
                        },
                        typed,
                    ));
                } else {
                    fields.push(field(&next(args, &mut i), typed));
                }
            } else if a.text.starts_with("-f") || a.text.starts_with("-F") {
                fields.push(field(
                    &Word::literal(&a.text[2..]),
                    a.text.starts_with("-F"),
                ));
            } else if name == "--input" {
                input = Some(if attached {
                    Word {
                        text: value.into(),
                        literal: a.literal,
                    }
                } else {
                    next(args, &mut i)
                });
            } else if GH_API_VALUED.contains(&a.text.as_str()) {
                i += 1;
            }
            i += 1;
        }
        if endpoint.is_none_or(|e| base(&e.text).trim_end_matches('/') != "graphql") {
            return None;
        }
        let mut document = None;
        for f in fields.iter().filter(|f| f.key == "query") {
            document = if !f.literal {
                return refuse("graphql", "the GraphQL document is not literal");
            } else if f.typed && f.value == "@-" {
                self.stdin(redirects)
            } else if f.typed && f.value.starts_with('@') {
                self.read(&f.value[1..])
            } else {
                Some(f.value.clone())
            };
        }
        if document.is_none()
            && let Some(input) = input.filter(|input| input.literal)
        {
            let body = if input.text == "-" {
                self.stdin(redirects)
            } else {
                self.read(&input.text)
            };
            document = body
                .and_then(|body| serde_json::from_str::<serde_json::Value>(&body).ok())
                .and_then(|request| request.get("query")?.as_str().map(str::to_owned))
                .filter(|query| !query.is_empty());
        }
        let Some(document) = document else {
            return refuse(
                "graphql",
                "cannot read the GraphQL document gh api graphql sends",
            );
        };
        match graphql::mutation(&document) {
            Err(err) => refuse(
                "graphql",
                format!("cannot read the GraphQL document: {err}"),
            ),
            Ok(true) => refuse("graphql", "gh api graphql runs a mutation"),
            Ok(false) => None,
        }
    }
}

fn in_place(name: &str, args: &[Word]) -> Option<Refusal> {
    for a in args {
        if a.text == "--in-place" || a.text.starts_with("--in-place=") {
            return refuse("file-write", format!("{name} --in-place edits files"));
        }
        if a.text.starts_with('-')
            && !a.text.starts_with("--")
            && a.text[1..].contains('i')
            && a.literal
        {
            let flags = &a.text[1..];
            if (name == "sed" || name == "gsed")
                && let (Some(script), Some(edit)) = (flags.find(['e', 'f']), flags.find('i'))
                && script < edit
            {
                continue;
            }
            return refuse("file-write", format!("{name} -i edits files in place"));
        }
    }
    None
}

const READ_METHODS: &[&str] = &["GET", "HEAD", "OPTIONS", "POST", "QUERY"];

fn method(tool: &str, value: &str, literal: bool) -> Option<Refusal> {
    if !literal {
        return refuse(
            "http-method",
            format!("{tool} sends a request whose method is not literal"),
        );
    }
    let upper = value.to_uppercase();
    if !READ_METHODS.contains(&upper.as_str()) {
        return refuse("http-method", format!("{tool} sends a {upper} request"));
    }
    None
}

const CURL_VALUED: &str = "AbcCdDeEFHKmoPQrtTuUwxXyYz";

fn curl(args: &[Word]) -> Option<Refusal> {
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        let text = a.text.as_str();
        if is_operand(a) {
        } else if text == "--request" {
            let v = next(args, &mut i);
            bail!(method("curl", &v.text, v.literal));
        } else if let Some(m) = text.strip_prefix("--request=") {
            bail!(method("curl", m, true));
        } else if text == "--upload-file" || text.starts_with("--upload-file=") {
            return refuse("http-method", "curl --upload-file sends a PUT request");
        } else if text == "--config" || text.starts_with("--config=") {
            return refuse(
                "uninspectable",
                "curl --config reads options Henia cannot inspect",
            );
        } else if !text.starts_with("--") {
            for (j, flag) in text.char_indices().skip(1) {
                if !CURL_VALUED.contains(flag) {
                    continue;
                }
                let attached = &text[j + flag.len_utf8()..];
                let value = if attached.is_empty() {
                    next(args, &mut i)
                } else {
                    Word::literal(attached)
                };
                match flag {
                    'X' => bail!(method("curl", &value.text, value.literal)),
                    'T' => return refuse("http-method", "curl -T sends a PUT request"),
                    'K' => {
                        return refuse(
                            "uninspectable",
                            "curl -K reads options Henia cannot inspect",
                        );
                    }
                    _ => {}
                }
                break;
            }
        }
        i += 1;
    }
    None
}

fn wget(args: &[Word]) -> Option<Refusal> {
    for (i, a) in args.iter().enumerate() {
        let text = a.text.as_str();
        if text == "--method" && i + 1 < args.len() {
            bail!(method("wget", &args[i + 1].text, args[i + 1].literal));
        } else if let Some(m) = text.strip_prefix("--method=") {
            bail!(method("wget", m, a.literal));
        } else if matches!(
            text,
            "-i" | "--input-file" | "-e" | "--execute" | "--config"
        ) || text.starts_with("--input-file=")
            || text.starts_with("--config=")
        {
            return refuse(
                "uninspectable",
                format!("wget {text} reads instructions Henia cannot inspect"),
            );
        }
    }
    None
}

const HTTPIE_VALUED: &[&str] = &[
    "-a",
    "--auth",
    "-A",
    "--auth-type",
    "-o",
    "--output",
    "--session",
    "--session-read-only",
    "--verify",
    "--cert",
    "--cert-key",
    "--proxy",
    "-p",
    "--print",
    "--pretty",
    "-s",
    "--style",
    "--format-options",
    "--timeout",
    "--max-redirects",
    "--boundary",
    "--raw",
];

fn httpie(name: &str, args: &[Word]) -> Option<Refusal> {
    let rest = positionals(args, HTTPIE_VALUED);
    if rest.len() >= 2
        && rest[0].literal
        && !rest[0].text.is_empty()
        && rest[0].text.chars().all(|c| c.is_ascii_alphabetic())
    {
        return method(name, &rest[0].text, true);
    }
    None
}

const GH_VALUED: &[&str] = &["-R", "--repo", "--hostname"];

const GH_API_VALUED: &[&str] = &[
    "-X",
    "--method",
    "-f",
    "--raw-field",
    "-F",
    "--field",
    "-H",
    "--header",
    "--input",
    "-q",
    "--jq",
    "-t",
    "--template",
    "--hostname",
    "--cache",
    "-p",
    "--preview",
];

const PRIVILEGED: &[&str] = &["sudo", "doas", "su", "pkexec", "run0"];

const SHELLS: &[&str] = &["sh", "bash", "zsh", "dash", "ksh", "mksh", "fish"];

const FILE_WRITERS: &[&str] = &[
    "rm", "rmdir", "mv", "cp", "tee", "touch", "mkdir", "ln", "chmod", "chown", "chgrp",
    "truncate", "dd", "install", "shred", "unlink", "mkfifo", "mknod", "patch", "split", "csplit",
];

const HTTPIE: &[&str] = &["http", "https", "xh", "xhs"];

const REMOTE_SHELLS: &[&str] = &["ssh", "scp", "sftp", "rsync", "mosh", "telnet"];

const PROCESS_CONTROL: &[&str] = &[
    "kill", "pkill", "killall", "shutdown", "reboot", "halt", "poweroff",
];

const SECURITY_WRITES: &[&str] = &[
    "add-",
    "delete-",
    "set-",
    "create-",
    "import",
    "unlock",
    "lock",
    "remove-",
    "authorizationdb",
    "trust-settings-import",
];

#[derive(Default)]
struct Wrapper {
    valued: &'static [&'static str],
    positional: bool,
    inspect_nothing: &'static [&'static str],
    uninspectable: &'static [&'static str],
}

fn wrapper(name: &str) -> Option<Wrapper> {
    const TIMEOUT: &[&str] = &["-s", "--signal", "-k", "--kill-after"];
    Some(match name {
        "env" => Wrapper {
            valued: &["-u", "--unset", "-C", "--chdir", "-P"],
            uninspectable: &["-S", "--split-string"],
            ..Wrapper::default()
        },
        "nice" => Wrapper {
            valued: &["-n", "--adjustment"],
            ..Wrapper::default()
        },
        "nohup" | "time" | "builtin" => Wrapper::default(),
        "command" => Wrapper {
            inspect_nothing: &["-v", "-V"],
            ..Wrapper::default()
        },
        "exec" => Wrapper {
            valued: &["-a"],
            ..Wrapper::default()
        },
        "stdbuf" => Wrapper {
            valued: &["-i", "-o", "-e"],
            ..Wrapper::default()
        },
        "caffeinate" => Wrapper {
            valued: &["-t", "-w"],
            ..Wrapper::default()
        },
        "timeout" | "gtimeout" => Wrapper {
            valued: TIMEOUT,
            positional: true,
            ..Wrapper::default()
        },
        "xargs" => Wrapper {
            valued: &[
                "-I",
                "-L",
                "-n",
                "-P",
                "-s",
                "-d",
                "-E",
                "-a",
                "--arg-file",
                "--delimiter",
                "--max-args",
                "--max-procs",
                "--max-chars",
                "--max-lines",
                "--replace",
                "--eof",
                "--process-slot-var",
            ],
            ..Wrapper::default()
        },
        _ => return None,
    })
}

#[derive(Default)]
struct Family {
    rule: &'static str,
    effect: &'static str,
    valued: &'static [&'static str],
    subcommands: &'static [&'static str],
    nested: &'static [(&'static str, &'static [&'static str])],
    always: bool,
}

fn packages(subcommands: &'static [&'static str]) -> Family {
    Family {
        rule: "package",
        effect: "changes installed packages or publishes one",
        subcommands,
        ..Family::default()
    }
}

fn daemon(subcommands: &'static [&'static str]) -> Family {
    Family {
        rule: "daemon",
        effect: "changes state through a daemon",
        subcommands,
        ..Family::default()
    }
}

fn service(subcommands: &'static [&'static str]) -> Family {
    Family {
        rule: "process-control",
        effect: "changes a running service",
        subcommands,
        ..Family::default()
    }
}

fn always(effect: &'static str) -> Family {
    Family {
        rule: "package",
        effect,
        always: true,
        ..Family::default()
    }
}

#[expect(clippy::too_many_lines, reason = "henia-go's builtin table, verbatim")]
fn family(name: &str) -> Option<Family> {
    Some(match name {
        "git" => Family {
            rule: "git",
            effect: "changes the repository or a remote",
            valued: &[
                "-C",
                "-c",
                "--git-dir",
                "--work-tree",
                "--namespace",
                "--config-env",
                "--super-prefix",
            ],
            subcommands: &[
                "push",
                "commit",
                "reset",
                "checkout",
                "switch",
                "restore",
                "merge",
                "rebase",
                "pull",
                "fetch",
                "clone",
                "init",
                "add",
                "rm",
                "mv",
                "clean",
                "cherry-pick",
                "revert",
                "am",
                "apply",
                "gc",
                "prune",
                "update-ref",
                "filter-branch",
                "send-email",
            ],
            nested: &[("stash", &["list", "show"])],
            always: false,
        },
        "npm" => packages(&[
            "install",
            "i",
            "add",
            "ci",
            "uninstall",
            "remove",
            "rm",
            "un",
            "update",
            "up",
            "upgrade",
            "publish",
            "unpublish",
            "link",
            "unlink",
            "dedupe",
            "prune",
            "exec",
            "x",
            "init",
            "create",
            "deprecate",
            "dist-tag",
            "owner",
            "access",
            "version",
        ]),
        "pnpm" => packages(&[
            "install",
            "i",
            "add",
            "remove",
            "rm",
            "uninstall",
            "update",
            "up",
            "upgrade",
            "publish",
            "link",
            "unlink",
            "dedupe",
            "prune",
            "dlx",
            "exec",
            "create",
            "import",
        ]),
        "yarn" => packages(&[
            "install", "add", "remove", "upgrade", "up", "publish", "link", "unlink", "dlx",
            "exec", "create", "init", "dedupe", "npm",
        ]),
        "bun" => packages(&[
            "install", "i", "add", "a", "remove", "rm", "update", "upgrade", "publish", "link",
            "unlink", "create", "init", "x",
        ]),
        "pip" | "pip3" => packages(&["install", "uninstall", "download", "wheel"]),
        "pipx" => packages(&[
            "install",
            "uninstall",
            "upgrade",
            "upgrade-all",
            "reinstall",
            "reinstall-all",
            "inject",
            "run",
            "ensurepath",
        ]),
        "uv" => packages(&[
            "add", "remove", "sync", "lock", "pip", "tool", "publish", "venv", "init", "python",
            "self", "run", "export", "build",
        ]),
        "poetry" => packages(&[
            "add", "remove", "install", "update", "lock", "publish", "build", "init", "new",
            "self", "run",
        ]),
        "cargo" => packages(&[
            "install",
            "uninstall",
            "add",
            "remove",
            "publish",
            "yank",
            "update",
            "new",
            "init",
            "run",
            "owner",
            "login",
            "logout",
        ]),
        "go" => packages(&["install", "get", "run", "generate", "work", "mod"]),
        "gem" => packages(&[
            "install",
            "uninstall",
            "update",
            "push",
            "yank",
            "owner",
            "cleanup",
        ]),
        "brew" => packages(&[
            "install",
            "uninstall",
            "remove",
            "rm",
            "reinstall",
            "upgrade",
            "update",
            "tap",
            "untap",
            "link",
            "unlink",
            "cleanup",
            "autoremove",
            "pin",
            "unpin",
            "services",
            "bundle",
        ]),
        "apt" => packages(&[
            "install",
            "remove",
            "purge",
            "upgrade",
            "full-upgrade",
            "dist-upgrade",
            "update",
            "autoremove",
        ]),
        "apt-get" => packages(&[
            "install",
            "remove",
            "purge",
            "upgrade",
            "dist-upgrade",
            "update",
            "autoremove",
            "build-dep",
        ]),
        "dnf" | "yum" => packages(&[
            "install",
            "remove",
            "erase",
            "upgrade",
            "update",
            "downgrade",
            "reinstall",
            "autoremove",
            "swap",
        ]),
        "zypper" => packages(&[
            "install",
            "in",
            "remove",
            "rm",
            "update",
            "up",
            "dist-upgrade",
            "dup",
            "patch",
        ]),
        "pacman" | "nix-env" => always("changes installed packages"),
        "apk" => packages(&["add", "del", "upgrade", "update", "fix"]),
        "nix" => packages(&[
            "profile",
            "build",
            "develop",
            "run",
            "shell",
            "copy",
            "store",
            "registry",
            "upgrade-nix",
        ]),
        "mise" => packages(&[
            "install",
            "i",
            "use",
            "u",
            "uninstall",
            "rm",
            "upgrade",
            "up",
            "prune",
            "self-update",
            "plugins",
            "trust",
            "settings",
            "set",
            "unuse",
            "run",
            "exec",
            "x",
        ]),
        "npx" | "uvx" => always("downloads and runs a package"),
        "pnpx" | "bunx" => packages(&[""]),
        "docker" => daemon(&[
            "run",
            "exec",
            "build",
            "buildx",
            "builder",
            "push",
            "pull",
            "rm",
            "rmi",
            "stop",
            "kill",
            "start",
            "restart",
            "create",
            "commit",
            "tag",
            "cp",
            "load",
            "import",
            "login",
            "logout",
            "pause",
            "unpause",
            "rename",
            "update",
            "attach",
            "network",
            "volume",
            "system",
            "compose",
            "container",
            "image",
            "plugin",
            "swarm",
            "service",
            "stack",
            "secret",
            "config",
            "node",
            "context",
            "trust",
            "manifest",
        ]),
        "podman" => daemon(&[
            "run",
            "exec",
            "build",
            "push",
            "pull",
            "rm",
            "rmi",
            "stop",
            "kill",
            "start",
            "restart",
            "create",
            "commit",
            "tag",
            "cp",
            "load",
            "import",
            "login",
            "logout",
            "pause",
            "unpause",
            "rename",
            "attach",
            "network",
            "volume",
            "system",
            "compose",
            "container",
            "image",
            "pod",
            "machine",
            "play",
            "kube",
            "secret",
            "manifest",
            "generate",
        ]),
        "kubectl" => daemon(&[
            "apply",
            "create",
            "delete",
            "edit",
            "patch",
            "replace",
            "scale",
            "rollout",
            "label",
            "annotate",
            "set",
            "expose",
            "run",
            "exec",
            "cp",
            "drain",
            "cordon",
            "uncordon",
            "taint",
            "autoscale",
            "debug",
            "attach",
            "port-forward",
            "proxy",
            "certificate",
            "config",
        ]),
        "systemctl" => service(&[
            "start",
            "stop",
            "restart",
            "reload",
            "try-restart",
            "reload-or-restart",
            "enable",
            "disable",
            "reenable",
            "kill",
            "mask",
            "unmask",
            "daemon-reload",
            "daemon-reexec",
            "isolate",
            "poweroff",
            "reboot",
            "halt",
            "suspend",
            "hibernate",
            "edit",
            "set-property",
            "link",
            "preset",
            "preset-all",
            "revert",
            "set-default",
            "set-environment",
            "unset-environment",
            "import-environment",
            "reset-failed",
            "freeze",
            "thaw",
            "clean",
        ]),
        "launchctl" => service(&[
            "load",
            "unload",
            "start",
            "stop",
            "kickstart",
            "bootstrap",
            "bootout",
            "enable",
            "disable",
            "kill",
            "remove",
            "submit",
            "setenv",
            "unsetenv",
            "config",
            "reboot",
        ]),
        "service" => service(&["start", "stop", "restart", "reload"]),
        "defaults" => Family {
            rule: "daemon",
            effect: "changes macOS preferences",
            subcommands: &["write", "delete", "import", "rename"],
            ..Family::default()
        },
        "tmux" => Family {
            rule: "daemon",
            effect: "changes the tmux server",
            valued: &["-L", "-S", "-f", "-T"],
            subcommands: &[
                "send-keys",
                "send",
                "kill-server",
                "kill-session",
                "kill-window",
                "killw",
                "kill-pane",
                "killp",
                "new-session",
                "new",
                "new-window",
                "neww",
                "split-window",
                "splitw",
                "run-shell",
                "run",
                "respawn-pane",
                "respawn-window",
                "rename-session",
                "rename-window",
                "set-option",
                "set",
                "set-window-option",
                "setw",
                "set-environment",
                "setenv",
                "source-file",
                "source",
                "load-buffer",
                "paste-buffer",
                "pipe-pane",
                "move-window",
                "swap-pane",
                "detach-client",
                "switch-client",
            ],
            ..Family::default()
        },
        _ => return None,
    })
}

fn gh_mutations(group: &str) -> Option<&'static [&'static str]> {
    Some(match group {
        "pr" => &[
            "merge",
            "create",
            "new",
            "edit",
            "comment",
            "close",
            "reopen",
            "ready",
            "review",
            "lock",
            "unlock",
            "update-branch",
            "checkout",
            "co",
            "revert",
        ],
        "issue" => &[
            "create", "new", "edit", "comment", "close", "reopen", "delete", "transfer", "lock",
            "unlock", "pin", "unpin", "develop",
        ],
        "repo" => &[
            "create",
            "new",
            "delete",
            "edit",
            "fork",
            "rename",
            "archive",
            "unarchive",
            "sync",
            "clone",
            "set-default",
            "deploy-key",
            "autolink",
            "gitignore",
            "license",
        ],
        "release" => &[
            "create",
            "new",
            "delete",
            "edit",
            "upload",
            "delete-asset",
            "download",
        ],
        "gist" => &["create", "new", "delete", "edit", "clone", "rename"],
        "label" => &["create", "delete", "edit", "clone"],
        "secret" | "variable" => &["set", "delete", "remove"],
        "workflow" => &["run", "enable", "disable"],
        "run" => &["rerun", "cancel", "delete", "download"],
        "cache" => &["delete"],
        "ssh-key" | "gpg-key" => &["add", "delete"],
        "project" => &[
            "create",
            "delete",
            "edit",
            "close",
            "copy",
            "field-create",
            "field-delete",
            "item-add",
            "item-archive",
            "item-create",
            "item-delete",
            "item-edit",
            "link",
            "unlink",
            "mark-template",
        ],
        "auth" => &["login", "logout", "refresh", "setup-git", "switch"],
        "config" => &["set", "clear-cache"],
        "extension" | "ext" => &["install", "upgrade", "remove", "create", "exec"],
        "alias" => &["set", "delete", "import"],
        "codespace" | "cs" => &[
            "create", "delete", "edit", "stop", "rebuild", "cp", "ssh", "code", "jupyter", "ports",
        ],
        "ruleset" => &[],
        "agent-task" => &["create"],
        _ => return None,
    })
}
