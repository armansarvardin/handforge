//! The CLI executor (task 7.3).

use std::time::{Duration, Instant};

use handforge_harness::{ChallengeTarget, CheckRequest, FailureKind, run_checks};

use crate::common::{Content, assert_pass, case, cases, cases_in, manifest_with, toys};

/// Spec: Expectation matching — JSON-equivalent output.
#[test]
fn json_equivalent_output_passes() {
    let cs = cases(
        "toy-cli",
        r#"
[[case]]
id = "json-equivalent"
args = ["json"]
expect = { stdout = { json = '{"a":1,"b":[2,3]}' } }
"#,
    );
    assert_pass(&cs, "json-equivalent");
}

/// Spec: Expectation matching — case timeout.
#[test]
fn case_timeout_kills_the_program_and_names_the_limit() {
    let started = Instant::now();
    let cs = cases(
        "toy-cli",
        r#"
[[case]]
id = "slow"
args = ["sleep", "20000"]
timeout_ms = 300
"#,
    );
    let c = case(&cs, "slow");
    let f = c.failure.as_ref().expect("the case fails");
    assert_eq!(f.kind, FailureKind::Timeout);
    assert!(f.message.contains("300 ms"), "{}", f.message);
    assert!(f.message.contains("killed"), "{}", f.message);
    assert!(started.elapsed() < Duration::from_secs(5));
}

/// Spec: Black-box execution — CLI case in isolation.
#[test]
fn cli_case_in_isolation() {
    let c = Content::new();
    c.fixture("in.txt", b"from a fixture\n")
        .fixture("data/nested.txt", b"nested\n");
    c.check(
        "m1",
        r#"
[[case]]
id = "args"
args = ["echo-args", "a b", "c"]
expect = { stdout = { exact = "a b c\n" }, exit = 0 }

[[case]]
id = "stdin"
args = ["cat"]
stdin = "line 1\nline 2\n"
expect = { stdout = { exact = "line 1\nline 2\n" } }

[[case]]
id = "stdin-hex"
args = ["cat"]
stdin_hex = "00 ff 10"
expect = { stdout = { bytes = "00ff10" } }

[[case]]
id = "stdin-file"
args = ["cat"]
stdin_file = "in.txt"
expect = { stdout = { exact_file = "in.txt" } }

[[case]]
id = "input-files"
args = ["read", "copied/nested.txt"]
files = ["in.txt", { from = "data/nested.txt", to = "copied/nested.txt" }]
expect = { stdout = { exact = "nested\n" } }

[[case]]
id = "cwd-is-fresh-tmp"
args = ["pwd"]
expect = { stdout = { exact = "{tmp}\n" } }

[[case]]
id = "output-file"
args = ["write", "out.txt", "hello"]
expect = { stdout = { exact = "" }, files = { "out.txt" = { exact = "hello" } } }

[[case]]
id = "previous-case-left-nothing"
args = ["read", "out.txt"]
expect = { exit = "nonzero" }

[[case]]
id = "exit-code-and-stderr"
args = ["exit", "3"]
expect = { exit = 3, stderr = { regex = "exiting with 3" } }

[[case]]
id = "env"
args = ["env", "GREETING"]
env = { GREETING = "hi from {fixtures}" }
expect = { stdout = { regex = '^hi from /.*/fixtures\n$' } }
"#,
    );
    let cs = cases_in(&c, "toy-cli");
    for c in &cs {
        assert!(c.passed(), "case {} failed: {:#?}", c.id, c.failure);
    }
    assert_eq!(cs.len(), 10);
}

#[test]
fn matchers_against_a_real_program() {
    let cs = cases(
        "toy-cli",
        r#"
[[case]]
id = "lines-unordered"
args = ["lines"]
expect = { stdout = { lines = "a\nb\nc\n", unordered = true } }

[[case]]
id = "lines-ordered-fails"
args = ["lines"]
expect = { stdout = { lines = "a\nb\nc\n" } }

[[case]]
id = "bytes"
args = ["bytes"]
expect = { stdout = { bytes = "1f 8b 08 00" } }

[[case]]
id = "exit-any"
args = ["exit", "7"]
expect = { exit = "any" }
"#,
    );
    assert_pass(&cs, "lines-unordered");
    assert_pass(&cs, "bytes");
    assert_pass(&cs, "exit-any");
    let f = case(&cs, "lines-ordered-fails").failure.as_ref().unwrap();
    assert!(f.mismatches[0].diff.is_some());
}

