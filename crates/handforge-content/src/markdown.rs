//! The shared Markdown document model (design D4 and D7).
//!
//! Every renderer (terminal, HTML, Typst) starts from one parse with `pulldown-cmark`, with GFM
//! tables, footnotes, task lists, strikethrough, heading attributes and GitHub alert callouts
//! turned on. On top of the parse, two figure kinds are recognised:
//!
//! - **image figures**: a paragraph that holds a single image, such as `![Ring](diagrams/ring.svg)`;
//! - **text figures**: a paragraph starting with `Figure:` followed directly by a `text` code
//!   block (byte layouts, packet formats).
//!
//! Headings carry GitHub-style anchors (see [`slugify`] and [`Slugger`]), so check failures can
//! link to `guide.md#<slug>`.

use std::collections::HashMap;
use std::ops::Range;

use pulldown_cmark::{
    Alignment as CmAlignment, BlockQuoteKind, CodeBlockKind, Event, Options, Parser, Tag, TagEnd,
};

/// The `pulldown-cmark` options every handforge document is parsed with.
///
/// Lint rules that walk the raw event stream should use the same options, so they see the same
/// structure as the renderers.
pub fn parser_options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_HEADING_ATTRIBUTES
        | Options::ENABLE_GFM
}

/// A parsed Markdown document.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Document {
    pub blocks: Vec<Block>,
    /// Footnote definitions that are referenced, in reference order (`number` 1, 2, …).
    pub footnotes: Vec<Footnote>,
}

