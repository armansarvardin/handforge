//! Manifest and package-layout rules.

use handforge_core::model::{CONTENT_SCHEMA, Status};

use super::Sink;
use crate::load::{LoadedChallenge, LoadedTrack, ids_to_dirs};

/// Check-harness kinds a manifest may declare.
pub const HARNESS_KINDS: &[&str] = &["cli", "tcp", "http", "udp", "browser", "sim"];

/// Languages a challenge may support.
pub const LANGUAGES: &[&str] = &["rust", "typescript"];

/// True for kebab-case ids such as `http-server` or `routing-astar`.
pub fn is_kebab(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('-')
        && !id.ends_with('-')
        && !id.contains("--")
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

pub(super) fn lint_manifest(
    loaded: &LoadedTrack,
    ch: &LoadedChallenge,
    status: Status,
    sink: &mut Sink,
) {
    let m = &ch.manifest;
    let path = ch.manifest_path();
    let st = Some(status);

    if m.schema != CONTENT_SCHEMA {
        sink.push(
            "manifest/schema",
            st,
            &path,
            ch.line_of("schema"),
            format!(
                "schema {} is not supported (this handforge supports schema {CONTENT_SCHEMA})",
                m.schema
            ),
        );
    }
    if !is_kebab(&m.id) {
        sink.push(
            "manifest/invalid-id",
            st,
            &path,
            ch.line_of("id"),
            format!("id `{}` must be kebab-case", m.id),
        );
    }
    let dir_name = ch
        .dir
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    if dir_name != m.id {
        sink.push(
            "manifest/id-mismatch",
            st,
            &path,
            ch.line_of("id"),
            format!(
                "directory `{dir_name}` declares id `{}`; rename one so they match",
                m.id
            ),
        );
    }
    if let Some(dirs) = ids_to_dirs(loaded).get(m.id.as_str())
        && dirs.len() > 1
        && dirs[0] == ch.dir.as_path()
    {
        let list: Vec<String> = dirs
            .iter()
            .map(|d| d.join("challenge.toml").display().to_string())
            .collect();
        sink.push(
            "manifest/duplicate-id",
            st,
            &path,
            ch.line_of("id"),
            format!(
                "id `{}` is declared by {} manifests: {}",
                m.id,
                dirs.len(),
                list.join(", ")
            ),
        );
    }
    if !(1..=5).contains(&m.difficulty) {
        sink.push(
            "manifest/difficulty-range",
            st,
            &path,
            ch.line_of("difficulty"),
            format!(
                "difficulty must be between 1 and 5, found {} in {}",
                m.difficulty,
                path.display()
            ),
        );
    }
    if let Some(topics) = &loaded.topics {
        for t in &m.topics {
            if topics.get(t).is_none() {
                sink.push(
                    "manifest/unknown-topic",
                    st,
                    &path,
                    ch.line_of("topics"),
                    format!(
                        "unknown topic id `{t}` in {} (define it in topics.toml)",
                        path.display()
                    ),
                );
            }
        }
    }
    if m.skill_areas.is_empty() {
        sink.push(
            "manifest/no-skill-area",
            st,
            &path,
            ch.line_of("skill_areas"),
            format!(
                "challenge `{}` declares no core skill area (algorithms-and-data-structures, system-design or performance)",
                m.id
            ),
        );
    }
    for h in &m.harness {
        if !HARNESS_KINDS.contains(&h.as_str()) {
            sink.push(
                "manifest/unknown-harness",
                st,
                &path,
                ch.line_of("harness"),
                format!(
                    "unknown harness kind `{h}`; allowed: {}",
                    HARNESS_KINDS.join(", ")
                ),
            );
        }
    }
    if let Some(arc) = &m.arc
        && arc.part < 1
    {
        sink.push(
            "manifest/arc-part",
            st,
            &path,
            ch.line_of("arc"),
            "arc part numbers start at 1",
        );
    }
    if m.real_world_system
        .as_deref()
        .is_none_or(|s| s.trim().is_empty())
    {
        sink.push(
            "manifest/missing-real-world-system",
            st,
            &path,
            None,
            "`real_world_system` is missing: every challenge builds a working version of a real production system",
        );
    }
    for lang in m.languages.keys() {
        if !LANGUAGES.contains(&lang.as_str()) {
            sink.push(
                "manifest/unknown-language",
                st,
                &path,
                None,
                format!(
                    "unknown language `{lang}`; allowed: {}",
                    LANGUAGES.join(", ")
                ),
            );
        }
    }

    if status == Status::Planned {
        return;
    }

    if m.hours.is_none() {
        sink.push(
            "manifest/missing-hours",
            st,
            &path,
            None,
            "`hours = { core = …, stretch = … }` is missing",
        );
    }
    if m.languages.is_empty() {
        sink.push(
            "manifest/no-language",
            st,
            &path,
            None,
            "no `[languages.<lang>]` table with build and run commands",
        );
    }
    for (lang, spec) in &m.languages {
        if spec.deps.is_none() {
            sink.push(
                "manifest/missing-dependency-policy",
                st,
                &path,
                line_of_table(&ch.manifest_text, &format!("languages.{lang}")),
                format!(
                    "language `{lang}` has no dependency policy; add `deps = {{ policy = \"std-only\" | \"allowlist\", allow = […], reason = \"…\" }}`"
                ),
            );
        }
    }
    if m.oracle.is_none() {
        sink.push(
            "manifest/missing-oracle",
            st,
            &path,
            None,
            "an oracle is required: `oracle = { kind = \"reference\" }` or `{ kind = \"external\", command = \"…\" }`",
        );
    }
    if m.milestones.is_empty() {
        sink.push(
            "manifest/no-milestones",
            st,
            &path,
            None,
            "define at least one `[[milestones]]`",
        );
    } else if !m.milestones.iter().any(|x| x.core) {
        sink.push(
            "manifest/no-core-milestone",
            st,
            &path,
            None,
            "at least one core milestone is required",
        );
    }
    let mut seen_stretch = false;
    let mut ids = std::collections::BTreeSet::new();
    for ms in &m.milestones {
        if !ids.insert(ms.id.as_str()) {
            sink.push(
                "manifest/duplicate-milestone",
                st,
                &path,
                None,
                format!("milestone id `{}` is used twice", ms.id),
            );
        }
        if ms.core && seen_stretch {
            sink.push(
                "manifest/stretch-before-core",
                st,
                &path,
                None,
                format!("core milestone `{}` comes after a stretch milestone", ms.id),
            );
        }
        seen_stretch |= !ms.core;
        if !ch.dir.join(&ms.checks).is_file() {
            sink.push(
                "manifest/missing-check-file",
                st,
                &path,
                line_containing(&ch.manifest_text, &ms.checks),
                format!(
                    "milestone `{}` references missing check file `{}`",
                    ms.id, ms.checks
                ),
            );
        } else {
            if let Err(e) = handforge_harness::load_check_file(&ch.dir, &ms.checks) {
                sink.push(
                    "checks/invalid",
                    st,
                    &ch.dir.join(&ms.checks),
                    e.line,
                    e.message,
                );
            }
        }
    }
    if let Some(b) = &m.bench {
        if !ch.dir.join(b).is_file() {
            sink.push(
                "manifest/missing-bench-file",
                st,
                &path,
                ch.line_of("bench"),
                format!("bench file `{b}` does not exist"),
            );
        } else if let Err(e) = handforge_harness::load_bench_file(&ch.dir, b) {
            sink.push("checks/invalid", st, &ch.dir.join(b), e.line, e.message);
        }
    }
}

pub(super) fn lint_layout(ch: &LoadedChallenge, status: Status, sink: &mut Sink) {
    let st = Some(status);
    for f in ["brief.md", "guide.md", "review.md"] {
        if !ch.dir.join(f).is_file() {
            sink.push(
                "layout/missing-file",
                st,
                &ch.dir.join(f),
                None,
                format!("challenge `{}` is missing `{f}`", ch.manifest.id),
            );
        }
    }
    for d in ["hints", "checks", "diagrams"] {
        if !ch.dir.join(d).is_dir() {
            sink.push(
                "layout/missing-file",
                st,
                &ch.dir.join(d),
                None,
                format!(
                    "challenge `{}` is missing the `{d}/` directory",
                    ch.manifest.id
                ),
            );
        }
    }
    for lang in ch.manifest.languages.keys() {
        let d = ch.dir.join("starters").join(lang);
        if !d.is_dir() {
            sink.push(
                "layout/missing-file",
                st,
                &d,
                None,
                format!(
                    "challenge `{}` supports `{lang}` but has no `starters/{lang}/` template",
                    ch.manifest.id
                ),
            );
        }
    }
}

fn line_of_table(text: &str, table: &str) -> Option<usize> {
    let header = format!("[{table}]");
    text.lines().position(|l| l.trim() == header).map(|i| i + 1)
}

fn line_containing(text: &str, needle: &str) -> Option<usize> {
    text.lines().position(|l| l.contains(needle)).map(|i| i + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kebab() {
        assert!(is_kebab("http-server"));
        assert!(is_kebab("lsm-memtable-wal"));
        assert!(!is_kebab("Http"));
        assert!(!is_kebab("a--b"));
        assert!(!is_kebab("-a"));
        assert!(!is_kebab("a_b"));
    }
}