/// A CLI that prints the wrong output: the report has what it verifies, the
/// input, the diff and the guide anchor.
#[test]
fn wrong_output_is_reported_with_context() {
    let cs = cases(
        "toy-cli",
        r#"
[[case]]
id = "greeting"
explains = "The program greets the user by name."
guide = "guide.md#milestone-1-greetings"
args = ["wrong"]
stdin = "Ada"
expect = { stdout = { exact = "hello, Ada\n" } }
"#,
    );
    let c = case(&cs, "greeting");
    assert!(!c.passed());
    let input = c.input.as_ref().unwrap();
    assert!(
        input.command.ends_with("toy-cli wrong"),
        "{}",
        input.command
    );
    assert_eq!(input.stdin.as_deref(), Some("\"Ada\""));
    let f = c.failure.as_ref().unwrap();
    assert_eq!(f.kind, FailureKind::Mismatch);
    assert_eq!(f.mismatches[0].subject, "stdout");
    assert_eq!(f.mismatches[0].actual, "this is not what you expected\n");
    assert_eq!(c.guide.as_deref(), Some("guide.md#milestone-1-greetings"));
}

#[test]
fn crash_reports_signal_or_code_and_stderr() {
    let cs = cases(
        "toy-cli",
        r#"
[[case]]
id = "panics"
args = ["panic"]
expect = { stdout = { exact = "fine\n" } }
"#,
    );
    let f = case(&cs, "panics").failure.as_ref().unwrap();
    assert_eq!(f.mismatches.len(), 2);
    assert_eq!(f.mismatches[1].subject, "exit code");
    assert_eq!(f.mismatches[1].actual, "101");
    assert!(f.stderr.as_ref().unwrap().contains("asked to panic"));
    assert!(f.notes.iter().any(|n| n.contains("printed nothing")));
}

#[test]
fn case_directories_are_removed() {
    let cs = cases(
        "toy-cli",
        r#"
[[case]]
id = "where"
args = ["pwd"]
expect = { stdout = { exact = "nowhere" } }
"#,
    );
    let f = case(&cs, "where").failure.as_ref().unwrap();
    let dir = f.mismatches[0].actual.trim().to_string();
    assert!(dir.contains("handforge-case-"), "{dir}");
    assert!(!std::path::Path::new(&dir).exists(), "{dir} should be gone");
}

/// Spec: Black-box execution — any implementation language. The same suite
/// passes against a different implementation in another language.
#[test]
fn same_suite_passes_for_another_language() {
    let c = Content::new();
    c.check(
        "m1",
        r#"
[[case]]
id = "echo"
args = ["echo-args", "x", "y"]
expect = { stdout = { exact = "x y\n" } }

[[case]]
id = "json"
args = ["json"]
expect = { stdout = { json = '{"a":1,"b":[2,3]}' } }
"#,
    );
    // A second implementation of the same CLI, as a JavaScript program when
    // node is available and a shell script otherwise.
    let has_node = std::process::Command::new("node")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    let (run, file, program) = if has_node {
        (
            "node {src}/main.js",
            "main.js",
            "const [mode, ...rest] = process.argv.slice(2);\nif (mode === 'echo-args') console.log(rest.join(' '));\nelse if (mode === 'json') console.log(JSON.stringify({ b: [2, 3], a: 1 }));\nelse process.exit(2);\n",
        )
    } else {
        (
            "sh {src}/main.sh",
            "main.sh",
            "mode=$1; shift\ncase $mode in\n  echo-args) echo \"$*\" ;;\n  json) echo '{\"b\":[2,3],\"a\":1}' ;;\n  *) exit 2 ;;\nesac\n",
        )
    };
    let src = tempfile::tempdir().unwrap();
    std::fs::write(src.path().join(file), program).unwrap();
    let extra = format!("\n[languages.typescript]\nbuild = \"true\"\nrun = {run:?}\n");
    let m = manifest_with(
        "toy",
        &format!("{}/{{bin}}", toys().display()),
        "toy-cli",
        "true",
        &[("m1", true)],
        "",
    );
    let mut m2 = m.clone();
    let ts: toml::Table = toml::from_str(&extra).unwrap();
    let spec: handforge_core::model::LanguageSpec =
        ts["languages"]["typescript"].clone().try_into().unwrap();
    m2.languages.insert("typescript".into(), spec);
    for (lang, dir) in [("rust", c.path()), ("typescript", src.path())] {
        let target = ChallengeTarget::new(c.path(), m2.clone(), vec!["m1".into()]);
        let report =
            run_checks(&CheckRequest::new(dir, target, lang), &mut std::io::sink()).unwrap();
        assert!(report.passed(), "{lang}: {}", report.text());
    }
}
