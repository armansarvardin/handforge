//! Output matchers: `exact`, `lines` (optionally `unordered`), `regex`,
//! `json` (semantic equality) and `bytes` (hex), each inline or from a
//! fixture file (`exact_file`, `lines_file`, `json_file`, `bytes_file`).

use std::path::Path;

use regex::Regex;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::report::Mismatch;
use crate::subst::Subst;
use crate::text::{MAX_VALUE_CHARS, hex, hex_dump, lossy, parse_hex, unified_diff};

/// A matcher table as written in TOML: exactly one kind key.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawMatcher {
    pub(crate) exact: Option<String>,
    pub(crate) exact_file: Option<String>,
    pub(crate) lines: Option<String>,
    pub(crate) lines_file: Option<String>,
    pub(crate) unordered: Option<bool>,
    pub(crate) regex: Option<String>,
    pub(crate) json: Option<String>,
    pub(crate) json_file: Option<String>,
    pub(crate) bytes: Option<String>,
    pub(crate) bytes_file: Option<String>,
}

/// A matcher value: a plain string (exact) or a matcher table.
#[derive(Debug, Clone)]
pub(crate) enum RawValueMatch {
    Text(String),
    Table(RawMatcher),
}

impl<'de> Deserialize<'de> for RawValueMatch {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match toml::Value::deserialize(d)? {
            toml::Value::String(s) => Ok(RawValueMatch::Text(s)),
            v @ toml::Value::Table(_) => v
                .try_into::<RawMatcher>()
                .map(RawValueMatch::Table)
                .map_err(|e| D::Error::custom(e.message())),
            other => Err(D::Error::custom(format!(
                "expected a string or a matcher table such as {{ regex = \"…\" }}, found {}",
                other.type_str()
            ))),
        }
    }
}

impl RawValueMatch {
    pub(crate) fn compile(self) -> Result<Matcher, String> {
        match self {
            RawValueMatch::Text(s) => Ok(Matcher::Exact(Expected::Text(s))),
            RawValueMatch::Table(t) => t.compile(),
        }
    }
}

/// Where an expected value comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expected {
    Text(String),
    Bytes(Vec<u8>),
    /// A path relative to the challenge's `fixtures/` directory.
    File(String),
}

/// A compiled matcher.
#[derive(Debug, Clone)]
pub enum Matcher {
    /// Byte-for-byte equality. `{tmp}`, `{port}`, … are substituted in inline text.
    Exact(Expected),
    /// Line-normalized equality: trailing whitespace trimmed, trailing blank
    /// lines ignored, optionally ignoring line order.
    Lines { expected: Expected, unordered: bool },
    /// The output (lossy UTF-8) contains a match of the regex.
    Regex(Regex),
    /// JSON-equivalent: whitespace and object key order are ignored, numbers
    /// compare by value. The output may be a stream of several JSON values.
    Json(Expected),
    /// Byte-exact comparison against hex (or a fixture file).
    Bytes(Expected),
}

impl RawMatcher {
    pub(crate) fn compile(self) -> Result<Matcher, String> {
        let mut kinds = Vec::new();
        macro_rules! seen {
            ($($f:ident),*) => { $( if self.$f.is_some() { kinds.push(stringify!($f)); } )* };
        }
        seen!(
            exact, exact_file, lines, lines_file, regex, json, json_file, bytes, bytes_file
        );
        if kinds.len() != 1 {
            return Err(if kinds.is_empty() {
                "a matcher needs one of exact, lines, regex, json, bytes (or exact_file, lines_file, json_file, bytes_file)".to_string()
            } else {
                format!(
                    "a matcher takes exactly one kind, found {}",
                    kinds.join(", ")
                )
            });
        }
        if self.unordered.is_some() && self.lines.is_none() && self.lines_file.is_none() {
            return Err("`unordered` only applies to the `lines` matcher".to_string());
        }
        let file = |p: String| -> Result<Expected, String> {
            check_relative(&p)?;
            Ok(Expected::File(p))
        };
        Ok(match self {
            RawMatcher { exact: Some(s), .. } => Matcher::Exact(Expected::Text(s)),
            RawMatcher {
                exact_file: Some(p),
                ..
            } => Matcher::Exact(file(p)?),
            RawMatcher {
                lines: Some(s),
                unordered,
                ..
            } => Matcher::Lines {
                expected: Expected::Text(s),
                unordered: unordered.unwrap_or(false),
            },
            RawMatcher {
                lines_file: Some(p),
                unordered,
                ..
            } => Matcher::Lines {
                expected: file(p)?,
                unordered: unordered.unwrap_or(false),
            },
            RawMatcher { regex: Some(r), .. } => {
                Matcher::Regex(Regex::new(&r).map_err(|e| format!("invalid regex: {e}"))?)
            }
            RawMatcher { json: Some(s), .. } => {
                let values = parse_json_stream(s.as_bytes())
                    .map_err(|e| format!("the expected value is not valid JSON: {e}"))?;
                if values.is_empty() {
                    return Err("the expected JSON is empty; use exact = \"\" for no output".into());
                }
                Matcher::Json(Expected::Text(s))
            }
            RawMatcher {
                json_file: Some(p), ..
            } => Matcher::Json(file(p)?),
            RawMatcher { bytes: Some(h), .. } => Matcher::Bytes(Expected::Bytes(parse_hex(&h)?)),
            RawMatcher {
                bytes_file: Some(p),
                ..
            } => Matcher::Bytes(file(p)?),
            _ => unreachable!("exactly one kind was checked above"),
        })
    }
}

