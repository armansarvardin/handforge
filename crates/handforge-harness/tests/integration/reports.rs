//! Failure reports (task 7.7): snapshots of the wrong-status and JSON-output scenarios.

use crate::common::{Content, check, stable};

/// Spec: Failure feedback — wrong status code. The report shows the request
/// sent, the expected 404, the actual 500, what the case verifies and the
/// guide section.
#[test]
fn wrong_status_code_report() {
    let c = Content::new();
    c.fixture("www/index.html", b"<h1>hi</h1>\n");
    c.check(
        "m1",
        r#"
[server]
args = ["--port", "{port}", "--root", "{fixtures}/www", "--broken-404"]

[[case]]
id = "missing-file-404"
explains = "A request for a file that does not exist gets 404 Not Found."
guide = "guide.md#milestone-2-status-codes"
steps = [
  { connect = "c1" },
  { send = { conn = "c1", data = "GET /missing.txt HTTP/1.1\r\nHost: localhost\r\n\r\n" } },
  { expect_http = { conn = "c1", status = 404 } },
]
"#,
    );
    let report = stable(check(&c, "toy-http", &["m1"]));
    let case = &report.milestones[0].cases[0];
    let f = case.failure.as_ref().unwrap();
    assert_eq!(
        f.message,
        "HTTP status: expected 404, got 500 Internal Server Error"
    );
    assert!(
        f.request
            .as_ref()
            .unwrap()
            .starts_with("GET /missing.txt HTTP/1.1")
    );
    let mut text = report.text();
    text = text.replace(&crate::common::toys().display().to_string(), "<toys>");
    insta::assert_snapshot!("wrong_status_text", text);
    let mut json: serde_json::Value = serde_json::from_str(&report.to_json()).unwrap();
    let case_json = json["milestones"][0]["cases"][0].take();
    let mut case_text = serde_json::to_string_pretty(&case_json).unwrap();
    case_text = case_text.replace(&crate::common::toys().display().to_string(), "<toys>");
    insta::assert_snapshot!("wrong_status_case_json", case_text);
}

/// Spec: Machine-readable results — JSON check output. Each case is listed
/// with `status` pass or fail, and the run does not pass (non-zero exit).
#[test]
fn json_check_output_lists_every_case() {
    let c = Content::new();
    c.check(
        "m1",
        r#"
[[case]]
id = "echoes"
explains = "Arguments are printed back."
args = ["echo-args", "hi"]
expect = { stdout = { exact = "hi\n" } }

[[case]]
id = "pretty-json"
explains = "The output is the same JSON document."
guide = "guide.md#milestone-1-printing"
args = ["wrong"]
expect = { stdout = { json = '{"a":1}' }, exit = 0 }
"#,
    );
    let report = stable(check(&c, "toy-cli", &["m1"]));
    assert!(
        !report.passed(),
        "one case fails, so the CLI must exit non-zero"
    );
    let json: serde_json::Value = serde_json::from_str(&report.to_json()).unwrap();
    let statuses: Vec<(&str, &str)> = json["milestones"][0]["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["id"].as_str().unwrap(), c["status"].as_str().unwrap()))
        .collect();
    assert_eq!(statuses, vec![("echoes", "pass"), ("pretty-json", "fail")]);
    assert_eq!(json["status"], "fail");
    let text = serde_json::to_string_pretty(&json["milestones"])
        .unwrap()
        .replace(&crate::common::toys().display().to_string(), "<toys>");
    insta::assert_snapshot!("json_output_milestones", text);
}
