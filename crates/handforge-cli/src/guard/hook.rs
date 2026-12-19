//! `handforge guard hook`: the Claude Code `PreToolUse` hook (design D11).
//!
//! Claude Code sends the tool call as JSON on stdin (`tool_name`,
//! `tool_input`, `cwd`). A path belongs to a challenge repository when an
//! ancestor directory holds `.handforge-challenge.toml`, or when it is under
//! `challenges/<dir>/` of a workspace, so the hook works inside the workspace
//! and in clones elsewhere. File tools that write into a challenge repository
//! are denied, except `NOTES.md`, `docs/` and build output (`target/`,
//! `node_modules/`, `dist/`); shell commands are split with
//! `shell-words` and denied when a write operation targets such a path.
//! Everything else is allowed by printing nothing, which leaves Claude Code's
//! normal permission flow in charge.
//!
//! A denial is printed as `hookSpecificOutput.permissionDecision = "deny"`
//! with a reason that explains tutor mode to the agent, and the hook exits 0
//! (see <https://code.claude.com/docs/en/hooks#pretooluse-decision-control>).

use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::marker::{MARKER_FILE, Marker};
use crate::workspace::CONFIG_FILE;

/// The tool call Claude Code sends on stdin.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ToolCall {
    #[serde(default)]
    pub hook_event_name: Option<String>,
    #[serde(default)]
    pub tool_name: String,
    #[serde(default)]
    pub tool_input: Value,
    #[serde(default)]
    pub cwd: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Deny(String),
}

/// Tools that write files, with the input key holding the path.
const FILE_TOOLS: &[(&str, &str)] = &[
    ("Edit", "file_path"),
    ("Write", "file_path"),
    ("MultiEdit", "file_path"),
    ("NotebookEdit", "notebook_path"),
];

/// Tools that run shell commands.
const SHELL_TOOLS: &[&str] = &["Bash", "PowerShell"];

/// A write target inside a challenge repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocked {
    /// The target, resolved.
    pub path: PathBuf,
    /// The challenge repository root.
    pub repo: PathBuf,
    /// The challenge id from the marker, or the directory name.
    pub name: String,
}

/// Reads the tool call from stdin and prints a deny decision when needed.
pub fn run() -> anyhow::Result<ExitCode> {
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input)?;
    let home = std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from);
    let decision = match serde_json::from_str::<ToolCall>(&input) {
        Ok(call) => decide(&call, home.as_deref()),
        Err(e) => Decision::Deny(format!(
            "handforge guard hook could not read the tool call ({e}), so it was blocked. handforge tutor mode is on: challenge code must be written by the learner."
        )),
    };
    if let Decision::Deny(reason) = decision {
        println!("{}", deny_output(&reason));
    }
    Ok(ExitCode::SUCCESS)
}

/// The hook-protocol JSON for a denial.
pub fn deny_output(reason: &str) -> String {
    json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": reason,
        }
    })
    .to_string()
}

/// Decides one tool call.
pub fn decide(call: &ToolCall, home: Option<&Path>) -> Decision {
    if call
        .hook_event_name
        .as_deref()
        .is_some_and(|e| e != "PreToolUse")
    {
        return Decision::Allow;
    }
    let cwd = call
        .cwd
        .clone()
        .filter(|c| c.is_absolute())
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("/"));
    let cwd = real_path(&cwd);
    if let Some((tool, key)) = FILE_TOOLS.iter().find(|(t, _)| *t == call.tool_name) {
        let Some(path) = call.tool_input.get(*key).and_then(Value::as_str) else {
            return Decision::Allow;
        };
        return match blocked(&resolve(path, &cwd, home)) {
            Some(b) => Decision::Deny(reason(&format!("this {tool} call targets"), &b, &cwd)),
            None => Decision::Allow,
        };
    }
    if SHELL_TOOLS.contains(&call.tool_name.as_str()) {
        let command = call
            .tool_input
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or("");
        return match analyze(command, &cwd, home, 0) {
            Some((what, b)) => Decision::Deny(reason(&format!("this command {what}"), &b, &cwd)),
            None => Decision::Allow,
        };
    }
    Decision::Allow
}

fn reason(what: &str, b: &Blocked, cwd: &Path) -> String {
    let shown = match b.path.strip_prefix(cwd) {
        Ok(rel) if !rel.as_os_str().is_empty() => rel.display().to_string(),
        _ => b.path.display().to_string(),
    };
    format!(
        "handforge tutor mode: {what} `{shown}`, which belongs to the handforge challenge repository for `{}`. Challenge code must be written by the learner, by hand: do not create, edit, move or delete it, and do not output the code in chat instead. As a tutor you may only explain: concepts, trade-offs, guiding questions, and bugs described in prose. In a challenge repository only NOTES.md and docs/ may be edited.",
        b.name
    )
}

// ---------------------------------------------------------------------------------------------
// Paths.

/// Removes `.` and `..` components without touching the file system.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// The path with symlinks resolved in its longest existing prefix.
fn real_path(path: &Path) -> PathBuf {
    let path = normalize(path);
    let mut existing = path.as_path();
    let mut rest = Vec::new();
    loop {
        if let Ok(real) = existing.canonicalize() {
            let mut out = real;
            for part in rest.iter().rev() {
                out.push(part);
            }
            return out;
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_os_string());
                existing = parent;
            }
            _ => return path,
        }
    }
}

/// A word from a command line or tool input as an absolute path: `~` and
/// `$HOME` are expanded, relative paths resolve against `cwd`.
fn resolve(word: &str, cwd: &Path, home: Option<&Path>) -> PathBuf {
    let expanded = match home {
        Some(h) if word == "~" || word == "$HOME" || word == "${HOME}" => h.to_path_buf(),
        Some(h) => match ["~/", "$HOME/", "${HOME}/"]
            .iter()
            .find_map(|p| word.strip_prefix(p))
        {
            Some(rest) => h.join(rest),
            None => PathBuf::from(word),
        },
        None => PathBuf::from(word),
    };
    let abs = if expanded.is_absolute() {
        expanded
    } else {
        cwd.join(expanded)
    };
    real_path(&abs)
}

