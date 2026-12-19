//! Snapshot and scenario tests for the terminal, HTML and Typst renderers (tasks 6.1–6.4).
//!
//! The fixture in `tests/fixtures/toy-kv/` is a neutral toy document, not challenge content.

use std::path::{Path, PathBuf};

use handforge_content::markdown::Document;
use handforge_content::render::html::{self, remote_resource_refs};
use handforge_content::render::terminal::{self, TerminalOptions};
use handforge_content::render::typst::{self, TypstMetadata, TypstOptions};
use handforge_content::render::{Source, absolute_path};

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/toy-kv")
}

fn load(name: &str) -> Document {
    let path = fixture_dir().join(format!("{name}.md"));
    Document::parse(&std::fs::read_to_string(path).expect("fixture"))
}

/// A fixed, fake location so terminal snapshots do not depend on the checkout path.
const FAKE_BASE: &str = "/challenges/toy-kv/docs";

fn terminal_opts(width: usize, color: bool) -> TerminalOptions {
    TerminalOptions {
        width,
        color,
        base_dir: PathBuf::from(FAKE_BASE),
    }
}

/// Makes ANSI escapes visible in snapshots.
fn visible_escapes(s: &str) -> String {
    s.replace('\x1b', "\\e")
}

fn meta() -> TypstMetadata {
    TypstMetadata {
        title: "Toy key-value store".into(),
        week: Some(3),
        difficulty: Some(2),
        hours_core: Some(6.0),
        hours_stretch: Some(2.5),
        topics: vec!["storage/append-log".into(), "networking/tcp".into()],
        real_world_system: Some("A \"toy\" cache".into()),
    }
}

// ---------------------------------------------------------------------------------------------
// 6.2 Terminal.

#[test]
fn terminal_brief_plain() {
    let out = terminal::render(&load("brief"), &terminal_opts(72, false));
    insta::assert_snapshot!(out);
}

#[test]
fn terminal_brief_color() {
    let out = terminal::render(&load("brief"), &terminal_opts(72, true));
    insta::assert_snapshot!(visible_escapes(&out));
}

#[test]
fn terminal_guide_narrow() {
    let out = terminal::render(&load("guide"), &terminal_opts(40, false));
    insta::assert_snapshot!(out);
}

/// Scenario "Figure in the terminal": the caption and the absolute path of the SVG are shown
/// where the figure appears.
#[test]
fn terminal_figure_scenario() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("diagrams")).unwrap();
    std::fs::write(dir.path().join("diagrams/ring.svg"), "<svg/>").unwrap();
    let guide = Document::parse(
        "## Milestone 1: Join the ring\n\nBefore the figure.\n\n![Nodes on a hash ring](diagrams/ring.svg)\n\nAfter the figure.\n",
    );
    let opts = TerminalOptions {
        width: 60,
        color: false,
        base_dir: dir.path().to_path_buf(),
    };
    let out = terminal::render(&guide, &opts);

    let svg = absolute_path(&dir.path().join("diagrams/ring.svg"));
    assert!(svg.is_absolute());
    let expected = format!("Figure: Nodes on a hash ring → {}", svg.display());
    let lines: Vec<&str> = out.lines().collect();
    let at = lines
        .iter()
        .position(|l| *l == expected)
        .unwrap_or_else(|| panic!("figure line missing:\n{out}"));
    let before = lines
        .iter()
        .position(|l| *l == "Before the figure.")
        .unwrap();
    let after = lines
        .iter()
        .position(|l| *l == "After the figure.")
        .unwrap();
    assert!(before < at && at < after, "figure is out of place:\n{out}");

    let base = absolute_path(dir.path()).display().to_string();
    insta::assert_snapshot!(out.replace(&base, "[BASE]"));
}

#[test]
fn terminal_relative_base_dir_becomes_absolute() {
    let doc = Document::parse("![Layout](diagrams/layout.svg)\n");
    let opts = TerminalOptions {
        width: 80,
        color: false,
        base_dir: PathBuf::from("docs"),
    };
    let out = terminal::render(&doc, &opts);
    let path = out.trim_end().rsplit(" → ").next().expect("figure line");
    assert!(Path::new(path).is_absolute(), "{out}");
    assert!(path.ends_with("docs/diagrams/layout.svg"), "{out}");
}

#[test]
fn terminal_text_figure_is_inline_with_caption() {
    let out = terminal::render(&load("brief"), &terminal_opts(72, false));
    let caption = out
        .lines()
        .position(|l| l == "Figure: Record layout on disk")
        .expect("caption");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[caption + 1], "┌─");
    assert_eq!(
        lines[caption + 2],
        "│ +----------+-----------+-------------+"
    );
}