/// Fixture paths must stay inside `fixtures/`.
pub(crate) fn check_relative(p: &str) -> Result<(), String> {
    let path = Path::new(p);
    if p.is_empty()
        || path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(format!(
            "{p:?} must be a relative path inside fixtures/ without `..`"
        ));
    }
    Ok(())
}

/// Everything a matcher needs at run time.
pub(crate) struct MatchCtx<'a> {
    pub fixtures: &'a Path,
    pub subst: &'a Subst,
}

impl Matcher {
    /// The matcher's name for reports.
    pub fn kind(&self) -> &'static str {
        match self {
            Matcher::Exact(_) => "exact",
            Matcher::Lines {
                unordered: false, ..
            } => "lines",
            Matcher::Lines {
                unordered: true, ..
            } => "lines (unordered)",
            Matcher::Regex(_) => "regex",
            Matcher::Json(_) => "json",
            Matcher::Bytes(_) => "bytes",
        }
    }

    /// Fixture files this matcher reads.
    pub(crate) fn fixture_file(&self) -> Option<&str> {
        match self {
            Matcher::Exact(Expected::File(p))
            | Matcher::Lines {
                expected: Expected::File(p),
                ..
            }
            | Matcher::Json(Expected::File(p))
            | Matcher::Bytes(Expected::File(p)) => Some(p),
            _ => None,
        }
    }

    /// A short description for step summaries: `exact "A\n"`, `regex /^OK/`.
    pub(crate) fn describe(&self) -> String {
        let src = |e: &Expected| match e {
            Expected::Text(t) => crate::text::quoted(t.as_bytes(), 60),
            Expected::Bytes(b) => hex(b, 24),
            Expected::File(p) => format!("fixtures/{p}"),
        };
        match self {
            Matcher::Exact(e) => format!("exact {}", src(e)),
            Matcher::Lines { expected, .. } => format!("{} {}", self.kind(), src(expected)),
            Matcher::Regex(r) => format!("regex /{}/", r.as_str()),
            Matcher::Json(e) => format!("json {}", src(e)),
            Matcher::Bytes(e) => format!("bytes {}", src(e)),
        }
    }

    fn expected_bytes(
        &self,
        e: &Expected,
        cx: &MatchCtx<'_>,
        substitute: bool,
    ) -> Result<Vec<u8>, String> {
        match e {
            Expected::Text(t) if substitute => Ok(cx.subst.apply(t).into_bytes()),
            Expected::Text(t) => Ok(t.clone().into_bytes()),
            Expected::Bytes(b) => Ok(b.clone()),
            Expected::File(p) => std::fs::read(cx.fixtures.join(p))
                .map_err(|err| format!("could not read fixture {p}: {err}")),
        }
    }

    /// Checks `actual` against the matcher.
    pub(crate) fn check(
        &self,
        subject: &str,
        actual: &[u8],
        cx: &MatchCtx<'_>,
    ) -> Result<(), Box<Mismatch>> {
        let setup = |msg: String| {
            Box::new(Mismatch {
                subject: subject.to_string(),
                matcher: self.kind().to_string(),
                expected: String::new(),
                actual: lossy(actual, MAX_VALUE_CHARS),
                diff: None,
                note: Some(msg),
            })
        };
        let mismatch =
            |expected: String, actual_s: String, diff: Option<String>, note: Option<String>| {
                Box::new(Mismatch {
                    subject: subject.to_string(),
                    matcher: self.kind().to_string(),
                    expected,
                    actual: actual_s,
                    diff,
                    note,
                })
            };
        match self {
            Matcher::Exact(e) => {
                let expected = self.expected_bytes(e, cx, true).map_err(setup)?;
                if expected == actual {
                    return Ok(());
                }
                let (es, as_) = (
                    String::from_utf8_lossy(&expected),
                    String::from_utf8_lossy(actual),
                );
                let note = if es.trim_end() == as_.trim_end() {
                    Some("the outputs differ only in trailing whitespace or newlines".to_string())
                } else {
                    None
                };
                let diff = if es.contains('\n') || as_.contains('\n') {
                    unified_diff(&es, &as_)
                } else {
                    None
                };
                Err(mismatch(
                    lossy(&expected, MAX_VALUE_CHARS),
                    lossy(actual, MAX_VALUE_CHARS),
                    diff,
                    note,
                ))
            }
            Matcher::Lines {
                expected,
                unordered,
            } => {
                let expected = self.expected_bytes(expected, cx, true).map_err(setup)?;
                let norm = |b: &[u8]| -> Vec<String> {
                    let text = String::from_utf8_lossy(b);
                    let mut lines: Vec<String> =
                        text.lines().map(|l| l.trim_end().to_string()).collect();
                    while lines.last().is_some_and(|l| l.is_empty()) {
                        lines.pop();
                    }
                    if *unordered {
                        lines.sort();
                    }
                    lines
                };
                let (e, a) = (norm(&expected), norm(actual));
                if e == a {
                    return Ok(());
                }
                let (ej, aj) = (e.join("\n") + "\n", a.join("\n") + "\n");
                let note = unordered.then(|| "lines are compared after sorting".to_string());
                Err(mismatch(
                    crate::text::truncate(&ej, MAX_VALUE_CHARS),
                    crate::text::truncate(&aj, MAX_VALUE_CHARS),
                    unified_diff(&ej, &aj),
                    note,
                ))
            }
            Matcher::Regex(re) => {
                let text = String::from_utf8_lossy(actual);
                if re.is_match(&text) {
                    return Ok(());
                }
                Err(mismatch(
                    format!("/{}/", re.as_str()),
                    lossy(actual, MAX_VALUE_CHARS),
                    None,
                    None,
                ))
            }
            Matcher::Json(e) => {
                let expected = self.expected_bytes(e, cx, false).map_err(setup)?;
                let ev = parse_json_stream(&expected)
                    .map_err(|err| setup(format!("the expected JSON is invalid: {err}")))?;
                let av = match parse_json_stream(actual) {
                    Ok(v) => v,
                    Err(err) => {
                        return Err(mismatch(
                            canonical_stream(&ev),
                            lossy(actual, MAX_VALUE_CHARS),
                            None,
                            Some(format!("the output is not valid JSON: {err}")),
                        ));
                    }
                };
                if ev.len() == av.len() && ev.iter().zip(&av).all(|(x, y)| json_eq(x, y)) {
                    return Ok(());
                }
                let (es, as_) = (canonical_stream(&ev), canonical_stream(&av));
                let note = (ev.len() != av.len())
                    .then(|| format!("expected {} JSON value(s), got {}", ev.len(), av.len()));
                Err(mismatch(
                    crate::text::truncate(&es, MAX_VALUE_CHARS),
                    crate::text::truncate(&as_, MAX_VALUE_CHARS),
                    unified_diff(&es, &as_),
                    note,
                ))
            }
            Matcher::Bytes(e) => {
                let expected = self.expected_bytes(e, cx, false).map_err(setup)?;
                if expected == actual {
                    return Ok(());
                }
                let first = expected
                    .iter()
                    .zip(actual)
                    .position(|(x, y)| x != y)
                    .unwrap_or(expected.len().min(actual.len()));
                let note = format!(
                    "expected {} bytes, got {}; first difference at offset {first}",
                    expected.len(),
                    actual.len()
                );
                Err(mismatch(
                    hex(&expected, 256),
                    hex(actual, 256),
                    unified_diff(&hex_dump(&expected), &hex_dump(actual)),
                    Some(note),
                ))
            }
        }
    }
}