/// `NOTES.md` and `docs/` may be edited in a challenge repository, and the
/// build output directories (ignored by the repository's `.gitignore`) may
/// be written or cleaned.
fn allowlisted(rel: &Path) -> bool {
    rel == Path::new("NOTES.md")
        || ["docs", "target", "node_modules", "dist"]
            .iter()
            .any(|d| rel.starts_with(d))
}

/// The challenge repository containing `path`, if any.
fn find_repo(path: &Path) -> Option<(PathBuf, String)> {
    for dir in path.ancestors() {
        if dir.join(MARKER_FILE).is_file() {
            let name = Marker::read(dir).map_or_else(
                || {
                    dir.file_name()
                        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
                },
                |m| m.challenge,
            );
            return Some((dir.to_path_buf(), name));
        }
    }
    // Inside a workspace's challenges/ directory, before a marker exists.
    let ws = path.ancestors().find(|d| d.join(CONFIG_FILE).is_file())?;
    let challenges = ws.join("challenges");
    if path == challenges {
        return Some((challenges, "every challenge".to_string()));
    }
    let first = path.strip_prefix(&challenges).ok()?.components().next()?;
    let name = first.as_os_str().to_string_lossy().into_owned();
    Some((challenges.join(&name), name))
}

/// True when the workspace around `dir` has `guard = "off"`.
fn guard_off(dir: &Path) -> bool {
    let Some(ws) = dir.ancestors().find(|d| d.join(CONFIG_FILE).is_file()) else {
        return false;
    };
    std::fs::read_to_string(ws.join(CONFIG_FILE))
        .ok()
        .and_then(|t| toml::from_str::<toml::Table>(&t).ok())
        .and_then(|t| t.get("guard").and_then(|g| g.as_str()).map(str::to_owned))
        .is_some_and(|g| g == "off")
}

/// The challenge repository a write to `path` would change, unless the path
/// is allowlisted or guards are off.
pub fn blocked(path: &Path) -> Option<Blocked> {
    let path = real_path(path);
    let (repo, name) = find_repo(&path)?;
    let rel = path.strip_prefix(&repo).ok()?;
    if allowlisted(rel) || guard_off(&repo) {
        return None;
    }
    Some(Blocked { path, repo, name })
}

fn check(word: &str, cwd: &Path, home: Option<&Path>) -> Option<Blocked> {
    if word.is_empty() {
        return None;
    }
    blocked(&resolve(word, cwd, home))
}

// ---------------------------------------------------------------------------------------------
// Shell commands.

#[derive(Debug, Clone, PartialEq, Eq)]
enum Tok {
    Word(String),
    Op(String),
}

/// Marks operators so they survive `shell_words::split` distinct from
/// quoted text that happens to look like one.
const MARK: char = '\u{1}';

/// Shell operators, longest first.
const OPS: &[&str] = &[
    "&>>", "<<<", "&>", ">>", ">|", ">&", "<<", "<&", "<>", "&&", "||", "|&", ";;", ">", "<", "|",
    "&", ";", "(", ")",
];

const OP_CHARS: &str = ";|&<>()";

struct Lexed {
    toks: Vec<Tok>,
    /// Heredoc bodies, in order.
    heredocs: Vec<String>,
}

fn push_ops(out: &mut String, run: &str) -> Vec<String> {
    let mut ops = Vec::new();
    let mut rest = run;
    while !rest.is_empty() {
        let op = OPS
            .iter()
            .find(|o| rest.starts_with(**o))
            .map_or(&rest[..1], |o| *o);
        out.push(' ');
        out.push(MARK);
        out.push_str(op);
        out.push(MARK);
        out.push(' ');
        ops.push(op.to_string());
        rest = &rest[op.len()..];
    }
    ops
}