/// A block-level element.
#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Heading(Heading),
    Paragraph(Paragraph),
    Code(CodeBlock),
    /// A `Figure:` caption line followed by a `text` code block.
    TextFigure(TextFigure),
    /// A paragraph that holds a single image.
    ImageFigure(ImageFigure),
    /// A plain block quote.
    Quote(Vec<Block>),
    /// A GitHub alert (`> [!NOTE]`, `> [!TIP]`, …).
    Callout(Callout),
    List(List),
    Table(Table),
    Rule,
    /// A raw HTML block, passed through as written.
    Html(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Heading {
    /// 1 to 6.
    pub level: u8,
    pub content: Vec<Inline>,
    /// The heading as plain text (emphasis removed, inline code kept).
    pub text: String,
    /// The GitHub-style anchor, or the explicit `{#id}` when one is given.
    pub anchor: String,
    /// 1-based source line.
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Paragraph {
    pub content: Vec<Inline>,
    /// 1-based source line.
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CodeBlock {
    /// The first word of the info string, lower-cased (`rust` for ```` ```rust,ignore ````).
    pub lang: Option<String>,
    /// The full info string as written.
    pub info: String,
    pub code: String,
    /// 1-based line of the opening fence.
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextFigure {
    /// The caption without the leading `Figure:`.
    pub caption: Vec<Inline>,
    pub caption_text: String,
    pub body: String,
    /// 1-based line of the `Figure:` caption.
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImageFigure {
    /// The image path as written, usually `diagrams/<name>.svg`.
    pub src: String,
    /// The alt text, used as the caption.
    pub caption: String,
    pub title: String,
    /// 1-based source line.
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Callout {
    pub kind: CalloutKind,
    pub blocks: Vec<Block>,
}

/// The five GitHub alert kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CalloutKind {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

impl CalloutKind {
    /// Lower-case id: `note`, `tip`, `important`, `warning`, `caution`.
    pub fn as_str(self) -> &'static str {
        match self {
            CalloutKind::Note => "note",
            CalloutKind::Tip => "tip",
            CalloutKind::Important => "important",
            CalloutKind::Warning => "warning",
            CalloutKind::Caution => "caution",
        }
    }

    /// Display label: `Note`, `Tip`, `Important`, `Warning`, `Caution`.
    pub fn label(self) -> &'static str {
        match self {
            CalloutKind::Note => "Note",
            CalloutKind::Tip => "Tip",
            CalloutKind::Important => "Important",
            CalloutKind::Warning => "Warning",
            CalloutKind::Caution => "Caution",
        }
    }
}

impl From<BlockQuoteKind> for CalloutKind {
    fn from(kind: BlockQuoteKind) -> Self {
        match kind {
            BlockQuoteKind::Note => CalloutKind::Note,
            BlockQuoteKind::Tip => CalloutKind::Tip,
            BlockQuoteKind::Important => CalloutKind::Important,
            BlockQuoteKind::Warning => CalloutKind::Warning,
            BlockQuoteKind::Caution => CalloutKind::Caution,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct List {
    /// `Some(n)` for an ordered list starting at `n`.
    pub start: Option<u64>,
    /// A tight list has no blank lines between its items.
    pub tight: bool,
    pub items: Vec<ListItem>,
}

impl List {
    pub fn is_task_list(&self) -> bool {
        self.items.iter().any(|item| item.task.is_some())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ListItem {
    /// `Some(checked)` for a task list item (`- [ ]` / `- [x]`).
    pub task: Option<bool>,
    pub blocks: Vec<Block>,
}

/// A table cell: a run of inline content.
pub type Cell = Vec<Inline>;

#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub alignments: Vec<Alignment>,
    pub header: Vec<Cell>,
    pub rows: Vec<Vec<Cell>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alignment {
    None,
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Footnote {
    pub label: String,
    /// 1-based number in order of first reference.
    pub number: usize,
    pub blocks: Vec<Block>,
}

/// Inline content.
#[derive(Debug, Clone, PartialEq)]
pub enum Inline {
    Text(String),
    Code(String),
    Emphasis(Vec<Inline>),
    Strong(Vec<Inline>),
    Strikethrough(Vec<Inline>),
    Link(Link),
    Image(Image),
    FootnoteRef(FootnoteRef),
    /// Inline raw HTML such as `<kbd>`.
    Html(String),
    SoftBreak,
    HardBreak,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub dest: String,
    pub title: String,
    pub content: Vec<Inline>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub src: String,
    pub alt: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FootnoteRef {
    pub label: String,
    pub number: usize,
}

/// A figure found in a document, for lint rules.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FigureRef<'a> {
    Image(&'a ImageFigure),
    Text(&'a TextFigure),
}

impl Document {
    /// Parses Markdown into the shared document model.
    pub fn parse(markdown: &str) -> Document {
        Builder::new(markdown).build()
    }

    /// The text of the first level-1 heading.
    pub fn title(&self) -> Option<&str> {
        self.headings()
            .into_iter()
            .find(|h| h.level == 1)
            .map(|h| h.text.as_str())
    }

    /// Every heading in document order, including headings nested in quotes, callouts and lists.
    pub fn headings(&self) -> Vec<&Heading> {
        let mut out = Vec::new();
        walk_blocks(&self.blocks, &mut |block| {
            if let Block::Heading(h) = block {
                out.push(h);
            }
        });
        out
    }

    /// The heading with the given anchor.
    pub fn heading(&self, anchor: &str) -> Option<&Heading> {
        self.headings().into_iter().find(|h| h.anchor == anchor)
    }

    /// Every heading anchor in document order.
    pub fn anchors(&self) -> Vec<&str> {
        self.headings()
            .into_iter()
            .map(|h| h.anchor.as_str())
            .collect()
    }

    /// Every image figure and text figure in document order.
    pub fn figures(&self) -> Vec<FigureRef<'_>> {
        let mut out = Vec::new();
        walk_blocks(&self.blocks, &mut |block| match block {
            Block::ImageFigure(f) => out.push(FigureRef::Image(f)),
            Block::TextFigure(f) => out.push(FigureRef::Text(f)),
            _ => {}
        });
        out
    }

    /// The footnote with the given number.
    pub fn footnote(&self, number: usize) -> Option<&Footnote> {
        self.footnotes.iter().find(|f| f.number == number)
    }
}

/// Calls `f` for every block, depth first, including blocks inside quotes, callouts and list
/// items. Footnote definitions are not visited.
pub fn walk_blocks<'a>(blocks: &'a [Block], f: &mut dyn FnMut(&'a Block)) {
    for block in blocks {
        f(block);
        match block {
            Block::Quote(inner) => walk_blocks(inner, f),
            Block::Callout(c) => walk_blocks(&c.blocks, f),
            Block::List(list) => {
                for item in &list.items {
                    walk_blocks(&item.blocks, f);
                }
            }
            _ => {}
        }
    }
}

/// Concatenates the text of inline content: emphasis and links are flattened, inline code keeps
/// its text, breaks become spaces, and HTML tags are dropped.
pub fn plain_text(inlines: &[Inline]) -> String {
    let mut out = String::new();
    push_plain_text(inlines, &mut out);
    out
}

fn push_plain_text(inlines: &[Inline], out: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Text(t) | Inline::Code(t) => out.push_str(t),
            Inline::Emphasis(c) | Inline::Strong(c) | Inline::Strikethrough(c) => {
                push_plain_text(c, out)
            }
            Inline::Link(link) => push_plain_text(&link.content, out),
            Inline::Image(img) => out.push_str(&img.alt),
            Inline::FootnoteRef(_) | Inline::Html(_) => {}
            Inline::SoftBreak | Inline::HardBreak => out.push(' '),
        }
    }
}

/// GitHub-style heading slug: lower-case, spaces become `-`, and everything except letters,
/// digits, `-` and `_` is removed.
///
/// `Milestone 1: Parse and print` becomes `milestone-1-parse-and-print`. This does not handle
/// duplicates; use [`Slugger`] for a whole document.
pub fn slugify(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.trim().chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() || c == '-' || c == '_' {
            out.push(c);
        } else if c.is_whitespace() {
            out.push('-');
        }
    }
    out
}

/// Assigns unique GitHub-style anchors within one document: the second `Overview` heading gets
/// `overview-1`, the third `overview-2`, as on GitHub.
#[derive(Debug, Clone, Default)]
pub struct Slugger {
    occurrences: HashMap<String, usize>,
}

impl Slugger {
    pub fn new() -> Self {
        Self::default()
    }

    /// The unique slug for a heading text.
    pub fn slug(&mut self, text: &str) -> String {
        self.unique(slugify(text))
    }

    /// Registers an explicit anchor (such as `{#id}`) and returns it, made unique if it was seen.
    pub fn unique(&mut self, slug: String) -> String {
        let original = slug;
        let mut result = original.clone();
        while self.occurrences.contains_key(&result) {
            let count = self.occurrences.entry(original.clone()).or_insert(0);
            *count += 1;
            result = format!("{original}-{count}");
        }
        self.occurrences.insert(result.clone(), 0);
        result
    }
}

/// The anchors of every heading in a Markdown source, in order. A shortcut for lint rules.
pub fn heading_anchors(markdown: &str) -> Vec<String> {
    Document::parse(markdown)
        .headings()
        .into_iter()
        .map(|h| h.anchor.clone())
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Builder: pulldown-cmark events → tree.

type Item<'a> = (Event<'a>, Range<usize>);

struct Builder<'a> {
    events: std::iter::Peekable<std::vec::IntoIter<Item<'a>>>,
    line_starts: Vec<usize>,
    slugger: Slugger,
    footnote_numbers: HashMap<String, usize>,
    footnote_defs: HashMap<String, Vec<Block>>,
}

/// What a run of blocks looked like in the source.
struct BlockRun {
    blocks: Vec<Block>,
    /// Whether a paragraph tag was seen directly in this run (loose list items have them).
    saw_paragraph: bool,
}

impl<'a> Builder<'a> {
    fn new(markdown: &'a str) -> Self {
        let events: Vec<Item<'a>> = Parser::new_ext(markdown, parser_options())
            .into_offset_iter()
            .collect();
        let mut line_starts = vec![0];
        line_starts.extend(
            markdown
                .bytes()
                .enumerate()
                .filter(|&(_, b)| b == b'\n')
                .map(|(i, _)| i + 1),
        );
        Self {
            events: events.into_iter().peekable(),
            line_starts,
            slugger: Slugger::new(),
            footnote_numbers: HashMap::new(),
            footnote_defs: HashMap::new(),
        }
    }

    fn build(mut self) -> Document {
        let run = self.blocks_until_end();
        let blocks = recognize_figures(run.blocks);
        let mut numbered: Vec<(String, usize)> = self.footnote_numbers.drain().collect();
        numbered.sort_by_key(|(_, n)| *n);
        let footnotes = numbered
            .into_iter()
            .map(|(label, number)| {
                let blocks = self.footnote_defs.remove(&label).unwrap_or_default();
                Footnote {
                    label,
                    number,
                    blocks: recognize_figures(blocks),
                }
            })
            .collect();
        Document { blocks, footnotes }
    }

    fn line(&self, offset: usize) -> usize {
        self.line_starts.partition_point(|&start| start <= offset)
    }

    /// Parses blocks until the end tag of the enclosing container (or the end of input), and
    /// consumes that end tag.
    fn blocks_until_end(&mut self) -> BlockRun {
        let mut blocks = Vec::new();
        let mut saw_paragraph = false;
        while let Some((event, range)) = self.events.peek() {
            if let Event::End(_) = event {
                self.events.next();
                break;
            }
            if is_inline_event(event) {
                let start = range.start;
                let line = self.line(start);
                let content = self.inline_run();
                if !content.is_empty() {
                    blocks.push(Block::Paragraph(Paragraph { content, line }));
                }
                continue;
            }
            let Some((event, range)) = self.events.next() else {
                break;
            };
            if matches!(event, Event::Start(Tag::Paragraph)) {
                saw_paragraph = true;
            }
            self.block(event, range, &mut blocks);
        }
        BlockRun {
            blocks,
            saw_paragraph,
        }
    }

    fn block(&mut self, event: Event<'a>, range: Range<usize>, out: &mut Vec<Block>) {
        let line = self.line(range.start);
        match event {
            Event::Start(Tag::Paragraph) => {
                let content = self.inlines_until(TagEnd::Paragraph);
                out.push(Block::Paragraph(Paragraph { content, line }));
            }
            Event::Start(Tag::Heading { level, id, .. }) => {
                let content = self.inlines_until(TagEnd::Heading(level));
                let text = plain_text(&content).trim().to_string();
                let anchor = match id {
                    Some(id) => self.slugger.unique(id.to_string()),
                    None => self.slugger.slug(&text),
                };
                out.push(Block::Heading(Heading {
                    level: level as u8,
                    content,
                    text,
                    anchor,
                    line,
                }));
            }
            Event::Start(Tag::BlockQuote(kind)) => {
                let inner = self.blocks_until_end().blocks;
                out.push(match kind {
                    Some(kind) => Block::Callout(Callout {
                        kind: kind.into(),
                        blocks: inner,
                    }),
                    None => Block::Quote(inner),
                });
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                let info = match kind {
                    CodeBlockKind::Fenced(info) => info.trim().to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                let lang = info
                    .split(|c: char| c.is_whitespace() || c == ',' || c == '{')
                    .next()
                    .filter(|s| !s.is_empty())
                    .map(str::to_lowercase);
                let mut code = String::new();
                for (event, _) in self.events.by_ref() {
                    match event {
                        Event::Text(t) => code.push_str(&t),
                        Event::End(_) => break,
                        _ => {}
                    }
                }
                out.push(Block::Code(CodeBlock {
                    lang,
                    info,
                    code,
                    line,
                }));
            }
            Event::Start(Tag::HtmlBlock) => {
                let mut html = String::new();
                for (event, _) in self.events.by_ref() {
                    match event {
                        Event::Html(t) | Event::Text(t) => html.push_str(&t),
                        Event::End(_) => break,
                        _ => {}
                    }
                }
                out.push(Block::Html(html));
            }
            Event::Html(t) => out.push(Block::Html(t.to_string())),
            Event::Start(Tag::List(start)) => out.push(Block::List(self.list(start))),
            Event::Start(Tag::FootnoteDefinition(label)) => {
                let blocks = self.blocks_until_end().blocks;
                self.footnote_defs.insert(label.to_string(), blocks);
            }
            Event::Start(Tag::Table(alignments)) => out.push(Block::Table(self.table(alignments))),
            Event::Rule => out.push(Block::Rule),
            Event::Start(tag) => {
                // Not enabled (math, definition lists, metadata): skip the whole element.
                self.skip_until(tag.to_end());
            }
            _ => {}
        }
    }

    fn skip_until(&mut self, end: TagEnd) {
        let mut depth = 0usize;
        for (event, _) in self.events.by_ref() {
            match event {
                Event::Start(_) => depth += 1,
                Event::End(e) if depth == 0 && e == end => break,
                Event::End(_) => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
    }

    fn list(&mut self, start: Option<u64>) -> List {
        let mut items = Vec::new();
        let mut tight = true;
        while let Some((event, _)) = self.events.next() {
            match event {
                Event::Start(Tag::Item) => {
                    let task = match self.events.peek() {
                        Some((Event::TaskListMarker(done), _)) => {
                            let done = *done;
                            self.events.next();
                            Some(done)
                        }
                        _ => None,
                    };
                    let run = self.blocks_until_end();
                    if run.saw_paragraph {
                        tight = false;
                    }
                    items.push(ListItem {
                        task,
                        blocks: run.blocks,
                    });
                }
                Event::End(_) => break,
                _ => {}
            }
        }
        List {
            start,
            tight,
            items,
        }
    }

    fn table(&mut self, alignments: Vec<CmAlignment>) -> Table {
        let alignments = alignments
            .into_iter()
            .map(|a| match a {
                CmAlignment::None => Alignment::None,
                CmAlignment::Left => Alignment::Left,
                CmAlignment::Center => Alignment::Center,
                CmAlignment::Right => Alignment::Right,
            })
            .collect();
        let mut header = Vec::new();
        let mut rows = Vec::new();
        while let Some((event, _)) = self.events.next() {
            match event {
                Event::Start(Tag::TableHead) => header = self.table_cells(TagEnd::TableHead),
                Event::Start(Tag::TableRow) => rows.push(self.table_cells(TagEnd::TableRow)),
                Event::End(_) => break,
                _ => {}
            }
        }
        Table {
            alignments,
            header,
            rows,
        }
    }

    fn table_cells(&mut self, end: TagEnd) -> Vec<Cell> {
        let mut cells = Vec::new();
        while let Some((event, _)) = self.events.next() {
            match event {
                Event::Start(Tag::TableCell) => cells.push(self.inlines_until(TagEnd::TableCell)),
                Event::End(e) if e == end => break,
                Event::End(_) => break,
                _ => {}
            }
        }
        cells
    }

    /// Inline events that appear directly in a block container (tight list items).
    fn inline_run(&mut self) -> Vec<Inline> {
        let mut out = Vec::new();
        while let Some((event, _)) = self.events.peek() {
            if !is_inline_event(event) {
                break;
            }
            let Some((event, _)) = self.events.next() else {
                break;
            };
            self.inline(event, &mut out);
        }
        trim_inlines(&mut out);
        out
    }

    fn inlines_until(&mut self, end: TagEnd) -> Vec<Inline> {
        let mut out = Vec::new();
        while let Some((event, _)) = self.events.next() {
            match event {
                Event::End(e) if e == end => break,
                Event::End(_) => break,
                event => self.inline(event, &mut out),
            }
        }
        out
    }

    fn inline(&mut self, event: Event<'a>, out: &mut Vec<Inline>) {
        match event {
            Event::Text(t) => push_text(out, &t),
            Event::Code(t) => out.push(Inline::Code(t.to_string())),
            Event::InlineHtml(t) | Event::Html(t) => out.push(Inline::Html(t.to_string())),
            Event::SoftBreak => out.push(Inline::SoftBreak),
            Event::HardBreak => out.push(Inline::HardBreak),
            Event::FootnoteReference(label) => {
                let next = self.footnote_numbers.len() + 1;
                let number = *self
                    .footnote_numbers
                    .entry(label.to_string())
                    .or_insert(next);
                out.push(Inline::FootnoteRef(FootnoteRef {
                    label: label.to_string(),
                    number,
                }));
            }
            Event::InlineMath(t) | Event::DisplayMath(t) => out.push(Inline::Code(t.to_string())),
            Event::Start(Tag::Emphasis) => {
                out.push(Inline::Emphasis(self.inlines_until(TagEnd::Emphasis)))
            }
            Event::Start(Tag::Strong) => {
                out.push(Inline::Strong(self.inlines_until(TagEnd::Strong)))
            }
            Event::Start(Tag::Strikethrough) => {
                out.push(Inline::Strikethrough(
                    self.inlines_until(TagEnd::Strikethrough),
                ));
            }
            Event::Start(Tag::Link {
                dest_url, title, ..
            }) => {
                let content = self.inlines_until(TagEnd::Link);
                out.push(Inline::Link(Link {
                    dest: dest_url.to_string(),
                    title: title.to_string(),
                    content,
                }));
            }
            Event::Start(Tag::Image {
                dest_url, title, ..
            }) => {
                let alt = plain_text(&self.inlines_until(TagEnd::Image));
                out.push(Inline::Image(Image {
                    src: dest_url.to_string(),
                    alt,
                    title: title.to_string(),
                }));
            }
            Event::Start(tag) => {
                // Superscript and subscript are not enabled; keep their text.
                let end = tag.to_end();
                let inner = self.inlines_until(end);
                out.extend(inner);
            }
            Event::TaskListMarker(_) | Event::End(_) | Event::Rule => {}
        }
    }
}

fn is_inline_event(event: &Event<'_>) -> bool {
    match event {
        Event::Text(_)
        | Event::Code(_)
        | Event::InlineHtml(_)
        | Event::InlineMath(_)
        | Event::FootnoteReference(_)
        | Event::SoftBreak
        | Event::HardBreak => true,
        Event::Start(tag) => matches!(
            tag,
            Tag::Emphasis
                | Tag::Strong
                | Tag::Strikethrough
                | Tag::Superscript
                | Tag::Subscript
                | Tag::Link { .. }
                | Tag::Image { .. }
        ),
        _ => false,
    }
}

fn push_text(out: &mut Vec<Inline>, text: &str) {
    if let Some(Inline::Text(last)) = out.last_mut() {
        last.push_str(text);
    } else {
        out.push(Inline::Text(text.to_string()));
    }
}

fn trim_inlines(inlines: &mut Vec<Inline>) {
    while matches!(inlines.last(), Some(Inline::SoftBreak | Inline::HardBreak)) {
        inlines.pop();
    }
    if let Some(Inline::Text(t)) = inlines.last_mut() {
        let trimmed = t.trim_end().len();
        t.truncate(trimmed);
        if t.is_empty() {
            inlines.pop();
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Figure recognition.

/// The caption prefix of a text figure.
pub const FIGURE_PREFIX: &str = "Figure:";

fn recognize_figures(blocks: Vec<Block>) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::with_capacity(blocks.len());
    let mut iter = blocks.into_iter().peekable();
    while let Some(block) = iter.next() {
        match block {
            Block::Paragraph(p) => {
                if let Some(figure) = image_figure(&p) {
                    out.push(Block::ImageFigure(figure));
                    continue;
                }
                let next_is_text_block = matches!(
                    iter.peek(),
                    Some(Block::Code(code)) if code.lang.as_deref() == Some("text")
                );
                if next_is_text_block && plain_text(&p.content).starts_with(FIGURE_PREFIX) {
                    let Some(Block::Code(code)) = iter.next() else {
                        unreachable!("peeked a code block");
                    };
                    let caption = strip_figure_prefix(p.content);
                    out.push(Block::TextFigure(TextFigure {
                        caption_text: plain_text(&caption).trim().to_string(),
                        caption,
                        body: code.code,
                        line: p.line,
                    }));
                    continue;
                }
                out.push(Block::Paragraph(p));
            }
            Block::Quote(inner) => out.push(Block::Quote(recognize_figures(inner))),
            Block::Callout(c) => out.push(Block::Callout(Callout {
                kind: c.kind,
                blocks: recognize_figures(c.blocks),
            })),
            Block::List(mut list) => {
                for item in &mut list.items {
                    item.blocks = recognize_figures(std::mem::take(&mut item.blocks));
                }
                out.push(Block::List(list));
            }
            other => out.push(other),
        }
    }
    out
}

fn image_figure(p: &Paragraph) -> Option<ImageFigure> {
    let mut image = None;
    for inline in &p.content {
        match inline {
            Inline::Image(img) if image.is_none() => image = Some(img),
            Inline::Text(t) if t.trim().is_empty() => {}
            Inline::SoftBreak | Inline::HardBreak => {}
            _ => return None,
        }
    }
    let img = image?;
    Some(ImageFigure {
        src: img.src.clone(),
        caption: img.alt.trim().to_string(),
        title: img.title.clone(),
        line: p.line,
    })
}

fn strip_figure_prefix(mut content: Vec<Inline>) -> Vec<Inline> {
    if let Some(Inline::Text(first)) = content.first_mut()
        && let Some(rest) = first.strip_prefix(FIGURE_PREFIX)
    {
        *first = rest.trim_start().to_string();
        if first.is_empty() {
            content.remove(0);
        }
    }
    content
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_follow_github() {
        assert_eq!(
            slugify("Milestone 1: Parse and print"),
            "milestone-1-parse-and-print"
        );
        assert_eq!(slugify("At a glance"), "at-a-glance");
        assert_eq!(slugify("What's `GET`?"), "whats-get");
        assert_eq!(slugify("Q1"), "q1");
        assert_eq!(
            slugify("Algorithms and trade-offs"),
            "algorithms-and-trade-offs"
        );
        assert_eq!(slugify("A -- B"), "a----b");
        assert_eq!(slugify("snake_case & more"), "snake_case--more");
        assert_eq!(slugify("Über Café"), "über-café");
    }

    #[test]
    fn slugger_dedupes_like_github() {
        let mut s = Slugger::new();
        assert_eq!(s.slug("Pitfalls"), "pitfalls");
        assert_eq!(s.slug("Pitfalls"), "pitfalls-1");
        assert_eq!(s.slug("Pitfalls"), "pitfalls-2");
        assert_eq!(s.slug("Pitfalls 1"), "pitfalls-1-1");
    }

    #[test]
    fn headings_get_anchors_and_lines() {
        let doc = Document::parse(
            "# Toy store\n\n## Milestone 1: Parse and print\n\ntext\n\n### Pitfalls\n\n## Milestone 2: Persist\n\n### Pitfalls\n\n## Custom {#my-id}\n",
        );
        let anchors = doc.anchors();
        assert_eq!(
            anchors,
            [
                "toy-store",
                "milestone-1-parse-and-print",
                "pitfalls",
                "milestone-2-persist",
                "pitfalls-1",
                "my-id"
            ]
        );
        assert_eq!(doc.title(), Some("Toy store"));
        let h = doc.heading("milestone-1-parse-and-print").unwrap();
        assert_eq!(h.level, 2);
        assert_eq!(h.line, 3);
        assert_eq!(h.text, "Milestone 1: Parse and print");
        assert_eq!(heading_anchors("## Q1\n## Q1\n"), ["q1", "q1-1"]);
    }

    #[test]
    fn alerts_become_callouts() {
        let doc = Document::parse(
            "> [!NOTE]\n> Keys are bytes.\n\n> [!warning]\n> Careful.\n\n> Plain quote.\n",
        );
        assert!(matches!(
            &doc.blocks[0],
            Block::Callout(Callout { kind: CalloutKind::Note, blocks }) if blocks.len() == 1
        ));
        assert!(matches!(
            &doc.blocks[1],
            Block::Callout(Callout {
                kind: CalloutKind::Warning,
                ..
            })
        ));
        assert!(matches!(&doc.blocks[2], Block::Quote(_)));
        for (src, kind) in [
            ("TIP", CalloutKind::Tip),
            ("IMPORTANT", CalloutKind::Important),
            ("CAUTION", CalloutKind::Caution),
        ] {
            let doc = Document::parse(&format!("> [!{src}]\n> body\n"));
            assert!(matches!(&doc.blocks[0], Block::Callout(c) if c.kind == kind));
        }
    }

    #[test]
    fn figures_are_recognized() {
        let md = "Intro.\n\n![Store architecture](diagrams/arch.svg)\n\nFigure: Record layout\n```text\n+-----+-------+\n| len | bytes |\n+-----+-------+\n```\n\nFigure: not a figure\n```rust\nfn f() {}\n```\n";
        let doc = Document::parse(md);
        let figures = doc.figures();
        assert_eq!(figures.len(), 2);
        match figures[0] {
            FigureRef::Image(f) => {
                assert_eq!(f.src, "diagrams/arch.svg");
                assert_eq!(f.caption, "Store architecture");
                assert_eq!(f.line, 3);
            }
            other => panic!("unexpected {other:?}"),
        }
        match figures[1] {
            FigureRef::Text(f) => {
                assert_eq!(f.caption_text, "Record layout");
                assert!(f.body.starts_with("+-----+"));
                assert_eq!(f.line, 5);
            }
            other => panic!("unexpected {other:?}"),
        }
        // The `Figure:` paragraph before a rust block stays a paragraph.
        assert!(matches!(&doc.blocks[3], Block::Paragraph(_)));
        assert!(matches!(&doc.blocks[4], Block::Code(c) if c.lang.as_deref() == Some("rust")));
    }

    #[test]
    fn inline_images_are_not_figures() {
        let doc = Document::parse("See ![icon](diagrams/i.svg) here.\n");
        assert!(doc.figures().is_empty());
        assert!(matches!(&doc.blocks[0], Block::Paragraph(_)));
    }

    #[test]
    fn task_lists_tables_footnotes() {
        let md = "- [x] done\n- [ ] todo\n  - nested\n\n1. one\n2. two\n\n| Key | Value |\n|:----|------:|\n| a | `1` |\n\nText[^b] and[^a] again[^b].\n\n[^a]: Alpha.\n[^b]: Beta.\n[^unused]: Never.\n";
        let doc = Document::parse(md);
        let Block::List(tasks) = &doc.blocks[0] else {
            panic!("expected list")
        };
        assert!(tasks.tight);
        assert!(tasks.is_task_list());
        assert_eq!(tasks.items[0].task, Some(true));
        assert_eq!(tasks.items[1].task, Some(false));
        assert!(matches!(tasks.items[1].blocks[1], Block::List(_)));
        let Block::List(ordered) = &doc.blocks[1] else {
            panic!("expected list")
        };
        assert_eq!(ordered.start, Some(1));
        let Block::Table(table) = &doc.blocks[2] else {
            panic!("expected table")
        };
        assert_eq!(table.alignments, [Alignment::Left, Alignment::Right]);
        assert_eq!(table.header.len(), 2);
        assert_eq!(table.rows[0][1], [Inline::Code("1".into())]);
        let labels: Vec<_> = doc
            .footnotes
            .iter()
            .map(|f| (f.label.as_str(), f.number))
            .collect();
        assert_eq!(labels, [("b", 1), ("a", 2)]);
        let Block::Paragraph(p) = &doc.blocks[3] else {
            panic!("expected paragraph")
        };
        let refs: Vec<_> = p
            .content
            .iter()
            .filter_map(|i| match i {
                Inline::FootnoteRef(r) => Some(r.number),
                _ => None,
            })
            .collect();
        assert_eq!(refs, [1, 2, 1]);
    }

    #[test]
    fn loose_lists_and_code_info() {
        let doc = Document::parse("- a\n\n- b\n\n```rust,ignore\nfn f();\n```\n");
        let Block::List(list) = &doc.blocks[0] else {
            panic!("expected list")
        };
        assert!(!list.tight);
        let Block::Code(code) = &doc.blocks[1] else {
            panic!("expected code")
        };
        assert_eq!(code.lang.as_deref(), Some("rust"));
        assert_eq!(code.info, "rust,ignore");
        assert_eq!(code.line, 5);
    }

    #[test]
    fn emphasis_links_and_breaks() {
        let doc = Document::parse(
            "Some *emph* and **strong** and ~~gone~~ with a [link](https://example.com \"t\").  \nNext line <kbd>Ctrl</kbd>.\n",
        );
        let Block::Paragraph(p) = &doc.blocks[0] else {
            panic!("expected paragraph")
        };
        assert!(p.content.iter().any(|i| matches!(i, Inline::Emphasis(_))));
        assert!(p.content.iter().any(|i| matches!(i, Inline::Strong(_))));
        assert!(
            p.content
                .iter()
                .any(|i| matches!(i, Inline::Strikethrough(_)))
        );
        assert!(p.content.iter().any(
            |i| matches!(i, Inline::Link(l) if l.dest == "https://example.com" && l.title == "t")
        ));
        assert!(p.content.iter().any(|i| matches!(i, Inline::HardBreak)));
        assert!(p.content.iter().any(|i| matches!(i, Inline::Html(_))));
        assert_eq!(
            plain_text(&p.content),
            "Some emph and strong and gone with a link. Next line Ctrl."
        );
    }
}
