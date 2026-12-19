//! Terminal renderer: ANSI styling, word wrapping, `syntect` highlighting, and paging.
//!
//! Image figures become `Figure: <caption> → <absolute path>` lines, so the learner can open the
//! SVG; text figures are shown inline under their caption.

use std::cell::Cell;
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use syntect::easy::HighlightLines;
use syntect::highlighting::{Color, FontStyle};
use syntect::util::LinesWithEndings;
use two_face::theme::EmbeddedThemeName;
use unicode_width::UnicodeWidthStr;

use super::{find_syntax, is_remote, resolve_local, theme};
use crate::markdown::{
    Alignment, Block, Callout, CalloutKind, CodeBlock, Document, Heading, ImageFigure, Inline,
    List, Table, TextFigure,
};

/// The pager used when `$PAGER` is not set.
pub const DEFAULT_PAGER: &str = "less -R";

/// The narrowest width the renderer wraps to.
pub const MIN_WIDTH: usize = 20;

/// Options for [`render`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalOptions {
    /// The column to wrap prose at. Code blocks and figure lines are never wrapped.
    pub width: usize,
    /// Emit ANSI escape codes. When `false` the output is plain text.
    pub color: bool,
    /// The directory the document lives in; figure paths are resolved against it.
    pub base_dir: PathBuf,
}

impl TerminalOptions {
    /// Width 80, color decided by [`color_enabled`].
    pub fn new(base_dir: impl Into<PathBuf>) -> Self {
        Self {
            width: 80,
            color: color_enabled(),
            base_dir: base_dir.into(),
        }
    }
}

/// Whether stdout should get ANSI colors: it is a terminal and `NO_COLOR` is unset or empty.
pub fn color_enabled() -> bool {
    std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty()) && io::stdout().is_terminal()
}

/// A comfortable reading width for the current terminal: its width, capped at 100 columns, or 80
/// when stdout is not a terminal.
pub fn detect_width() -> usize {
    match terminal_size::terminal_size() {
        Some((terminal_size::Width(w), _)) => usize::from(w).clamp(MIN_WIDTH, 100),
        None => 80,
    }
}

/// Renders a document for the terminal. The result ends with a newline.
pub fn render(doc: &Document, opts: &TerminalOptions) -> String {
    let renderer = Renderer {
        opts,
        list_depth: Cell::new(0),
    };
    let width = opts.width.max(MIN_WIDTH);
    let mut lines = renderer.blocks(&doc.blocks, width, false);
    if !doc.footnotes.is_empty() {
        lines.push(String::new());
        lines.push(renderer.paint(&"─".repeat(width.min(24)), DIM));
        for footnote in &doc.footnotes {
            let marker = format!("[{}]", footnote.number);
            let indent = UnicodeWidthStr::width(marker.as_str()) + 1;
            let body = renderer.blocks(&footnote.blocks, width.saturating_sub(indent), false);
            lines.extend(hang(&renderer.paint(&marker, FOOTNOTE), indent, body));
        }
    }
    let mut out = String::new();
    for line in lines {
        out.push_str(line.trim_end_matches(' '));
        out.push('\n');
    }
    while out.ends_with("\n\n") {
        out.pop();
    }
    out
}

/// Shows text through `$PAGER` (default `less -R`). When stdout is not a terminal, `$PAGER` is
/// empty, or the pager cannot be started or fails, the text is written to stdout instead.
pub fn page(text: &str) -> io::Result<()> {
    let stdout = io::stdout();
    let is_tty = stdout.is_terminal();
    let pager = std::env::var("PAGER").ok();
    page_with(text, is_tty, pager.as_deref(), &mut stdout.lock())
}

/// [`page`] with its inputs made explicit: `pager` is the `$PAGER` value (`None` when unset) and
/// `fallback` receives the text when paging is skipped or fails.
pub fn page_with(
    text: &str,
    is_tty: bool,
    pager: Option<&str>,
    fallback: &mut dyn Write,
) -> io::Result<()> {
    let command = match pager {
        _ if !is_tty => None,
        None => Some(DEFAULT_PAGER),
        Some(p) if p.trim().is_empty() => None,
        Some(p) => Some(p),
    };
    if let Some(command) = command
        && run_pager(command, text)
    {
        return Ok(());
    }
    fallback.write_all(text.as_bytes())?;
    fallback.flush()
}