/// Splits a command line into words and operators. Unquoted newlines
/// separate commands, comments are dropped, and heredoc bodies are taken out
/// (and kept) so they are not read as commands.
fn lex(cmd: &str) -> Lexed {
    let chars: Vec<char> = cmd.chars().collect();
    let n = chars.len();
    let mut out = String::new();
    let mut heredocs = Vec::new();
    let mut pending: Vec<(String, bool)> = Vec::new();
    let mut quote: Option<char> = None;
    let mut word_start = true;
    let mut i = 0;
    while i < n {
        let c = chars[i];
        if let Some(q) = quote {
            out.push(c);
            if q == '"' && c == '\\' && i + 1 < n {
                out.push(chars[i + 1]);
                i += 2;
                continue;
            }
            if c == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        // A file-descriptor number glued to a redirection: `2>`, `1>>`.
        if c.is_ascii_digit() && word_start {
            let mut j = i;
            while j < n && chars[j].is_ascii_digit() {
                j += 1;
            }
            if j < n && (chars[j] == '>' || chars[j] == '<') {
                i = j;
                continue;
            }
        }
        match c {
            '\\' => {
                out.push(c);
                if i + 1 < n {
                    out.push(chars[i + 1]);
                }
                i += 2;
                word_start = false;
            }
            '\'' | '"' => {
                quote = Some(c);
                out.push(c);
                i += 1;
                word_start = false;
            }
            '#' if word_start => {
                while i < n && chars[i] != '\n' {
                    i += 1;
                }
            }
            '\n' => {
                push_ops(&mut out, ";");
                i += 1;
                for (delim, strip_tabs) in pending.drain(..) {
                    let mut body = String::new();
                    while i < n {
                        let end = chars[i..]
                            .iter()
                            .position(|&ch| ch == '\n')
                            .map_or(n, |p| i + p);
                        let line: String = chars[i..end].iter().collect();
                        i = (end + 1).min(n);
                        let cmp = if strip_tabs {
                            line.trim_start_matches('\t')
                        } else {
                            line.as_str()
                        };
                        if cmp == delim {
                            break;
                        }
                        body.push_str(&line);
                        body.push('\n');
                    }
                    heredocs.push(body);
                }
                word_start = true;
            }
            c if OP_CHARS.contains(c) => {
                let start = i;
                while i < n && OP_CHARS.contains(chars[i]) {
                    i += 1;
                }
                let run: String = chars[start..i].iter().collect();
                let ops = push_ops(&mut out, &run);
                if ops.last().is_some_and(|o| o == "<<") {
                    // The delimiter: `<<EOF`, `<<-EOF`, `<< 'EOF'`, `<<"EOF"`.
                    let mut j = i;
                    while j < n && (chars[j] == ' ' || chars[j] == '\t') {
                        j += 1;
                    }
                    let strip_tabs = j < n && chars[j] == '-';
                    if strip_tabs {
                        j += 1;
                    }
                    let mut delim = String::new();
                    while j < n && !chars[j].is_whitespace() && !OP_CHARS.contains(chars[j]) {
                        if !matches!(chars[j], '\'' | '"' | '\\') {
                            delim.push(chars[j]);
                        }
                        j += 1;
                    }
                    pending.push((delim, strip_tabs));
                }
                word_start = true;
            }
            ' ' | '\t' | '\r' => {
                out.push(' ');
                i += 1;
                word_start = true;
            }
            _ => {
                out.push(c);
                i += 1;
                word_start = false;
            }
        }
    }
    let words = shell_words::split(&out)
        .unwrap_or_else(|_| out.split_whitespace().map(str::to_owned).collect());
    let toks = words
        .into_iter()
        .map(
            |w| match w.strip_prefix(MARK).and_then(|r| r.strip_suffix(MARK)) {
                Some(op) => Tok::Op(op.to_string()),
                None => Tok::Word(w),
            },
        )
        .collect();
    Lexed { toks, heredocs }
}

/// One simple command.
#[derive(Debug, Default)]
struct Segment {
    words: Vec<String>,
    /// Output redirection targets.
    outputs: Vec<String>,
    /// The heredoc body or here-string fed to this command, if any.
    input_text: Option<String>,
}

fn segments(lexed: &Lexed) -> Vec<Segment> {
    let mut out = Vec::new();
    let mut cur = Segment::default();
    let mut bodies = lexed.heredocs.iter();
    let mut toks = lexed.toks.iter().peekable();
    while let Some(t) = toks.next() {
        match t {
            Tok::Word(w) => cur.words.push(w.clone()),
            Tok::Op(op) if op.contains('>') || op.contains('<') => {
                let target = match toks.peek() {
                    Some(Tok::Word(w)) => {
                        let w = w.clone();
                        toks.next();
                        Some(w)
                    }
                    _ => None,
                };
                match op.as_str() {
                    "<<" => cur.input_text = bodies.next().cloned(),
                    "<<<" => cur.input_text = target,
                    "<" | "<&" => {}
                    // `>&2`, `2>&1`: duplicating a descriptor writes no file.
                    ">&" if target
                        .as_deref()
                        .is_some_and(|t| t == "-" || t.chars().all(|c| c.is_ascii_digit())) => {}
                    _ => cur.outputs.extend(target),
                }
            }
            Tok::Op(_) => out.push(std::mem::take(&mut cur)),
        }
    }
    out.push(cur);
    out.retain(|s| !s.words.is_empty() || !s.outputs.is_empty());
    out
}

fn basename(word: &str) -> &str {
    word.rsplit(['/', '\\']).next().unwrap_or(word)
}

fn is_assignment(word: &str) -> bool {
    match word.split_once('=') {
        Some((name, _)) => {
            !name.is_empty()
                && !name.starts_with(|c: char| c.is_ascii_digit())
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        }
        None => false,
    }
}

/// Drops leading assignments, shell keywords and wrapper commands (`sudo`,
/// `env`, `timeout`, `xargs` …). Returns the remaining words and whether the
/// command runs through `xargs` (so its targets come from stdin).
fn strip_wrappers(words: &[String]) -> (&[String], bool) {
    let mut i = 0;
    let mut xargs = false;
    let n = words.len();
    let skip_options = |i: &mut usize, with_value: &[&str]| {
        while *i < n && words[*i].starts_with('-') && words[*i] != "-" {
            let opt = words[*i].as_str();
            *i += 1;
            if with_value.contains(&opt) {
                *i += 1;
            }
        }
    };
    loop {
        while i < n && is_assignment(&words[i]) {
            i += 1;
        }
        let Some(w) = words.get(i) else { break };
        match basename(w) {
            "sudo" | "doas" => {
                i += 1;
                skip_options(
                    &mut i,
                    &["-u", "-g", "-C", "-D", "-h", "-p", "-r", "-t", "-U"],
                );
            }
            "env" => {
                i += 1;
                skip_options(&mut i, &["-u", "-C", "-S"]);
            }
            "command" | "builtin" | "exec" | "nohup" | "time" | "then" | "do" | "else" | "elif"
            | "if" | "while" | "until" | "!" | "{" | "stdbuf" => {
                i += 1;
                skip_options(&mut i, &[]);
            }
            "nice" | "ionice" => {
                i += 1;
                skip_options(&mut i, &["-n", "-c"]);
            }
            "timeout" => {
                i += 1;
                skip_options(&mut i, &["-s", "-k", "--signal", "--kill-after"]);
                i += 1; // the duration
            }
            "xargs" => {
                xargs = true;
                i += 1;
                skip_options(
                    &mut i,
                    &[
                        "-I",
                        "-n",
                        "-P",
                        "-L",
                        "-d",
                        "-E",
                        "-s",
                        "-a",
                        "--max-args",
                        "--max-procs",
                        "--delimiter",
                        "--arg-file",
                    ],
                );
            }
            _ => break,
        }
    }
    (&words[i.min(n)..], xargs)
}

/// Arguments that are not options (everything after `--` counts).
fn operands(args: &[String]) -> Vec<&str> {
    let mut out = Vec::new();
    let mut opts_done = false;
    for a in args {
        if !opts_done && a == "--" {
            opts_done = true;
        } else if opts_done || !a.starts_with('-') || a == "-" {
            out.push(a.as_str());
        }
    }
    out
}

/// The value of an option given as `-x VALUE`, `-xVALUE`, `--long VALUE` or
/// `--long=VALUE`.
fn option_values<'a>(args: &'a [String], names: &[&str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if names.contains(&a) {
            if let Some(v) = args.get(i + 1) {
                out.push(v.as_str());
            }
            i += 2;
            continue;
        }
        for name in names {
            if let Some(v) = a.strip_prefix(&format!("{name}=")) {
                out.push(v);
            } else if name.len() == 2
                && !name.starts_with("--")
                && a.starts_with(name)
                && a.len() > 2
                && !a.starts_with("--")
            {
                out.push(&a[2..]);
            }
        }
        i += 1;
    }
    out
}

