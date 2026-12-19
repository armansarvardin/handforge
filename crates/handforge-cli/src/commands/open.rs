//! `handforge open [brief|guide|review] [--challenge <id>] [--viewer …]`:
//! read an unlocked challenge's documents in the terminal, a browser, a PDF
//! viewer or the learner's editor.
//!
//! Locked challenges are refused. Before completion the review shows only
//! its questions.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result};
use handforge_content::load::LoadedChallenge;
use handforge_content::markdown::Document;
use handforge_content::render::typst::find_typst;
use handforge_content::render::{Source, html, terminal};
use handforge_content::review;
use handforge_core::config::Viewer;

use crate::cli::{DocKind, Global, OpenArgs, ViewerArg};
use crate::docs;
use crate::exit::{refused, usage};
use crate::session::Session;

/// Cached renderings live under `.handforge/cache/` in the workspace.
const CACHE: &str = ".handforge/cache";

pub fn run(g: &Global, a: OpenArgs) -> Result<ExitCode> {
    let s = Session::open(g)?;
    let id = s.unlocked_challenge(a.challenge.as_deref())?;
    let ch = s.content.get(&id).with_context(|| {
        format!("`{id}` is not in the installed content; run `handforge update`")
    })?;
    let doc = a.doc.unwrap_or(DocKind::Brief);
    let viewer = match a.viewer {
        Some(v) => v,
        None => match s.ws.config.viewer {
            Viewer::Terminal => ViewerArg::Terminal,
            Viewer::Html => ViewerArg::Html,
            // The review has no PDF; read it in the terminal instead.
            Viewer::Pdf if doc == DocKind::Review => ViewerArg::Terminal,
            Viewer::Pdf => ViewerArg::Pdf,
        },
    };
    let completed = s.progress().get(&id).is_some_and(|c| c.completed.is_some());
    let text = read_doc(ch, doc, completed)?;
    let cache = s.ws.root.join(CACHE);
    match viewer {
        ViewerArg::Terminal => {
            let document = Document::parse(&text);
            let mut opts = terminal::TerminalOptions::new(&ch.dir);
            opts.width = terminal::detect_width();
            terminal::page(&terminal::render(&document, &opts))?;
        }
        ViewerArg::Html => {
            let document = Document::parse(&text);
            let source = Source {
                name: doc.name(),
                title: doc.title(),
                document: &document,
                base_dir: &ch.dir,
            };
            let page_title = format!("{} — {}", ch.manifest.title, doc.title());
            let page = html::render_page(&page_title, &[source]);
            let path = docs::write_file(
                &cache.join("html").join(format!("{id}-{}.html", doc.name())),
                &page,
            )?;
            docs::open_external(&path)?;
        }
        ViewerArg::Pdf => {
            let path = pdf(&s, ch, doc, &cache)?;
            docs::open_external(&path)?;
        }
        ViewerArg::Markdown => {
            let path = markdown_file(&s, ch, doc, completed, &text, &cache)?;
            docs::open_in_editor(&path)?;
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// The Markdown of a document, with review answers removed before completion.
fn read_doc(ch: &LoadedChallenge, doc: DocKind, completed: bool) -> Result<String> {
    let path = ch.dir.join(format!("{}.md", doc.name()));
    let text = std::fs::read_to_string(&path).map_err(|e| {
        refused(format!(
            "`{}` has no {} in the installed content ({e}); run `handforge update`",
            ch.manifest.id,
            doc.name()
        ))
    })?;
    Ok(if doc == DocKind::Review && !completed {
        review::questions_only(&text)
    } else {
        text
    })
}

/// The PDF of a brief or guide: the prebuilt one from the content, or one
/// rendered into the cache when `typst` is installed.
fn pdf(s: &Session, ch: &LoadedChallenge, doc: DocKind, cache: &Path) -> Result<PathBuf> {
    let id = &ch.manifest.id;
    if doc == DocKind::Review {
        return Err(usage(
            "the review has no PDF; open it with `--viewer terminal` or `--viewer html`",
        ));
    }
    let prebuilt = ch.dir.join(format!("{}.pdf", doc.name()));
    if prebuilt.is_file() {
        return Ok(prebuilt);
    }
    if find_typst().is_none() {
        return Err(refused(format!(
            "the PDF of the {} of `{id}` is unavailable: the installed content has no prebuilt PDF and the PDF toolchain (`typst`) is not installed. Open it as HTML instead: `handforge open {} --challenge {id} --viewer html`",
            doc.name(),
            doc.name()
        )));
    }
    let out = cache.join("pdf").join(format!("{id}-{}.pdf", doc.name()));
    let week = s.progress().get(id).map(|c| c.seq);
    docs::render_pdf(ch, doc.name(), doc.title(), week, &out).map_err(|e| {
        refused(format!(
            "cannot render the PDF of the {}: {e}. Open it as HTML instead: `handforge open {} --viewer html`",
            doc.name(),
            doc.name()
        ))
    })?;
    Ok(out)
}

/// The Markdown file to open in the editor: the started challenge's copy in
/// `docs/` if there is one, else the installed source. Before completion the
/// review is a questions-only copy in the cache.
fn markdown_file(
    s: &Session,
    ch: &LoadedChallenge,
    doc: DocKind,
    completed: bool,
    text: &str,
    cache: &Path,
) -> Result<PathBuf> {
    let id = &ch.manifest.id;
    if doc == DocKind::Review {
        if completed {
            return Ok(ch.dir.join("review.md"));
        }
        return docs::write_file(&cache.join("md").join(format!("{id}-review.md")), text);
    }
    let name = format!("{}.md", doc.name());
    if let Some(started) = s.progress().get(id).and_then(|c| c.started.clone()) {
        let mut copy = s.ws.root.join(&started.dir).join("docs");
        if let Some(arc) = &ch.manifest.arc {
            copy = copy.join(format!("part-{}", arc.part));
        }
        let copy = copy.join(&name);
        if copy.is_file() {
            return Ok(copy);
        }
    }
    Ok(ch.dir.join(name))
}
