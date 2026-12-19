//! One failing fixture per lint rule: a complete, clean toy challenge is
//! mutated so that exactly the rule under test fires.
//!
//! The toy challenge ("toy-kv") is neutral fixture content, not curriculum.

use std::fs;
use std::path::{Path, PathBuf};

use handforge_content::lint::{LintOptions, RULES, Severity, lint_track_dir};

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/clean-track");
const TOPICS: &str = include_str!("fixtures/clean-track/topics.toml");
const PLANNED_TWO: &str = include_str!("fixtures/clean-track/challenges/toy-two/challenge.toml");

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let target = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &target);
        } else {
            fs::copy(e.path(), target).unwrap();
        }
    }
}

struct Fixture {
    _tmp: tempfile::TempDir,
    root: PathBuf,
}

impl Fixture {
    fn new() -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        copy_dir(Path::new(FIXTURE), &root);
        Fixture { _tmp: tmp, root }
    }

    fn write(&self, rel: &str, text: &str) {
        let p = self.root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn edit(&self, rel: &str, from: &str, to: &str) {
        let p = self.root.join(rel);
        let s = fs::read_to_string(&p).unwrap();
        assert!(s.contains(from), "fixture {rel} does not contain {from:?}");
        fs::write(p, s.replacen(from, to, 1)).unwrap();
    }

    fn remove(&self, rel: &str) {
        let p = self.root.join(rel);
        if p.is_dir() {
            fs::remove_dir_all(p).unwrap();
        } else {
            fs::remove_file(p).unwrap();
        }
    }

    fn lint(&self) -> Vec<(String, Severity, String, Option<usize>, String)> {
        let r = lint_track_dir(&self.root, &LintOptions::default());
        r.findings
            .iter()
            .map(|f| {
                (
                    f.rule.to_string(),
                    f.severity,
                    f.path
                        .strip_prefix(&self.root)
                        .unwrap_or(&f.path)
                        .display()
                        .to_string(),
                    f.line,
                    f.message.clone(),
                )
            })
            .collect()
    }
}

const BRIEF_PATH: &str = "challenges/toy-kv/brief.md";
const GUIDE_PATH: &str = "challenges/toy-kv/guide.md";
const MANIFEST_PATH: &str = "challenges/toy-kv/challenge.toml";

#[test]
fn clean_fixture_has_no_findings() {
    // Scenario: Clean track.
    let f = Fixture::new();
    let findings = f.lint();
    assert!(findings.is_empty(), "{findings:#?}");
}

type Mutation = fn(&Fixture);

