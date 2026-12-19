//! `handforge author pr-body`: the spoiler-free description of a content
//! pipeline pull request (and the workflow run summary). It renders only
//! gate names, results and their one-line summaries, the review verdict's
//! counts, and usage figures. Gate problem lists and review findings can
//! quote challenge content, so they are counted, never printed.

use std::fmt::Write as _;
use std::path::Path;
use std::process::ExitCode;

use anyhow::{Context, Result};
use serde_json::Value;

use crate::cli::PrBodyArgs;
use crate::exit::usage;

/// Starts every generated description, so the workflows can find and
/// replace it.
pub const MARKER: &str = "<!-- handforge:content-pipeline -->";

/// One AI step, as the authoring driver records it (one JSON object per line).
#[derive(Debug, Default, Clone, PartialEq)]
struct Usage {
    step: String,
    attempt: u64,
    model: String,
    turns: u64,
    input_tokens: u64,
    output_tokens: u64,
    cache_tokens: u64,
    cost_usd: f64,
    subtype: String,
}

fn read_json(path: &Path) -> Result<Value> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("{} is not JSON", path.display()))
}

fn read_usage(path: &Path) -> Result<Vec<Usage>> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    let mut out = Vec::new();
    for (n, line) in text
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
    {
        let v: Value = serde_json::from_str(line)
            .with_context(|| format!("{}:{}: not JSON", path.display(), n + 1))?;
        let u = |k: &str| v[k].as_u64().unwrap_or(0);
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        out.push(Usage {
            step: s("step"),
            attempt: u("attempt"),
            model: s("model"),
            turns: u("turns"),
            input_tokens: u("input_tokens"),
            output_tokens: u("output_tokens"),
            cache_tokens: u("cache_tokens"),
            cost_usd: v["cost_usd"].as_f64().unwrap_or(0.0),
            subtype: s("subtype"),
        });
    }
    Ok(out)
}

/// One table cell: one line, no pipes, at most 120 characters.
fn cell(s: &str) -> String {
    let one: String = s
        .lines()
        .next()
        .unwrap_or("")
        .replace('|', "/")
        .chars()
        .take(120)
        .collect();
    one.trim().to_string()
}

fn mark(status: &str) -> &'static str {
    match status {
        "pass" => "✅ pass",
        "fail" => "❌ fail",
        "skipped" => "⏭️ skipped",
        _ => "❔",
    }
}

fn kebab(s: &str) -> bool {
    handforge_content::lint::is_kebab_id(s)
}

struct Inputs<'a> {
    challenge: &'a str,
    title: Option<&'a str>,
    week: Option<u64>,
    branch: Option<&'a str>,
    issue: Option<u64>,
    outcome: Option<&'a str>,
    gate: Option<Value>,
    review: Option<Value>,
    usage: Vec<Usage>,
}

