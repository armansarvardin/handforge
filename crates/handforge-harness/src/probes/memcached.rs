//! `memcached.text`: a client for the memcached text protocol that runs a
//! script of commands and checks each response. It frames requests and
//! parses `VALUE … END` blocks by byte count, which raw line steps cannot do
//! for values containing line breaks.

use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

use serde::Deserialize;

use super::{ProbeCtx, ProbeOutcome};
use crate::net::{Conn, NetError};
use crate::process::is_interrupted;
use crate::report::{Failure, FailureKind};
use crate::text::quoted;

/// The probe parameters: `ops = [ { cmd = "set", key = "a", value = "1" }, … ]`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Script {
    pub ops: Vec<Op>,
}

/// One command. Every command except `sleep_ms` takes an optional `conn`
/// (default `"main"`); connections open on first use.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Op {
    Set(Store),
    Add(Store),
    Replace(Store),
    Append(Store),
    Prepend(Store),
    Get(Retrieve),
    Gets(Retrieve),
    Delete(Delete),
    Incr(Arith),
    Decr(Arith),
    Touch(Touch),
    FlushAll(Flush),
    Raw(Raw),
    SleepMs(Sleep),
}

/// `set`/`add`/`replace`/`append`/`prepend`; `expect` defaults to `STORED`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Store {
    #[serde(default)]
    pub conn: Option<String>,
    pub key: String,
    pub value: String,
    #[serde(default)]
    pub flags: u32,
    #[serde(default)]
    pub exptime: i64,
    #[serde(default)]
    pub noreply: bool,
    #[serde(default)]
    pub expect: Option<String>,
}

/// `get`/`gets` of `key` or `keys`; `expect` maps keys to values, and every
/// requested key missing from `expect` must be a miss.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Retrieve {
    #[serde(default)]
    pub conn: Option<String>,
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub keys: Vec<String>,
    #[serde(default)]
    pub expect: BTreeMap<String, String>,
    /// Expected flags per key.
    #[serde(default)]
    pub flags: BTreeMap<String, u32>,
}

/// `delete`; `expect` defaults to `DELETED`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Delete {
    #[serde(default)]
    pub conn: Option<String>,
    pub key: String,
    #[serde(default)]
    pub noreply: bool,
    #[serde(default)]
    pub expect: Option<String>,
}

/// `incr`/`decr` by `by`; `expect` is the new value or `NOT_FOUND`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Arith {
    #[serde(default)]
    pub conn: Option<String>,
    pub key: String,
    pub by: u64,
    pub expect: String,
}

/// `touch`; `expect` defaults to `TOUCHED`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Touch {
    #[serde(default)]
    pub conn: Option<String>,
    pub key: String,
    pub exptime: i64,
    #[serde(default)]
    pub expect: Option<String>,
}

/// `flush_all [delay]`; `expect` defaults to `OK`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Flush {
    #[serde(default)]
    pub conn: Option<String>,
    #[serde(default)]
    pub delay: Option<i64>,
    #[serde(default)]
    pub expect: Option<String>,
}

/// Anything else: `send` verbatim (include the `\r\n`), then expect one line
/// (`expect`) or several (`expect_lines`), each without its `\r\n`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Raw {
    #[serde(default)]
    pub conn: Option<String>,
    pub send: String,
    #[serde(default)]
    pub expect: Option<String>,
    #[serde(default)]
    pub expect_lines: Vec<String>,
}

/// A pause, for expiry tests.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sleep {
    pub ms: u64,
}

fn valid_key(k: &str) -> Result<(), String> {
    if k.is_empty() || k.len() > 250 || k.bytes().any(|b| b <= b' ' || b == 0x7f) {
        return Err(format!(
            "{k:?} is not a valid memcached key (1–250 bytes, no spaces or control characters)"
        ));
    }
    Ok(())
}

impl Retrieve {
    fn all_keys(&self) -> Vec<String> {
        let mut keys = self.keys.clone();
        if let Some(k) = &self.key {
            keys.insert(0, k.clone());
        }
        keys
    }
}