/// Runs the pager; `false` when it could not be started or exited unsuccessfully.
fn run_pager(command: &str, text: &str) -> bool {
    let mut parts = command.split_whitespace();
    let Some(program) = parts.next() else {
        return false;
    };
    let Ok(mut child) = Command::new(program)
        .args(parts)
        .stdin(Stdio::piped())
        .spawn()
    else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        // A broken pipe means the reader quit early, which is fine.
        let _ = stdin.write_all(text.as_bytes());
    }
    child.wait().is_ok_and(|status| status.success())
}

// ---------------------------------------------------------------------------------------------
// Styles.

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Style {
    bold: bool,
    dim: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    fg: Option<Fg>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fg {
    /// One of the 16 terminal palette colors.
    Ansi(u8),
    /// A 256-color palette index.
    Fixed(u8),
    Rgb(u8, u8, u8),
}

const PLAIN: Style = Style {
    bold: false,
    dim: false,
    italic: false,
    underline: false,
    strike: false,
    fg: None,
};
const DIM: Style = Style { dim: true, ..PLAIN };
const BOLD: Style = Style {
    bold: true,
    ..PLAIN
};
const FOOTNOTE: Style = Style {
    fg: Some(Fg::Ansi(6)),
    ..PLAIN
};

const fn fg(code: u8) -> Style {
    Style {
        fg: Some(Fg::Ansi(code)),
        ..PLAIN
    }
}

impl Style {
    fn sgr(self) -> String {
        let mut codes: Vec<String> = Vec::new();
        if self.bold {
            codes.push("1".into());
        }
        if self.dim {
            codes.push("2".into());
        }
        if self.italic {
            codes.push("3".into());
        }
        if self.underline {
            codes.push("4".into());
        }
        if self.strike {
            codes.push("9".into());
        }
        match self.fg {
            Some(Fg::Ansi(n)) if n < 8 => codes.push(format!("{}", 30 + n)),
            Some(Fg::Ansi(n)) => codes.push(format!("{}", 90 + (n - 8))),
            Some(Fg::Fixed(n)) => codes.push(format!("38;5;{n}")),
            Some(Fg::Rgb(r, g, b)) => codes.push(format!("38;2;{r};{g};{b}")),
            None => {}
        }
        format!("\x1b[{}m", codes.join(";"))
    }

    fn merge(self, other: Style) -> Style {
        Style {
            bold: self.bold || other.bold,
            dim: self.dim || other.dim,
            italic: self.italic || other.italic,
            underline: self.underline || other.underline,
            strike: self.strike || other.strike,
            fg: other.fg.or(self.fg),
        }
    }
}

fn callout_style(kind: CalloutKind) -> Style {
    match kind {
        CalloutKind::Note => fg(4),
        CalloutKind::Tip => fg(2),
        CalloutKind::Important => fg(5),
        CalloutKind::Warning => fg(3),
        CalloutKind::Caution => fg(1),
    }
}

/// Converts a color from the bundled `ansi` theme, which encodes palette indexes in the alpha
/// channel (as `bat` does): alpha 0 means "palette color `r`", alpha 1 means "default color".
fn syntect_fg(color: Color) -> Option<Fg> {
    match color.a {
        0 if color.r < 16 => Some(Fg::Ansi(color.r)),
        0 => Some(Fg::Fixed(color.r)),
        1 => None,
        _ => Some(Fg::Rgb(color.r, color.g, color.b)),
    }
}

// ---------------------------------------------------------------------------------------------
// Inline layout.

#[derive(Debug, Clone)]
enum Piece {
    Text(String, Style),
    Break,
}

/// A rendered line and its display width.
struct Line {
    text: String,
    width: usize,
}

struct Renderer<'a> {
    opts: &'a TerminalOptions,
    list_depth: Cell<usize>,
}