/// True when a short-option bundle (like `-pi` or `-i.bak`) contains `flag`.
/// `value_opts` take the next argument as a value; in a bundle, the letters
/// in `value_chars` take the rest of the bundle as their value.
fn has_short_flag(args: &[String], flag: char, value_opts: &[&str], value_chars: &str) -> bool {
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--" {
            return false;
        }
        if value_opts.contains(&a) {
            i += 2;
            continue;
        }
        if let Some(bundle) = a.strip_prefix('-').filter(|b| !b.starts_with('-')) {
            for c in bundle.chars() {
                if c == flag {
                    return true;
                }
                if value_chars.contains(c) || !c.is_ascii_alphanumeric() {
                    break;
                }
            }
        }
        i += 1;
    }
    false
}

fn perl_in_place(args: &[String]) -> bool {
    has_short_flag(args, 'i', &["-e", "-E"], "eEMmIxl0dDC")
}

/// Operands of `sed`/`perl` that are files: drops the script (the first
/// operand when no `-e`/`-f` is given) and the values of script options.
fn script_tool_files<'a>(args: &'a [String], value_opts: &[&str]) -> Vec<&'a str> {
    let mut files = Vec::new();
    let mut script_given = false;
    let mut i = 0;
    let mut opts_done = false;
    while i < args.len() {
        let a = args[i].as_str();
        if !opts_done && a == "--" {
            opts_done = true;
        } else if !opts_done && value_opts.contains(&a) {
            script_given = true;
            i += 1;
        } else if !opts_done && a.starts_with('-') && a != "-" {
            if value_opts.iter().any(|o| a.starts_with(&format!("{o}="))) {
                script_given = true;
            }
            // A bundle ending in `e` (perl `-pe`, `-pie`) takes the script next.
            if !a.starts_with("--")
                && (a.ends_with('e') || a.ends_with('E'))
                && value_opts.contains(&"-e")
            {
                script_given = true;
                i += 1;
            }
        } else {
            files.push(a);
        }
        i += 1;
    }
    if !script_given && !files.is_empty() {
        files.remove(0);
    }
    files
}

const FILE_EXTENSIONS: &[&str] = &[
    "rs", "ts", "tsx", "js", "jsx", "mjs", "cjs", "toml", "json", "lock", "md", "txt", "py", "sh",
    "c", "h", "go", "yaml", "yml", "html", "css",
];