impl Op {
    fn name(&self) -> &'static str {
        match self {
            Op::Set(_) => "set",
            Op::Add(_) => "add",
            Op::Replace(_) => "replace",
            Op::Append(_) => "append",
            Op::Prepend(_) => "prepend",
            Op::Get(_) => "get",
            Op::Gets(_) => "gets",
            Op::Delete(_) => "delete",
            Op::Incr(_) => "incr",
            Op::Decr(_) => "decr",
            Op::Touch(_) => "touch",
            Op::FlushAll(_) => "flush_all",
            Op::Raw(_) => "raw",
            Op::SleepMs(_) => "sleep_ms",
        }
    }

    fn conn(&self) -> &str {
        let c = match self {
            Op::Set(s) | Op::Add(s) | Op::Replace(s) | Op::Append(s) | Op::Prepend(s) => &s.conn,
            Op::Get(r) | Op::Gets(r) => &r.conn,
            Op::Delete(d) => &d.conn,
            Op::Incr(a) | Op::Decr(a) => &a.conn,
            Op::Touch(t) => &t.conn,
            Op::FlushAll(f) => &f.conn,
            Op::Raw(r) => &r.conn,
            Op::SleepMs(_) => &None,
        };
        c.as_deref().unwrap_or("main")
    }

    fn validate(&self) -> Result<(), String> {
        match self {
            Op::Set(s) | Op::Add(s) | Op::Replace(s) | Op::Append(s) | Op::Prepend(s) => {
                valid_key(&s.key)?;
                if s.noreply && s.expect.is_some() {
                    return Err("noreply and expect cannot be combined".into());
                }
                Ok(())
            }
            Op::Get(r) | Op::Gets(r) => {
                let keys = r.all_keys();
                if keys.is_empty() {
                    return Err("get needs `key` or `keys`".into());
                }
                keys.iter().try_for_each(|k| valid_key(k))?;
                for k in r.expect.keys().chain(r.flags.keys()) {
                    if !keys.contains(k) {
                        return Err(format!(
                            "expected key {k:?} is not among the requested keys"
                        ));
                    }
                }
                Ok(())
            }
            Op::Delete(d) => valid_key(&d.key),
            Op::Incr(a) | Op::Decr(a) => valid_key(&a.key),
            Op::Touch(t) => valid_key(&t.key),
            Op::FlushAll(_) | Op::SleepMs(_) => Ok(()),
            Op::Raw(r) => {
                if r.send.is_empty() {
                    return Err("raw needs `send`".into());
                }
                if r.expect.is_some() && !r.expect_lines.is_empty() {
                    return Err("use either expect or expect_lines".into());
                }
                Ok(())
            }
        }
    }

    /// The bytes to send.
    fn request(&self) -> Vec<u8> {
        let nr = |b: bool| if b { " noreply" } else { "" };
        match self {
            Op::Set(s) | Op::Add(s) | Op::Replace(s) | Op::Append(s) | Op::Prepend(s) => {
                let mut v = format!(
                    "{} {} {} {} {}{}\r\n",
                    self.name(),
                    s.key,
                    s.flags,
                    s.exptime,
                    s.value.len(),
                    nr(s.noreply)
                )
                .into_bytes();
                v.extend_from_slice(s.value.as_bytes());
                v.extend_from_slice(b"\r\n");
                v
            }
            Op::Get(r) | Op::Gets(r) => {
                format!("{} {}\r\n", self.name(), r.all_keys().join(" ")).into_bytes()
            }
            Op::Delete(d) => format!("delete {}{}\r\n", d.key, nr(d.noreply)).into_bytes(),
            Op::Incr(a) | Op::Decr(a) => {
                format!("{} {} {}\r\n", self.name(), a.key, a.by).into_bytes()
            }
            Op::Touch(t) => format!("touch {} {}\r\n", t.key, t.exptime).into_bytes(),
            Op::FlushAll(f) => match f.delay {
                Some(d) => format!("flush_all {d}\r\n").into_bytes(),
                None => b"flush_all\r\n".to_vec(),
            },
            Op::Raw(r) => r.send.clone().into_bytes(),
            Op::SleepMs(_) => Vec::new(),
        }
    }

    /// The single expected reply line, for commands that have one.
    fn expected_line(&self) -> Option<String> {
        match self {
            Op::Set(s) | Op::Add(s) | Op::Replace(s) | Op::Append(s) | Op::Prepend(s)
                if !s.noreply =>
            {
                Some(s.expect.clone().unwrap_or_else(|| "STORED".into()))
            }
            Op::Delete(d) if !d.noreply => {
                Some(d.expect.clone().unwrap_or_else(|| "DELETED".into()))
            }
            Op::Incr(a) | Op::Decr(a) => Some(a.expect.clone()),
            Op::Touch(t) => Some(t.expect.clone().unwrap_or_else(|| "TOUCHED".into())),
            Op::FlushAll(f) => Some(f.expect.clone().unwrap_or_else(|| "OK".into())),
            _ => None,
        }
    }
}