impl Renderer<'_> {
    fn paint(&self, text: &str, style: Style) -> String {
        if !self.opts.color || style == PLAIN || text.is_empty() {
            text.to_string()
        } else {
            format!("{}{text}\x1b[0m", style.sgr())
        }
    }

    fn inlines(&self, inlines: &[Inline], style: Style, out: &mut Vec<Piece>) {
        for inline in inlines {
            match inline {
                Inline::Text(t) => out.push(Piece::Text(t.clone(), style)),
                Inline::Code(t) => {
                    if self.opts.color {
                        out.push(Piece::Text(t.clone(), style.merge(fg(3))));
                    } else {
                        out.push(Piece::Text(format!("`{t}`"), style));
                    }
                }
                Inline::Emphasis(c) => self.inlines(
                    c,
                    style.merge(Style {
                        italic: true,
                        ..PLAIN
                    }),
                    out,
                ),
                Inline::Strong(c) => self.inlines(c, style.merge(BOLD), out),
                Inline::Strikethrough(c) => {
                    if self.opts.color {
                        self.inlines(
                            c,
                            style.merge(Style {
                                strike: true,
                                ..PLAIN
                            }),
                            out,
                        );
                    } else {
                        out.push(Piece::Text("~~".into(), style));
                        self.inlines(c, style, out);
                        out.push(Piece::Text("~~".into(), style));
                    }
                }
                Inline::Link(link) => {
                    let link_style = style.merge(Style {
                        underline: true,
                        fg: Some(Fg::Ansi(4)),
                        ..PLAIN
                    });
                    self.inlines(&link.content, link_style, out);
                    let text = crate::markdown::plain_text(&link.content);
                    let dest = link.dest.strip_prefix("mailto:").unwrap_or(&link.dest);
                    if !link.dest.starts_with('#') && text.trim() != dest {
                        out.push(Piece::Text(format!(" ({dest})"), style.merge(DIM)));
                    }
                }
                Inline::Image(img) => {
                    let target = if is_remote(&img.src) {
                        img.src.clone()
                    } else {
                        resolve_local(&self.opts.base_dir, &img.src)
                            .display()
                            .to_string()
                    };
                    let alt = if img.alt.is_empty() {
                        "image"
                    } else {
                        &img.alt
                    };
                    out.push(Piece::Text(format!("[{alt} → {target}]"), style.merge(DIM)));
                }
                Inline::FootnoteRef(r) => {
                    out.push(Piece::Text(
                        format!("[{}]", r.number),
                        style.merge(FOOTNOTE),
                    ));
                }
                Inline::Html(html) => {
                    let tag = html.trim().to_ascii_lowercase();
                    if tag.starts_with("<br") {
                        out.push(Piece::Break);
                    }
                }
                Inline::SoftBreak => out.push(Piece::Text(" ".into(), style)),
                Inline::HardBreak => out.push(Piece::Break),
            }
        }
    }

    /// Word-wraps pieces at `width` columns. Words longer than the width are kept whole.
    fn wrap(&self, pieces: &[Piece], width: usize) -> Vec<Line> {
        let mut wrapper = Wrapper::new(width.max(1));
        for piece in pieces {
            match piece {
                Piece::Break => wrapper.hard_break(),
                Piece::Text(text, style) => {
                    for ch in text.chars() {
                        if ch.is_whitespace() {
                            wrapper.space(*style);
                        } else {
                            wrapper.push_char(ch, *style);
                        }
                    }
                }
            }
        }
        wrapper
            .finish()
            .into_iter()
            .map(|segments| {
                let mut text = String::new();
                let mut width = 0;
                for (s, style) in merge_segments(segments) {
                    width += UnicodeWidthStr::width(s.as_str());
                    text.push_str(&self.paint(&s, style));
                }
                Line { text, width }
            })
            .collect()
    }

    fn wrap_inlines(&self, inlines: &[Inline], style: Style, width: usize) -> Vec<Line> {
        let mut pieces = Vec::new();
        self.inlines(inlines, style, &mut pieces);
        self.wrap(&pieces, width)
    }

    // -----------------------------------------------------------------------------------------
    // Blocks.

    fn blocks(&self, blocks: &[Block], width: usize, tight: bool) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for block in blocks {
            let lines = self.block(block, width);
            if lines.is_empty() {
                continue;
            }
            let joins_tightly = tight && !matches!(block, Block::Code(_) | Block::Table(_));
            if !out.is_empty() && !joins_tightly {
                out.push(String::new());
            }
            out.extend(lines);
        }
        out
    }

    fn block(&self, block: &Block, width: usize) -> Vec<String> {
        match block {
            Block::Heading(h) => self.heading(h, width),
            Block::Paragraph(p) => self
                .wrap_inlines(&p.content, PLAIN, width)
                .into_iter()
                .map(|l| l.text)
                .collect(),
            Block::Code(code) => self.code(code),
            Block::TextFigure(figure) => self.text_figure(figure, width),
            Block::ImageFigure(figure) => vec![self.image_figure(figure)],
            Block::Quote(inner) => {
                let bar = self.paint("│ ", DIM);
                self.blocks(inner, width.saturating_sub(2).max(1), false)
                    .into_iter()
                    .map(|l| format!("{bar}{l}"))
                    .collect()
            }
            Block::Callout(callout) => self.callout(callout, width),
            Block::List(list) => self.list(list, width),
            Block::Table(table) => self.table(table, width),
            Block::Rule => vec![self.paint(&"─".repeat(width), DIM)],
            Block::Html(html) => html
                .trim_end()
                .lines()
                .map(|l| self.paint(l, DIM))
                .collect(),
        }
    }

    fn heading(&self, h: &Heading, width: usize) -> Vec<String> {
        let (style, rule, prefix) = match h.level {
            1 => (BOLD.merge(fg(5)), Some("═"), ""),
            2 => (BOLD.merge(fg(6)), Some("─"), ""),
            3 => (BOLD, None, "### "),
            4 => (BOLD, None, "#### "),
            5 => (BOLD, None, "##### "),
            _ => (BOLD, None, "###### "),
        };
        let indent = UnicodeWidthStr::width(prefix);
        let lines = self.wrap_inlines(&h.content, style, width.saturating_sub(indent).max(1));
        let longest = lines.iter().map(|l| l.width).max().unwrap_or(0);
        let mut out: Vec<String> = lines
            .into_iter()
            .enumerate()
            .map(|(i, l)| {
                if i == 0 {
                    format!("{}{}", self.paint(prefix, DIM), l.text)
                } else {
                    format!("{}{}", " ".repeat(indent), l.text)
                }
            })
            .collect();
        if let Some(rule) = rule {
            out.push(self.paint(&rule.repeat(longest.clamp(1, width)), style));
        }
        out
    }

    fn code_lines(&self, code: &str, lang: Option<&str>) -> Vec<String> {
        let code = code
            .strip_suffix('\n')
            .unwrap_or(code)
            .replace('\t', "    ");
        let syntax = if self.opts.color {
            find_syntax(lang)
        } else {
            None
        };
        let Some(syntax) = syntax else {
            return code.lines().map(str::to_string).collect();
        };
        let mut highlighter = HighlightLines::new(syntax, theme(EmbeddedThemeName::Ansi));
        let mut out = Vec::new();
        for line in LinesWithEndings::from(&code) {
            let Ok(ranges) = highlighter.highlight_line(line, super::syntax_set()) else {
                out.push(line.trim_end_matches('\n').to_string());
                continue;
            };
            let mut text = String::new();
            for (style, piece) in ranges {
                let piece = piece.trim_end_matches('\n');
                let st = Style {
                    bold: style.font_style.contains(FontStyle::BOLD),
                    italic: style.font_style.contains(FontStyle::ITALIC),
                    underline: style.font_style.contains(FontStyle::UNDERLINE),
                    fg: syntect_fg(style.foreground),
                    ..PLAIN
                };
                text.push_str(&self.paint(piece, st));
            }
            out.push(text);
        }
        out
    }

    fn framed(&self, label: Option<&str>, body: Vec<String>) -> Vec<String> {
        let mut out = Vec::with_capacity(body.len() + 2);
        let top = match label {
            Some(label) => format!("┌─ {label}"),
            None => "┌─".to_string(),
        };
        out.push(self.paint(&top, DIM));
        let bar = self.paint("│", DIM);
        for line in body {
            if line.is_empty() {
                out.push(bar.clone());
            } else {
                out.push(format!("{bar} {line}"));
            }
        }
        out.push(self.paint("└─", DIM));
        out
    }

    fn code(&self, code: &CodeBlock) -> Vec<String> {
        let body = self.code_lines(&code.code, code.lang.as_deref());
        self.framed(code.lang.as_deref(), body)
    }

    fn text_figure(&self, figure: &TextFigure, width: usize) -> Vec<String> {
        let mut pieces = vec![
            Piece::Text("Figure:".into(), BOLD),
            Piece::Text(" ".into(), PLAIN),
        ];
        self.inlines(
            &figure.caption,
            Style {
                italic: true,
                ..PLAIN
            },
            &mut pieces,
        );
        let mut out: Vec<String> = self
            .wrap(&pieces, width)
            .into_iter()
            .map(|l| l.text)
            .collect();
        let body = self.code_lines(&figure.body, None);
        out.extend(self.framed(None, body));
        out
    }

    fn image_figure(&self, figure: &ImageFigure) -> String {
        let target = if is_remote(&figure.src) {
            figure.src.clone()
        } else {
            resolve_local(&self.opts.base_dir, &figure.src)
                .display()
                .to_string()
        };
        let caption = if figure.caption.is_empty() {
            figure.src.rsplit('/').next().unwrap_or(&figure.src)
        } else {
            &figure.caption
        };
        format!(
            "{} {} → {}",
            self.paint("Figure:", BOLD),
            self.paint(
                caption,
                Style {
                    italic: true,
                    ..PLAIN
                }
            ),
            self.paint(&target, fg(6)),
        )
    }

    fn callout(&self, callout: &Callout, width: usize) -> Vec<String> {
        let style = callout_style(callout.kind);
        let bar = self.paint("│", style);
        let mut out = vec![format!(
            "{bar} {}",
            self.paint(callout.kind.label(), style.merge(BOLD))
        )];
        for line in self.blocks(&callout.blocks, width.saturating_sub(2).max(1), false) {
            if line.is_empty() {
                out.push(bar.clone());
            } else {
                out.push(format!("{bar} {line}"));
            }
        }
        out
    }

    fn list(&self, list: &List, width: usize) -> Vec<String> {
        let depth = self.list_depth.get();
        self.list_depth.set(depth + 1);
        let bullet = ["•", "◦", "▪"][depth % 3];
        let markers: Vec<(String, Style)> = list
            .items
            .iter()
            .enumerate()
            .map(|(i, item)| match (item.task, list.start) {
                (Some(true), _) => ("[x]".to_string(), fg(2)),
                (Some(false), _) => ("[ ]".to_string(), PLAIN),
                (None, Some(start)) => (format!("{}.", start + i as u64), DIM),
                (None, None) => (bullet.to_string(), DIM),
            })
            .collect();
        let marker_width = markers
            .iter()
            .map(|(m, _)| UnicodeWidthStr::width(m.as_str()))
            .max()
            .unwrap_or(1);
        let indent = marker_width + 1;
        let mut out = Vec::new();
        for (item, (marker, style)) in list.items.iter().zip(markers) {
            if !list.tight && !out.is_empty() {
                out.push(String::new());
            }
            let pad = marker_width - UnicodeWidthStr::width(marker.as_str());
            let marker = if list.start.is_some() && item.task.is_none() {
                format!("{}{}", " ".repeat(pad), self.paint(&marker, style))
            } else {
                format!("{}{}", self.paint(&marker, style), " ".repeat(pad))
            };
            let body = self.blocks(
                &item.blocks,
                width.saturating_sub(indent).max(1),
                list.tight,
            );
            out.extend(hang(&marker, indent, body));
        }
        self.list_depth.set(depth);
        out
    }

    fn table(&self, table: &Table, width: usize) -> Vec<String> {
        let columns = table
            .alignments
            .len()
            .max(table.header.len())
            .max(table.rows.iter().map(Vec::len).max().unwrap_or(0));
        if columns == 0 {
            return Vec::new();
        }
        let cell_pieces = |cell: &[Inline], style: Style| {
            let mut pieces = Vec::new();
            self.inlines(cell, style, &mut pieces);
            pieces
        };
        let header: Vec<Vec<Piece>> = (0..columns)
            .map(|i| cell_pieces(table.header.get(i).map_or(&[], |c| c), BOLD))
            .collect();
        let rows: Vec<Vec<Vec<Piece>>> = table
            .rows
            .iter()
            .map(|row| {
                (0..columns)
                    .map(|i| cell_pieces(row.get(i).map_or(&[], |c| c), PLAIN))
                    .collect()
            })
            .collect();

        // Natural widths and the longest word of every column.
        let mut natural = vec![1usize; columns];
        let mut longest_word = vec![1usize; columns];
        for row in std::iter::once(&header).chain(rows.iter()) {
            for (i, pieces) in row.iter().enumerate() {
                let lines = self.wrap(pieces, usize::MAX / 2);
                let w = lines.iter().map(|l| l.width).max().unwrap_or(0);
                natural[i] = natural[i].max(w);
                let words = self.wrap(pieces, 1);
                let lw = words.iter().map(|l| l.width).max().unwrap_or(0);
                longest_word[i] = longest_word[i].max(lw);
            }
        }
        let available = width.saturating_sub(3 * columns + 1).max(columns);
        let mut widths = natural.clone();
        if natural.iter().sum::<usize>() > available {
            let mut order: Vec<usize> = (0..columns).collect();
            order.sort_by_key(|&i| natural[i]);
            let mut remaining = available;
            for (k, &i) in order.iter().enumerate() {
                let share = remaining / (columns - k);
                widths[i] = natural[i].min(share).max(longest_word[i]).max(1);
                remaining = remaining.saturating_sub(widths[i]);
            }
        }

        let border = |left: &str, mid: &str, right: &str| {
            let inner: Vec<String> = widths.iter().map(|w| "─".repeat(w + 2)).collect();
            self.paint(&format!("{left}{}{right}", inner.join(mid)), DIM)
        };
        let bar = self.paint("│", DIM);
        let render_row = |cells: &[Vec<Piece>]| -> Vec<String> {
            let wrapped: Vec<Vec<Line>> = cells
                .iter()
                .enumerate()
                .map(|(i, pieces)| self.wrap(pieces, widths[i]))
                .collect();
            let height = wrapped.iter().map(Vec::len).max().unwrap_or(0).max(1);
            (0..height)
                .map(|line_no| {
                    let mut line = bar.clone();
                    for (i, cell) in wrapped.iter().enumerate() {
                        let (text, w) = cell
                            .get(line_no)
                            .map_or((String::new(), 0), |l| (l.text.clone(), l.width));
                        let gap = widths[i].saturating_sub(w);
                        let align = table.alignments.get(i).copied().unwrap_or(Alignment::None);
                        let (left, right) = match align {
                            Alignment::Right => (gap, 0),
                            Alignment::Center => (gap / 2, gap - gap / 2),
                            Alignment::Left | Alignment::None => (0, gap),
                        };
                        line.push(' ');
                        line.push_str(&" ".repeat(left));
                        line.push_str(&text);
                        line.push_str(&" ".repeat(right));
                        line.push(' ');
                        line.push_str(&bar);
                    }
                    line
                })
                .collect()
        };

        let mut out = vec![border("┌", "┬", "┐")];
        out.extend(render_row(&header));
        out.push(border("├", "┼", "┤"));
        for row in &rows {
            out.extend(render_row(row));
        }
        out.push(border("└", "┴", "┘"));
        out
    }
}