// ---------------------------------------------------------------------------------------------
// 6.3 HTML.

fn sources<'a>(brief: &'a Document, guide: &'a Document, dir: &'a Path) -> [Source<'a>; 2] {
    [
        Source {
            name: "brief",
            title: "Brief",
            document: brief,
            base_dir: dir,
        },
        Source {
            name: "guide",
            title: "Guide",
            document: guide,
            base_dir: dir,
        },
    ]
}

/// Replaces the embedded stylesheet so page snapshots stay readable.
fn redact_style(page: &str) -> String {
    let start = page.find("<style>").expect("style") + "<style>".len();
    let end = page.find("</style>").expect("style end");
    format!("{}\n[stylesheet]\n{}", &page[..start], &page[end..])
}

#[test]
fn html_single_document() {
    let dir = fixture_dir();
    let guide = load("guide");
    let page = html::render_page(
        "Toy key-value store: guide",
        &[Source {
            name: "guide",
            title: "Guide",
            document: &guide,
            base_dir: &dir,
        }],
    );
    // A single document keeps plain GitHub anchors.
    assert!(page.contains("<h2 id=\"milestone-1-parse-and-print\">"));
    insta::assert_snapshot!(redact_style(&page));
}

#[test]
fn html_brief_and_guide() {
    let dir = fixture_dir();
    let (brief, guide) = (load("brief"), load("guide"));
    let page = html::render_page("Toy key-value store", &sources(&brief, &guide, &dir));
    // Links between the documents resolve inside the page.
    assert!(page.contains("href=\"#guide-milestone-1-parse-and-print\""));
    assert!(page.contains("<h2 id=\"guide-milestone-1-parse-and-print\">"));
    assert!(page.contains("href=\"#doc-brief\""));
    insta::assert_snapshot!(redact_style(&page));
}

/// Scenario "Offline HTML": all text and diagrams are in the page, and nothing is loaded from
/// the network.
#[test]
fn html_loads_no_remote_resources() {
    let dir = fixture_dir();
    let (brief, guide) = (load("brief"), load("guide"));
    let page = html::render_page("Toy key-value store", &sources(&brief, &guide, &dir));

    let remote = remote_resource_refs(&page);
    assert!(remote.is_empty(), "remote resources: {remote:#?}");

    // Diagrams are inlined, with ids made unique per figure.
    assert_eq!(page.matches("<svg ").count(), 2);
    assert!(page.contains("id=\"hf-brief-fig1-my-svg\""));
    assert!(page.contains("id=\"hf-guide-fig1-my-svg\""));
    assert!(page.contains("url(#hf-brief-fig1-my-svg_arrow)"));
    assert!(!page.contains("@import"));
    // Ordinary links to sources are fine.
    assert!(page.contains("<a href=\"https://example.com/docs\">"));
    // A remote image becomes a link instead of a load; raw HTML loses its remote src.
    assert!(page.contains("Remote image not embedded"));
    assert!(page.contains(
        "Remote image not embedded: <a href=\"https://example.com/pixel.png\">pixel</a>"
    ));
    // The page is self-contained: one inline stylesheet, light/dark and print rules.
    assert!(!page.contains("<link"));
    assert!(!page.contains("<script"));
    assert!(page.contains("prefers-color-scheme: dark"));
    assert!(page.contains("@media print"));
    assert!(page.contains("break-before: page"));
    assert!(page.contains("<title>Toy key-value store</title>"));
}

#[test]
fn html_stylesheet_has_no_remote_loads() {
    let css = html::stylesheet();
    assert!(!css.contains("@import"));
    assert!(!css.contains("url("));
}

#[test]
fn html_missing_diagram_is_reported_in_page() {
    let dir = tempfile::tempdir().unwrap();
    let doc = Document::parse("![Gone](diagrams/gone.svg)\n");
    let out = html::render_articles(&[Source {
        name: "brief",
        title: "Brief",
        document: &doc,
        base_dir: dir.path(),
    }]);
    assert!(
        out.contains("Missing image: <code>diagrams/gone.svg</code>"),
        "{out}"
    );
}

// ---------------------------------------------------------------------------------------------
// 6.4 Typst.

fn typst_body(source: &str) -> &str {
    let template_end =
        source.find(typst::TEMPLATE).expect("template embedded") + typst::TEMPLATE.len();
    &source[template_end..]
}

#[test]
fn typst_brief_and_guide() {
    let dir = fixture_dir();
    let (brief, guide) = (load("brief"), load("guide"));
    let source = typst::render(
        &meta(),
        &sources(&brief, &guide, &dir),
        &TypstOptions { root: dir.clone() },
    );
    assert!(source.starts_with("// Generated by handforge"));
    insta::assert_snapshot!(typst_body(&source));
}

