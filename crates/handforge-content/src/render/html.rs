//! HTML renderer: one self-contained page with inlined SVG diagrams, an embedded light/dark
//! theme, a print stylesheet and highlighted code. The page loads nothing from the network.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::ops::Range;
use std::path::Path;

use syntect::highlighting::{FontStyle, Highlighter, Style as SynStyle};
use syntect::parsing::{ParseState, ScopeStack};
use syntect::util::LinesWithEndings;
use two_face::theme::EmbeddedThemeName;

use super::{Anchors, LinkTarget, Source, find_syntax, id_fragment, is_remote, resolve_local};
use crate::markdown::{
    Alignment, Block, Callout, CodeBlock, Footnote, Heading, ImageFigure, Inline, List, Table,
    TextFigure,
};

/// The embedded theme (`templates/html/theme.css`).
pub const THEME_CSS: &str = include_str!("../../../../templates/html/theme.css");

const LIGHT_THEME: EmbeddedThemeName = EmbeddedThemeName::Github;
const DARK_THEME: EmbeddedThemeName = EmbeddedThemeName::OneHalfDark;

/// Renders one or more documents into a complete HTML page.
///
/// With several documents (brief and guide), each becomes an `<article>` and the print
/// stylesheet starts each one on a new page. Heading ids are then prefixed with the document
/// name (`guide-milestone-1-parse-and-print`); with a single document they are the plain
/// GitHub slugs, so `guide.html#milestone-1-parse-and-print` works.
pub fn render_page(title: &str, sources: &[Source<'_>]) -> String {
    let mut out = String::new();
    out.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    out.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    out.push_str("<meta name=\"color-scheme\" content=\"light dark\">\n");
    out.push_str("<meta name=\"generator\" content=\"handforge\">\n");
    let _ = writeln!(out, "<title>{}</title>", escape(title));
    out.push_str("<style>\n");
    out.push_str(&stylesheet());
    out.push_str("</style>\n</head>\n<body>\n<main class=\"hf-page\">\n");
    out.push_str(&render_articles(sources));
    out.push_str("</main>\n</body>\n</html>\n");
    out
}

/// Renders the `<article>` elements of a page without the surrounding document and stylesheet.
pub fn render_articles(sources: &[Source<'_>]) -> String {
    let anchors = Anchors::new(sources, sources.len() > 1);
    let mut out = String::new();
    for source in sources {
        let mut writer = Writer {
            out: String::new(),
            anchors: &anchors,
            doc: source.name,
            base_dir: source.base_dir,
            footnotes: &source.document.footnotes,
            figure_count: 0,
            fnref_counts: HashMap::new(),
            prefix: if sources.len() > 1 {
                format!("{}-", id_fragment(source.name))
            } else {
                String::new()
            },
        };
        let _ = writeln!(
            out,
            "<article class=\"hf-doc\" id=\"{}\">",
            anchors.doc_id(source.name)
        );
        writer.blocks(&source.document.blocks, false);
        writer.footnote_section();
        out.push_str(&writer.out);
        out.push_str("</article>\n");
    }
    out
}

/// The full embedded stylesheet: the theme plus code highlighting colors.
pub fn stylesheet() -> String {
    let mut css = String::from(THEME_CSS);
    let light = super::theme(LIGHT_THEME);
    let dark = super::theme(DARK_THEME);
    css.push_str("\n/* Code colors come from the bundled syntect themes. */\n");
    if let Some(fg) = light.settings.foreground {
        let _ = writeln!(css, ".hf-code {{ color: {}; }}", hex(fg));
    }
    if let Some(fg) = dark.settings.foreground {
        let _ = writeln!(
            css,
            "@media screen and (prefers-color-scheme: dark) {{ .hf-code {{ color: {}; }} }}",
            hex(fg)
        );
    }
    css
}

/// Finds references that would make a browser load a remote resource: `src`, `srcset`, `href`
/// (outside `<a>`), `data`, `poster` and similar attributes, CSS `url(...)` and `@import`, when
/// they point at `http://`, `https://` or `//` URLs. Ordinary `<a href="https://…">` links are
/// allowed. Each finding is a short description such as `<script src="https://…">`.
pub fn remote_resource_refs(html: &str) -> Vec<String> {
    let mut found = Vec::new();
    for tag in scan_tags(html) {
        for attr in &tag.attrs {
            let value = &html[attr.value.clone()];
            if attr.name == "style" {
                found.extend(
                    css_remote_refs(value)
                        .into_iter()
                        .map(|r| format!("<{} style=\"…{r}…\">", tag.name)),
                );
            } else if is_resource_attr(&tag.name, &attr.name) && attr_is_remote(&attr.name, value) {
                found.push(format!("<{} {}=\"{value}\">", tag.name, attr.name));
            }
        }
        if let Some(raw) = &tag.raw_text
            && tag.name == "style"
        {
            found.extend(
                css_remote_refs(&html[raw.clone()])
                    .into_iter()
                    .map(|r| format!("<style>…{r}…</style>")),
            );
        }
    }
    found
}

// ---------------------------------------------------------------------------------------------
// Writer.

struct Writer<'a> {
    out: String,
    anchors: &'a Anchors,
    doc: &'a str,
    base_dir: &'a Path,
    footnotes: &'a [Footnote],
    figure_count: usize,
    fnref_counts: HashMap<usize, usize>,
    /// Prefix for footnote and diagram ids (empty for a single document).
    prefix: String,
}

impl Writer<'_> {
    fn blocks(&mut self, blocks: &[Block], tight: bool) {
        for block in blocks {
            self.block(block, tight);
        }
    }

    fn block(&mut self, block: &Block, tight: bool) {
        match block {
            Block::Heading(h) => self.heading(h),
            Block::Paragraph(p) => {
                if tight {
                    self.inlines(&p.content);
                    self.out.push('\n');
                } else {
                    self.out.push_str("<p>");
                    self.inlines(&p.content);
                    self.out.push_str("</p>\n");
                }
            }
            Block::Code(code) => self.code(code),
            Block::TextFigure(figure) => self.text_figure(figure),
            Block::ImageFigure(figure) => self.image_figure(figure),
            Block::Quote(inner) => {
                self.out.push_str("<blockquote>\n");
                self.blocks(inner, false);
                self.out.push_str("</blockquote>\n");
            }
            Block::Callout(callout) => self.callout(callout),
            Block::List(list) => self.list(list),
            Block::Table(table) => self.table(table),
            Block::Rule => self.out.push_str("<hr>\n"),
            Block::Html(html) => {
                self.out.push_str(&sanitize_html(html));
                if !html.ends_with('\n') {
                    self.out.push('\n');
                }
            }
        }
    }

    fn heading(&mut self, h: &Heading) {
        let id = self.anchors.heading_id(self.doc, &h.anchor);
        let _ = write!(self.out, "<h{} id=\"{}\">", h.level, escape(&id));
        self.inlines(&h.content);
        let _ = writeln!(self.out, "</h{}>", h.level);
    }

    fn code(&mut self, code: &CodeBlock) {
        let lang = code.lang.as_deref();
        match lang {
            Some(lang) => {
                let _ = write!(
                    self.out,
                    "<pre class=\"hf-code\" data-lang=\"{}\"><code>",
                    escape(lang)
                );
            }
            None => self.out.push_str("<pre class=\"hf-code\"><code>"),
        }
        self.out.push_str(&highlight(&code.code, lang));
        self.out.push_str("</code></pre>\n");
    }

    fn text_figure(&mut self, figure: &TextFigure) {
        self.out
            .push_str("<figure class=\"hf-figure hf-text-figure\">\n<pre class=\"hf-code\"><code>");
        self.out.push_str(&escape(&figure.body));
        self.out.push_str("</code></pre>\n<figcaption>");
        self.inlines(&figure.caption);
        self.out.push_str("</figcaption>\n</figure>\n");
    }

    fn image_figure(&mut self, figure: &ImageFigure) {
        self.figure_count += 1;
        self.out.push_str("<figure class=\"hf-figure\">\n");
        let media = self.media(&figure.src, &figure.caption, true);
        self.out.push_str(&media);
        if !figure.caption.is_empty() {
            let _ = writeln!(
                self.out,
                "<figcaption>{}</figcaption>",
                escape(&figure.caption)
            );
        }
        self.out.push_str("</figure>\n");
    }

    /// The embedded form of an image: inline SVG, a data URI for raster images, or a notice.
    fn media(&mut self, src: &str, alt: &str, block: bool) -> String {
        if is_remote(src) {
            return format!(
                "<span class=\"hf-missing\">Remote image not embedded: <a href=\"{}\">{}</a></span>",
                escape(src),
                escape(if alt.is_empty() { src } else { alt })
            );
        }
        let path = resolve_local(self.base_dir, src);
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        let missing = || {
            format!(
                "<span class=\"hf-missing\">Missing image: <code>{}</code></span>",
                escape(src)
            )
        };
        if ext == "svg" && block {
            let Ok(svg) = std::fs::read_to_string(&path) else {
                return missing();
            };
            let prefix = format!("hf-{}fig{}-", self.prefix, self.figure_count);
            return match embed_svg(&svg, &prefix) {
                Some(svg) => format!("<div class=\"hf-diagram\">\n{svg}\n</div>\n"),
                None => missing(),
            };
        }
        let mime = match ext.as_str() {
            "svg" => "image/svg+xml",
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            _ => return missing(),
        };
        let Ok(bytes) = std::fs::read(&path) else {
            return missing();
        };
        let img = format!(
            "<img src=\"data:{mime};base64,{}\" alt=\"{}\">",
            base64(&bytes),
            escape(alt)
        );
        if block {
            format!("<div class=\"hf-diagram\">{img}</div>\n")
        } else {
            img
        }
    }

    fn callout(&mut self, callout: &Callout) {
        let kind = callout.kind.as_str();
        let _ = writeln!(
            self.out,
            "<div class=\"hf-callout hf-callout-{kind}\" role=\"note\">\n<p class=\"hf-callout-title\">{}</p>",
            callout.kind.label()
        );
        self.blocks(&callout.blocks, false);
        self.out.push_str("</div>\n");
    }

    fn list(&mut self, list: &List) {
        let tasks = list.is_task_list();
        let class = if tasks { " class=\"hf-tasks\"" } else { "" };
        match list.start {
            Some(1) => {
                let _ = writeln!(self.out, "<ol{class}>");
            }
            Some(n) => {
                let _ = writeln!(self.out, "<ol{class} start=\"{n}\">");
            }
            None => {
                let _ = writeln!(self.out, "<ul{class}>");
            }
        }
        for item in &list.items {
            match item.task {
                Some(done) => {
                    let checked = if done { " checked" } else { "" };
                    let _ = write!(
                        self.out,
                        "<li class=\"hf-task\"><input type=\"checkbox\" disabled{checked}> "
                    );
                }
                None => self.out.push_str("<li>"),
            }
            self.blocks(&item.blocks, list.tight);
            trim_trailing_newline(&mut self.out);
            self.out.push_str("</li>\n");
        }
        self.out.push_str(if list.start.is_some() {
            "</ol>\n"
        } else {
            "</ul>\n"
        });
    }

    fn table(&mut self, table: &Table) {
        let align = |i: usize| match table.alignments.get(i) {
            Some(Alignment::Left) => " style=\"text-align: left\"",
            Some(Alignment::Center) => " style=\"text-align: center\"",
            Some(Alignment::Right) => " style=\"text-align: right\"",
            _ => "",
        };
        self.out
            .push_str("<div class=\"hf-table\">\n<table>\n<thead>\n<tr>\n");
        for (i, cell) in table.header.iter().enumerate() {
            let _ = write!(self.out, "<th{}>", align(i));
            self.inlines(cell);
            self.out.push_str("</th>\n");
        }
        self.out.push_str("</tr>\n</thead>\n<tbody>\n");
        for row in &table.rows {
            self.out.push_str("<tr>\n");
            for (i, cell) in row.iter().enumerate() {
                let _ = write!(self.out, "<td{}>", align(i));
                self.inlines(cell);
                self.out.push_str("</td>\n");
            }
            self.out.push_str("</tr>\n");
        }
        self.out.push_str("</tbody>\n</table>\n</div>\n");
    }

    fn footnote_section(&mut self) {
        if self.footnotes.is_empty() {
            return;
        }
        self.out
            .push_str("<section class=\"hf-footnotes\" role=\"doc-endnotes\">\n<hr>\n<ol>\n");
        for footnote in self.footnotes {
            let _ = writeln!(
                self.out,
                "<li id=\"{}fn-{}\">",
                self.prefix, footnote.number
            );
            self.blocks(&footnote.blocks, false);
            let backref = format!(
                " <a href=\"#{}fnref-{}\" class=\"hf-backref\" aria-label=\"Back to reference {}\">↩</a>",
                self.prefix, footnote.number, footnote.number
            );
            if self.out.ends_with("</p>\n") {
                let at = self.out.len() - "</p>\n".len();
                self.out.insert_str(at, &backref);
            } else {
                self.out.push_str(backref.trim_start());
                self.out.push('\n');
            }
            self.out.push_str("</li>\n");
        }
        self.out.push_str("</ol>\n</section>\n");
    }

    fn inlines(&mut self, inlines: &[Inline]) {
        for inline in inlines {
            self.inline(inline);
        }
    }

    fn inline(&mut self, inline: &Inline) {
        match inline {
            Inline::Text(t) => self.out.push_str(&escape(t)),
            Inline::Code(t) => {
                let _ = write!(self.out, "<code>{}</code>", escape(t));
            }
            Inline::Emphasis(c) => self.wrap("em", c),
            Inline::Strong(c) => self.wrap("strong", c),
            Inline::Strikethrough(c) => self.wrap("del", c),
            Inline::Link(link) => {
                let href = match self.anchors.resolve(self.doc, &link.dest) {
                    LinkTarget::Internal(id) => format!("#{id}"),
                    LinkTarget::External | LinkTarget::Dangling => safe_href(&link.dest),
                };
                let _ = write!(self.out, "<a href=\"{}\"", escape(&href));
                if !link.title.is_empty() {
                    let _ = write!(self.out, " title=\"{}\"", escape(&link.title));
                }
                self.out.push('>');
                self.inlines(&link.content);
                self.out.push_str("</a>");
            }
            Inline::Image(img) => {
                let media = self.media(&img.src, &img.alt, false);
                self.out.push_str(&media);
            }
            Inline::FootnoteRef(r) => {
                let count = self.fnref_counts.entry(r.number).or_insert(0);
                *count += 1;
                let id = if *count == 1 {
                    format!("{}fnref-{}", self.prefix, r.number)
                } else {
                    format!("{}fnref-{}-{}", self.prefix, r.number, count)
                };
                let _ = write!(
                    self.out,
                    "<sup class=\"hf-fnref\"><a href=\"#{}fn-{}\" id=\"{id}\" role=\"doc-noteref\">{}</a></sup>",
                    self.prefix, r.number, r.number
                );
            }
            Inline::Html(html) => self.out.push_str(&sanitize_html(html)),
            Inline::SoftBreak => self.out.push('\n'),
            Inline::HardBreak => self.out.push_str("<br>\n"),
        }
    }

    fn wrap(&mut self, tag: &str, content: &[Inline]) {
        let _ = write!(self.out, "<{tag}>");
        self.inlines(content);
        let _ = write!(self.out, "</{tag}>");
    }
}