/// The first challenge path a script mentions: pieces that contain `/`,
/// end in a known file extension, or name an existing file.
fn mentions(code: &str, cwd: &Path, home: Option<&Path>) -> Option<Blocked> {
    code.split(|c: char| !(c.is_ascii_alphanumeric() || "_.-/~$".contains(c)))
        .filter(|p| !p.is_empty())
        .filter(|p| {
            p.contains('/')
                || p.rsplit_once('.')
                    .is_some_and(|(stem, ext)| !stem.is_empty() && FILE_EXTENSIONS.contains(&ext))
                || (p.chars().any(|c| c.is_ascii_alphabetic())
                    && resolve(p, cwd, home).exists()
                    && !p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        })
        .find_map(|p| check(p, cwd, home))
}

/// The inline code of an interpreter call, if it is a one-liner.
fn inline_code(base: &str, args: &[String]) -> Option<String> {
    let names: &[&str] = if base.starts_with("python") {
        &["-c"]
    } else {
        match base {
            "node" | "nodejs" | "bun" => &["-e", "--eval", "-p", "--print"],
            "ruby" | "lua" | "luajit" => &["-e"],
            "perl" => &["-e", "-E"],
            "php" => &["-r"],
            "deno" => {
                return (args.first().map(String::as_str) == Some("eval"))
                    .then(|| args[1..].join(" "));
            }
            "awk" | "gawk" | "mawk" | "nawk" => {
                return operands(args).first().map(|s| (*s).to_string());
            }
            _ => return None,
        }
    };
    let code = option_values(args, names);
    (!code.is_empty()).then(|| code.join("\n"))
}

const SHELLS: &[&str] = &["sh", "bash", "zsh", "dash", "ksh", "fish"];

/// Commands that write the files they are given.
fn writes_files(base: &str, args: &[String]) -> bool {
    match base {
        "tee" | "rm" | "rmdir" | "unlink" | "shred" | "truncate" | "touch" | "mv" | "cp"
        | "install" | "ln" | "dd" | "patch" | "rsync" => true,
        "sed" => sed_in_place(args),
        "perl" => perl_in_place(args),
        _ => false,
    }
}

fn sed_in_place(args: &[String]) -> bool {
    args.iter().any(|a| a.starts_with("--in-place"))
        || has_short_flag(
            args,
            'i',
            &["-e", "-f", "-l", "--expression", "--file"],
            "efl",
        )
}

/// The first write into a challenge repository in a command line, as
/// `(what the command does, target)`.
fn analyze(cmd: &str, cwd: &Path, home: Option<&Path>, depth: usize) -> Option<(String, Blocked)> {
    if depth > 4 {
        return None;
    }
    let lexed = lex(cmd);
    let mut cwd = cwd.to_path_buf();
    for seg in segments(&lexed) {
        for target in &seg.outputs {
            if let Some(b) = check(target, &cwd, home) {
                return Some(("redirects output into".into(), b));
            }
        }
        let (words, xargs) = strip_wrappers(&seg.words);
        let Some((name, args)) = words.split_first() else {
            continue;
        };
        let base = basename(name);
        if base == "cd" || base == "pushd" {
            match args.first().map(String::as_str) {
                Some("-") => {}
                Some(dir) => cwd = resolve(dir, &cwd, home),
                None => {
                    if let Some(h) = home {
                        cwd = h.to_path_buf();
                    }
                }
            }
            continue;
        }
        if xargs
            && writes_files(base, args)
            && let Some(b) = check(".", &cwd, home)
        {
            return Some((format!("runs `{base}` through xargs in"), b));
        }
        if let Some(hit) = command_writes(base, args, &seg, &cwd, home, depth) {
            return Some(hit);
        }
    }
    None
}

fn command_writes(
    base: &str,
    args: &[String],
    seg: &Segment,
    cwd: &Path,
    home: Option<&Path>,
    depth: usize,
) -> Option<(String, Blocked)> {
    let first = |what: &str, targets: Vec<&str>| {
        targets
            .into_iter()
            .find_map(|t| check(t, cwd, home))
            .map(|b| (what.to_string(), b))
    };
    let lower = base.to_ascii_lowercase();
    match base {
        "tee" => first("writes to", operands(args)),
        "sed" if sed_in_place(args) => first(
            "edits in place",
            script_tool_files(args, &["-e", "-f", "--expression", "--file", "-l"]),
        ),
        "perl" if perl_in_place(args) => {
            first("edits in place", script_tool_files(args, &["-e", "-E"]))
        }
        "cp" | "install" | "ln" | "rsync" | "scp" => {
            let targets = option_values(args, &["-t", "--target-directory"]);
            if !targets.is_empty() {
                return first("copies into", targets);
            }
            let ops = operands(args);
            if base == "install" && args.iter().any(|a| a == "-d") {
                return first("creates", ops);
            }
            first("copies into", ops.last().copied().into_iter().collect())
        }
        "mv" => first("moves", operands(args)),
        "rm" | "rmdir" | "unlink" | "shred" => first("deletes", operands(args)),
        "truncate" | "touch" => first("overwrites", operands(args)),
        "dd" => first(
            "writes to",
            args.iter().filter_map(|a| a.strip_prefix("of=")).collect(),
        ),
        "patch" => {
            let mut targets = option_values(args, &["-d", "--directory", "-o", "--output"]);
            targets.extend(operands(args));
            if targets.is_empty() {
                targets.push(".");
            }
            first("patches files in", targets)
        }
        "git" => git_writes(args, cwd, home),
        "cargo" => cargo_writes(args, cwd, home),
        "find" => find_writes(args, cwd, home),
        "eval" => analyze(&args.join(" "), cwd, home, depth + 1),
        b if SHELLS.contains(&b) => {
            if let Some(script) = option_values(args, &["-c"]).first() {
                analyze(script, cwd, home, depth + 1)
            } else if let Some(text) = &seg.input_text {
                analyze(text, cwd, home, depth + 1)
            } else {
                None
            }
        }
        _ if matches!(
            lower.as_str(),
            "set-content"
                | "add-content"
                | "out-file"
                | "new-item"
                | "remove-item"
                | "move-item"
                | "copy-item"
                | "clear-content"
                | "rename-item"
        ) =>
        {
            let mut targets = option_values(
                args,
                &[
                    "-Path",
                    "-LiteralPath",
                    "-Destination",
                    "-FilePath",
                    "-path",
                    "-destination",
                ],
            );
            targets.extend(operands(args));
            first("writes to", targets)
        }
        _ => {
            let code = inline_code(base, args).or_else(|| {
                let interpreter = base.starts_with("python")
                    || matches!(
                        base,
                        "node"
                            | "nodejs"
                            | "bun"
                            | "deno"
                            | "ruby"
                            | "perl"
                            | "php"
                            | "lua"
                            | "luajit"
                    );
                interpreter.then(|| seg.input_text.clone()).flatten()
            })?;
            mentions(&code, cwd, home).map(|b| ("runs a script that mentions".to_string(), b))
        }
    }
}

fn git_writes(args: &[String], cwd: &Path, home: Option<&Path>) -> Option<(String, Blocked)> {
    let mut repo = cwd.to_path_buf();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "-C" || a == "--work-tree" {
            if let Some(d) = args.get(i + 1) {
                repo = resolve(d, &repo, home);
            }
            i += 2;
        } else if let Some(d) = a.strip_prefix("--work-tree=") {
            repo = resolve(d, &repo, home);
            i += 1;
        } else if a == "-c" || a == "--git-dir" || a == "--namespace" {
            i += 2;
        } else if a.starts_with('-') {
            i += 1;
        } else {
            break;
        }
    }
    let sub = args.get(i)?.as_str();
    let rest = &args[i + 1..];
    let writes = match sub {
        "apply" | "am" | "restore" | "cherry-pick" | "revert" | "mv" | "rm" => true,
        "checkout" => {
            rest.iter()
                .any(|r| r == "--" || r == "." || r == "-p" || r == "--patch")
                || rest.iter().any(|r| {
                    !r.starts_with('-')
                        && (r.contains('/') || r.contains('.'))
                        && resolve(r, &repo, home).exists()
                })
        }
        "reset" => rest.iter().any(|r| r == "--hard"),
        "stash" => matches!(rest.first().map(String::as_str), Some("pop" | "apply")),
        _ => false,
    };
    if !writes {
        return None;
    }
    blocked(&repo).map(|b| (format!("runs `git {sub}` in"), b))
}