/// `(rule, expected severity, mutation)`: one failing fixture per rule id.
fn cases() -> Vec<(&'static str, Severity, Mutation)> {
    use Severity::*;
    vec![
        ("track/missing", Error, |f| f.remove("track.toml")),
        ("track/missing-challenge", Error, |f| {
            f.edit(
                "track.toml",
                "\"toy-two\"]",
                "\"toy-two\", \"dns-resolver\"]",
            )
        }),
        ("track/unreachable-challenge", Warning, |f| {
            f.write(
                "challenges/extra/challenge.toml",
                &PLANNED_TWO.replace("toy-two", "extra"),
            )
        }),
        ("track/duplicate-entry", Error, |f| {
            f.edit("track.toml", "\"toy-two\"]", "\"toy-two\", \"toy-kv\"]")
        }),
        ("track/first-difficulty", Error, |f| {
            f.edit(MANIFEST_PATH, "difficulty = 1", "difficulty = 2")
        }),
        ("track/difficulty-jump", Error, |f| {
            f.edit(
                "challenges/toy-two/challenge.toml",
                "difficulty = 2",
                "difficulty = 3",
            )
        }),
        ("track/unknown-prerequisite", Error, |f| {
            f.edit(
                MANIFEST_PATH,
                "prerequisites = []",
                "prerequisites = [\"nope\"]",
            )
        }),
        ("track/prerequisite-order", Error, |f| {
            f.edit(
                MANIFEST_PATH,
                "prerequisites = []",
                "prerequisites = [\"toy-two\"]",
            )
        }),
        ("track/arc-not-consecutive", Error, |f| {
            f.edit(
                MANIFEST_PATH,
                "prerequisites = []",
                "prerequisites = []\narc = { id = \"x\", part = 1 }",
            );
            f.write(
                "challenges/toy-three/challenge.toml",
                &PLANNED_TWO
                    .replace("toy-two", "toy-three")
                    .replace("summary", "arc = { id = \"x\", part = 2 }\nsummary"),
            );
            f.edit("track.toml", "\"toy-two\"]", "\"toy-two\", \"toy-three\"]");
        }),
        ("track/arc-part-sequence", Error, |f| {
            f.edit(
                MANIFEST_PATH,
                "prerequisites = []",
                "prerequisites = []\narc = { id = \"x\", part = 2 }",
            );
            f.edit(
                "challenges/toy-two/challenge.toml",
                "summary",
                "arc = { id = \"x\", part = 1 }\nsummary",
            );
        }),
        ("track/frontend-share", Error, |f| {
            f.edit(
                "challenges/toy-two/challenge.toml",
                "kind = \"systems\"",
                "kind = \"frontend\"",
            )
        }),
        ("topics/missing", Error, |f| {
            f.write("topics.toml", "schema = [")
        }),
        ("topics/duplicate", Error, |f| {
            f.write("topics.toml", &format!("{TOPICS}\n[[topic]]\nid = \"networking/tcp\"\nname = \"Again\"\nskill_area = \"system-design\"\n"))
        }),
        ("topics/invalid-id", Error, |f| {
            f.write("topics.toml", &format!("{TOPICS}\n[[topic]]\nid = \"Bad\"\nname = \"Bad\"\nskill_area = \"system-design\"\n"))
        }),
        ("manifest/invalid", Error, |f| {
            f.edit(
                MANIFEST_PATH,
                "kind = \"systems\"",
                "kind = \"systems\"\ncolour = \"red\"",
            )
        }),
        ("manifest/schema", Error, |f| {
            f.edit(MANIFEST_PATH, "schema = 1", "schema = 9")
        }),
        ("manifest/invalid-id", Error, |f| {
            f.edit(MANIFEST_PATH, "id = \"toy-kv\"", "id = \"Toy_KV\"");
            f.edit("track.toml", "\"toy-kv\"", "\"Toy_KV\"");
        }),
        ("manifest/id-mismatch", Error, |f| {
            f.edit(MANIFEST_PATH, "id = \"toy-kv\"", "id = \"toy-kv2\"");
            f.edit("track.toml", "\"toy-kv\"", "\"toy-kv2\"");
        }),
        ("manifest/duplicate-id", Error, |f| {
            f.write("challenges/zz-copy/challenge.toml", PLANNED_TWO)
        }),
        ("manifest/difficulty-range", Error, |f| {
            f.edit(MANIFEST_PATH, "difficulty = 1", "difficulty = 7")
        }),
        ("manifest/unknown-topic", Error, |f| {
            f.edit(
                MANIFEST_PATH,
                "topics = [\"storage/hash-table\", ",
                "topics = [\"storage/hash-table\", \"storage/nope\", ",
            )
        }),
        ("manifest/no-skill-area", Error, |f| {
            f.edit(
                MANIFEST_PATH,
                "skill_areas = [\"algorithms-and-data-structures\"]",
                "skill_areas = []",
            )
        }),
        ("manifest/unknown-harness", Error, |f| {
            f.edit(
                MANIFEST_PATH,
                "harness = [\"cli\"]",
                "harness = [\"quantum\"]",
            )
        }),
        ("manifest/arc-part", Error, |f| {
            f.edit(
                MANIFEST_PATH,
                "prerequisites = []",
                "prerequisites = []\narc = { id = \"x\", part = 0 }",
            )
        }),
        ("manifest/missing-real-world-system", Error, |f| {
            f.edit(MANIFEST_PATH, "real_world_system = \"memcached\"\n", "")
        }),
        ("manifest/missing-hours", Error, |f| {
            f.edit(MANIFEST_PATH, "hours = { core = 6, stretch = 3 }\n", "")
        }),
        ("manifest/no-language", Error, |f| {
            f.edit(MANIFEST_PATH, "[languages.rust]\nbuild = \"cargo build --release --quiet\"\nrun = \"target/release/{bin}\"\ndeps = { policy = \"std-only\", reason = \"Build the table yourself.\" }\n", "");
            f.remove("challenges/toy-kv/starters");
        }),
        ("manifest/unknown-language", Error, |f| {
            f.edit(MANIFEST_PATH, "[[milestones]]", "[languages.go]\nbuild = \"go build\"\nrun = \"./x\"\ndeps = { policy = \"std-only\", reason = \"r\" }\n\n[[milestones]]")
        }),
        ("manifest/missing-dependency-policy", Error, |f| {
            f.edit(
                MANIFEST_PATH,
                "deps = { policy = \"std-only\", reason = \"Build the table yourself.\" }\n",
                "",
            )
        }),
        ("manifest/missing-oracle", Error, |f| {
            f.edit(MANIFEST_PATH, "oracle = { kind = \"reference\" }\n", "")
        }),
        ("manifest/no-milestones", Error, |f| {
            let s = fs::read_to_string(f.root.join(MANIFEST_PATH)).unwrap();
            let cut = s.find("[[milestones]]").unwrap();
            f.write(MANIFEST_PATH, &s[..cut]);
        }),
        ("manifest/no-core-milestone", Error, |f| {
            f.edit(MANIFEST_PATH, "core = true", "core = false")
        }),
        ("manifest/stretch-before-core", Error, |f| {
            f.edit(MANIFEST_PATH, "core = true", "core = false");
            f.edit(
                MANIFEST_PATH,
                "title = \"Go faster\"\ncore = false",
                "title = \"Go faster\"\ncore = true",
            );
        }),
        ("manifest/duplicate-milestone", Error, |f| {
            f.edit(MANIFEST_PATH, "id = \"m2\"", "id = \"m1\"")
        }),
        ("manifest/missing-check-file", Error, |f| {
            f.remove("challenges/toy-kv/checks/m2.toml")
        }),
        ("manifest/missing-bench-file", Error, |f| {
            f.edit(
                MANIFEST_PATH,
                "harness = [\"cli\"]",
                "harness = [\"cli\"]\nbench = \"bench.toml\"",
            )
        }),
        ("checks/invalid", Error, |f| {
            f.write(
                "challenges/toy-kv/checks/m2.toml",
                "[[case]]\nid = \"a\"\nargz = [\"typo\"]\n",
            )
        }),
        ("layout/missing-file", Error, |f| {
            f.remove("challenges/toy-kv/review.md")
        }),
        ("brief/missing-section", Error, |f| {
            f.edit(BRIEF_PATH, "## Constraints\n\nStd only.\n", "")
        }),
        ("brief/section-order", Error, |f| {
            f.edit(BRIEF_PATH, "## Requirements\n\n1. Store values.\n\n", "");
            f.edit(
                BRIEF_PATH,
                "## Milestones",
                "## Requirements\n\n1. Store values.\n\n## Milestones",
            );
        }),
        ("brief/production-examples", Error, |f| {
            f.edit(
                BRIEF_PATH,
                "- **Globex** stores feature flags. [Globex docs](https://example.com/globex)\n",
                "",
            )
        }),
        ("brief/production-source", Error, |f| {
            f.edit(BRIEF_PATH, " [Globex docs](https://example.com/globex)", "")
        }),
        ("brief/topic-missing", Error, |f| {
            f.edit(
                BRIEF_PATH,
                "- **TCP sockets** (`networking/tcp`): how clients connect.\n",
                "",
            )
        }),
        ("brief/topic-extra", Error, |f| {
            f.edit(
                BRIEF_PATH,
                "how clients connect.",
                "how clients connect.\n- **Extra** (`storage/b-tree`): not declared.",
            )
        }),
        ("brief/examples-count", Error, |f| {
            f.edit(BRIEF_PATH, "### Example 2: Get", "#### Get")
        }),
        ("brief/example-code-block", Error, |f| {
            f.edit(
                BRIEF_PATH,
                "```console\n$ toy-kv get a\n1\n```\n",
                "Just prose.\n",
            )
        }),
        ("brief/interview-subsections", Error, |f| {
            f.edit(
                BRIEF_PATH,
                "### System design\n\n- How would you shard it?\n\n",
                "",
            )
        }),
        ("brief/interview-questions", Error, |f| {
            f.edit(BRIEF_PATH, "- What load factor would you pick?\n", "")
        }),
        ("brief/architecture-figure", Error, |f| {
            f.edit(
                BRIEF_PATH,
                "![Architecture](diagrams/arch.svg)",
                "Words only.",
            )
        }),
        ("guide/missing-milestone", Error, |f| {
            f.edit(
                GUIDE_PATH,
                "## Milestone 2: Go faster",
                "## Later: Go faster",
            )
        }),
        ("guide/milestone-order", Error, |f| {
            f.edit(
                GUIDE_PATH,
                "## Milestone 1: Store and fetch",
                "## Milestone 3: Store and fetch",
            );
        }),
        ("guide/missing-subsection", Error, |f| {
            f.edit(GUIDE_PATH, "### Pitfalls\n\n- Collisions.\n", "")
        }),
        ("guide/verify-command", Error, |f| {
            f.edit(
                GUIDE_PATH,
                "Run `handforge check --milestone m2`.",
                "Run the tests.",
            )
        }),
        ("guide/milestone-figure", Error, |f| {
            f.edit(
                GUIDE_PATH,
                "Figure: Slots\n\n```text\n[ a | - | b ]\n```\n",
                "Words.\n",
            )
        }),
        ("figure/broken-reference", Error, |f| {
            f.edit(BRIEF_PATH, "diagrams/arch.svg", "diagrams/ring.svg")
        }),
        ("diagram/missing-render", Error, |f| {
            f.write("challenges/toy-kv/diagrams/flow.mmd", "flowchart LR\n")
        }),
        ("code/implementation", Error, |f| {
            f.edit(
                GUIDE_PATH,
                "{ todo!() }",
                "{ Store { slots: vec![None; capacity] } }",
            )
        }),
        ("code/unparseable", Error, |f| {
            f.edit(GUIDE_PATH, "pub struct Store {", "pub struct Store {{{")
        }),
        ("code/unsupported-language", Error, |f| {
            f.edit(GUIDE_PATH, "```rust", "```python")
        }),
        ("code/missing-language", Error, |f| {
            f.edit(GUIDE_PATH, "```rust", "```")
        }),
        ("hints/missing", Error, |f| {
            f.remove("challenges/toy-kv/hints/m1-1.md");
            f.remove("challenges/toy-kv/hints/m1-2.md");
        }),
        ("hints/too-many", Error, |f| {
            for n in 3..=4 {
                f.write(
                    &format!("challenges/toy-kv/hints/m1-{n}.md"),
                    "# Hint\n\nMore.\n",
                );
            }
        }),
        ("hints/unknown-milestone", Error, |f| {
            f.write("challenges/toy-kv/hints/m9-1.md", "# Hint\n\nX.\n")
        }),
        ("hints/numbering", Error, |f| {
            f.remove("challenges/toy-kv/hints/m1-2.md");
            f.write("challenges/toy-kv/hints/m1-3.md", "# Hint\n\nX.\n");
        }),
        ("review/too-few-questions", Error, |f| {
            f.write("challenges/toy-kv/review.md", "# Review\n\n### Q1: A?\n\n**Answer:** a.\n\n### Q2: B?\n\n**Answer:** b.\n\n### Q3: C?\n\n**Answer:** c.\n")
        }),
        ("review/missing-answer", Error, |f| {
            f.edit(
                "challenges/toy-kv/review.md",
                "**Answer:** Answer 3.",
                "No answer.",
            )
        }),
    ]
}

