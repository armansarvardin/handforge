//! Test harness: an isolated HOME, git identity and content track, with
//! `HANDFORGE_NOW` pinned per command.
#![allow(dead_code)]

pub mod githttp;
pub mod http;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;

use assert_cmd::Command;

pub struct Env {
    _tmp: tempfile::TempDir,
    pub home: PathBuf,
    pub content: PathBuf,
    pub ws: PathBuf,
}

/// `(id, status, arc, languages)` of a fixture challenge.
type FixtureChallenge = (
    &'static str,
    &'static str,
    Option<(&'static str, u32)>,
    &'static [&'static str],
);

/// The fixture track, in order.
const CHALLENGES: &[FixtureChallenge] = &[
    ("alpha", "ready", None, &["rust"]),
    ("beta", "ready", None, &["rust"]),
    ("kv-proto", "ready", Some(("kv", 1)), &["rust"]),
    ("kv-persist", "ready", Some(("kv", 2)), &["rust"]),
    ("gamma", "ready", None, &["rust", "typescript"]),
    ("delta", "planned", None, &[]),
];

impl Env {
    pub fn new() -> Env {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let content = tmp.path().join("content");
        fs::create_dir_all(&home).unwrap();
        fs::write(
            home.join(".gitconfig"),
            "[user]\n\tname = Test Learner\n\temail = learner@example.com\n[init]\n\tdefaultBranch = main\n[commit]\n\tgpgsign = false\n",
        )
        .unwrap();
        write_track(&content);
        let ws = home.join("handforge");
        Env {
            _tmp: tmp,
            home,
            content,
            ws,
        }
    }

    /// A `handforge` command at time `now`, run in `cwd`.
    pub fn cmd_at(&self, now: &str, cwd: &Path) -> Command {
        let mut c = Command::cargo_bin("handforge").unwrap();
        self.isolate(&mut c, now, cwd);
        c
    }

    /// Whether `unshare --net --map-root-user` works here. Without it the
    /// offline tests are skipped, unless `HANDFORGE_REQUIRE_UNSHARE=1` (set
    /// in CI) makes that a failure.
    pub fn can_unshare() -> bool {
        let ok = StdCommand::new("unshare")
            .args(["--net", "--map-root-user", "sh", "-c", "ip link set lo up"])
            .status()
            .is_ok_and(|s| s.success());
        if !ok && std::env::var("HANDFORGE_REQUIRE_UNSHARE").is_ok_and(|v| v == "1") {
            panic!("unshare --net --map-root-user is required (HANDFORGE_REQUIRE_UNSHARE=1)");
        }
        ok
    }

    /// Like [`Env::cmd_at`], but in a new network namespace with only
    /// loopback up: no network access.
    pub fn offline_at(&self, now: &str, cwd: &Path) -> Command {
        let bin = assert_cmd::cargo::cargo_bin("handforge");
        let mut c = Command::new("unshare");
        c.args(["--net", "--map-root-user", "sh", "-c"])
            .arg("ip link set lo up && exec \"$0\" \"$@\"")
            .arg(bin);
        self.isolate(&mut c, now, cwd);
        c
    }