fn render(i: &Inputs) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "{MARKER}");
    let mut head = format!("Content pipeline: `{}`", i.challenge);
    if let Some(t) = i.title {
        let _ = write!(head, " — {}", cell(t));
    }
    if let Some(w) = i.week {
        let _ = write!(head, " (week {w})");
    }
    let _ = writeln!(s, "{head}.");
    if let Some(b) = i.branch {
        let _ = writeln!(s, "\nBranch `{}`.", cell(b));
    }
    if let Some(n) = i.issue {
        let _ = writeln!(s, "\nCloses #{n}.");
    }
    if let Some(o) = i.outcome {
        let _ = writeln!(s, "\n**{}**", cell(o));
    }

    let _ = writeln!(s, "\n| Gate | Result | Summary |\n|---|---|---|");
    match &i.gate {
        Some(g) => {
            for gate in g["gates"].as_array().into_iter().flatten() {
                let name = gate["gate"].as_str().unwrap_or("?");
                let status = gate["status"].as_str().unwrap_or("?");
                // A list, or just its length (the sanitized form workflows pass on).
                let problems = gate["problems"]
                    .as_array()
                    .map_or(gate["problems"].as_u64().unwrap_or(0) as usize, Vec::len);
                let mut summary = cell(gate["summary"].as_str().unwrap_or(""));
                // Some summaries already give the count ("…, 2 problems").
                if problems > 0 && status != "pass" && !summary.contains("problem") {
                    let _ = write!(
                        summary,
                        " ({problems} problem{})",
                        if problems == 1 { "" } else { "s" }
                    );
                }
                let _ = writeln!(s, "| {} | {} | {summary} |", cell(name), mark(status));
            }
        }
        None => {
            let _ = writeln!(s, "| gates | ❔ | not run |");
        }
    }
    match &i.review {
        Some(r) => {
            let valid = r["valid"].as_bool().unwrap_or(false);
            let verdict = r["verdict"].as_str().unwrap_or("fail");
            let summary = if valid {
                let lowest = r["scores"]
                    .as_object()
                    .and_then(|m| m.values().filter_map(Value::as_i64).min())
                    .map_or("-".to_string(), |n| n.to_string());
                format!(
                    "lowest score {lowest}, {} issues, {} blockers",
                    r["issues"].as_u64().unwrap_or(0),
                    r["blockers"].as_u64().unwrap_or(0)
                )
            } else {
                "malformed verdict".to_string()
            };
            let status = if valid && verdict == "pass" {
                "pass"
            } else {
                "fail"
            };
            let _ = writeln!(s, "| review | {} | {summary} |", mark(status));
        }
        None if i.gate.as_ref().is_some_and(|g| g["passed"] == true) => {
            let _ = writeln!(s, "| review | ❔ | not run |");
        }
        None => {
            let _ = writeln!(s, "| review | ⏭️ skipped | the gates must pass first |");
        }
    }
    if i.gate
        .as_ref()
        .is_some_and(|g| g["needs_maintainer"] == true)
    {
        let _ = writeln!(
            s,
            "\nThe change touches files outside the challenge, so it needs a maintainer and is not merged automatically."
        );
    }

    if !i.usage.is_empty() {
        let _ = writeln!(
            s,
            "\n| Step | Model | Turns | Input tokens | Output tokens | Cache tokens | Cost (USD) | Stop |\n|---|---|---:|---:|---:|---:|---:|---|"
        );
        let mut total = Usage::default();
        for u in &i.usage {
            let _ = writeln!(
                s,
                "| {} {} | {} | {} | {} | {} | {} | {:.2} | {} |",
                cell(&u.step),
                u.attempt,
                cell(&u.model),
                u.turns,
                u.input_tokens,
                u.output_tokens,
                u.cache_tokens,
                u.cost_usd,
                stop_label(&u.subtype)
            );
            total.turns += u.turns;
            total.input_tokens += u.input_tokens;
            total.output_tokens += u.output_tokens;
            total.cache_tokens += u.cache_tokens;
            total.cost_usd += u.cost_usd;
        }
        let _ = writeln!(
            s,
            "| **total** | | {} | {} | {} | {} | {:.2} | |",
            total.turns,
            total.input_tokens,
            total.output_tokens,
            total.cache_tokens,
            total.cost_usd
        );
        if i.usage.iter().any(|u| u.subtype == "error_max_budget_usd") {
            let _ = writeln!(s, "\n**The spending cap was reached.**");
        }
    }
    let _ = writeln!(
        s,
        "\n<sub>Generated by the content pipeline. It names challenges, gates and figures only and contains no challenge text.</sub>"
    );
    s
}

fn stop_label(subtype: &str) -> String {
    match subtype {
        "" | "success" => "done".to_string(),
        "error_max_turns" => "turn limit".to_string(),
        "error_max_budget_usd" => "spending cap".to_string(),
        "error_during_execution" => "error".to_string(),
        other if kebab(&other.replace('_', "-")) => cell(other),
        _ => "other".to_string(),
    }
}