#[test]
fn one_failing_fixture_per_rule() {
    let cases = cases();
    for rule in RULES {
        assert!(
            cases.iter().any(|(id, _, _)| *id == rule.id),
            "no fixture for rule {}",
            rule.id
        );
    }
    for (rule, severity, mutate) in cases {
        let f = Fixture::new();
        mutate(&f);
        let findings = f.lint();
        let hit = findings.iter().find(|x| x.0 == rule);
        assert!(
            hit.is_some(),
            "rule {rule} did not fire; findings: {findings:#?}"
        );
        assert_eq!(
            hit.unwrap().1,
            severity,
            "rule {rule} severity; findings: {findings:#?}"
        );
    }
}

// ---- Scenarios from specs/challenge-format/spec.md -------------------------

fn has(
    findings: &[(String, Severity, String, Option<usize>, String)],
    rule: &str,
    needle: &str,
) -> bool {
    findings
        .iter()
        .any(|f| f.0 == rule && (f.4.contains(needle) || f.2.contains(needle)))
}

#[test]
fn ready_challenge_missing_its_guide() {
    let f = Fixture::new();
    f.remove(GUIDE_PATH);
    let r = lint_track_dir(&f.root, &LintOptions::default());
    assert!(r.findings.iter().any(|x| x.rule == "layout/missing-file"
        && x.message.contains("toy-kv")
        && x.message.contains("guide.md")));
    assert!(r.errors() > 0);
}