/// Puts `marker` before the first line and indents the rest by `indent` columns.
fn hang(marker: &str, indent: usize, body: Vec<String>) -> Vec<String> {
    if body.is_empty() {
        return vec![marker.to_string()];
    }
    body.into_iter()
        .enumerate()
        .map(|(i, line)| {
            if i == 0 {
                format!("{marker} {line}")
            } else if line.is_empty() {
                line
            } else {
                format!("{}{line}", " ".repeat(indent))
            }
        })
        .collect()
}

fn merge_segments(segments: Vec<(String, Style)>) -> Vec<(String, Style)> {
    let mut out: Vec<(String, Style)> = Vec::with_capacity(segments.len());
    for (text, style) in segments {
        match out.last_mut() {
            Some((last, last_style)) if *last_style == style => last.push_str(&text),
            _ => out.push((text, style)),
        }
    }
    out
}

/// Greedy word wrapper over styled characters.
struct Wrapper {
    width: usize,
    lines: Vec<Vec<(String, Style)>>,
    line: Vec<(String, Style)>,
    line_width: usize,
    word: Vec<(String, Style)>,
    word_width: usize,
    pending_space: Option<Style>,
}

impl Wrapper {
    fn new(width: usize) -> Self {
        Self {
            width,
            lines: Vec::new(),
            line: Vec::new(),
            line_width: 0,
            word: Vec::new(),
            word_width: 0,
            pending_space: None,
        }
    }