#[test]
fn typst_paths_are_relative_to_root() {
    let dir = fixture_dir();
    let brief = load("brief");
    let parent = dir.parent().unwrap().to_path_buf();
    let source = typst::render(
        &TypstMetadata::default(),
        &[Source {
            name: "brief",
            title: "Brief",
            document: &brief,
            base_dir: &dir,
        }],
        &TypstOptions { root: parent },
    );
    assert!(source.contains("hf-image(\"toy-kv/diagrams/architecture.svg\""));
}

#[test]
fn typst_common_root_contains_documents() {
    let dir = fixture_dir();
    let (brief, guide) = (load("brief"), load("guide"));
    assert_eq!(
        typst::common_root(&sources(&brief, &guide, &dir)),
        absolute_path(&dir)
    );
}

#[test]
fn typst_metadata_from_manifest() {
    let manifest: handforge_core::model::ChallengeManifest = toml::from_str(
        r#"
schema = 1
id = "toy-kv"
title = "Toy key-value store"
status = "draft"
difficulty = 2
hours = { core = 6, stretch = 4 }
kind = "systems"
real_world_system = "a toy cache"
topics = ["storage/append-log"]
"#,
    )
    .unwrap();
    let meta = TypstMetadata::from_manifest(&manifest, Some(3));
    assert_eq!(meta.title, "Toy key-value store");
    assert_eq!(meta.difficulty, Some(2));
    assert_eq!(meta.hours_core, Some(6.0));
    assert_eq!(meta.hours_stretch, Some(4.0));
    assert_eq!(meta.week, Some(3));
}

/// Compiles the fixture to a PDF when `typst` is installed (CI installs it).
#[test]
fn typst_compiles_to_pdf() {
    if typst::find_typst().is_none() {
        eprintln!("note: `typst` is not on PATH; skipping the PDF compile test");
        return;
    }
    let dir = fixture_dir();
    let (brief, guide) = (load("brief"), load("guide"));
    let out = tempfile::tempdir().unwrap();
    let pdf = out.path().join("toy-kv.pdf");
    let warnings = typst::render_pdf(&meta(), &sources(&brief, &guide, &dir), &pdf)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(
        !warnings.contains("warning"),
        "typst printed warnings:\n{warnings}"
    );
    let bytes = std::fs::read(&pdf).unwrap();
    assert!(bytes.starts_with(b"%PDF-"), "not a PDF");

    // A single document without metadata compiles too.
    let pdf = out.path().join("guide.pdf");
    typst::render_pdf(
        &TypstMetadata {
            title: "Guide".into(),
            ..TypstMetadata::default()
        },
        &[Source {
            name: "guide",
            title: "Guide",
            document: &guide,
            base_dir: &dir,
        }],
        &pdf,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF-"));
}

// ---------------------------------------------------------------------------------------------
// Edge cases: markup that is special in Typst, HTML or the terminal.

fn edge_source<'a>(doc: &'a Document, dir: &'a Path) -> [Source<'a>; 1] {
    [Source {
        name: "edge",
        title: "Edge cases",
        document: doc,
        base_dir: dir,
    }]
}

#[test]
fn edge_cases_terminal() {
    let out = terminal::render(&load("edge"), &terminal_opts(64, false));
    insta::assert_snapshot!(out);
}

#[test]
fn edge_cases_html() {
    let dir = fixture_dir();
    let doc = load("edge");
    let out = html::render_articles(&edge_source(&doc, &dir));
    assert!(remote_resource_refs(&out).is_empty());
    insta::assert_snapshot!(out);
}

#[test]
fn edge_cases_typst() {
    let dir = fixture_dir();
    let doc = load("edge");
    let source = typst::render(
        &TypstMetadata {
            title: "Edge #cases \"quoted\" \\ [x]".into(),
            topics: vec!["a/b".into()],
            ..TypstMetadata::default()
        },
        &edge_source(&doc, &dir),
        &TypstOptions { root: dir.clone() },
    );
    insta::assert_snapshot!(typst_body(&source));

    if typst::find_typst().is_none() {
        eprintln!("note: `typst` is not on PATH; skipping the edge-case PDF compile");
        return;
    }
    let out = tempfile::tempdir().unwrap();
    let pdf = out.path().join("edge.pdf");
    let warnings = typst::compile(&source, &dir, &pdf).unwrap_or_else(|e| panic!("{e}"));
    assert!(
        !warnings.contains("warning"),
        "typst printed warnings:\n{warnings}"
    );
    assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF-"));
}