#[test]
fn planned_challenge_with_only_a_manifest() {
    let f = Fixture::new();
    let findings = f.lint();
    assert!(!findings.iter().any(|x| x.2.contains("toy-two")));
}

#[test]
fn difficulty_out_of_range_names_the_file() {
    let f = Fixture::new();
    f.edit(MANIFEST_PATH, "difficulty = 1", "difficulty = 7");
    let findings = f.lint();
    let d = findings
        .iter()
        .find(|x| x.0 == "manifest/difficulty-range")
        .unwrap();
    assert!(d.4.contains("between 1 and 5"));
    assert!(d.4.contains("challenge.toml"));
    assert_eq!(d.3, Some(5));
}

#[test]
fn unknown_topic_names_id_and_path() {
    let f = Fixture::new();
    f.edit(MANIFEST_PATH, "\"networking/tcp\"]", "\"networking/udp\"]");
    let findings = f.lint();
    assert!(has(&findings, "manifest/unknown-topic", "networking/udp"));
    assert!(has(&findings, "manifest/unknown-topic", "challenge.toml"));
}

#[test]
fn duplicate_challenge_id_lists_both_paths() {
    let f = Fixture::new();
    f.write("challenges/zz-copy/challenge.toml", PLANNED_TWO);
    let findings = f.lint();
    let d = findings
        .iter()
        .find(|x| x.0 == "manifest/duplicate-id")
        .unwrap();
    assert!(
        d.4.contains("toy-two/challenge.toml") && d.4.contains("zz-copy/challenge.toml"),
        "{}",
        d.4
    );
}