    fn push_char(&mut self, ch: char, style: Style) {
        self.word_width += unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
        match self.word.last_mut() {
            Some((text, s)) if *s == style => text.push(ch),
            _ => self.word.push((ch.to_string(), style)),
        }
    }

    fn space(&mut self, style: Style) {
        self.flush_word();
        if self.line_width > 0 {
            self.pending_space = Some(style);
        }
    }

    fn flush_word(&mut self) {
        if self.word.is_empty() {
            return;
        }
        let mut space = match self.pending_space {
            Some(_) if self.line_width > 0 => 1,
            _ => 0,
        };
        if self.line_width > 0 && self.line_width + space + self.word_width > self.width {
            self.lines.push(std::mem::take(&mut self.line));
            self.line_width = 0;
            space = 0;
        }
        if space == 1
            && let Some(style) = self.pending_space
        {
            self.line.push((" ".into(), style));
        }
        self.line.append(&mut self.word);
        self.line_width += space + self.word_width;
        self.word_width = 0;
        self.pending_space = None;
    }

    fn hard_break(&mut self) {
        self.flush_word();
        self.lines.push(std::mem::take(&mut self.line));
        self.line_width = 0;
        self.pending_space = None;
    }

    fn finish(mut self) -> Vec<Vec<(String, Style)>> {
        self.flush_word();
        if !self.line.is_empty() {
            self.lines.push(self.line);
        }
        self.lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(width: usize) -> TerminalOptions {
        TerminalOptions {
            width,
            color: false,
            base_dir: PathBuf::from("/challenge"),
        }
    }

    #[test]
    fn wraps_at_width() {
        let doc = Document::parse(
            "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod.\n",
        );
        let out = render(&doc, &plain(24));
        for line in out.lines() {
            assert!(UnicodeWidthStr::width(line) <= 24, "{line:?}");
        }
        assert_eq!(out.lines().count(), 4);
    }

    #[test]
    fn long_words_stay_whole() {
        let doc = Document::parse("see https://example.com/a/very/long/path/that/does/not/fit\n");
        let out = render(&doc, &plain(20));
        assert!(out.contains("https://example.com/a/very/long/path/that/does/not/fit"));
    }

    #[test]
    fn image_figure_shows_absolute_path() {
        let doc = Document::parse("![Store layout](./diagrams/layout.svg)\n");
        let out = render(&doc, &plain(30));
        assert_eq!(
            out,
            "Figure: Store layout → /challenge/diagrams/layout.svg\n"
        );
    }

    #[test]
    fn no_escape_codes_without_color() {
        let doc = Document::parse(
            "# Title\n\n**bold** `code`\n\n```rust\nfn f() -> u8 { todo!() }\n```\n",
        );
        let out = render(&doc, &plain(40));
        assert!(!out.contains('\x1b'));
        let colored = render(
            &doc,
            &TerminalOptions {
                color: true,
                ..plain(40)
            },
        );
        assert!(colored.contains("\x1b["));
    }

    #[test]
    fn pager_falls_back_when_not_a_tty() {
        let mut out = Vec::new();
        page_with("hello\n", false, Some("definitely-not-a-pager"), &mut out).unwrap();
        assert_eq!(out, b"hello\n");
    }

    #[test]
    fn pager_falls_back_when_it_cannot_start() {
        let mut out = Vec::new();
        page_with(
            "hello\n",
            true,
            Some("handforge-test-missing-pager-binary -R"),
            &mut out,
        )
        .unwrap();
        assert_eq!(out, b"hello\n");
    }

    #[test]
    fn empty_pager_disables_paging() {
        let mut out = Vec::new();
        page_with("hello\n", true, Some(""), &mut out).unwrap();
        assert_eq!(out, b"hello\n");
    }

    #[cfg(unix)]
    #[test]
    fn pager_receives_text() {
        let mut out = Vec::new();
        page_with("hello\n", true, Some("true"), &mut out).unwrap();
        // The pager succeeded, so nothing went to the fallback.
        assert!(out.is_empty());
        let mut out = Vec::new();
        page_with("hello\n", true, Some("false"), &mut out).unwrap();
        assert_eq!(out, b"hello\n");
    }
}
