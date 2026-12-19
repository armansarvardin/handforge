//! The check DSL: `checks/<milestone>.toml`.
//!
//! A check file is a list of `[[case]]` tables, plus an optional `[server]`
//! block for server challenges and optional `[upstream.<name>]` fixture
//! services. See `docs/check-dsl.md` for the reference.
//!
//! Parsing is strict: unknown fields are errors, and every error names the
//! file and line (`checks/m2.toml:14: …`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};
use toml::Spanned;

use crate::error::DslError;
use crate::matcher::{Matcher, RawMatcher, RawValueMatch, check_relative};
use crate::probes::ProbeSpec;
use crate::subst::{self, Scope};
use crate::text::parse_hex;

/// Default time limit of a CLI case.
pub const DEFAULT_CLI_TIMEOUT_MS: u64 = 5_000;
/// Default time limit of a server case (after the server is listening).
pub const DEFAULT_SERVER_TIMEOUT_MS: u64 = 10_000;
/// Default time the server gets to start listening.
pub const DEFAULT_READY_TIMEOUT_MS: u64 = 5_000;
/// Default wait of `expect_closed`.
pub const DEFAULT_CLOSE_WITHIN_MS: u64 = 1_000;

// ---------------------------------------------------------------------------
// Public, compiled model
// ---------------------------------------------------------------------------

/// A parsed and validated check file.
#[derive(Debug, Clone)]
pub struct CheckFile {
    /// The path as given to the parser (used in messages).
    pub path: String,
    pub server: Option<ServerSpec>,
    pub upstreams: BTreeMap<String, UpstreamSpec>,
    pub cases: Vec<Case>,
}

/// How to start the server for server cases.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerSpec {
    /// Arguments after the program's run command; `{port}` is substituted.
    #[serde(default)]
    pub args: Vec<String>,
    /// Extra environment variables (`PORT` is always set).
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// How long the server may take to accept connections.
    #[serde(default)]
    pub ready_timeout_ms: Option<u64>,
}

impl ServerSpec {
    pub fn ready_timeout(&self) -> Duration {
        Duration::from_millis(self.ready_timeout_ms.unwrap_or(DEFAULT_READY_TIMEOUT_MS))
    }
}

/// A case-level `server = { … }` override: `args` and `ready_timeout_ms`
/// replace the file's values, `env` is merged into them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ServerOverride {
    args: Option<Vec<String>>,
    env: Option<BTreeMap<String, String>>,
    ready_timeout_ms: Option<u64>,
}

/// A built-in fixture service the harness starts in-process on a free port.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpstreamSpec {
    pub service: UpstreamService,
    /// `slow_http` only: delay before each response (default 1000 ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delay_ms: Option<u64>,
    /// `static_files` only: the directory to serve; `{fixtures}` is substituted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
}

/// The fixture services.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpstreamService {
    /// Answers every request with `200` and the request line plus body.
    EchoHttp,
    /// Like `echo_http`, after `delay_ms`.
    SlowHttp,
    /// Serves files from `root`.
    StaticFiles,
}

impl UpstreamService {
    pub fn as_str(self) -> &'static str {
        match self {
            UpstreamService::EchoHttp => "echo_http",
            UpstreamService::SlowHttp => "slow_http",
            UpstreamService::StaticFiles => "static_files",
        }
    }
}

/// One check case.
#[derive(Debug, Clone)]
pub struct Case {
    pub id: String,
    /// The 1-based line of the case in its file.
    pub line: usize,
    pub explains: Option<String>,
    pub guide: Option<String>,
    pub timeout_ms: u64,
    /// Fixture files copied into the case's temporary directory.
    pub files: Vec<FileCopy>,
    pub env: BTreeMap<String, String>,
    pub kind: CaseKind,
}

impl Case {
    pub fn timeout(&self) -> Duration {
        Duration::from_millis(self.timeout_ms)
    }
}

/// A fixture copy: `from` (relative to `fixtures/`) to `to` (relative to the case directory).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileCopy {
    pub from: String,
    pub to: String,
}

/// What a case does.
#[derive(Debug, Clone)]
pub enum CaseKind {
    /// Run the program once with arguments and stdin; compare its outputs.
    Cli(CliCase),
    /// Start the server and run scripted steps against it.
    Steps {
        server: ServerSpec,
        steps: Vec<StepNode>,
    },
    /// Start the server and run a built-in probe against it.
    Probe {
        server: ServerSpec,
        probe: ProbeSpec,
        /// The probe as written, for reports.
        display: String,
    },
}

/// A CLI case.
#[derive(Debug, Clone)]
pub struct CliCase {
    pub args: Vec<String>,
    pub stdin: Option<Stdin>,
    pub expect: CliExpect,
}

/// Where stdin comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stdin {
    /// Text; placeholders are substituted.
    Text(String),
    Bytes(Vec<u8>),
    /// A path relative to `fixtures/`.
    File(String),
}

/// The expectations of a CLI case.
#[derive(Debug, Clone)]
pub struct CliExpect {
    pub stdout: Option<Matcher>,
    pub stderr: Option<Matcher>,
    pub exit: ExitExpect,
    /// Files the program must leave in its directory, with their content.
    pub files: Vec<(String, Matcher)>,
}

/// The expected exit status. Defaults to `Code(0)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitExpect {
    Code(i32),
    /// Any non-zero exit code (but not death by signal).
    Nonzero,
    /// Not checked.
    Any,
}

/// A step and where it was written.
#[derive(Debug, Clone)]
pub struct StepNode {
    pub line: usize,
    pub step: Step,
}