fn read_text_line(conn: &mut Conn, deadline: Instant) -> Result<String, NetError> {
    let line = conn.read_line(64 * 1024, deadline)?;
    let line = line.strip_suffix(b"\n").unwrap_or(&line);
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    Ok(String::from_utf8_lossy(line).into_owned())
}

impl Script {
    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.ops.is_empty() {
            return Err("ops is empty".into());
        }
        for (i, op) in self.ops.iter().enumerate() {
            op.validate()
                .map_err(|m| format!("op {} ({}): {m}", i + 1, op.name()))?;
        }
        Ok(())
    }

    pub(crate) fn min_duration(&self) -> Duration {
        self.ops
            .iter()
            .map(|op| match op {
                Op::SleepMs(s) => Duration::from_millis(s.ms),
                _ => Duration::ZERO,
            })
            .sum()
    }

    pub(crate) fn run(&self, ctx: &ProbeCtx<'_>) -> ProbeOutcome {
        let mut conns: HashMap<String, Conn> = HashMap::new();
        let metrics = BTreeMap::from([("ops".to_string(), self.ops.len() as f64)]);
        for (i, op) in self.ops.iter().enumerate() {
            if is_interrupted() {
                return ProbeOutcome::fail(
                    Failure::new(FailureKind::Probe, "interrupted"),
                    metrics,
                );
            }
            let request = op.request();
            let label = format!(
                "op {} ({}{})",
                i + 1,
                op.name(),
                if op.conn() == "main" {
                    String::new()
                } else {
                    format!(" on {}", op.conn())
                }
            );
            let fail = |kind: FailureKind, msg: String| {
                let mut f = Failure::new(kind, format!("{label}: {msg}"));
                if !request.is_empty() {
                    f.request = Some(crate::text::lossy(&request, 2_000));
                }
                ProbeOutcome::fail(f, metrics.clone())
            };
            if let Op::SleepMs(s) = op {
                std::thread::sleep(Duration::from_millis(s.ms));
                continue;
            }
            if !conns.contains_key(op.conn()) {
                match Conn::connect(ctx.addr, ctx.deadline) {
                    Ok(c) => {
                        conns.insert(op.conn().to_string(), c);
                    }
                    Err(e) => {
                        return fail(FailureKind::Connection, format!("could not connect: {e}"));
                    }
                }
            }
            let conn = conns.get_mut(op.conn()).expect("inserted above");
            if let Err(e) = conn.send(&request, ctx.deadline) {
                return fail(FailureKind::Connection, format!("sending failed: {e}"));
            }
            let net = |e: NetError| {
                let kind = match e {
                    NetError::Timeout { .. } => FailureKind::Timeout,
                    NetError::Protocol(_) => FailureKind::Protocol,
                    _ => FailureKind::Connection,
                };
                (kind, e.describe("the reply"))
            };
            let result: Result<(), (FailureKind, String)> = match op {
                Op::Get(r) | Op::Gets(r) => (|| {
                    let mut got: BTreeMap<String, (u32, Vec<u8>)> = BTreeMap::new();
                    loop {
                        let line = read_text_line(conn, ctx.deadline).map_err(net)?;
                        if line == "END" {
                            break;
                        }
                        let parts: Vec<&str> = line.split(' ').collect();
                        let header_ok = parts.first() == Some(&"VALUE")
                            && (parts.len() == 4 || parts.len() == 5);
                        let (Some(flags), Some(len)) = (
                            parts.get(2).and_then(|f| f.parse::<u32>().ok()),
                            parts.get(3).and_then(|n| n.parse::<usize>().ok()),
                        ) else {
                            return Err((
                                FailureKind::Protocol,
                                format!(
                                    "expected `VALUE <key> <flags> <bytes>` or `END`, got {}",
                                    quoted(line.as_bytes(), 120)
                                ),
                            ));
                        };
                        if !header_ok {
                            return Err((
                                FailureKind::Protocol,
                                format!("malformed VALUE line {}", quoted(line.as_bytes(), 120)),
                            ));
                        }
                        if matches!(op, Op::Gets(_)) && parts.len() != 5 {
                            return Err((
                                FailureKind::Protocol,
                                format!(
                                    "gets replies need a cas value: {}",
                                    quoted(line.as_bytes(), 120)
                                ),
                            ));
                        }
                        let data = conn.read_exact_n(len + 2, ctx.deadline).map_err(net)?;
                        if !data.ends_with(b"\r\n") {
                            return Err((
                                FailureKind::Protocol,
                                format!(
                                    "the {len}-byte data block for {} is not followed by \\r\\n",
                                    parts[1]
                                ),
                            ));
                        }
                        got.insert(parts[1].to_string(), (flags, data[..len].to_vec()));
                    }
                    let keys = r.all_keys();
                    for k in got.keys() {
                        if !keys.contains(k) {
                            return Err((
                                FailureKind::Mismatch,
                                format!("the reply contains key {k:?}, which was not requested"),
                            ));
                        }
                    }
                    for k in &keys {
                        match (r.expect.get(k), got.get(k)) {
                            (Some(want), Some((_, data))) if want.as_bytes() != data.as_slice() => {
                                return Err((
                                    FailureKind::Mismatch,
                                    format!(
                                        "key {k}: expected value {}, got {}",
                                        quoted(want.as_bytes(), 80),
                                        quoted(data, 80)
                                    ),
                                ));
                            }
                            (Some(want), None) => {
                                return Err((
                                    FailureKind::Mismatch,
                                    format!(
                                        "key {k}: expected value {}, got a miss",
                                        quoted(want.as_bytes(), 80)
                                    ),
                                ));
                            }
                            (None, Some((_, data))) => {
                                return Err((
                                    FailureKind::Mismatch,
                                    format!(
                                        "key {k}: expected a miss, got value {}",
                                        quoted(data, 80)
                                    ),
                                ));
                            }
                            _ => {}
                        }
                        if let (Some(want), Some((flags, _))) = (r.flags.get(k), got.get(k))
                            && want != flags
                        {
                            return Err((
                                FailureKind::Mismatch,
                                format!("key {k}: expected flags {want}, got {flags}"),
                            ));
                        }
                    }
                    Ok(())
                })(),
                Op::Raw(r) => (|| {
                    let mut want: Vec<String> = r.expect.iter().cloned().collect();
                    want.extend(r.expect_lines.iter().cloned());
                    for w in want {
                        let line = read_text_line(conn, ctx.deadline).map_err(net)?;
                        if line != w {
                            return Err((
                                FailureKind::Mismatch,
                                format!(
                                    "expected {}, got {}",
                                    quoted(w.as_bytes(), 120),
                                    quoted(line.as_bytes(), 120)
                                ),
                            ));
                        }
                    }
                    Ok(())
                })(),
                _ => match op.expected_line() {
                    Some(want) => match read_text_line(conn, ctx.deadline) {
                        Ok(line) if line == want => Ok(()),
                        Ok(line) => Err((
                            FailureKind::Mismatch,
                            format!(
                                "expected {}, got {}",
                                quoted(want.as_bytes(), 120),
                                quoted(line.as_bytes(), 120)
                            ),
                        )),
                        Err(e) => Err(net(e)),
                    },
                    None => Ok(()),
                },
            };
            if let Err((kind, msg)) = result {
                return fail(kind, msg);
            }
        }
        ProbeOutcome::pass(metrics)
    }
}
