//! Markdown structure rules for briefs and guides, figures and diagram renders.

use std::path::Path;

use handforge_core::model::Status;

use super::{Sink, code};
use crate::load::{LoadedChallenge, LoadedTrack};
use crate::mdscan::{Doc, ItemKind, Section};

/// Required second-level sections of `brief.md`, in order.
pub const BRIEF_SECTIONS: &[&str] = &[
    "At a glance",
    "The story",
    "What you will build",
    "Topics covered",
    "In production",
    "Requirements",
    "Examples",
    "Milestones",
    "Constraints",
    "Stretch goals",
    "Interview angle",
    "Further reading",
];

/// Required third-level subsections of each guide milestone section.
pub const GUIDE_SUBSECTIONS: &[&str] = &[
    "Concepts",
    "Design sketch",
    "Step by step",
    "Pitfalls",
    "Verify",
];

pub(super) fn lint_docs(
    loaded: &LoadedTrack,
    ch: &LoadedChallenge,
    status: Status,
    sink: &mut Sink,
) {
    let st = Some(status);
    if let Some(text) = ch.read("brief.md") {
        let path = ch.dir.join("brief.md");
        let doc = Doc::parse(&text);
        lint_brief(loaded, ch, &path, &doc, st, sink);
        check_images(ch, &path, &doc, st, sink);
        code::check_markdown_blocks(&path, &doc, st, sink);
    }
    if let Some(text) = ch.read("guide.md") {
        let path = ch.dir.join("guide.md");
        let doc = Doc::parse(&text);
        lint_guide(ch, &path, &doc, st, sink);
        check_images(ch, &path, &doc, st, sink);
        code::check_markdown_blocks(&path, &doc, st, sink);
    }
    if let Some(text) = ch.read("review.md") {
        let path = ch.dir.join("review.md");
        let doc = Doc::parse(&text);
        check_images(ch, &path, &doc, st, sink);
        code::check_markdown_blocks(&path, &doc, st, sink);
    }
    if let Ok(rd) = std::fs::read_dir(ch.dir.join("hints")) {
        let mut files: Vec<_> = rd.filter_map(Result::ok).map(|e| e.path()).collect();
        files.sort();
        for p in files
            .into_iter()
            .filter(|p| p.extension().is_some_and(|e| e == "md"))
        {
            if let Ok(text) = std::fs::read_to_string(&p) {
                let doc = Doc::parse(&text);
                check_images(ch, &p, &doc, st, sink);
                code::check_markdown_blocks(&p, &doc, st, sink);
            }
        }
    }
    check_diagrams(ch, st, sink);
}