/// One scripted step of a server case.
#[derive(Debug, Clone)]
pub enum Step {
    /// Open a TCP connection to the server.
    Connect {
        conn: String,
    },
    /// Send bytes; text has placeholders substituted.
    Send {
        conn: String,
        data: SendData,
    },
    /// Read exactly `bytes.len()` bytes and compare.
    ExpectBytes {
        conn: String,
        bytes: Vec<u8>,
    },
    /// Read one line (CRLF or LF, stripped) and match it.
    ExpectLine {
        conn: String,
        matcher: Matcher,
    },
    /// Read one HTTP response and check it.
    ExpectHttp {
        conn: String,
        expect: HttpExpect,
    },
    /// Send a well-formed HTTP/1.1 request and check the response.
    Http(HttpStep),
    SleepMs(u64),
    /// Close the client side of a connection.
    Close {
        conn: String,
    },
    /// Expect the server to close the connection within `within_ms`.
    ExpectClosed {
        conn: String,
        within_ms: u64,
    },
    /// Run branches of steps concurrently.
    Parallel(Vec<Vec<StepNode>>),
    /// Expect a fixture upstream to have received exactly `requests` requests so far.
    ExpectUpstream {
        upstream: String,
        requests: u64,
    },
}

/// The payload of a `send` or `send_hex` step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendData {
    Text(String),
    Bytes(Vec<u8>),
}

/// A high-level HTTP request.
#[derive(Debug, Clone)]
pub struct HttpStep {
    /// Reuse (or open) this named connection with keep-alive; otherwise a
    /// fresh connection with `Connection: close`.
    pub conn: Option<String>,
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    pub expect: HttpExpect,
}

/// Expectations on an HTTP response.
#[derive(Debug, Clone, Default)]
pub struct HttpExpect {
    pub status: Option<u16>,
    /// Header name (case-insensitive) and value matcher.
    pub headers: Vec<(String, Matcher)>,
    pub body: Option<Matcher>,
    /// The response has no body regardless of its headers (a `HEAD` response).
    pub no_body: bool,
}

