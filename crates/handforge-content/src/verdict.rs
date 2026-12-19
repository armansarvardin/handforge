//! The independent review's verdict (`docs/review-verdict.schema.json`) and
//! the consistency rules from `docs/authoring-rubric.md`. A verdict that is
//! not valid JSON, does not match the schema, or contradicts its own scores
//! counts as a failed review.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

/// The rubric criteria, in rubric order.
pub const CRITERIA: &[&str] = &[
    "correctness",
    "clarity",
    "difficulty_fit",
    "production_examples",
    "no_hidden_solution",
    "hint_progression",
    "examples_match_checks",
];
pub const SEVERITIES: &[&str] = &["blocker", "major", "minor"];
/// A passing verdict needs at least this score on every criterion.
pub const PASS_MIN_SCORE: i64 = 3;

const TOP_KEYS: &[&str] = &[
    "schema",
    "challenge",
    "verdict",
    "scores",
    "issues",
    "summary",
];
const ISSUE_KEYS: &[&str] = &[
    "criterion",
    "severity",
    "file",
    "line",
    "description",
    "suggestion",
];

/// What [`check`] found. Counts and scores only: issue text stays in the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VerdictCheck {
    /// The file parses and matches the schema and the consistency rules.
    pub valid: bool,
    /// `pass` only for a valid passing verdict; everything else is `fail`.
    pub verdict: &'static str,
    pub challenge: Option<String>,
    pub scores: BTreeMap<String, i64>,
    pub issues: usize,
    pub blockers: usize,
    /// Why the file is malformed or inconsistent.
    pub errors: Vec<String>,
}

impl VerdictCheck {
    pub fn passed(&self) -> bool {
        self.valid && self.verdict == "pass"
    }
}

fn kebab(s: &str) -> bool {
    crate::lint::is_kebab_id(s)
}