#[test]
fn missing_check_file_names_milestone() {
    let f = Fixture::new();
    f.remove("challenges/toy-kv/checks/m2.toml");
    assert!(has(&f.lint(), "manifest/missing-check-file", "`m2`"));
}

#[test]
fn sections_out_of_order_names_both() {
    let f = Fixture::new();
    f.edit(BRIEF_PATH, "## Requirements\n\n1. Store values.\n\n", "");
    f.edit(
        BRIEF_PATH,
        "## Milestones",
        "## Requirements\n\n1. Store values.\n\n## Milestones",
    );
    let findings = f.lint();
    let d = findings
        .iter()
        .find(|x| x.0 == "brief/section-order")
        .unwrap();
    assert!(
        d.4.contains("Requirements") && d.4.contains("Examples"),
        "{}",
        d.4
    );
}

#[test]
fn production_example_without_source_names_example() {
    let f = Fixture::new();
    f.edit(BRIEF_PATH, " [Globex docs](https://example.com/globex)", "");
    let findings = f.lint();
    let d = findings
        .iter()
        .find(|x| x.0 == "brief/production-source")
        .unwrap();
    assert!(d.4.contains("Globex"));
    assert!(d.3.is_some());
}

#[test]
fn topic_mismatch_has_section_line() {
    let f = Fixture::new();
    f.edit(
        BRIEF_PATH,
        "- **TCP sockets** (`networking/tcp`): how clients connect.\n",
        "",
    );
    let findings = f.lint();
    let d = findings
        .iter()
        .find(|x| x.0 == "brief/topic-missing")
        .unwrap();
    assert!(d.4.contains("networking/tcp"));
    assert_eq!(d.3, Some(15));
}

#[test]
fn missing_pitfalls_names_milestone() {
    let f = Fixture::new();
    f.edit(
        GUIDE_PATH,
        "### Pitfalls\n\n- Premature optimization.\n",
        "",
    );
    assert!(has(&f.lint(), "guide/missing-subsection", "`m2`"));
}