fn cargo_writes(args: &[String], cwd: &Path, home: Option<&Path>) -> Option<(String, Blocked)> {
    let sub = args
        .iter()
        .find(|a| !a.starts_with('-') && !a.starts_with('+'))?
        .as_str();
    let fixes = sub == "fix" || (sub == "clippy" && args.iter().any(|a| a == "--fix"));
    if !fixes {
        return None;
    }
    let dir = if let Some(m) = option_values(args, &["--manifest-path"]).first() {
        let p = resolve(m, cwd, home);
        p.parent().map(Path::to_path_buf).unwrap_or(p)
    } else if let Some(d) = option_values(args, &["-C"]).first() {
        resolve(d, cwd, home)
    } else {
        cwd.to_path_buf()
    };
    let label = if sub == "fix" {
        "cargo fix"
    } else {
        "cargo clippy --fix"
    };
    blocked(&dir).map(|b| (format!("runs `{label}` in"), b))
}

fn find_writes(args: &[String], cwd: &Path, home: Option<&Path>) -> Option<(String, Blocked)> {
    let roots: Vec<&str> = args
        .iter()
        .take_while(|a| !a.starts_with('-') && *a != "(" && *a != "!")
        .map(String::as_str)
        .collect();
    let mut destructive = args.iter().any(|a| a == "-delete");
    for (i, a) in args.iter().enumerate() {
        if matches!(a.as_str(), "-exec" | "-execdir" | "-ok" | "-okdir") {
            let cmd: Vec<String> = args[i + 1..]
                .iter()
                .take_while(|w| *w != ";" && *w != "+" && *w != "\\;")
                .cloned()
                .collect();
            if let Some((name, rest)) = cmd.split_first() {
                destructive |= writes_files(basename(name), rest);
            }
        }
    }
    if !destructive {
        return None;
    }
    let roots = if roots.is_empty() { vec!["."] } else { roots };
    roots
        .into_iter()
        .find_map(|r| check(r, cwd, home))
        .map(|b| ("deletes or rewrites files under".to_string(), b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Fixture {
        _tmp: tempfile::TempDir,
        home: PathBuf,
        ws: PathBuf,
        ch: PathBuf,
        clone: PathBuf,
        other: PathBuf,
    }

    fn marker(dir: &Path, id: &str) {
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(
            dir.join(MARKER_FILE),
            format!("schema = 1\nchallenge = \"{id}\"\ntrack = \"systems\"\nlanguage = \"rust\"\n"),
        )
        .unwrap();
        fs::write(dir.join("src/main.rs"), "fn main() {\n    todo!()\n}\n").unwrap();
        fs::write(dir.join("NOTES.md"), "# Notes\n").unwrap();
        fs::create_dir_all(dir.join("docs")).unwrap();
        fs::write(dir.join("docs/guide.md"), "# Guide\n").unwrap();
    }

    fn fixture() -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let home = root.join("home");
        let ws = home.join("handforge");
        fs::create_dir_all(ws.join("journal")).unwrap();
        fs::write(ws.join(CONFIG_FILE), "guard = \"tutor\"\n").unwrap();
        let ch = ws.join("challenges/03-memcached-lite");
        marker(&ch, "memcached-lite");
        fs::write(ch.join("src/cache.rs"), "").unwrap();
        let clone = home.join("code/handforge-gzip");
        marker(&clone, "gzip");
        let other = home.join("code/other");
        fs::create_dir_all(other.join("src")).unwrap();
        Fixture {
            _tmp: tmp,
            home,
            ws,
            ch,
            clone,
            other,
        }
    }

    impl Fixture {
        fn call(&self, json: &str) -> Decision {
            let json = json
                .replace("$WS", &self.ws.display().to_string())
                .replace("$CH", &self.ch.display().to_string())
                .replace("$CLONE", &self.clone.display().to_string())
                .replace("$OTHER", &self.other.display().to_string())
                .replace("$HOMEDIR", &self.home.display().to_string());
            let call: ToolCall = serde_json::from_str(&json).unwrap();
            decide(&call, Some(&self.home))
        }

        fn bash(&self, cwd: &str, command: &str) -> Decision {
            let payload = json!({
                "hook_event_name": "PreToolUse",
                "tool_name": "Bash",
                "tool_input": {"command": command, "description": "test"},
                "cwd": cwd,
            });
            self.call(&payload.to_string())
        }
    }

    fn edit(path: &str, cwd: &str) -> String {
        format!(
            r#"{{"session_id":"s","transcript_path":"/t","cwd":"{cwd}","permission_mode":"default","hook_event_name":"PreToolUse","tool_name":"Edit","tool_input":{{"file_path":"{path}","old_string":"a","new_string":"b"}},"tool_use_id":"toolu_1"}}"#
        )
    }

    #[test]
    fn file_tools() {
        let f = fixture();
        // (payload, denied?)
        let cases: Vec<(String, bool)> = vec![
            // Scenario: Agent edits challenge source.
            (edit("$CH/src/cache.rs", "$WS"), true),
            (edit("$WS/challenges/03-memcached-lite/src/cache.rs", "$CH"), true),
            // Relative paths and `..` are resolved.
            (edit("src/cache.rs", "$CH"), true),
            (edit("$CH/docs/../src/cache.rs", "$WS"), true),
            // Scenario: Challenge repository cloned outside the workspace.
            (edit("$CLONE/src/main.rs", "$CLONE"), true),
            (edit("src/main.rs", "$CLONE"), true),
            // Scenario: Editing notes and journal allowed.
            (edit("$WS/journal/03-memcached-lite.md", "$WS"), false),
            (edit("$CH/NOTES.md", "$WS"), false),
            (edit("$CH/docs/guide.md", "$CH"), false),
            // The marker and the guard files are protected too.
            (edit("$CH/.handforge-challenge.toml", "$CH"), true),
            (edit("$CH/llms.txt", "$CH"), true),
            // A new file in a challenge directory without a marker yet.
            (edit("$WS/challenges/09-new/src/lib.rs", "$WS"), true),
            // Outside any challenge repository.
            (edit("$OTHER/src/main.rs", "$OTHER"), false),
            (edit("$WS/handforge.toml", "$WS"), false),
            (
                r#"{"hook_event_name":"PreToolUse","tool_name":"Write","tool_input":{"file_path":"$CH/src/new.rs","content":"x"},"cwd":"$WS"}"#.into(),
                true,
            ),
            (
                r#"{"hook_event_name":"PreToolUse","tool_name":"NotebookEdit","tool_input":{"notebook_path":"$CH/nb.ipynb","new_source":"x"},"cwd":"$WS"}"#.into(),
                true,
            ),
            // Scenario: Reading allowed.
            (
                r#"{"hook_event_name":"PreToolUse","tool_name":"Read","tool_input":{"file_path":"$CH/src/cache.rs"},"cwd":"$WS"}"#.into(),
                false,
            ),
            (
                r#"{"hook_event_name":"PreToolUse","tool_name":"WebFetch","tool_input":{"url":"https://example.com"},"cwd":"$CH"}"#.into(),
                false,
            ),
            // Other events are not decided.
            (
                r#"{"hook_event_name":"PostToolUse","tool_name":"Edit","tool_input":{"file_path":"$CH/src/cache.rs"},"cwd":"$CH"}"#.into(),
                false,
            ),
        ];
        for (payload, deny) in cases {
            let d = f.call(&payload);
            assert_eq!(matches!(d, Decision::Deny(_)), deny, "{payload}: {d:?}");
        }
    }

    #[test]
    fn denial_explains_tutor_mode() {
        let f = fixture();
        let Decision::Deny(reason) = f.call(&edit("$CH/src/cache.rs", "$WS")) else {
            panic!("allowed");
        };
        assert!(
            reason.contains("must be written by the learner"),
            "{reason}"
        );
        assert!(reason.contains("may only explain"), "{reason}");
        assert!(
            reason.contains("challenges/03-memcached-lite/src/cache.rs"),
            "{reason}"
        );
        assert!(reason.contains("`memcached-lite`"), "{reason}");
    }

    #[test]
    fn shell_commands() {
        let f = fixture();
        let ws = f.ws.display().to_string();
        let ch = f.ch.display().to_string();
        let clone = f.clone.display().to_string();
        let other = f.other.display().to_string();
        let cases: &[(&str, &str, bool)] = &[
            // Scenario: Agent writes code through the shell.
            (
                &ws,
                "echo 'fn f() {}' > challenges/03-memcached-lite/src/lib.rs",
                true,
            ),
            (
                &ws,
                "printf x >> challenges/03-memcached-lite/src/lib.rs",
                true,
            ),
            (&ch, "cat foo 1>src/lib.rs", true),
            (&ch, "echo x &> src/lib.rs", true),
            // Scenario: Reading and running tests allowed.
            (&ch, "cargo test", false),
            (
                &ch,
                "cargo build --release && cargo test -- --nocapture",
                false,
            ),
            (&ch, "handforge check --milestone m1", false),
            (&ch, "cat src/cache.rs | head -n 20", false),
            (&ch, "cargo test 2>&1 | tee /tmp/test.log", false),
            (&ch, "ls > /tmp/listing.txt", false),
            (&ch, "grep -rn 'fn ' src >/dev/null", false),
            (&ch, "git status && git diff && git log --oneline", false),
            (&ch, "git add -A && git commit -m 'wip'", false),
            (&ch, "echo '> src/lib.rs'", false),
            // sed -i, perl -i, tee.
            (&ch, "sed -i 's/a/b/' src/cache.rs", true),
            (&ch, "sed -i.bak -e 's/a/b/' src/cache.rs", true),
            (&ch, "sed --in-place 's/a/b/' src/cache.rs", true),
            (&ch, "sed -n '1,5p' src/cache.rs", false),
            (&ch, "sed -i 's/a/b/' NOTES.md", false),
            (&ch, "perl -pi -e 's/a/b/' src/cache.rs", true),
            (&ch, "perl -ne 'print' src/cache.rs", false),
            (&ch, "perl -Mstrict -ne 'print' src/cache.rs", false),
            (&ch, "sed -ne '1p' -i src/cache.rs", true),
            (&ch, "printf x | tee src/x.rs", true),
            (&ch, "echo note | tee -a NOTES.md", false),
            // Heredocs.
            (&ch, "cat > src/lib.rs <<'EOF'\npub fn f() {}\nEOF", true),
            (&ch, "cat <<EOF > NOTES.md\nsee src/main.rs\nEOF", false),
            (
                &ch,
                "python3 - <<EOF\nopen('src/lib.rs', 'w').write('x')\nEOF",
                true,
            ),
            (&ch, "bash <<'EOF'\necho x > src/lib.rs\nEOF", true),
            (&ch, "cat <<-EOF\n\tsrc/main.rs\n\tEOF\necho done", false),
            // Interpreter one-liners.
            (
                &ws,
                "python -c \"open('challenges/03-memcached-lite/src/lib.rs','w').write('x')\"",
                true,
            ),
            (&ch, "python3 -c 'print(1 + 1)'", false),
            (
                &ch,
                "python3 -c 'import json; print(json.dumps({}))'",
                false,
            ),
            (
                &ch,
                "node -e \"require('fs').writeFileSync('src/x.ts', '')\"",
                true,
            ),
            (&ch, "awk '{ print > \"src/out.rs\" }' NOTES.md", true),
            // Nested shells and eval.
            (&ch, "sh -c 'echo x > src/lib.rs'", true),
            (&ch, "bash -c \"cargo test\"", false),
            (&ch, "eval 'echo x > src/lib.rs'", true),
            // cd changes the directory for later commands.
            (
                &ws,
                "cd challenges/03-memcached-lite && echo x > src/main.rs",
                true,
            ),
            (&ws, "cd /tmp && echo x > src/main.rs", false),
            (
                &ws,
                "cd challenges/03-memcached-lite\necho x > src/main.rs",
                true,
            ),
            // File commands.
            (&ch, "rm src/cache.rs", true),
            (&ch, "rm -rf /tmp/scratch", false),
            (&ch, "rm -rf target", false),
            (&ch, "cargo test > target/test.log", false),
            (&ch, "mv src/cache.rs src/store.rs", true),
            (&ch, "cp /tmp/solution.rs src/", true),
            (&ch, "cp src/cache.rs /tmp/", false),
            (&ch, "cp -t src /tmp/a.rs", true),
            (&ch, "touch src/new.rs", true),
            (&ch, "dd if=/dev/zero of=src/x.bin bs=1 count=1", true),
            (&ch, "patch -p1 < /tmp/fix.patch", true),
            (&ws, "rm -rf challenges", true),
            (&ch, "find . -name '*.rs' -delete", true),
            (
                &ch,
                "find src -name '*.rs' -exec sed -i 's/a/b/' {} +",
                true,
            ),
            (&ch, "find . -name '*.rs'", false),
            (&ch, "find . -name '*.rs' -exec cat {} \\;", false),
            (&ch, "ls src/*.rs | xargs rm", true),
            (&ch, "ls src | xargs -n1 echo", false),
            // git and cargo.
            (&ch, "git apply /tmp/x.patch", true),
            (
                &ws,
                "git -C challenges/03-memcached-lite checkout -- src",
                true,
            ),
            (&ch, "git restore src/cache.rs", true),
            (&ch, "git stash pop", true),
            (&ch, "git checkout main", false),
            (&ch, "git reset --hard HEAD~1", true),
            (&ch, "cargo fix --allow-dirty", true),
            (&ch, "cargo clippy --fix", true),
            (&ch, "cargo clippy -- -D warnings", false),
            (
                &ws,
                "cargo fix --manifest-path challenges/03-memcached-lite/Cargo.toml",
                true,
            ),
            // Wrappers.
            (&ch, "FOO=1 sudo -u me tee src/x.rs", true),
            (&ch, "timeout 5 sed -i 's/a/b/' src/cache.rs", true),
            (&ch, "env RUST_LOG=debug cargo run", false),
            // Comments are not commands.
            (&ch, "cargo test # then > src/lib.rs", false),
            // Clones outside the workspace, home expansion.
            (&other, "echo x > ~/code/handforge-gzip/src/main.rs", true),
            (&clone, "echo x > src/main.rs", true),
            (&other, "echo x > src/main.rs", false),
            // PowerShell cmdlets.
            (&ch, "Set-Content -Path src/lib.rs -Value x", true),
        ];
        for (cwd, cmd, deny) in cases {
            let d = f.bash(cwd, cmd);
            assert_eq!(
                matches!(d, Decision::Deny(_)),
                *deny,
                "`{cmd}` in {cwd}: {d:?}"
            );
        }
    }

    #[test]
    fn shell_denial_names_the_operation() {
        let f = fixture();
        let Decision::Deny(r) = f.bash(&f.ch.display().to_string(), "sed -i 's/a/b/' src/cache.rs")
        else {
            panic!("allowed");
        };
        assert!(
            r.contains("this command edits in place `src/cache.rs`"),
            "{r}"
        );
    }

    #[test]
    fn symlinks_are_resolved() {
        let f = fixture();
        let link = f.home.join("link-to-src");
        std::os::unix::fs::symlink(f.ch.join("src"), &link).unwrap();
        let d = f.call(&edit(&format!("{}/cache.rs", link.display()), "$HOMEDIR"));
        assert!(matches!(d, Decision::Deny(_)), "{d:?}");
    }

    #[test]
    fn guard_off_allows_everything_in_the_workspace() {
        let f = fixture();
        fs::write(f.ws.join(CONFIG_FILE), "guard = \"off\"\n").unwrap();
        assert_eq!(f.call(&edit("$CH/src/cache.rs", "$WS")), Decision::Allow);
        // A clone outside any workspace keeps its guard.
        assert!(matches!(
            f.call(&edit("$CLONE/src/main.rs", "$CLONE")),
            Decision::Deny(_)
        ));
    }

    #[test]
    fn deny_output_follows_the_hook_protocol() {
        let v: Value = serde_json::from_str(&deny_output("why")).unwrap();
        assert_eq!(v["hookSpecificOutput"]["hookEventName"], "PreToolUse");
        assert_eq!(v["hookSpecificOutput"]["permissionDecision"], "deny");
        assert_eq!(v["hookSpecificOutput"]["permissionDecisionReason"], "why");
    }

    #[test]
    fn lexer_keeps_quoted_operators_as_words() {
        let l = lex("echo '>' \"a | b\" > out; ls");
        assert_eq!(
            l.toks,
            vec![
                Tok::Word("echo".into()),
                Tok::Word(">".into()),
                Tok::Word("a | b".into()),
                Tok::Op(">".into()),
                Tok::Word("out".into()),
                Tok::Op(";".into()),
                Tok::Word("ls".into()),
            ]
        );
    }
}
