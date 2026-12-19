//! Test harness: an isolated HOME, git identity and content track, with
//! `HANDFORGE_NOW` pinned per command.
#![allow(dead_code)]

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
        c.current_dir(cwd)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", &self.home)
            .env("XDG_DATA_HOME", self.home.join(".local/share"))
            .env("GIT_CONFIG_GLOBAL", self.home.join(".gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("TZ", "UTC")
            .env("NO_COLOR", "1")
            .env("HANDFORGE_CONTENT", &self.content)
            .env("HANDFORGE_NOW", now);
        c
    }

    /// A command at `now` that uses the release channel at `api` (no
    /// `HANDFORGE_CONTENT` override).
    pub fn cmd_release(&self, now: &str, api: &str) -> Command {
        let mut c = self.cmd(now);
        c.env_remove("HANDFORGE_CONTENT")
            .env("HANDFORGE_GITHUB_API", api);
        c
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

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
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
                "\n[languages.{l}]\nbuild = \"true\"\nrun = \"true\"\ndeps = {{ policy = \"std-only\", reason = \"r\" }}\n"
            ));
        }
        if !langs.is_empty() {
            m.push_str("\n[[milestones]]\nid = \"m1\"\ntitle = \"First\"\ncore = true\nchecks = \"checks/m1.toml\"\n");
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
            &format!("# Guide\n\nGuide v1 of {id}.\n"),
        );
        write(root, &format!("{dir}/review.md"), "# Review\n");
        write(root, &format!("{dir}/hints/m1-1.md"), "# Hint\n");
        write(root, &format!("{dir}/checks/m1.toml"), "");
        write(root, &format!("{dir}/diagrams/arch.mmd"), "flowchart LR\n");
        write(
            root,
            &format!("{dir}/diagrams/arch.svg"),
            "<svg xmlns=\"http://www.w3.org/2000/svg\"/>\n",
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