    fn isolate(&self, c: &mut Command, now: &str, cwd: &Path) {
        c.current_dir(cwd)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", &self.home)
            .env("XDG_DATA_HOME", self.home.join(".local/share"))
            .env("GIT_CONFIG_GLOBAL", self.home.join(".gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("TZ", "UTC")
            .env("NO_COLOR", "1")
            .env("HANDFORGE_OPENER", self.opener())
            .env("EDITOR", self.opener())
            .env("HANDFORGE_CONTENT", &self.content)
            // The dependency policy runs `cargo metadata`; keep rustup working
            // with the isolated HOME.
            .env("RUSTUP_HOME", real_tool_home("RUSTUP_HOME", ".rustup"))
            .env("CARGO_HOME", real_tool_home("CARGO_HOME", ".cargo"))
            .env("HANDFORGE_NOW", now);
    }

    /// A command at `now` that uses the release channel at `api` (no
    /// `HANDFORGE_CONTENT` override).
    pub fn cmd_release(&self, now: &str, api: &str) -> Command {
        let mut c = self.cmd(now);
        c.env_remove("HANDFORGE_CONTENT")
            .env("HANDFORGE_GITHUB_API", api);
        c
    }

    /// A stand-in for `xdg-open` and `$EDITOR` that records its arguments in
    /// `opened.log` under HOME.
    pub fn opener(&self) -> PathBuf {
        let path = self.home.join("bin/opener");
        if !path.exists() {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(
                &path,
                format!(
                    "#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{}'\n",
                    self.home.join("opened.log").display()
                ),
            )
            .unwrap();
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }

    /// The files the opener was asked to open, in order.
    pub fn opened(&self) -> Vec<PathBuf> {
        fs::read_to_string(self.home.join("opened.log"))
            .unwrap_or_default()
            .lines()
            .map(PathBuf::from)
            .collect()
    }

    pub fn data_dir(&self) -> PathBuf {
        self.home.join(".local/share/handforge/content")
    }

    pub fn current_content(&self) -> String {
        fs::read_to_string(self.data_dir().join("current"))
            .unwrap()
            .trim()
            .to_string()
    }

    /// A command at `now` in the workspace.
    pub fn cmd(&self, now: &str) -> Command {
        let cwd = if self.ws.exists() {
            self.ws.clone()
        } else {
            self.home.clone()
        };
        self.cmd_at(now, &cwd)
    }

    /// `init --yes` on Saturday 2027-01-02 10:00 UTC, plus extra flags.
    pub fn init(&self, extra: &[&str]) {
        let ws = self.ws.display().to_string();
        let mut args = vec!["init", ws.as_str(), "--yes", "--timezone", "UTC"];
        args.extend_from_slice(extra);
        self.cmd("2027-01-02T10:00:00Z")
            .args(&args)
            .assert()
            .success();
    }

    pub fn log(&self) -> Vec<serde_json::Value> {
        fs::read_to_string(self.ws.join(".handforge/progress.jsonl"))
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    /// Appends a raw event to the progress log (for states no command can
    /// produce yet, such as a completion).
    pub fn append_event(&self, ts: &str, payload: serde_json::Value) {
        use std::io::Write;
        let learner = self.log()[0]["learner"].clone();
        let mut event = serde_json::json!({
            "v": 1,
            "id": format!("01ZZZZZZZZZZZZZZZZ{:08}", self.log().len()),
            "ts": ts,
            "learner": learner,
        });
        for (k, v) in payload.as_object().unwrap() {
            event[k] = v.clone();
        }
        let mut f = fs::OpenOptions::new()
            .append(true)
            .open(self.ws.join(".handforge/progress.jsonl"))
            .unwrap();
        writeln!(f, "{event}").unwrap();
    }

    /// Records the completion of a challenge.
    pub fn complete(&self, ts: &str, id: &str) {
        self.append_event(
            ts,
            serde_json::json!({"type": "challenge_completed", "challenge": id, "ai_use": "none", "pledge": true}),
        );
    }

    pub fn events_of(&self, ty: &str) -> Vec<serde_json::Value> {
        self.log().into_iter().filter(|e| e["type"] == ty).collect()
    }

    pub fn status_json(&self, now: &str) -> serde_json::Value {
        let out = self.cmd(now).args(["status", "--json"]).output().unwrap();
        assert!(
            out.status.success(),
            "status failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }

    pub fn active_ids(&self, now: &str) -> Vec<String> {
        self.status_json(now)["active"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["id"].as_str().unwrap().to_string())
            .collect()
    }

    pub fn git(&self, dir: &Path, args: &[&str]) -> String {
        let out = StdCommand::new("git")
            .args(args)
            .current_dir(dir)
            .env("HOME", &self.home)
            .env("GIT_CONFIG_GLOBAL", self.home.join(".gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }
}

/// `$VAR`, or `~/<default>` of the real home directory.
fn real_tool_home(var: &str, default: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(default)
    })
}

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

/// Milestone 1 of every fixture challenge: print the first argument.
pub const CHECK_M1: &str = "[[case]]\nid = \"echo\"\nexplains = \"Prints its first argument.\"\nguide = \"guide.md#milestone-1-first\"\nargs = [\"hello\"]\nexpect.stdout = \"hello\\n\"\n";

/// Milestone 2: `--upper <word>` prints the word in upper case.
pub const CHECK_M2: &str = "[[case]]\nid = \"upper\"\nexplains = \"Upper-cases its argument with --upper.\"\nguide = \"guide.md#milestone-2-second\"\nargs = [\"--upper\", \"hi\"]\nexpect.stdout = \"HI\\n\"\n";

/// Milestone 3 of `beta`: `serve <port>` answers HTTP.
pub const CHECK_M3: &str = "[server]\nargs = [\"serve\", \"{port}\"]\nready_timeout_ms = 10000\n\n[[case]]\nid = \"serves\"\nexplains = \"GET / answers 200.\"\nsteps = [{ http = { path = \"/\", expect = { status = 200 } } }]\n";

/// `beta`'s benchmark: one short HTTP load gating milestone `m3`, requiring
/// `rps` requests per second.
pub fn bench_toml(rps: f64) -> String {
    format!(
        "[server]\nargs = [\"serve\", \"{{port}}\"]\nready_timeout_ms = 10000\n\n[[workload]]\nid = \"root\"\nmilestone = \"m3\"\nexplains = \"Many GET / requests.\"\nprobe = \"http.load\"\nclients = 2\nduration_ms = 300\nkeep_alive = false\npath = \"/\"\nthreshold = {{ rps = {rps} }}\n"
    )
}

/// A toy program for the fixture checks (a harness test double, not a
/// challenge solution): `m1` only, or `m1` and `m2`, optionally serving HTTP
/// with Python for `beta`'s `m3`.
pub fn toy_program(m2: bool) -> String {
    let mut s = String::from(
        "#!/bin/sh\nif [ \"$1\" = serve ]; then exec python3 -m http.server \"$2\" --bind 127.0.0.1 >/dev/null 2>&1; fi\n",
    );
    if m2 {
        s.push_str("if [ \"$1\" = --upper ]; then echo \"$2\" | tr a-z A-Z; exit 0; fi\n");
    }
    s.push_str("echo \"$1\"\n");
    s
}

/// A small neutral content track named `systems`.
fn write_track(root: &Path) {
    let ids: Vec<String> = CHALLENGES.iter().map(|c| format!("\"{}\"", c.0)).collect();
    write(
        root,
        "track.toml",
        &format!(
            "schema = 1\nid = \"systems\"\ntitle = \"Fixture\"\n\n[[tier]]\nid = \"one\"\ntitle = \"Tier one\"\nchallenges = [{}]\n",
            ids.join(", ")
        ),
    );
    write(
        root,
        "topics.toml",
        "schema = 1\n\n[[topic]]\nid = \"misc/topic\"\nname = \"Topic\"\nskill_area = \"system-design\"\n",
    );
    for (n, (id, status, arc, langs)) in CHALLENGES.iter().enumerate() {
        let title = format!("Build {id}");
        let mut m = format!(
            "schema = 1\nid = \"{id}\"\ntitle = \"{title}\"\nstatus = \"{status}\"\ndifficulty = {}\nkind = \"systems\"\nreal_world_system = \"X\"\nskill_areas = [\"system-design\"]\ntopics = [\"misc/topic\"]\n",
            1 + n.min(3) as i64 / 2
        );
        if let Some((a, part)) = arc {
            m.push_str(&format!("arc = {{ id = \"{a}\", part = {part} }}\n"));
        }
        for l in *langs {
            m.push_str(&format!(
                "\n[languages.{l}]\nbuild = \"true\"\nrun = \"sh {{src}}/main.sh\"\ndeps = {{ policy = \"std-only\", reason = \"r\" }}\n"
            ));
        }
        if !langs.is_empty() {
            m.push_str("\n[[milestones]]\nid = \"m1\"\ntitle = \"First\"\ncore = true\nchecks = \"checks/m1.toml\"\n");
            m.push_str("\n[[milestones]]\nid = \"m2\"\ntitle = \"Second\"\ncore = true\nchecks = \"checks/m2.toml\"\n");
            if *id == "beta" {
                // A performance milestone gated by `bench.toml`.
                m.push_str("\n[[milestones]]\nid = \"m3\"\ntitle = \"Fast\"\ncore = false\nperformance = true\nchecks = \"checks/m3.toml\"\n");
                m = m.replace("topics = [", "bench = \"bench.toml\"\ntopics = [");
            }
        }
        let dir = format!("challenges/{id}");
        write(root, &format!("{dir}/challenge.toml"), &m);
        if *status == "planned" {
            continue;
        }
        write(
            root,
            &format!("{dir}/brief.md"),
            &format!("# {title}\n\nBrief v1 of {id}.\n\n![Arch](diagrams/arch.svg)\n"),
        );
        write(
            root,
            &format!("{dir}/guide.md"),
            &format!(
                "# Guide\n\nGuide v1 of {id}.\n\n## Milestone 1: First\n\n### Pitfalls\n\nPitfall one.\n\n## Milestone 2: Second\n\n### Pitfalls\n\nPitfall two.\n"
            ),
        );
        write(
            root,
            &format!("{dir}/review.md"),
            "# Review\n\n### Q1: Question one?\n\n**Answer:** Answer one.\n\n### Q2: Question two?\n\n**Answer:** Answer two.\n",
        );
        write(
            root,
            &format!("{dir}/hints/m1-1.md"),
            &format!("Hint one of m1 for {id}.\n"),
        );
        write(
            root,
            &format!("{dir}/hints/m1-2.md"),
            &format!("Hint two of m1 for {id}.\n"),
        );
        write(
            root,
            &format!("{dir}/hints/m2-1.md"),
            &format!("Hint one of m2 for {id}.\n"),
        );
        write(root, &format!("{dir}/checks/m1.toml"), CHECK_M1);
        write(root, &format!("{dir}/checks/m2.toml"), CHECK_M2);
        if *id == "beta" {
            write(root, &format!("{dir}/checks/m3.toml"), CHECK_M3);
            write(root, &format!("{dir}/bench.toml"), &bench_toml(1.0));
        }
        write(root, &format!("{dir}/diagrams/arch.mmd"), "flowchart LR\n");
        write(
            root,
            &format!("{dir}/diagrams/arch.svg"),
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 10 10\"><rect width=\"10\" height=\"10\"/></svg>\n",
        );
        for l in *langs {
            match *l {
                "rust" => {
                    write(
                        root,
                        &format!("{dir}/starters/rust/Cargo.toml"),
                        "[package]\nname = \"{{challenge}}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
                    );
                    write(
                        root,
                        &format!("{dir}/starters/rust/src/main.rs"),
                        "fn main() {\n    todo!()\n}\n",
                    );
                }
                _ => write(
                    root,
                    &format!("{dir}/starters/{l}/src/main.ts"),
                    "export function main(): void {\n  throw new Error(\"todo\");\n}\n",
                ),
            }
        }
    }
}

/// Bumps the fixture brief/guide of a challenge to "v2" (a content update).
pub fn bump_docs(content: &Path, id: &str) {
    let dir = content.join("challenges").join(id);
    for f in ["brief.md", "guide.md"] {
        let p = dir.join(f);
        let s = fs::read_to_string(&p).unwrap().replace(" v1 ", " v2 ");
        fs::write(p, s).unwrap();
    }
}