fn trim_trailing_newline(s: &mut String) {
    while s.ends_with('\n') {
        s.pop();
    }
}

/// Escapes text for HTML element content and attribute values.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn safe_href(dest: &str) -> String {
    let lower = dest.trim().to_ascii_lowercase();
    if lower.starts_with("javascript:") || lower.starts_with("vbscript:") {
        "#".into()
    } else {
        dest.to_string()
    }
}

fn hex(c: syntect::highlighting::Color) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
}

// ---------------------------------------------------------------------------------------------
// Code highlighting with two themes at once: every token carries its light color in `--l` and
// its dark color in `--d`; the stylesheet picks one through `prefers-color-scheme`.

fn highlight(code: &str, lang: Option<&str>) -> String {
    let Some(syntax) = find_syntax(lang) else {
        return escape(code);
    };
    let light = Highlighter::new(super::theme(LIGHT_THEME));
    let dark = Highlighter::new(super::theme(DARK_THEME));
    let mut parse = ParseState::new(syntax);
    let mut stack = ScopeStack::new();
    let mut out = String::new();
    let mut run = TokenRun::default();
    for line in LinesWithEndings::from(code) {
        let Ok(ops) = parse.parse_line(line, super::syntax_set()) else {
            run.flush(&mut out);
            out.push_str(&escape(line));
            continue;
        };
        let mut last = 0;
        for (pos, op) in ops {
            if pos > last {
                run.push(&line[last..pos], &stack, &light, &dark, &mut out);
                last = pos;
            }
            if stack.apply(&op).is_err() {
                stack = ScopeStack::new();
            }
        }
        if last < line.len() {
            run.push(&line[last..], &stack, &light, &dark, &mut out);
        }
    }
    run.flush(&mut out);
    out
}