// ---------------------------------------------------------------------------
// Raw serde model
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCheckFile {
    #[serde(default)]
    server: Option<Spanned<ServerSpec>>,
    #[serde(default)]
    upstream: BTreeMap<String, Spanned<UpstreamSpec>>,
    #[serde(default)]
    case: Vec<Spanned<RawCase>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawCase {
    id: String,
    #[serde(default)]
    explains: Option<String>,
    #[serde(default)]
    guide: Option<String>,
    #[serde(default)]
    args: Option<Vec<String>>,
    #[serde(default)]
    stdin: Option<String>,
    #[serde(default)]
    stdin_hex: Option<String>,
    #[serde(default)]
    stdin_file: Option<String>,
    #[serde(default)]
    files: Vec<RawFile>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    expect: Option<Spanned<RawExpect>>,
    #[serde(default)]
    timeout_ms: Option<u64>,
    #[serde(default)]
    steps: Option<Vec<Spanned<RawStep>>>,
    #[serde(default)]
    probe: Option<Spanned<toml::Table>>,
    #[serde(default)]
    server: Option<ServerOverride>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawExpect {
    #[serde(default)]
    stdout: Option<RawValueMatch>,
    #[serde(default)]
    stderr: Option<RawValueMatch>,
    #[serde(default)]
    exit: Option<RawExit>,
    #[serde(default)]
    files: BTreeMap<String, RawValueMatch>,
}

struct RawExit(ExitExpect);

impl<'de> Deserialize<'de> for RawExit {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match toml::Value::deserialize(d)? {
            toml::Value::Integer(i) if (0..=255).contains(&i) => {
                Ok(RawExit(ExitExpect::Code(i as i32)))
            }
            toml::Value::Integer(i) => Err(D::Error::custom(format!(
                "exit code {i} is out of range 0–255"
            ))),
            toml::Value::String(s) if s == "nonzero" => Ok(RawExit(ExitExpect::Nonzero)),
            toml::Value::String(s) if s == "any" => Ok(RawExit(ExitExpect::Any)),
            other => Err(D::Error::custom(format!(
                "exit must be an integer, \"nonzero\" or \"any\", found {other}"
            ))),
        }
    }
}

/// `files = ["a.txt", { from = "big.json", to = "in.json" }]`
pub(crate) struct RawFile(FileCopy);

impl<'de> Deserialize<'de> for RawFile {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct FromTo {
            from: String,
            to: String,
        }
        match toml::Value::deserialize(d)? {
            toml::Value::String(s) => Ok(RawFile(FileCopy {
                from: s.clone(),
                to: s,
            })),
            v @ toml::Value::Table(_) => {
                let t: FromTo = v.try_into().map_err(|e| D::Error::custom(e.message()))?;
                Ok(RawFile(FileCopy {
                    from: t.from,
                    to: t.to,
                }))
            }
            other => Err(D::Error::custom(format!(
                "a file is a path string or {{ from = \"…\", to = \"…\" }}, found {}",
                other.type_str()
            ))),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum RawStep {
    Connect(String),
    Send(RawSend),
    SendHex(RawSend),
    ExpectBytes(RawExpectBytes),
    ExpectLine(RawExpectLine),
    ExpectHttp(RawExpectHttp),
    Http(RawHttp),
    SleepMs(u64),
    Close(String),
    ExpectClosed(RawClosed),
    Parallel(Vec<Vec<Spanned<RawStep>>>),
    ExpectUpstream(RawExpectUpstream),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSend {
    conn: String,
    data: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawExpectBytes {
    conn: String,
    #[serde(default)]
    hex: Option<String>,
    #[serde(default)]
    text: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawExpectLine {
    conn: String,
    #[serde(default)]
    exact: Option<String>,
    #[serde(default)]
    regex: Option<String>,
    #[serde(default)]
    json: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawExpectHttp {
    conn: String,
    #[serde(default)]
    status: Option<u16>,
    #[serde(default)]
    headers: BTreeMap<String, RawValueMatch>,
    #[serde(default)]
    body: Option<RawValueMatch>,
    #[serde(default)]
    no_body: bool,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawHttpExpect {
    #[serde(default)]
    status: Option<u16>,
    #[serde(default)]
    headers: BTreeMap<String, RawValueMatch>,
    #[serde(default)]
    body: Option<RawValueMatch>,
    #[serde(default)]
    no_body: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawHttp {
    #[serde(default)]
    conn: Option<String>,
    #[serde(default)]
    method: Option<String>,
    path: String,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    expect: RawHttpExpect,
}

struct RawClosed {
    conn: String,
    within_ms: Option<u64>,
}

impl<'de> Deserialize<'de> for RawClosed {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct T {
            conn: String,
            #[serde(default)]
            within_ms: Option<u64>,
        }
        match toml::Value::deserialize(d)? {
            toml::Value::String(conn) => Ok(RawClosed {
                conn,
                within_ms: None,
            }),
            v @ toml::Value::Table(_) => {
                let t: T = v.try_into().map_err(|e| D::Error::custom(e.message()))?;
                Ok(RawClosed {
                    conn: t.conn,
                    within_ms: t.within_ms,
                })
            }
            other => Err(D::Error::custom(format!(
                "expect_closed takes a connection name or {{ conn = \"…\", within_ms = … }}, found {}",
                other.type_str()
            ))),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawExpectUpstream {
    upstream: String,
    requests: u64,
}

// ---------------------------------------------------------------------------
// Parsing
// ---------------------------------------------------------------------------

/// Byte offset to 1-based line.
pub(crate) struct LineIndex {
    starts: Vec<usize>,
}

impl LineIndex {
    pub(crate) fn new(text: &str) -> Self {
        let mut starts = vec![0];
        starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
        LineIndex { starts }
    }

    pub(crate) fn line(&self, offset: usize) -> usize {
        match self.starts.binary_search(&offset) {
            Ok(i) => i + 1,
            Err(i) => i,
        }
    }
}

/// Parsing context: file name and line index.
pub(crate) struct Cx<'a> {
    pub path: &'a str,
    pub index: LineIndex,
}

impl<'a> Cx<'a> {
    pub(crate) fn new(path: &'a str, text: &str) -> Self {
        Cx {
            path,
            index: LineIndex::new(text),
        }
    }

    pub(crate) fn err(&self, offset: usize, msg: impl Into<String>) -> DslError {
        DslError::new(self.path, Some(self.index.line(offset)), msg)
    }

    pub(crate) fn at_line(&self, line: usize, msg: impl Into<String>) -> DslError {
        DslError::new(self.path, Some(line), msg)
    }

    pub(crate) fn toml_err(&self, e: &toml::de::Error) -> DslError {
        DslError::new(
            self.path,
            e.span().map(|s| self.index.line(s.start)),
            e.message().trim_end(),
        )
    }
}

/// Parses a check file. `path` is only used in error messages.
///
/// This validates everything that can be checked without the challenge's
/// fixture directory; [`load_check_file`] also checks that referenced
/// fixture files exist.
pub fn parse_check_file(text: &str, path: &str) -> Result<CheckFile, DslError> {
    let cx = Cx::new(path, text);
    let raw: RawCheckFile = toml::from_str(text).map_err(|e| cx.toml_err(&e))?;
    let upstreams = compile_upstreams(&cx, raw.upstream)?;
    let names: BTreeSet<String> = upstreams.keys().cloned().collect();
    let server = match raw.server {
        Some(s) => {
            let line = cx.index.line(s.span().start);
            let s = s.into_inner();
            validate_server(&cx, line, &s, &names)?;
            Some(s)
        }
        None => None,
    };
    let mut cases = Vec::with_capacity(raw.case.len());
    let mut seen = BTreeMap::new();
    for rc in raw.case {
        let case = compile_case(&cx, rc, server.as_ref(), &names)?;
        if let Some(first) = seen.insert(case.id.clone(), case.line) {
            return Err(cx.at_line(
                case.line,
                format!(
                    "duplicate case id {:?} (first defined on line {first})",
                    case.id
                ),
            ));
        }
        cases.push(case);
    }
    if cases.is_empty() {
        return Err(DslError::new(path, None, "the file has no [[case]]"));
    }
    Ok(CheckFile {
        path: path.to_string(),
        server,
        upstreams,
        cases,
    })
}

/// Reads `content_dir/rel`, parses it, and checks that every fixture file it
/// references exists under `content_dir/fixtures/`.
pub fn load_check_file(content_dir: &Path, rel: &str) -> Result<CheckFile, DslError> {
    let text = std::fs::read_to_string(content_dir.join(rel))
        .map_err(|e| DslError::new(rel, None, format!("cannot read the check file: {e}")))?;
    let file = parse_check_file(&text, rel)?;
    let fixtures = content_dir.join("fixtures");
    for case in &file.cases {
        for f in referenced_fixtures(case) {
            if !fixtures.join(&f).exists() {
                return Err(DslError::new(
                    rel,
                    Some(case.line),
                    format!("case {:?} uses fixtures/{f}, which does not exist", case.id),
                ));
            }
        }
    }
    Ok(file)
}

fn referenced_fixtures(case: &Case) -> Vec<String> {
    let mut out: Vec<String> = case.files.iter().map(|f| f.from.clone()).collect();
    if let CaseKind::Cli(cli) = &case.kind {
        if let Some(Stdin::File(p)) = &cli.stdin {
            out.push(p.clone());
        }
        let ms = cli
            .expect
            .stdout
            .iter()
            .chain(&cli.expect.stderr)
            .chain(cli.expect.files.iter().map(|(_, m)| m));
        out.extend(ms.filter_map(|m| m.fixture_file().map(str::to_string)));
    }
    out
}

pub(crate) fn compile_upstreams(
    cx: &Cx<'_>,
    raw: BTreeMap<String, Spanned<UpstreamSpec>>,
) -> Result<BTreeMap<String, UpstreamSpec>, DslError> {
    let mut out = BTreeMap::new();
    for (name, spec) in raw {
        let off = spec.span().start;
        let spec = spec.into_inner();
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(cx.err(
                off,
                format!("upstream name {name:?} may only use letters, digits, `_` and `-`"),
            ));
        }
        match spec.service {
            UpstreamService::StaticFiles if spec.root.is_none() => {
                return Err(cx.err(off, format!("upstream {name:?}: static_files needs `root`")));
            }
            UpstreamService::EchoHttp | UpstreamService::SlowHttp if spec.root.is_some() => {
                return Err(cx.err(
                    off,
                    format!("upstream {name:?}: `root` only applies to static_files"),
                ));
            }
            UpstreamService::EchoHttp | UpstreamService::StaticFiles if spec.delay_ms.is_some() => {
                return Err(cx.err(
                    off,
                    format!("upstream {name:?}: `delay_ms` only applies to slow_http"),
                ));
            }
            _ => {}
        }
        out.insert(name, spec);
    }
    Ok(out)
}

pub(crate) fn validate_server(
    cx: &Cx<'_>,
    line: usize,
    s: &ServerSpec,
    upstreams: &BTreeSet<String>,
) -> Result<(), DslError> {
    for text in s.args.iter().chain(s.env.values()) {
        subst::validate(text, Scope::Server, upstreams)
            .map_err(|m| cx.at_line(line, format!("[server]: {m}")))?;
    }
    if s.ready_timeout_ms == Some(0) {
        return Err(cx.at_line(line, "ready_timeout_ms must be positive"));
    }
    Ok(())
}

pub(crate) fn merge_server(
    base: Option<&ServerSpec>,
    over: Option<ServerOverride>,
) -> Option<ServerSpec> {
    match (base, over) {
        (None, None) => None,
        (Some(b), None) => Some(b.clone()),
        (base, Some(o)) => {
            let mut s = base.cloned().unwrap_or_default();
            if let Some(args) = o.args {
                s.args = args;
            }
            if let Some(env) = o.env {
                s.env.extend(env);
            }
            if o.ready_timeout_ms.is_some() {
                s.ready_timeout_ms = o.ready_timeout_ms;
            }
            Some(s)
        }
    }
}

pub(crate) fn compile_files(raw: Vec<RawFile>) -> Result<Vec<FileCopy>, String> {
    raw.into_iter()
        .map(|RawFile(f)| {
            check_relative(&f.from)?;
            check_relative(&f.to)?;
            Ok(f)
        })
        .collect()
}

fn compile_case(
    cx: &Cx<'_>,
    rc: Spanned<RawCase>,
    file_server: Option<&ServerSpec>,
    upstreams: &BTreeSet<String>,
) -> Result<Case, DslError> {
    let line = cx.index.line(rc.span().start);
    let r = rc.into_inner();
    let fail = |msg: String| cx.at_line(line, format!("case {:?}: {msg}", r.id));
    if r.id.trim().is_empty() || r.id.contains(char::is_whitespace) {
        return Err(cx.at_line(
            line,
            format!(
                "case id {:?} must be non-empty and contain no whitespace",
                r.id
            ),
        ));
    }
    if r.timeout_ms == Some(0) {
        return Err(fail("timeout_ms must be positive".into()));
    }
    let files = compile_files(r.files).map_err(&fail)?;
    let network = r.steps.is_some() || r.probe.is_some();
    let scope = if network { Scope::Server } else { Scope::Cli };
    for v in r.env.values() {
        subst::validate(v, scope, upstreams).map_err(&fail)?;
    }

    let (kind, timeout_ms) = if network {
        for (present, field) in [
            (r.args.is_some(), "args"),
            (
                r.stdin.is_some() || r.stdin_hex.is_some() || r.stdin_file.is_some(),
                "stdin",
            ),
            (r.expect.is_some(), "expect"),
        ] {
            if present {
                return Err(fail(format!(
                    "`{field}` only applies to CLI cases; a case with steps or a probe talks to the server (use [server] args for its command line)"
                )));
            }
        }
        let Some(server) = merge_server(file_server, r.server) else {
            return Err(fail(
                "cases with steps or a probe need a [server] block (or a case-level `server`)"
                    .into(),
            ));
        };
        validate_server(cx, line, &server, upstreams)?;
        match (r.steps, r.probe) {
            (Some(_), Some(_)) => {
                return Err(fail("a case has either steps or a probe, not both".into()));
            }
            (Some(steps), None) => {
                if steps.is_empty() {
                    return Err(fail("steps is empty".into()));
                }
                let steps = compile_steps(cx, steps, upstreams)?;
                let timeout = r.timeout_ms.unwrap_or(DEFAULT_SERVER_TIMEOUT_MS);
                (CaseKind::Steps { server, steps }, timeout)
            }
            (None, Some(probe)) => {
                let pline = cx.index.line(probe.span().start);
                let mut table = probe.into_inner();
                let display = probe_display(&table);
                let name = match table.remove("name") {
                    Some(toml::Value::String(n)) => n,
                    Some(other) => {
                        return Err(cx.at_line(
                            pline,
                            format!("probe name must be a string, found {}", other.type_str()),
                        ));
                    }
                    None => {
                        return Err(cx.at_line(
                            pline,
                            format!(
                                "probe needs a `name` (one of {})",
                                crate::probes::PROBES.join(", ")
                            ),
                        ));
                    }
                };
                let probe = ProbeSpec::parse(&name, table).map_err(|m| cx.at_line(pline, m))?;
                for u in probe.upstream_refs() {
                    if !upstreams.contains(u) {
                        return Err(cx.at_line(
                            pline,
                            format!(
                                "probe refers to upstream {u:?}, which this file does not declare"
                            ),
                        ));
                    }
                }
                let min = probe.min_duration().as_millis() as u64;
                let timeout = match r.timeout_ms {
                    Some(t) if t <= min => {
                        return Err(fail(format!(
                            "timeout_ms ({t}) must be longer than the probe's duration ({min} ms)"
                        )));
                    }
                    Some(t) => t,
                    None => DEFAULT_SERVER_TIMEOUT_MS.max(min + 5_000),
                };
                (
                    CaseKind::Probe {
                        server,
                        probe,
                        display,
                    },
                    timeout,
                )
            }
            (None, None) => unreachable!("network implies steps or probe"),
        }
    } else {
        if r.server.is_some() {
            return Err(fail(
                "`server` only applies to cases with steps or a probe".into(),
            ));
        }
        let args = r.args.unwrap_or_default();
        for a in &args {
            subst::validate(a, Scope::Cli, upstreams).map_err(&fail)?;
        }
        let stdin = match (r.stdin, r.stdin_hex, r.stdin_file) {
            (None, None, None) => None,
            (Some(s), None, None) => {
                subst::validate(&s, Scope::Cli, upstreams).map_err(&fail)?;
                Some(Stdin::Text(s))
            }
            (None, Some(h), None) => Some(Stdin::Bytes(
                parse_hex(&h).map_err(|e| fail(format!("stdin_hex: {e}")))?,
            )),
            (None, None, Some(p)) => {
                check_relative(&p).map_err(&fail)?;
                Some(Stdin::File(p))
            }
            _ => {
                return Err(fail(
                    "use only one of stdin, stdin_hex and stdin_file".into(),
                ));
            }
        };
        let expect = match r.expect {
            Some(spanned) => {
                let eline = cx.index.line(spanned.span().start);
                let fail = |msg: String| cx.at_line(eline, format!("case {:?}: {msg}", r.id));
                let e = spanned.into_inner();
                let m = |field: &str,
                         raw: Option<RawValueMatch>|
                 -> Result<Option<Matcher>, DslError> {
                    raw.map(|x| {
                        x.compile()
                            .map_err(|msg| fail(format!("expect.{field}: {msg}")))
                    })
                    .transpose()
                };
                let mut files = Vec::new();
                for (name, raw) in e.files {
                    check_relative(&name).map_err(&fail)?;
                    let matcher = raw
                        .compile()
                        .map_err(|msg| fail(format!("expect.files.{name:?}: {msg}")))?;
                    files.push((name, matcher));
                }
                CliExpect {
                    stdout: m("stdout", e.stdout)?,
                    stderr: m("stderr", e.stderr)?,
                    exit: e.exit.map(|x| x.0).unwrap_or(ExitExpect::Code(0)),
                    files,
                }
            }
            None => CliExpect {
                stdout: None,
                stderr: None,
                exit: ExitExpect::Code(0),
                files: Vec::new(),
            },
        };
        let timeout = r.timeout_ms.unwrap_or(DEFAULT_CLI_TIMEOUT_MS);
        (
            CaseKind::Cli(CliCase {
                args,
                stdin,
                expect,
            }),
            timeout,
        )
    };

    Ok(Case {
        id: r.id,
        line,
        explains: r.explains,
        guide: r.guide,
        timeout_ms,
        files,
        env: r.env,
        kind,
    })
}

/// The probe table rendered back as inline TOML for reports.
pub(crate) fn probe_display(table: &toml::Table) -> String {
    let name = table.get("name").and_then(|v| v.as_str()).unwrap_or("?");
    let params: Vec<String> = table
        .iter()
        .filter(|(k, _)| k.as_str() != "name")
        .map(|(k, v)| format!("{k} = {}", inline_value(v)))
        .collect();
    if params.is_empty() {
        name.to_string()
    } else {
        format!("{name} {{ {} }}", params.join(", "))
    }
}

fn inline_value(v: &toml::Value) -> String {
    match v {
        toml::Value::String(s) => crate::text::quoted(s.as_bytes(), 80),
        toml::Value::Array(a) => format!(
            "[{}]",
            a.iter().map(inline_value).collect::<Vec<_>>().join(", ")
        ),
        toml::Value::Table(t) => format!(
            "{{ {} }}",
            t.iter()
                .map(|(k, v)| format!("{k} = {}", inline_value(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        other => other.to_string(),
    }
}

fn validate_conn(name: &str) -> Result<(), String> {
    if name.is_empty() || name.contains(char::is_whitespace) {
        return Err(format!(
            "connection name {name:?} must be non-empty without whitespace"
        ));
    }
    Ok(())
}

fn compile_steps(
    cx: &Cx<'_>,
    raw: Vec<Spanned<RawStep>>,
    upstreams: &BTreeSet<String>,
) -> Result<Vec<StepNode>, DslError> {
    raw.into_iter()
        .map(|s| {
            let line = cx.index.line(s.span().start);
            let step = compile_step(cx, s.into_inner(), upstreams).map_err(|e| match e {
                StepErr::Msg(m) => cx.at_line(line, m),
                StepErr::Dsl(d) => d,
            })?;
            Ok(StepNode { line, step })
        })
        .collect()
}

enum StepErr {
    Msg(String),
    Dsl(DslError),
}

impl From<String> for StepErr {
    fn from(m: String) -> Self {
        StepErr::Msg(m)
    }
}

fn compile_step(cx: &Cx<'_>, raw: RawStep, upstreams: &BTreeSet<String>) -> Result<Step, StepErr> {
    let text_ok = |t: &str, what: &str| {
        subst::validate(t, Scope::Server, upstreams).map_err(|m| format!("{what}: {m}"))
    };
    Ok(match raw {
        RawStep::Connect(conn) => {
            validate_conn(&conn)?;
            Step::Connect { conn }
        }
        RawStep::Send(s) => {
            validate_conn(&s.conn)?;
            text_ok(&s.data, "send")?;
            Step::Send {
                conn: s.conn,
                data: SendData::Text(s.data),
            }
        }
        RawStep::SendHex(s) => {
            validate_conn(&s.conn)?;
            let bytes = parse_hex(&s.data).map_err(|e| format!("send_hex: {e}"))?;
            Step::Send {
                conn: s.conn,
                data: SendData::Bytes(bytes),
            }
        }
        RawStep::ExpectBytes(e) => {
            validate_conn(&e.conn)?;
            let bytes = match (e.hex, e.text) {
                (Some(h), None) => parse_hex(&h).map_err(|e| format!("expect_bytes: {e}"))?,
                (None, Some(t)) => t.into_bytes(),
                _ => {
                    return Err("expect_bytes takes exactly one of `hex` and `text`"
                        .to_string()
                        .into());
                }
            };
            if bytes.is_empty() {
                return Err("expect_bytes needs at least one byte".to_string().into());
            }
            Step::ExpectBytes {
                conn: e.conn,
                bytes,
            }
        }
        RawStep::ExpectLine(e) => {
            validate_conn(&e.conn)?;
            let raw = RawMatcher {
                exact: e.exact,
                regex: e.regex,
                json: e.json,
                ..RawMatcher::default()
            };
            let matcher = raw.compile().map_err(|m| format!("expect_line: {m}"))?;
            Step::ExpectLine {
                conn: e.conn,
                matcher,
            }
        }
        RawStep::ExpectHttp(e) => {
            validate_conn(&e.conn)?;
            let expect = compile_http_expect(e.status, e.headers, e.body, e.no_body)?;
            Step::ExpectHttp {
                conn: e.conn,
                expect,
            }
        }
        RawStep::Http(h) => {
            if let Some(c) = &h.conn {
                validate_conn(c)?;
            }
            let method = h.method.unwrap_or_else(|| "GET".to_string());
            if method.is_empty() || !method.bytes().all(|b| b.is_ascii_uppercase()) {
                return Err(format!(
                    "http method {method:?} must be an uppercase token such as GET"
                )
                .into());
            }
            if !h.path.starts_with('/') && h.path != "*" && !h.path.starts_with("http") {
                return Err(format!("http path {:?} must start with `/`", h.path).into());
            }
            text_ok(&h.path, "http path")?;
            for v in h.headers.values() {
                text_ok(v, "http header")?;
            }
            if let Some(b) = &h.body {
                text_ok(b, "http body")?;
            }
            let mut expect = compile_http_expect(
                h.expect.status,
                h.expect.headers,
                h.expect.body,
                h.expect.no_body,
            )?;
            if method == "HEAD" {
                expect.no_body = true;
            }
            Step::Http(HttpStep {
                conn: h.conn,
                method,
                path: h.path,
                headers: h.headers.into_iter().collect(),
                body: h.body,
                expect,
            })
        }
        RawStep::SleepMs(ms) => Step::SleepMs(ms),
        RawStep::Close(conn) => {
            validate_conn(&conn)?;
            Step::Close { conn }
        }
        RawStep::ExpectClosed(c) => {
            validate_conn(&c.conn)?;
            Step::ExpectClosed {
                conn: c.conn,
                within_ms: c.within_ms.unwrap_or(DEFAULT_CLOSE_WITHIN_MS),
            }
        }
        RawStep::Parallel(branches) => {
            if branches.len() < 2 {
                return Err("parallel needs at least two branches".to_string().into());
            }
            let mut out = Vec::new();
            for b in branches {
                if b.is_empty() {
                    return Err("a parallel branch is empty".to_string().into());
                }
                out.push(compile_steps(cx, b, upstreams).map_err(StepErr::Dsl)?);
            }
            Step::Parallel(out)
        }
        RawStep::ExpectUpstream(u) => {
            if !upstreams.contains(&u.upstream) {
                return Err(format!(
                    "expect_upstream refers to upstream {:?}, which this file does not declare",
                    u.upstream
                )
                .into());
            }
            Step::ExpectUpstream {
                upstream: u.upstream,
                requests: u.requests,
            }
        }
    })
}

fn compile_http_expect(
    status: Option<u16>,
    headers: BTreeMap<String, RawValueMatch>,
    body: Option<RawValueMatch>,
    no_body: bool,
) -> Result<HttpExpect, String> {
    if let Some(s) = status
        && !(100..=999).contains(&s)
    {
        return Err(format!("HTTP status {s} must be between 100 and 999"));
    }
    let mut hs = Vec::new();
    for (name, m) in headers {
        hs.push((
            name.to_ascii_lowercase(),
            m.compile().map_err(|e| format!("header {name:?}: {e}"))?,
        ));
    }
    let body = body
        .map(|b| b.compile().map_err(|e| format!("body: {e}")))
        .transpose()?;
    if no_body && body.is_some() {
        return Err("`no_body` and `body` cannot be combined".into());
    }
    Ok(HttpExpect {
        status,
        headers: hs,
        body,
        no_body,
    })
}

// ---------------------------------------------------------------------------
// Summaries for reports
// ---------------------------------------------------------------------------

impl Step {
    /// A one-line description such as `expect_http c1 status 404`.
    pub fn summary(&self) -> String {
        use crate::text::{hex, quoted};
        match self {
            Step::Connect { conn } => format!("connect {conn}"),
            Step::Send {
                conn,
                data: SendData::Text(t),
            } => format!("send {conn} {}", quoted(t.as_bytes(), 120)),
            Step::Send {
                conn,
                data: SendData::Bytes(b),
            } => format!("send_hex {conn} {}", hex(b, 32)),
            Step::ExpectBytes { conn, bytes } => format!("expect_bytes {conn} {}", hex(bytes, 32)),
            Step::ExpectLine { conn, matcher } => {
                format!("expect_line {conn} {}", matcher.describe())
            }
            Step::ExpectHttp { conn, expect } => format!("expect_http {conn}{}", expect.describe()),
            Step::Http(h) => {
                let via = h
                    .conn
                    .as_deref()
                    .map(|c| format!(" via {c}"))
                    .unwrap_or_default();
                format!(
                    "http {} {}{via} ->{}",
                    h.method,
                    h.path,
                    h.expect.describe()
                )
            }
            Step::SleepMs(ms) => format!("sleep_ms {ms}"),
            Step::Close { conn } => format!("close {conn}"),
            Step::ExpectClosed { conn, within_ms } => {
                format!("expect_closed {conn} within {within_ms} ms")
            }
            Step::Parallel(b) => format!("parallel ({} branches)", b.len()),
            Step::ExpectUpstream { upstream, requests } => {
                format!("expect_upstream {upstream} requests {requests}")
            }
        }
    }
}

impl HttpExpect {
    fn describe(&self) -> String {
        let mut s = String::new();
        if let Some(st) = self.status {
            s.push_str(&format!(" status {st}"));
        }
        for (h, m) in &self.headers {
            s.push_str(&format!(" header {h} {}", m.describe()));
        }
        if let Some(b) = &self.body {
            s.push_str(&format!(" body {}", b.describe()));
        }
        if s.is_empty() {
            s.push_str(" any response");
        }
        s
    }
}

/// Step summaries, numbered and indented (`3.`, `4.1.2`).
pub(crate) fn step_lines(steps: &[StepNode], prefix: &str, out: &mut Vec<String>) {
    let depth = prefix.matches('.').count() / 2;
    for (i, node) in steps.iter().enumerate() {
        let num = format!("{prefix}{}", i + 1);
        out.push(format!(
            "{}{num}. {}",
            "  ".repeat(depth),
            node.step.summary()
        ));
        if let Step::Parallel(branches) = &node.step {
            for (b, branch) in branches.iter().enumerate() {
                step_lines(branch, &format!("{num}.{}.", b + 1), out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const D6_CLI: &str = r#"
[[case]]
id = "identity-pretty-print"
explains = "Pretty-printing re-serializes the parsed tree with two-space indentation."
guide = "guide.md#milestone-1-parse-and-print"
args = ["."]
stdin = '{"a":[1,2]}'
expect = { stdout = { json = '{"a":[1,2]}' }, exit = 0 }
timeout_ms = 2000
"#;

    const D6_SERVER: &str = r#"
[server]
args = ["--port", "{port}", "--root", "{fixtures}/www"]
ready_timeout_ms = 5000

[[case]]
id = "keep-alive-two-requests"
explains = "HTTP/1.1 connections are persistent unless the client says otherwise."
steps = [
  { connect = "c1" },
  { send = { conn = "c1", data = "GET /a.txt HTTP/1.1\r\nHost: t\r\n\r\n" } },
  { expect_http = { conn = "c1", status = 200, body = "A\n" } },
  { send = { conn = "c1", data = "GET /b.txt HTTP/1.1\r\nHost: t\r\n\r\n" } },
  { expect_http = { conn = "c1", status = 200, body = "B\n" } },
]

[[case]]
id = "parallel-clients"
probe = { name = "http.concurrent_get", clients = 64, requests_each = 50, path = "/a.txt" }
"#;

    fn err(text: &str) -> String {
        parse_check_file(text, "checks/m1.toml")
            .unwrap_err()
            .to_string()
    }

    #[test]
    fn design_examples_parse() {
        let f = parse_check_file(D6_CLI, "checks/m1.toml").unwrap();
        assert_eq!(f.cases.len(), 1);
        let c = &f.cases[0];
        assert_eq!(c.line, 2);
        assert_eq!(c.timeout_ms, 2000);
        let CaseKind::Cli(cli) = &c.kind else {
            panic!()
        };
        assert_eq!(cli.args, vec!["."]);
        assert_eq!(cli.expect.exit, ExitExpect::Code(0));
        assert!(matches!(cli.expect.stdout, Some(Matcher::Json(_))));

        let f = parse_check_file(D6_SERVER, "checks/m2.toml").unwrap();
        assert_eq!(f.server.as_ref().unwrap().ready_timeout_ms, Some(5000));
        let CaseKind::Steps { steps, .. } = &f.cases[0].kind else {
            panic!()
        };
        assert_eq!(steps.len(), 5);
        assert_eq!(steps[0].line, 10);
        assert_eq!(steps[2].line, 12);
        let CaseKind::Probe { probe, display, .. } = &f.cases[1].kind else {
            panic!()
        };
        assert_eq!(probe.name(), "http.concurrent_get");
        assert!(display.starts_with("http.concurrent_get { "), "{display}");
        assert_eq!(f.cases[1].line, 17);
    }

    #[test]
    fn errors_are_line_numbered() {
        let e = err("[[case]]\nid = \"a\"\n\nexpect.stdout = { exactt = \"x\" }\n");
        assert!(e.starts_with("checks/m1.toml:4: "), "{e}");
        assert!(e.contains("unknown field `exactt`"), "{e}");
        let e = err("[[case]]\nid = \"a\"\nstdot = { exact = \"x\" }\n");
        assert!(
            e.starts_with("checks/m1.toml:3: unknown field `stdot`"),
            "{e}"
        );
        let e = err("[[case]]\nid = \"a\"\n\n[[case]]\nid = \"a\"\n");
        assert!(e.starts_with("checks/m1.toml:4: duplicate case id"), "{e}");
        let e = err("[[case]]\nid = \"a\"\nexpect = { stdout = { regex = \"(\" } }\n");
        assert!(
            e.starts_with("checks/m1.toml:3: case \"a\": expect.stdout: invalid regex"),
            "{e}"
        );
        let e = err("[[case]]\nid = \"a\"\nsteps = [{ connect = \"c\" }]\n");
        assert!(e.contains("need a [server] block"), "{e}");
        let e = err(
            "[server]\n[[case]]\nid = \"a\"\nsteps = [\n  { connect = \"c\" },\n  { sendd = { conn = \"c\", data = \"x\" } },\n]\n",
        );
        assert!(
            e.starts_with("checks/m1.toml:6: unknown variant `sendd`"),
            "{e}"
        );
        let e = err("[server]\n[[case]]\nid = \"a\"\nprobe = { name = \"nope\" }\n");
        assert!(
            e.starts_with("checks/m1.toml:4: unknown probe \"nope\""),
            "{e}"
        );
        let e = err(
            "[server]\n[[case]]\nid = \"a\"\n\nprobe = { name = \"http.concurrent_get\", clientz = 3 }\n",
        );
        assert!(
            e.starts_with("checks/m1.toml:5: probe http.concurrent_get: unknown field `clientz`"),
            "{e}"
        );
        let e = err("[[case]]\nid = \"a\"\nargs = [\"--port\", \"{port}\"]\n");
        assert!(e.contains("only available in server cases"), "{e}");
        let e = err(
            "[server]\nargs = [\"{upstream.api}\"]\n[[case]]\nid = \"a\"\nsteps = [{ connect = \"c\" }]\n",
        );
        assert!(e.starts_with("checks/m1.toml:1: [server]:"), "{e}");
        let e =
            err("[server]\n[[case]]\nid = \"a\"\nargs = [\"x\"]\nsteps = [{ connect = \"c\" }]\n");
        assert!(e.contains("`args` only applies to CLI cases"), "{e}");
        let e = err("[[case]]\nid = \"a\"\nexpect = { exit = \"sometimes\" }\n");
        assert!(e.contains("exit must be an integer"), "{e}");
        let e = err("[[case]]\nid = \"a\"\nfiles = [\"../etc/passwd\"]\n");
        assert!(e.contains("without `..`"), "{e}");
        let e = err("[upstream.x]\nservice = \"static_files\"\n[[case]]\nid = \"a\"\n");
        assert!(e.starts_with("checks/m1.toml:"), "{e}");
        assert!(e.contains("static_files needs `root`"), "{e}");
        assert!(err("").contains("no [[case]]"));
        let e = err("[[case]]\nid = \"a\"\ntimeout_ms = \"x\"\n");
        assert!(e.starts_with("checks/m1.toml:3:"), "{e}");
    }

    #[test]
    fn steps_parallel_and_summaries() {
        let text = r#"
[server]
args = ["{port}"]

[upstream.api]
service = "echo_http"

[[case]]
id = "p"
steps = [
  { connect = "a" },
  { connect = "b" },
  { parallel = [
      [ { send = { conn = "a", data = "x\n" } }, { expect_line = { conn = "a", exact = "x" } } ],
      [ { send_hex = { conn = "b", data = "79 0a" } }, { expect_bytes = { conn = "b", text = "y\n" } } ],
  ] },
  { http = { method = "HEAD", path = "/", expect = { status = 200, headers = { "Content-Type" = { regex = "text" } } } } },
  { expect_closed = { conn = "a", within_ms = 50 } },
  { expect_closed = "b" },
  { expect_upstream = { upstream = "api", requests = 0 } },
  { sleep_ms = 5 },
  { close = "a" },
]
"#;
        let f = parse_check_file(text, "c.toml").unwrap();
        let CaseKind::Steps { steps, .. } = &f.cases[0].kind else {
            panic!()
        };
        let Step::Parallel(branches) = &steps[2].step else {
            panic!()
        };
        assert_eq!(branches[1][0].line, 15);
        let Step::Http(h) = &steps[3].step else {
            panic!()
        };
        assert!(h.expect.no_body);
        assert_eq!(h.expect.headers[0].0, "content-type");
        let mut lines = Vec::new();
        step_lines(steps, "", &mut lines);
        assert_eq!(lines[2], "3. parallel (2 branches)");
        assert_eq!(lines[3], "  3.1.1. send a \"x\\n\"");
        assert!(
            lines
                .iter()
                .any(|l| l.contains("expect_closed b within 1000 ms"))
        );
    }

    #[test]
    fn case_level_server_override_merges() {
        let text = r#"
[server]
args = ["--port", "{port}"]
env = { A = "1" }

[[case]]
id = "o"
server = { args = ["--port", "{port}", "--limit", "3"], env = { B = "2" } }
steps = [{ connect = "c" }]
"#;
        let f = parse_check_file(text, "c.toml").unwrap();
        let CaseKind::Steps { server, .. } = &f.cases[0].kind else {
            panic!()
        };
        assert_eq!(server.args.len(), 4);
        assert_eq!(server.env.len(), 2);
    }

    #[test]
    fn load_checks_fixture_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("checks")).unwrap();
        std::fs::create_dir_all(dir.path().join("fixtures")).unwrap();
        std::fs::write(dir.path().join("fixtures/in.json"), "{}").unwrap();
        std::fs::write(
            dir.path().join("checks/m1.toml"),
            "[[case]]\nid = \"ok\"\nstdin_file = \"in.json\"\n\n[[case]]\nid = \"bad\"\nfiles = [\"missing.txt\"]\n",
        )
        .unwrap();
        let e = load_check_file(dir.path(), "checks/m1.toml").unwrap_err();
        assert_eq!(
            e.to_string(),
            "checks/m1.toml:5: case \"bad\" uses fixtures/missing.txt, which does not exist"
        );
        let e = load_check_file(dir.path(), "checks/nope.toml").unwrap_err();
        assert!(e.to_string().starts_with("checks/nope.toml: cannot read"));
    }

    /// Every ```toml block in docs/check-dsl.md parses (task 7.1). Blocks whose
    /// first line is `# bench.toml` are parsed as bench files, blocks whose
    /// first line is `# challenge.toml` are skipped (they belong to the
    /// challenge manifest), and everything else as a check file.
    #[test]
    fn every_doc_example_parses() {
        let doc = include_str!("../../../docs/check-dsl.md");
        let mut blocks = 0;
        let mut lines = doc.lines().enumerate();
        while let Some((start, line)) = lines.next() {
            if line.trim() != "```toml" {
                continue;
            }
            let mut body = String::new();
            for (_, l) in lines.by_ref() {
                if l.trim() == "```" {
                    break;
                }
                body.push_str(l);
                body.push('\n');
            }
            let first = body.lines().next().unwrap_or("").trim();
            let name = format!("docs/check-dsl.md (block at line {})", start + 1);
            if first.starts_with("# challenge.toml") {
                continue;
            }
            if first.starts_with("# bench.toml") {
                crate::bench::parse_bench_file(&body, &name).unwrap_or_else(|e| panic!("{e}"));
            } else {
                parse_check_file(&body, &name).unwrap_or_else(|e| panic!("{e}"));
            }
            blocks += 1;
        }
        assert!(
            blocks >= 10,
            "expected the reference to have many examples, found {blocks}"
        );
    }
}