/// Parses whitespace-separated JSON values.
pub(crate) fn parse_json_stream(bytes: &[u8]) -> Result<Vec<Value>, serde_json::Error> {
    serde_json::Deserializer::from_slice(bytes)
        .into_iter::<Value>()
        .collect()
}

/// Semantic JSON equality: object key order is ignored and numbers compare by
/// value (`1` equals `1.0`).
pub fn json_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            if let (Some(x), Some(y)) = (x.as_i64(), y.as_i64()) {
                x == y
            } else if let (Some(x), Some(y)) = (x.as_u64(), y.as_u64()) {
                x == y
            } else {
                x.as_f64() == y.as_f64()
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| json_eq(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| json_eq(v, w)))
        }
        _ => a == b,
    }
}

/// Pretty JSON with sorted keys, one value after another.
fn canonical_stream(values: &[Value]) -> String {
    fn sorted(v: &Value) -> Value {
        match v {
            Value::Object(m) => {
                let mut keys: Vec<&String> = m.keys().collect();
                keys.sort();
                let mut out = serde_json::Map::new();
                for k in keys {
                    out.insert(k.clone(), sorted(&m[k]));
                }
                Value::Object(out)
            }
            Value::Array(a) => Value::Array(a.iter().map(sorted).collect()),
            other => other.clone(),
        }
    }
    let mut out = String::new();
    for v in values {
        out.push_str(&serde_json::to_string_pretty(&sorted(v)).unwrap_or_default());
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn cx_check(m: &Matcher, actual: &[u8]) -> Result<(), Box<Mismatch>> {
        let subst = Subst {
            tmp: Some(PathBuf::from("/tmp/case")),
            ..Subst::default()
        };
        let cx = MatchCtx {
            fixtures: Path::new("/nonexistent"),
            subst: &subst,
        };
        m.check("stdout", actual, &cx)
    }

    fn raw(toml_text: &str) -> Result<Matcher, String> {
        let v: RawMatcher = toml::from_str(toml_text).map_err(|e| e.message().to_string())?;
        v.compile()
    }

    #[test]
    fn json_equivalent_ignores_whitespace_and_key_order() {
        // Spec scenario: JSON-equivalent output.
        let m = raw(r#"json = '{"a":1,"b":[2,3]}'"#).unwrap();
        assert!(cx_check(&m, br#"{ "b": [2, 3], "a": 1 }"#).is_ok());
        assert!(cx_check(&m, b"{\"a\":1.0,\"b\":[2,3]}\n").is_ok());
        let err = cx_check(&m, br#"{"a":1,"b":[3,2]}"#).unwrap_err();
        assert!(err.diff.is_some());
        let err = cx_check(&m, b"not json").unwrap_err();
        assert!(err.note.unwrap().contains("not valid JSON"));
    }

    #[test]
    fn json_streams() {
        let m = raw("json = '1 2 3'").unwrap();
        assert!(cx_check(&m, b"1\n2\n3\n").is_ok());
        assert!(
            cx_check(&m, b"1\n2\n")
                .unwrap_err()
                .note
                .unwrap()
                .contains("3 JSON value(s), got 2")
        );
    }

    #[test]
    fn exact_and_trailing_whitespace_note() {
        let m = raw(r#"exact = "hello\n""#).unwrap();
        assert!(cx_check(&m, b"hello\n").is_ok());
        let err = cx_check(&m, b"hello").unwrap_err();
        assert!(err.note.unwrap().contains("trailing"));
        let m = raw(r#"exact = "{tmp}/out""#).unwrap();
        assert!(cx_check(&m, b"/tmp/case/out").is_ok());
    }

    #[test]
    fn lines_trim_and_unordered() {
        let m = raw("lines = \"a\\nb\\n\"").unwrap();
        assert!(cx_check(&m, b"a  \nb\n\n\n").is_ok());
        assert!(cx_check(&m, b"b\na\n").is_err());
        let m = raw("lines = \"a\\nb\"\nunordered = true").unwrap();
        assert!(cx_check(&m, b"b\r\na\r\n").is_ok());
        assert!(cx_check(&m, b"b\nc\n").is_err());
    }

    #[test]
    fn regex_and_bytes() {
        let m = raw(r#"regex = '^error: .*line 3'"#).unwrap();
        assert!(cx_check(&m, b"error: unexpected token at line 3\n").is_ok());
        assert!(cx_check(&m, b"ok").is_err());
        let m = raw(r#"bytes = "1f 8b 08""#).unwrap();
        assert!(cx_check(&m, &[0x1f, 0x8b, 0x08]).is_ok());
        let err = cx_check(&m, &[0x1f, 0x8c]).unwrap_err();
        assert!(err.note.unwrap().contains("first difference at offset 1"));
    }

    #[test]
    fn compile_errors() {
        assert!(raw("").unwrap_err().contains("needs one of"));
        assert!(
            raw("exact = 'a'\nregex = 'b'")
                .unwrap_err()
                .contains("exactly one")
        );
        assert!(
            raw("exact = 'a'\nunordered = true")
                .unwrap_err()
                .contains("unordered")
        );
        assert!(raw("regex = '('").unwrap_err().contains("invalid regex"));
        assert!(raw("json = '{'").unwrap_err().contains("not valid JSON"));
        assert!(raw("bytes = 'xyz'").is_err());
        assert!(
            raw("exact_file = '../x'")
                .unwrap_err()
                .contains("without `..`")
        );
        assert!(raw("exakt = 'a'").unwrap_err().contains("unknown field"));
    }

    #[test]
    fn json_eq_numbers() {
        let v = |s: &str| serde_json::from_str::<Value>(s).unwrap();
        assert!(json_eq(&v("1"), &v("1.0")));
        assert!(!json_eq(&v("1"), &v("2")));
        assert!(json_eq(
            &v(r#"{"x":{"b":1,"a":2}}"#),
            &v(r#"{"x":{"a":2,"b":1}}"#)
        ));
        assert!(!json_eq(&v(r#"{"a":1}"#), &v(r#"{"a":1,"b":2}"#)));
    }
}