#[derive(Default)]
struct TokenRun {
    style: String,
    text: String,
}

impl TokenRun {
    fn push(
        &mut self,
        text: &str,
        stack: &ScopeStack,
        light: &Highlighter<'_>,
        dark: &Highlighter<'_>,
        out: &mut String,
    ) {
        let style = if text.trim().is_empty() {
            // Whitespace takes whatever style the run already has.
            self.style.clone()
        } else {
            token_style(
                light.style_for_stack(stack.as_slice()),
                dark.style_for_stack(stack.as_slice()),
            )
        };
        if style != self.style {
            self.flush(out);
            self.style = style;
        }
        self.text.push_str(text);
    }

    fn flush(&mut self, out: &mut String) {
        if self.text.is_empty() {
            return;
        }
        if self.style.is_empty() {
            out.push_str(&escape(&self.text));
        } else {
            let _ = write!(
                out,
                "<span style=\"{}\">{}</span>",
                self.style,
                escape(&self.text)
            );
        }
        self.text.clear();
    }
}

fn token_style(light: SynStyle, dark: SynStyle) -> String {
    let mut style = format!("--l:{};--d:{}", hex(light.foreground), hex(dark.foreground));
    let flags = [(light.font_style, "l"), (dark.font_style, "d")];
    for (font, side) in flags {
        if font.contains(FontStyle::ITALIC) {
            let _ = write!(style, ";--{side}i:italic");
        }
        if font.contains(FontStyle::BOLD) {
            let _ = write!(style, ";--{side}b:bold");
        }
    }
    style
}