fn lint_brief(
    loaded: &LoadedTrack,
    ch: &LoadedChallenge,
    path: &Path,
    doc: &Doc,
    st: Option<Status>,
    sink: &mut Sink,
) {
    let sections = doc.sections(2);
    let present: Vec<(&str, usize)> = BRIEF_SECTIONS
        .iter()
        .filter_map(|want| {
            sections
                .iter()
                .find(|s| s.title.eq_ignore_ascii_case(want))
                .map(|s| (*want, s.line))
        })
        .collect();
    for want in BRIEF_SECTIONS {
        if !present.iter().any(|(n, _)| n == want) {
            sink.push(
                "brief/missing-section",
                st,
                path,
                None,
                format!("{} has no `## {want}` section", path.display()),
            );
        }
    }
    // Order: the present sections must appear with increasing lines.
    for w in present.windows(2) {
        if w[1].1 < w[0].1 {
            sink.push(
                "brief/section-order",
                st,
                path,
                Some(w[1].1),
                format!("`## {}` must come after `## {}`", w[0].0, w[1].0),
            );
        }
    }

    if let Some(sec) = doc.section(2, "Topics covered") {
        let text = sec.text();
        for t in &ch.manifest.topics {
            if !text.contains(t.as_str()) {
                let name = loaded
                    .topics
                    .as_ref()
                    .and_then(|x| x.get(t))
                    .map(|x| x.name.as_str())
                    .unwrap_or("");
                sink.push(
                    "brief/topic-missing",
                    st,
                    path,
                    Some(sec.line),
                    format!("Topics covered does not mention manifest topic `{t}` ({name})"),
                );
            }
        }
        let known: Vec<&str> = loaded
            .topics
            .as_ref()
            .map(|x| x.topics.iter().map(|t| t.id.as_str()).collect())
            .unwrap_or_default();
        for i in sec.items {
            if let ItemKind::InlineCode { text } = &i.kind
                && (known.contains(&text.as_str()) || looks_like_topic(text))
                && !ch.manifest.topics.iter().any(|t| t == text)
            {
                sink.push(
                    "brief/topic-extra",
                    st,
                    path,
                    Some(i.line),
                    format!("Topics covered lists `{text}`, which the manifest does not declare"),
                );
            }
        }
    }

    if let Some(sec) = doc.section(2, "In production") {
        let items = sec.list_items();
        if items.len() < 2 {
            sink.push(
                "brief/production-examples",
                st,
                path,
                Some(sec.line),
                format!("In production lists {} example(s); at least two real production examples are required", items.len()),
            );
        }
        for i in items {
            if let ItemKind::ListItem { text, links, .. } = &i.kind
                && !links
                    .iter()
                    .any(|l| l.starts_with("http://") || l.starts_with("https://"))
            {
                sink.push(
                    "brief/production-source",
                    st,
                    path,
                    Some(i.line),
                    format!(
                        "production example \"{}\" needs a link to a public source",
                        truncate(text, 60)
                    ),
                );
            }
        }
    }

    if let Some(sec) = doc.section(2, "Examples") {
        let examples: Vec<Section<'_>> = sec
            .subsections(3)
            .into_iter()
            .filter(|s| s.title.to_ascii_lowercase().starts_with("example"))
            .collect();
        if examples.len() < 2 {
            sink.push(
                "brief/examples-count",
                st,
                path,
                Some(sec.line),
                format!(
                    "Examples has {} `### Example` subsection(s); at least two are required",
                    examples.len()
                ),
            );
        }
        for ex in examples {
            if ex.code_blocks().next().is_none() {
                sink.push(
                    "brief/example-code-block",
                    st,
                    path,
                    Some(ex.line),
                    format!("`### {}` needs a code block showing the exact input and the expected output", ex.title),
                );
            }
        }
    }

    if let Some(sec) = doc.section(2, "Interview angle") {
        let mut total = 0;
        for sub in ["System design", "Algorithms and trade-offs"] {
            match sec.subsection(3, sub) {
                None => sink.push(
                    "brief/interview-subsections",
                    st,
                    path,
                    Some(sec.line),
                    format!("Interview angle needs a `### {sub}` subsection"),
                ),
                Some(s) => {
                    let n = question_count(&s);
                    if n == 0 {
                        sink.push(
                            "brief/interview-subsections",
                            st,
                            path,
                            Some(s.line),
                            format!("`### {sub}` needs at least one question"),
                        );
                    }
                    total += n;
                }
            }
        }
        if total < 3 {
            sink.push(
                "brief/interview-questions",
                st,
                path,
                Some(sec.line),
                format!("Interview angle has {total} question(s); at least three interview questions are required"),
            );
        }
    }

    if doc.figure_count() == 0 {
        sink.push(
            "brief/architecture-figure",
            st,
            path,
            None,
            "the brief needs an architecture figure: an image from diagrams/ or a `Figure:` caption followed by a ```text block",
        );
    }
}

fn question_count(s: &Section<'_>) -> usize {
    let items = s.list_items();
    if !items.is_empty() {
        return items.len();
    }
    s.items
        .iter()
        .filter(
            |i| matches!(&i.kind, ItemKind::Paragraph { text } if text.trim_end().ends_with('?')),
        )
        .count()
}

