//! `handforge author new <id>`: scaffold a `draft` challenge with every
//! required file and heading as TODO placeholders.

use std::fs;
use std::path::{Path, PathBuf};

/// Creates `challenges/<id>/` under the track root. Refuses to overwrite.
pub fn scaffold_challenge(track_root: &Path, id: &str) -> Result<PathBuf, String> {
    if !crate::lint::is_kebab_id(id) {
        return Err(format!(
            "challenge id `{id}` must be kebab-case, like `http-server`"
        ));
    }
    let dir = track_root.join("challenges").join(id);
    if dir.exists() {
        return Err(format!(
            "{} already exists; refusing to overwrite it",
            dir.display()
        ));
    }
    let files: Vec<(String, String)> = vec![
        ("challenge.toml".into(), manifest(id)),
        ("brief.md".into(), brief(id)),
        ("guide.md".into(), guide()),
        ("review.md".into(), review()),
        ("hints/m1-1.md".into(), "# Hint 1 for milestone 1\n\nTODO: a conceptual nudge. No code.\n".into()),
        (
            "checks/m1.toml".into(),
            "# Checks for milestone 1. See docs/check-dsl.md.\n\n[[case]]\nid = \"todo\"\nexplains = \"TODO: what this case verifies.\"\nguide = \"guide.md#milestone-1-todo\"\nargs = [\"--version\"]\nexpect = { exit = 0 }\n".into(),
        ),
        ("diagrams/.gitkeep".into(), String::new()),
        (
            "starters/rust/Cargo.toml".into(),
            format!("[package]\nname = \"{id}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n"),
        ),
        ("starters/rust/src/main.rs".into(), "fn main() {\n    todo!(\"start here\")\n}\n".into()),
    ];
    for (rel, text) in files {
        let p = dir.join(rel);
        fs::create_dir_all(p.parent().expect("has parent")).map_err(|e| e.to_string())?;
        fs::write(&p, text).map_err(|e| format!("cannot write {}: {e}", p.display()))?;
    }
    Ok(dir)
}

fn brief(id: &str) -> String {
    format!(
        r#"# TODO: Build your own …

## At a glance

TODO: one paragraph: what you build, the real system it mirrors, and what you will learn. Challenge id: `{id}`.

## The story

TODO: why this system exists and the problem it solves.

## What you will build

TODO: the finished program, from the outside.

Figure: TODO architecture

```text
+--------+      +--------+
| client | ---> | server |
+--------+      +--------+
```

## Topics covered

TODO: one bullet per manifest topic: **Display name** (`area/topic`): why it matters.

## In production

- TODO: a real system or company, one sentence on how it uses this, and a link to a public source.
- TODO: a second example with a source link.

## Requirements

TODO: the exact behavior, as a numbered list.

## Examples

### Example 1: TODO

```console
$ TODO
```

### Example 2: TODO

```console
$ TODO
```

## Milestones

TODO: one line per milestone.

## Constraints

TODO: the dependency policy and its reason, limits, and what is out of scope.

## Stretch goals

TODO

## Interview angle

### System design

- TODO: a design question connected to this challenge?

### Algorithms and trade-offs

- TODO: an algorithms question?
- TODO: a trade-off question?

## Further reading

- TODO
"#
    )
}

fn guide() -> String {
    r#"# Guide

TODO: how to use this guide.

## Milestone 1: TODO

### Concepts

TODO: explain the ideas. No solution code.

### Design sketch

Figure: TODO

```text
TODO
```

### Step by step

1. TODO

### Pitfalls

- TODO

### Verify

Run `handforge check --milestone m1`.
"#
    .to_string()
}

fn review() -> String {
    let mut s = String::from("# Review questions\n");
    for n in 1..=5 {
        s.push_str(&format!("\n### Q{n}: TODO?\n\n**Answer:** TODO\n"));
    }
    s
}

fn manifest(id: &str) -> String {
    format!(
        r#"schema = 1
id = "{id}"
title = "TODO: Build your own …"
status = "draft"
difficulty = 1
hours = {{ core = 6, stretch = 3 }}
kind = "systems"
real_world_system = "TODO"
skill_areas = ["system-design"]
topics = []
prerequisites = []
harness = ["cli"]
oracle = {{ kind = "reference" }}
summary = "TODO: one paragraph."

[languages.rust]
build = "cargo build --release --quiet"
run = "target/release/{{bin}}"
deps = {{ policy = "std-only", reason = "TODO: why third-party crates are not allowed." }}

[[milestones]]
id = "m1"
title = "TODO"
core = true
checks = "checks/m1.toml"
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lint::{LintOptions, Severity, lint_track_dir};

    #[test]
    fn scaffolded_challenge_lints_with_warnings_only() {
        let t = tempfile::tempdir().unwrap();
        fs::write(
            t.path().join("track.toml"),
            "schema = 1\nid = \"t\"\ntitle = \"T\"\n[[tier]]\nid = \"a\"\ntitle = \"A\"\nchallenges = [\"toy-store\"]\n",
        )
        .unwrap();
        fs::write(t.path().join("topics.toml"), "schema = 1\n").unwrap();
        scaffold_challenge(t.path(), "toy-store").unwrap();
        let r = lint_track_dir(t.path(), &LintOptions::default());
        let errors: Vec<_> = r
            .findings
            .iter()
            .filter(|f| f.severity == Severity::Error)
            .collect();
        assert!(errors.is_empty(), "{errors:#?}");
        assert!(r.warnings() > 0);
        assert!(
            scaffold_challenge(t.path(), "toy-store").is_err(),
            "refuses to overwrite"
        );
        assert!(scaffold_challenge(t.path(), "Bad_Id").is_err());
    }
}