// ---------------------------------------------------------------------------------------------
// SVG embedding.

/// Prepares an SVG file for inlining: drops the XML prolog, scripts, event handlers, `@import`
/// rules and remote references, and prefixes element ids (and the references to them) so several
/// diagrams on one page cannot collide.
fn embed_svg(svg: &str, prefix: &str) -> Option<String> {
    let start = find_ci(svg, "<svg")?;
    let end = rfind_ci(svg, "</svg>")? + "</svg>".len();
    if end <= start {
        return None;
    }
    Some(rewrite_markup(&svg[start..end], Some(prefix)))
}

/// Removes remote resource loads, scripts and event handlers from author-written raw HTML, so the
/// page stays offline even when a document embeds `<img src="https://…">`.
fn sanitize_html(html: &str) -> String {
    rewrite_markup(html, None)
}

fn rewrite_markup(markup: &str, id_prefix: Option<&str>) -> String {
    let tags = scan_tags(markup);
    let ids: HashSet<&str> = match id_prefix {
        Some(_) => tags
            .iter()
            .flat_map(|t| t.attrs.iter())
            .filter(|a| a.name == "id")
            .map(|a| &markup[a.value.clone()])
            .filter(|v| is_simple_id(v))
            .collect(),
        None => HashSet::new(),
    };
    let prefix = id_prefix.unwrap_or("");

    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for tag in &tags {
        if tag.name == "script" {
            let end = tag.raw_text.as_ref().map_or(tag.end, |raw| {
                markup[raw.end..]
                    .find('>')
                    .map_or(markup.len(), |i| raw.end + i + 1)
            });
            edits.push((tag.start..end, String::new()));
            continue;
        }
        if id_prefix.is_none()
            && tag.name == "img"
            && let Some(src) = tag.attrs.iter().find(|a| a.name == "src")
            && is_remote(&markup[src.value.clone()])
        {
            // An author-written remote image becomes a link, like a Markdown remote image.
            let alt = tag
                .attrs
                .iter()
                .find(|a| a.name == "alt")
                .map(|a| &markup[a.value.clone()])
                .filter(|a| !a.is_empty())
                .unwrap_or("image");
            edits.push((
                tag.start..tag.end,
                format!(
                    "<span class=\"hf-missing\">Remote image not embedded: <a href=\"{}\">{}</a></span>",
                    &markup[src.value.clone()],
                    alt
                ),
            ));
            continue;
        }
        for attr in &tag.attrs {
            let value = &markup[attr.value.clone()];
            let replacement = if attr.name == "id" {
                ids.contains(value).then(|| format!("{prefix}{value}"))
            } else if attr.name.starts_with("on")
                || (is_resource_attr(&tag.name, &attr.name) && attr_is_remote(&attr.name, value))
            {
                // Event handlers and remote resource references are dropped.
                Some(String::new())
            } else if attr.name == "aria-labelledby" || attr.name == "aria-describedby" {
                let mapped: Vec<String> = value
                    .split_whitespace()
                    .map(|v| {
                        if ids.contains(v) {
                            format!("{prefix}{v}")
                        } else {
                            v.to_string()
                        }
                    })
                    .collect();
                Some(mapped.join(" "))
            } else if attr.name == "style" {
                Some(prefix_refs(&strip_remote_css(value), &ids, prefix))
            } else {
                Some(prefix_refs(value, &ids, prefix))
            };
            if let Some(replacement) = replacement
                && replacement != value
            {
                edits.push((attr.value.clone(), escape_attr_value(&replacement)));
            }
        }
        if let Some(raw) = &tag.raw_text
            && tag.name == "style"
        {
            let css = strip_remote_css(&markup[raw.clone()]);
            let css = prefix_refs(&css, &ids, prefix);
            if css != markup[raw.clone()] {
                edits.push((raw.clone(), css));
            }
        }
    }
    if edits.is_empty() {
        return markup.to_string();
    }
    edits.sort_by_key(|(r, _)| r.start);
    let mut out = String::with_capacity(markup.len() + edits.len() * prefix.len());
    let mut pos = 0;
    for (range, replacement) in edits {
        if range.start < pos {
            continue;
        }
        out.push_str(&markup[pos..range.start]);
        out.push_str(&replacement);
        pos = range.end;
    }
    out.push_str(&markup[pos..]);
    out
}