fn lint_guide(ch: &LoadedChallenge, path: &Path, doc: &Doc, st: Option<Status>, sink: &mut Sink) {
    let sections = doc.sections(2);
    let numbered: Vec<(usize, &Section<'_>)> = sections
        .iter()
        .filter_map(|s| parse_milestone_heading(s.title).map(|n| (n, s)))
        .collect();
    for w in numbered.windows(2) {
        if w[1].0 <= w[0].0 {
            sink.push(
                "guide/milestone-order",
                st,
                path,
                Some(w[1].1.line),
                format!(
                    "`## Milestone {}` comes after `## Milestone {}`; keep milestone order",
                    w[1].0, w[0].0
                ),
            );
        }
    }
    for (i, ms) in ch.manifest.milestones.iter().enumerate() {
        let n = i + 1;
        let Some((_, sec)) = numbered.iter().find(|(k, _)| *k == n) else {
            sink.push(
                "guide/missing-milestone",
                st,
                path,
                None,
                format!(
                    "guide.md has no `## Milestone {n}: {}` section for milestone `{}`",
                    ms.title, ms.id
                ),
            );
            continue;
        };
        for sub in GUIDE_SUBSECTIONS {
            if sec.subsection(3, sub).is_none() {
                sink.push(
                    "guide/missing-subsection",
                    st,
                    path,
                    Some(sec.line),
                    format!("milestone `{}` has no `### {sub}` subsection", ms.id),
                );
            }
        }
        if let Some(v) = sec.subsection(3, "Verify") {
            let text = v.text();
            if !(text.contains("handforge check") && text.contains(ms.id.as_str())) {
                sink.push(
                    "guide/verify-command",
                    st,
                    path,
                    Some(v.line),
                    format!("Verify for `{}` must name the command, e.g. `handforge check --milestone {}`", ms.id, ms.id),
                );
            }
        }
        if ms.core && sec.figure_count() == 0 {
            sink.push(
                "guide/milestone-figure",
                st,
                path,
                Some(sec.line),
                format!("core milestone `{}` needs at least one figure", ms.id),
            );
        }
    }
}

/// Parses `Milestone 3: Title` → 3.
pub fn parse_milestone_heading(title: &str) -> Option<usize> {
    let rest = title.strip_prefix("Milestone ")?;
    let (n, _) = rest.split_once(':')?;
    n.trim().parse().ok()
}

fn check_images(ch: &LoadedChallenge, path: &Path, doc: &Doc, st: Option<Status>, sink: &mut Sink) {
    let base = path.parent().unwrap_or(&ch.dir);
    for (dest, line) in doc.images() {
        if dest.starts_with("http://") || dest.starts_with("https://") || dest.starts_with("data:")
        {
            continue;
        }
        let target = dest.split('#').next().unwrap_or(dest);
        if !base.join(target).is_file() {
            sink.push(
                "figure/broken-reference",
                st,
                path,
                Some(line),
                format!("image `{dest}` does not exist"),
            );
        }
    }
}

fn check_diagrams(ch: &LoadedChallenge, st: Option<Status>, sink: &mut Sink) {
    let Ok(rd) = std::fs::read_dir(ch.dir.join("diagrams")) else {
        return;
    };
    let mut files: Vec<_> = rd.filter_map(Result::ok).map(|e| e.path()).collect();
    files.sort();
    for p in files {
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
        if (ext == "mmd" || ext == "dot") && !p.with_extension("svg").is_file() {
            sink.push(
                "diagram/missing-render",
                st,
                &p,
                None,
                format!(
                    "`{}` has no `{}`; run `handforge author diagrams` to regenerate the renders",
                    p.file_name().unwrap_or_default().to_string_lossy(),
                    p.with_extension("svg")
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                ),
            );
        }
    }
}

fn looks_like_topic(s: &str) -> bool {
    let parts: Vec<&str> = s.split('/').collect();
    parts.len() == 2 && parts.iter().all(|p| super::manifest::is_kebab(p))
}

fn truncate(s: &str, n: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}