/// Checks a verdict file's text. `expected` is the challenge under review.
pub fn check(text: &str, expected: Option<&str>) -> VerdictCheck {
    let mut c = VerdictCheck {
        valid: false,
        verdict: "fail",
        challenge: None,
        scores: BTreeMap::new(),
        issues: 0,
        blockers: 0,
        errors: Vec::new(),
    };
    let v: Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(e) => {
            c.errors.push(format!("not valid JSON: {e}"));
            return c;
        }
    };
    let Some(obj) = v.as_object() else {
        c.errors.push("the verdict must be a JSON object".into());
        return c;
    };
    let errs = &mut c.errors;
    for k in obj.keys().filter(|k| !TOP_KEYS.contains(&k.as_str())) {
        errs.push(format!("unknown property `{k}`"));
    }
    for k in ["schema", "challenge", "verdict", "scores", "issues"] {
        if !obj.contains_key(k) {
            errs.push(format!("missing property `{k}`"));
        }
    }
    if let Some(s) = obj.get("schema")
        && s.as_i64() != Some(1)
    {
        errs.push("`schema` must be 1".into());
    }
    match obj.get("challenge") {
        Some(Value::String(s)) if kebab(s) => {
            if let Some(e) = expected
                && e != s
            {
                errs.push(format!("the verdict is for `{s}`, not `{e}`"));
            }
            c.challenge = Some(s.clone());
        }
        Some(_) => errs.push("`challenge` must be a kebab-case challenge id".into()),
        None => {}
    }
    let verdict = match obj.get("verdict").and_then(Value::as_str) {
        Some("pass") => Some(true),
        Some("fail") => Some(false),
        Some(other) => {
            errs.push(format!(
                "`verdict` must be \"pass\" or \"fail\", found \"{other}\""
            ));
            None
        }
        None if obj.contains_key("verdict") => {
            errs.push("`verdict` must be \"pass\" or \"fail\"".into());
            None
        }
        None => None,
    };
    if let Some(scores) = obj.get("scores") {
        match scores.as_object() {
            None => errs.push("`scores` must be an object".into()),
            Some(s) => {
                for k in s.keys().filter(|k| !CRITERIA.contains(&k.as_str())) {
                    errs.push(format!("unknown criterion `{k}` in `scores`"));
                }
                for k in CRITERIA {
                    match s.get(*k) {
                        None => errs.push(format!("`scores.{k}` is missing")),
                        Some(x) => match x.as_i64() {
                            Some(n) if (1..=5).contains(&n) && x.is_i64() => {
                                c.scores.insert(k.to_string(), n);
                            }
                            _ => errs.push(format!("`scores.{k}` must be an integer from 1 to 5")),
                        },
                    }
                }
            }
        }
    }
    if let Some(issues) = obj.get("issues") {
        match issues.as_array() {
            None => errs.push("`issues` must be an array".into()),
            Some(list) => {
                c.issues = list.len();
                for (i, issue) in list.iter().enumerate() {
                    let Some(o) = issue.as_object() else {
                        errs.push(format!("`issues[{i}]` must be an object"));
                        continue;
                    };
                    for k in o.keys().filter(|k| !ISSUE_KEYS.contains(&k.as_str())) {
                        errs.push(format!("unknown property `{k}` in `issues[{i}]`"));
                    }
                    let s = |k: &str| o.get(k).and_then(Value::as_str);
                    match s("criterion") {
                        Some(x) if CRITERIA.contains(&x) => {}
                        _ => errs.push(format!(
                            "`issues[{i}].criterion` must be a rubric criterion"
                        )),
                    }
                    match s("severity") {
                        Some("blocker") => c.blockers += 1,
                        Some(x) if SEVERITIES.contains(&x) => {}
                        _ => errs.push(format!(
                            "`issues[{i}].severity` must be blocker, major or minor"
                        )),
                    }
                    for k in ["file", "description"] {
                        if s(k).is_none_or(|x| x.trim().is_empty()) {
                            errs.push(format!("`issues[{i}].{k}` must be a non-empty string"));
                        }
                    }
                    if let Some(l) = o.get("line")
                        && l.as_u64().is_none_or(|n| n < 1)
                    {
                        errs.push(format!("`issues[{i}].line` must be a positive integer"));
                    }
                    if let Some(x) = o.get("suggestion")
                        && !x.is_string()
                    {
                        errs.push(format!("`issues[{i}].suggestion` must be a string"));
                    }
                }
            }
        }
    }
    if let Some(x) = obj.get("summary")
        && !x.is_string()
    {
        errs.push("`summary` must be a string".into());
    }
    // Consistency rules (docs/authoring-rubric.md).
    if errs.is_empty() {
        match verdict {
            Some(true) => {
                for (k, n) in &c.scores {
                    if *n < PASS_MIN_SCORE {
                        errs.push(format!(
                            "a passing verdict needs every score at {PASS_MIN_SCORE} or more, but `{k}` is {n}"
                        ));
                    }
                }
                if c.blockers > 0 {
                    errs.push("a passing verdict cannot list blocker issues".into());
                }
            }
            Some(false) if c.issues == 0 => {
                errs.push("a failing verdict must list at least one issue for the author".into());
            }
            _ => {}
        }
    }
    c.valid = c.errors.is_empty();
    if c.valid && verdict == Some(true) {
        c.verdict = "pass";
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verdict(v: &str, scores: i64, issues: &str) -> String {
        let s: Vec<String> = CRITERIA
            .iter()
            .map(|k| format!("\"{k}\": {scores}"))
            .collect();
        format!(
            "{{\"schema\": 1, \"challenge\": \"gzip\", \"verdict\": \"{v}\", \"scores\": {{{}}}, \"issues\": [{issues}]}}",
            s.join(", ")
        )
    }

    const ISSUE: &str = "{\"criterion\": \"clarity\", \"severity\": \"minor\", \"file\": \"guide.md\", \"line\": 3, \"description\": \"x\"}";

    #[test]
    fn valid_pass_and_fail() {
        let c = check(&verdict("pass", 4, ISSUE), Some("gzip"));
        assert!(c.passed(), "{:?}", c.errors);
        assert_eq!((c.issues, c.blockers), (1, 0));
        let c = check(
            &verdict("fail", 2, &ISSUE.replace("minor", "blocker")),
            Some("gzip"),
        );
        assert!(c.valid && !c.passed(), "{:?}", c.errors);
        assert_eq!(c.verdict, "fail");
        assert_eq!(c.blockers, 1);
    }

    #[test]
    fn malformed_verdicts_fail() {
        // Scenario: Malformed verdict.
        for text in [
            "not json".to_string(),
            "[]".to_string(),
            verdict("maybe", 4, ""),
            verdict("pass", 6, ""),
            verdict(
                "pass",
                4,
                "{\"criterion\": \"vibes\", \"severity\": \"minor\", \"file\": \"a\", \"description\": \"b\"}",
            ),
            verdict("pass", 4, "").replace("\"issues\"", "\"problems\""),
            verdict("pass", 4, "").replace("\"clarity\": 4, ", ""),
            verdict("pass", 4, "").replace("}", ", \"extra\": true}"),
        ] {
            let c = check(&text, None);
            assert!(!c.valid, "{text}");
            assert!(!c.passed());
            assert!(!c.errors.is_empty());
        }
    }

    #[test]
    fn inconsistent_verdicts_fail() {
        let c = check(&verdict("pass", 2, ""), None);
        assert!(!c.valid);
        assert!(
            c.errors[0].contains("needs every score at 3"),
            "{:?}",
            c.errors
        );
        let c = check(
            &verdict("pass", 4, &ISSUE.replace("minor", "blocker")),
            None,
        );
        assert!(c.errors[0].contains("blocker"), "{:?}", c.errors);
        let c = check(&verdict("fail", 2, ""), None);
        assert!(c.errors[0].contains("at least one issue"), "{:?}", c.errors);
        let c = check(&verdict("pass", 4, ""), Some("http-server"));
        assert!(c.errors[0].contains("not `http-server`"), "{:?}", c.errors);
    }

    #[test]
    fn the_schema_file_matches_these_rules() {
        let schema: Value =
            serde_json::from_str(include_str!("../../../docs/review-verdict.schema.json")).unwrap();
        let required: Vec<&str> = schema["properties"]["scores"]["required"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(required, CRITERIA);
        let criteria: Vec<&str> =
            schema["properties"]["issues"]["items"]["properties"]["criterion"]["enum"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap())
                .collect();
        assert_eq!(criteria, CRITERIA);
        let severities: Vec<&str> =
            schema["properties"]["issues"]["items"]["properties"]["severity"]["enum"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap())
                .collect();
        assert_eq!(severities, SEVERITIES);
        let top: Vec<&str> = schema["properties"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        let mut expected: Vec<&str> = TOP_KEYS.to_vec();
        expected.sort();
        let mut top = top;
        top.sort();
        assert_eq!(top, expected);
        let issue_keys: Vec<&str> = schema["properties"]["issues"]["items"]["properties"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        let mut a = issue_keys;
        a.sort();
        let mut b = ISSUE_KEYS.to_vec();
        b.sort();
        assert_eq!(a, b);
    }
}