fn escape_attr_value(value: &str) -> String {
    value.replace('"', "&quot;")
}

fn is_simple_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Rewrites `#id` references (CSS selectors, `url(#id)`, `href="#id"`) for known ids.
fn prefix_refs(text: &str, ids: &HashSet<&str>, prefix: &str) -> String {
    if !text.contains('#') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('#') {
        out.push_str(&rest[..=i]);
        rest = &rest[i + 1..];
        let len = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
            .unwrap_or(rest.len());
        let ident = &rest[..len];
        if ids.contains(ident) {
            out.push_str(prefix);
        }
        out.push_str(ident);
        rest = &rest[len..];
    }
    out.push_str(rest);
    out
}

/// Removes `@import` rules and remote `url(...)` values from CSS.
fn strip_remote_css(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(i) = find_ci(rest, "@import") {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.find(';').map_or(rest.len(), |e| e + 1);
        rest = &rest[end..];
    }
    out.push_str(rest);

    let css = out;
    let mut out = String::with_capacity(css.len());
    let mut rest = css.as_str();
    while let Some(i) = find_ci(rest, "url(") {
        out.push_str(&rest[..i + 4]);
        rest = &rest[i + 4..];
        let end = rest.find(')').unwrap_or(rest.len());
        let arg = rest[..end].trim().trim_matches(['"', '\'']);
        if !is_remote(arg) {
            out.push_str(&rest[..end]);
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

fn css_remote_refs(css: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = css;
    while let Some(i) = find_ci(rest, "url(") {
        rest = &rest[i + 4..];
        let end = rest.find(')').unwrap_or(rest.len());
        let arg = rest[..end].trim().trim_matches(['"', '\'']);
        if is_remote(arg) {
            found.push(format!("url({arg})"));
        }
        rest = &rest[end..];
    }
    let mut rest = css;
    while let Some(i) = find_ci(rest, "@import") {
        rest = &rest[i + "@import".len()..];
        let arg = rest.trim_start();
        let arg = arg.trim_start_matches(['"', '\'']);
        if is_remote(arg) {
            let end = arg.find(['"', '\'', ';']).unwrap_or(arg.len());
            found.push(format!("@import {}", &arg[..end]));
        }
    }
    found
}

fn is_resource_attr(tag: &str, attr: &str) -> bool {
    if tag == "a" {
        return false;
    }
    matches!(
        attr,
        "src"
            | "srcset"
            | "href"
            | "xlink:href"
            | "data"
            | "poster"
            | "background"
            | "action"
            | "formaction"
            | "manifest"
            | "icon"
    )
}

fn attr_is_remote(attr: &str, value: &str) -> bool {
    if attr == "srcset" {
        value
            .split(',')
            .any(|candidate| is_remote(candidate.trim()))
    } else {
        is_remote(value)
    }
}

fn find_ci(haystack: &str, needle: &str) -> Option<usize> {
    let needle = needle.as_bytes();
    haystack
        .as_bytes()
        .windows(needle.len())
        .position(|w| w.eq_ignore_ascii_case(needle))
}

fn rfind_ci(haystack: &str, needle: &str) -> Option<usize> {
    let needle = needle.as_bytes();
    haystack
        .as_bytes()
        .windows(needle.len())
        .rposition(|w| w.eq_ignore_ascii_case(needle))
}

// ---------------------------------------------------------------------------------------------
// A small tag scanner (enough for generated HTML and SVG files, not a full HTML parser).

struct ScannedTag {
    /// Lower-case tag name.
    name: String,
    start: usize,
    end: usize,
    attrs: Vec<ScannedAttr>,
    /// For `<style>` and `<script>`: the range of the element's text.
    raw_text: Option<Range<usize>>,
}

struct ScannedAttr {
    /// Lower-case attribute name.
    name: String,
    /// The value without its quotes.
    value: Range<usize>,
}

fn scan_tags(html: &str) -> Vec<ScannedTag> {
    let bytes = html.as_bytes();
    let mut tags = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        let start = i;
        if html[i..].starts_with("<!--") {
            i = html[i..].find("-->").map_or(bytes.len(), |e| i + e + 3);
            continue;
        }
        if html[i..].starts_with("<![CDATA[") {
            i = html[i..].find("]]>").map_or(bytes.len(), |e| i + e + 3);
            continue;
        }
        i += 1;
        if i >= bytes.len() || !bytes[i].is_ascii_alphabetic() {
            continue;
        }
        let name_start = i;
        while i < bytes.len()
            && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b':'))
        {
            i += 1;
        }
        let name = html[name_start..i].to_ascii_lowercase();
        let mut attrs = Vec::new();
        // Attributes.
        loop {
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i >= bytes.len() {
                break;
            }
            if bytes[i] == b'>' {
                i += 1;
                break;
            }
            if bytes[i] == b'/' {
                i += 1;
                continue;
            }
            let attr_start = i;
            while i < bytes.len()
                && !bytes[i].is_ascii_whitespace()
                && !matches!(bytes[i], b'=' | b'>' | b'/')
            {
                i += 1;
            }
            let attr_name = html[attr_start..i].to_ascii_lowercase();
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && bytes[i] == b'=' {
                i += 1;
                while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                let value = if i < bytes.len() && matches!(bytes[i], b'"' | b'\'') {
                    let quote = bytes[i];
                    let value_start = i + 1;
                    let value_end = html[value_start..]
                        .find(quote as char)
                        .map_or(bytes.len(), |e| value_start + e);
                    i = (value_end + 1).min(bytes.len());
                    value_start..value_end
                } else {
                    let value_start = i;
                    while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                        i += 1;
                    }
                    value_start..i
                };
                attrs.push(ScannedAttr {
                    name: attr_name,
                    value,
                });
            } else if attr_name.is_empty() {
                i += 1;
            }
        }
        let end = i;
        let mut raw_text = None;
        if name == "style" || name == "script" {
            let close = format!("</{name}");
            let text_end = find_ci(&html[end..], &close).map_or(bytes.len(), |e| end + e);
            raw_text = Some(end..text_end);
            i = text_end;
        }
        tags.push(ScannedTag {
            name,
            start,
            end,
            attrs,
            raw_text,
        });
    }
    tags
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_rfc4648() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn scanner_flags_remote_resources() {
        let html = r#"<a href="https://example.com">ok</a>
<script src="https://cdn.example.com/x.js"></script>
<link rel="stylesheet" href="//cdn.example.com/x.css">
<img src='http://example.com/x.png' alt="x">
<img srcset="a.png 1x, https://example.com/b.png 2x">
<div style="background: url('https://example.com/bg.png')"></div>
<style>@import "https://fonts.example.com/f.css"; p { background: url(local.png) }</style>
<img src="data:image/png;base64,AAAA">"#;
        let found = remote_resource_refs(html);
        assert_eq!(found.len(), 6, "{found:#?}");
        assert!(found.iter().all(|f| !f.contains("example.com\">ok")));
    }

    #[test]
    fn svg_is_sanitized_and_prefixed() {
        let svg = r##"<?xml version="1.0"?>
<!DOCTYPE svg>
<svg id="my-svg" xmlns="http://www.w3.org/2000/svg" aria-labelledby="t-my-svg">
<title id="t-my-svg">x</title>
<style>@import url("https://cdn.example.com/fa.css");#my-svg .node{fill:#fff}</style>
<script>alert(1)</script>
<defs><marker id="arrow"/></defs>
<path marker-end="url(#arrow)" onclick="x()"/>
<image href="https://example.com/x.png"/>
<use href="#arrow"/>
</svg>"##;
        let out = embed_svg(svg, "p-").unwrap();
        assert!(out.starts_with("<svg id=\"p-my-svg\""));
        assert!(out.contains("aria-labelledby=\"p-t-my-svg\""));
        assert!(out.contains("#p-my-svg .node{fill:#fff}"));
        assert!(out.contains("url(#p-arrow)"));
        assert!(out.contains("href=\"#p-arrow\""));
        assert!(!out.contains("<script"));
        assert!(!out.contains("onclick=\"x()\""));
        assert!(!out.contains("@import"));
        assert!(remote_resource_refs(&out).is_empty(), "{out}");
        // The xmlns namespace URI is not a resource load.
        assert!(out.contains("xmlns=\"http://www.w3.org/2000/svg\""));
    }
}