/// `handforge author pr-body`.
pub fn run(args: PrBodyArgs) -> Result<ExitCode> {
    if !kebab(&args.challenge) {
        return Err(usage(format!(
            "`{}` is not a challenge id (kebab-case)",
            args.challenge
        )));
    }
    let gate = args.gate.as_deref().map(read_json).transpose()?;
    let review = args.review.as_deref().map(read_json).transpose()?;
    let usage = match &args.usage {
        Some(p) if p.exists() => read_usage(p)?,
        _ => Vec::new(),
    };
    let body = render(&Inputs {
        challenge: &args.challenge,
        title: args.title.as_deref(),
        week: args.week,
        branch: args.branch.as_deref(),
        issue: args.issue,
        outcome: args.outcome.as_deref(),
        gate,
        review,
        usage,
    });
    print!("{body}");
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gate() -> Value {
        serde_json::json!({
            "passed": false,
            "needs_maintainer": false,
            "gates": [
                {"gate": "scope", "status": "pass", "summary": "1 challenge: toy", "problems": []},
                {"gate": "oracle", "status": "fail", "summary": "toy reference: 1/2 core cases passed",
                 "problems": ["failed: m1/echo — expected stdout SECRET-CHECK-TEXT"]},
            ]
        })
    }

    #[test]
    fn problems_are_counted_not_printed() {
        let body = render(&Inputs {
            challenge: "toy",
            title: Some("Build a toy"),
            week: Some(3),
            branch: Some("content/toy"),
            issue: None,
            outcome: Some("Attempts exhausted: needs attention"),
            gate: Some(gate()),
            review: None,
            usage: vec![],
        });
        assert!(body.starts_with(MARKER));
        assert!(body.contains("Content pipeline: `toy` — Build a toy (week 3)."));
        assert!(
            body.contains(
                "| oracle | ❌ fail | toy reference: 1/2 core cases passed (1 problem) |"
            )
        );
        assert!(body.contains("| review | ⏭️ skipped |"));
        assert!(!body.contains("SECRET"), "{body}");
    }

    #[test]
    fn review_counts_and_usage_totals() {
        let mut g = gate();
        g["passed"] = true.into();
        let review = serde_json::json!({
            "valid": true, "verdict": "fail", "challenge": "toy",
            "scores": {"clarity": 4, "correctness": 2}, "issues": 3, "blockers": 1,
            "errors": []
        });
        let usage = vec![
            Usage {
                step: "author".into(),
                attempt: 1,
                model: "claude-opus-5-5".into(),
                turns: 40,
                input_tokens: 1000,
                output_tokens: 200,
                cache_tokens: 5000,
                cost_usd: 1.5,
                subtype: "success".into(),
            },
            Usage {
                step: "review".into(),
                attempt: 1,
                model: "claude-opus-5-5".into(),
                turns: 10,
                input_tokens: 500,
                output_tokens: 100,
                cache_tokens: 0,
                cost_usd: 0.25,
                subtype: "error_max_budget_usd".into(),
            },
        ];
        let body = render(&Inputs {
            challenge: "toy",
            title: None,
            week: None,
            branch: None,
            issue: Some(12),
            outcome: None,
            gate: Some(g),
            review: Some(review),
            usage,
        });
        assert!(body.contains("Closes #12."));
        assert!(body.contains("| review | ❌ fail | lowest score 2, 3 issues, 1 blockers |"));
        assert!(
            body.contains("| author 1 | claude-opus-5-5 | 40 | 1000 | 200 | 5000 | 1.50 | done |")
        );
        assert!(body.contains("| **total** | | 50 | 1500 | 300 | 5000 | 1.75 | |"));
        assert!(body.contains("spending cap |"));
        assert!(body.contains("**The spending cap was reached.**"));
    }

    #[test]
    fn sanitized_gate_reports_carry_problem_counts() {
        let g = serde_json::json!({"passed": false, "gates": [
            {"gate": "lint", "status": "fail", "summary": "2 errors, 0 warnings at ready", "problems": 2}
        ]});
        let body = render(&Inputs {
            challenge: "toy",
            title: None,
            week: None,
            branch: None,
            issue: None,
            outcome: None,
            gate: Some(g),
            review: None,
            usage: vec![],
        });
        assert!(
            body.contains("| lint | ❌ fail | 2 errors, 0 warnings at ready (2 problems) |"),
            "{body}"
        );

        // A summary that already counts its problems isn't counted twice.
        let g = serde_json::json!({"passed": false, "gates": [
            {"gate": "scope", "status": "fail", "summary": "0 challenges, 1 changed file, 2 problems", "problems": 2}
        ]});
        let body = render(&Inputs {
            challenge: "toy",
            title: None,
            week: None,
            branch: None,
            issue: None,
            outcome: None,
            gate: Some(g),
            review: None,
            usage: vec![],
        });
        assert!(
            body.contains("| scope | ❌ fail | 0 challenges, 1 changed file, 2 problems |"),
            "{body}"
        );
    }

    #[test]
    fn cells_stay_on_one_line() {
        assert_eq!(cell("a|b\nsecond line"), "a/b");
        assert_eq!(cell(&"x".repeat(300)).len(), 120);
    }
}