#[test]
fn broken_image_has_line() {
    let f = Fixture::new();
    f.edit(BRIEF_PATH, "diagrams/arch.svg", "diagrams/ring.svg");
    let findings = f.lint();
    let d = findings
        .iter()
        .find(|x| x.0 == "figure/broken-reference")
        .unwrap();
    assert!(d.4.contains("diagrams/ring.svg"));
    assert_eq!(d.3, Some(13));
}

#[test]
fn source_without_render_suggests_command() {
    let f = Fixture::new();
    f.write("challenges/toy-kv/diagrams/flow.mmd", "flowchart LR\n");
    assert!(has(
        &f.lint(),
        "diagram/missing-render",
        "handforge author diagrams"
    ));
}

#[test]
fn implemented_function_reports_file_line_and_name() {
    let f = Fixture::new();
    f.edit(
        GUIDE_PATH,
        "{ todo!() }",
        "{ Store { slots: vec![None; capacity] } }",
    );
    let findings = f.lint();
    let d = findings
        .iter()
        .find(|x| x.0 == "code/implementation")
        .unwrap();
    assert_eq!(d.2, GUIDE_PATH);
    assert_eq!(d.3, Some(6));
    assert!(d.4.contains("`new`"));
}

#[test]
fn starter_with_implementation_rejected() {
    let f = Fixture::new();
    f.write(
        "challenges/toy-kv/starters/rust/src/main.rs",
        "fn main() {\n    println!(\"hi\");\n}\n",
    );
    assert!(has(&f.lint(), "code/implementation", "`main`"));
}

#[test]
fn hint_with_solution_code_rejected() {
    let f = Fixture::new();
    f.write(
        "challenges/toy-kv/hints/m1-2.md",
        "# Hint\n\n```rust\nfn hash(s: &str) -> u64 { s.len() as u64 }\n```\n",
    );
    assert!(has(&f.lint(), "code/implementation", "`hash`"));
}

#[test]
fn draft_with_missing_sections_is_warning_only() {
    // Scenario: Draft with missing sections.
    let f = Fixture::new();
    f.edit(MANIFEST_PATH, "status = \"ready\"", "status = \"draft\"");
    f.edit(BRIEF_PATH, "## Interview angle", "## Interviews");
    let r = lint_track_dir(&f.root, &LintOptions::default());
    assert_eq!(r.errors(), 0, "{:#?}", r.findings);
    assert!(
        r.findings
            .iter()
            .any(|x| x.rule == "brief/missing-section" && x.severity == Severity::Warning)
    );
}

#[test]
fn draft_with_solution_code_is_an_error() {
    // Scenario: Draft with solution code.
    let f = Fixture::new();
    f.edit(MANIFEST_PATH, "status = \"ready\"", "status = \"draft\"");
    f.edit(GUIDE_PATH, "{ todo!() }", "{ Store { slots: Vec::new() } }");
    let r = lint_track_dir(&f.root, &LintOptions::default());
    assert!(
        r.findings
            .iter()
            .any(|x| x.rule == "code/implementation" && x.severity == Severity::Error)
    );
    assert!(r.errors() > 0);
}

#[test]
fn as_ready_upgrades_drafts() {
    let f = Fixture::new();
    f.edit(MANIFEST_PATH, "status = \"ready\"", "status = \"draft\"");
    f.edit(BRIEF_PATH, "## Interview angle", "## Interviews");
    let r = lint_track_dir(
        &f.root,
        &LintOptions {
            as_ready: true,
            only: Some(vec!["toy-kv".into()]),
        },
    );
    assert!(r.errors() > 0);
    assert_eq!(r.checked, ["toy-kv"]);
}

#[test]
fn json_findings_have_required_fields() {
    // Scenario: JSON findings.
    let f = Fixture::new();
    f.edit(MANIFEST_PATH, "difficulty = 1", "difficulty = 7");
    let r = lint_track_dir(&f.root, &LintOptions::default());
    let v = r.to_json(&f.root);
    let arr = v.as_array().unwrap();
    assert!(!arr.is_empty());
    for x in arr {
        for k in ["rule", "severity", "path", "line", "message"] {
            assert!(x.get(k).is_some(), "missing {k} in {x}");
        }
    }
}
