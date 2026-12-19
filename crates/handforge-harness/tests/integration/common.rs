//! Shared helpers: build the toy fixture programs once, write throwaway
//! challenge content, run checks.

#![allow(dead_code)]

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use handforge_core::model::ChallengeManifest;
use handforge_harness::{CaseResult, ChallengeTarget, CheckReport, CheckRequest, run_checks};

/// The workspace `target/` directory.
pub fn workspace_target() -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"))
}

/// Builds `tests/fixtures` once per test binary (cargo makes concurrent
/// builds from other test binaries wait on the target-dir lock) and returns
/// the directory with the toy binaries.
pub fn toys() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/Cargo.toml");
        let target = workspace_target().join("harness-fixtures");
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let out = Command::new(cargo)
            .args(["build", "--quiet", "--manifest-path"])
            .arg(&manifest)
            .arg("--target-dir")
            .arg(&target)
            .env_remove("CARGO_TARGET_DIR")
            .output()
            .expect("run cargo build for the toy fixtures");
        assert!(
            out.status.success(),
            "building the toy fixtures failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        std::fs::canonicalize(target.join("debug")).unwrap()
    })
}

/// A throwaway challenge content directory.
pub struct Content {
    pub dir: tempfile::TempDir,
}

impl Content {
    pub fn new() -> Self {
        Content {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    /// Writes `checks/<milestone>.toml`.
    pub fn check(&self, milestone: &str, toml: &str) -> &Self {
        self.file(&format!("checks/{milestone}.toml"), toml.as_bytes())
    }

    /// Writes `fixtures/<rel>`.
    pub fn fixture(&self, rel: &str, contents: &[u8]) -> &Self {
        self.file(&format!("fixtures/{rel}"), contents)
    }

    pub fn file(&self, rel: &str, contents: &[u8]) -> &Self {
        let p = self.path().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, contents).unwrap();
        self
    }
}

/// A manifest whose rust language runs the toy `bin` (build is a no-op).
/// `milestones` are `(id, core)`, each with `checks/<id>.toml`.
pub fn manifest(id: &str, bin: &str, milestones: &[(&str, bool)]) -> ChallengeManifest {
    manifest_with(
        id,
        &format!("{}/{{bin}}", toys().display()),
        bin,
        "true",
        milestones,
        "",
    )
}

pub fn manifest_with(
    id: &str,
    run: &str,
    bin: &str,
    build: &str,
    milestones: &[(&str, bool)],
    extra: &str,
) -> ChallengeManifest {
    let mut text = format!(
        "schema = 1\nid = \"{id}\"\ntitle = \"Toy\"\nstatus = \"ready\"\ndifficulty = 1\nkind = \"systems\"\n{extra}\n\n[languages.rust]\nbuild = {build:?}\nrun = {run:?}\nbin = {bin:?}\n"
    );
    for (i, (m, core)) in milestones.iter().enumerate() {
        text.push_str(&format!(
            "\n[[milestones]]\nid = \"{m}\"\ntitle = \"Milestone {}\"\ncore = {core}\nchecks = \"checks/{m}.toml\"\n",
            i + 1
        ));
    }
    toml::from_str(&text).unwrap_or_else(|e| panic!("{e}\n{text}"))
}

/// Runs `milestones` of a toy challenge whose content is `content`.
pub fn check(content: &Content, bin: &str, milestones: &[&str]) -> CheckReport {
    let ms: Vec<(&str, bool)> = milestones.iter().map(|m| (*m, true)).collect();
    let target = ChallengeTarget::new(
        content.path(),
        manifest("toy", bin, &ms),
        milestones.iter().map(|s| s.to_string()).collect(),
    );
    let req = CheckRequest::new(content.path(), target, "rust");
    run_checks(&req, &mut std::io::sink()).unwrap()
}

/// Runs a single check file as milestone `m1` and returns its cases.
pub fn cases(bin: &str, toml: &str) -> Vec<CaseResult> {
    let c = Content::new();
    c.check("m1", toml);
    cases_in(&c, bin)
}

pub fn cases_in(content: &Content, bin: &str) -> Vec<CaseResult> {
    let report = check(content, bin, &["m1"]);
    assert!(report.build.as_ref().unwrap().ok(), "{:?}", report.build);
    report.milestones.into_iter().next().unwrap().cases
}

/// Finds a case by id.
pub fn case<'a>(cases: &'a [CaseResult], id: &str) -> &'a CaseResult {
    cases
        .iter()
        .find(|c| c.id == id)
        .unwrap_or_else(|| panic!("no case {id}"))
}

/// Asserts a case passed, printing its failure otherwise.
pub fn assert_pass(cases: &[CaseResult], id: &str) {
    let c = case(cases, id);
    assert!(c.passed(), "case {id} failed: {:#?}", c.failure);
}

/// Whether a process is alive (zombies count as dead).
#[cfg(target_os = "linux")]
pub fn alive(pid: u32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => {
            let state = stat
                .rsplit_once(") ")
                .and_then(|(_, rest)| rest.chars().next());
            !matches!(state, Some('Z') | Some('X'))
        }
        Err(_) => false,
    }
}

/// Whether a process is alive (zombies count as dead).
#[cfg(not(target_os = "linux"))]
pub fn alive(pid: u32) -> bool {
    let out = Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .expect("run ps");
    let stat = String::from_utf8_lossy(&out.stdout);
    let stat = stat.trim();
    !stat.is_empty() && !stat.starts_with('Z')
}

/// Waits up to 3 s for a process to die.
pub fn wait_dead(pid: u32) -> bool {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if !alive(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    !alive(pid)
}

/// Whether nothing listens on the port any more.
pub fn port_free(port: u16) -> bool {
    TcpListener::bind(("127.0.0.1", port)).is_ok()
}

/// Lines of a pidfile written by the toys (`<pid> <port> <cwd>`, `child <pid>`, `upstream <addr>`).
pub fn pidfile_lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(String::from)
        .collect()
}

/// Zeroes timings (and other run-dependent numbers) for snapshots.
pub fn stable(mut report: CheckReport) -> CheckReport {
    report.duration_ms = 0;
    if let Some(b) = report.build.as_mut() {
        b.duration_ms = 0;
    }
    for m in &mut report.milestones {
        m.duration_ms = 0;
        for c in &mut m.cases {
            c.duration_ms = 0;
        }
    }
    report
}
