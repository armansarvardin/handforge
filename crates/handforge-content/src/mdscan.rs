//! A lint-oriented Markdown scanner: a flat, line-numbered list of the
//! structural items the content rules need (headings, code blocks, images,
//! list items, paragraphs, links and inline code).

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

/// What a scanned item is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemKind {
    Heading {
        level: u8,
        text: String,
    },
    /// A code block. `lang` is the first word of the info string (`None` for no tag);
    /// indented blocks are reported with `indented = true`.
    Code {
        lang: Option<String>,
        code: String,
        indented: bool,
    },
    Image {
        dest: String,
        alt: String,
    },
    Link {
        dest: String,
    },
    InlineCode {
        text: String,
    },
    Strong {
        text: String,
    },
    /// A list item. `depth` 1 is a top-level list. `links` are inside the item.
    ListItem {
        depth: usize,
        text: String,
        links: Vec<String>,
    },
    Paragraph {
        text: String,
    },
}

/// One item with its 1-based line and whether it is inline (inside a block).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub kind: ItemKind,
    pub line: usize,
    pub inline: bool,
}

/// A scanned document.
#[derive(Debug, Clone, Default)]
pub struct Doc {
    pub items: Vec<Item>,
}

/// A heading-delimited section: the heading plus the items up to the next
/// heading of the same or a higher level.
#[derive(Debug, Clone, Copy)]
pub struct Section<'a> {
    pub title: &'a str,
    pub level: u8,
    pub line: usize,
    pub items: &'a [Item],
}

impl<'a> Section<'a> {
    /// Subsections of the given level inside this section.
    pub fn subsections(&self, level: u8) -> Vec<Section<'a>> {
        sections_in(self.items, level)
    }

    pub fn subsection(&self, level: u8, title: &str) -> Option<Section<'a>> {
        self.subsections(level)
            .into_iter()
            .find(|s| s.title.eq_ignore_ascii_case(title))
    }

    pub fn code_blocks(&self) -> impl Iterator<Item = &'a Item> {
        self.items
            .iter()
            .filter(|i| matches!(i.kind, ItemKind::Code { .. }))
    }

    /// Top-level list items.
    pub fn list_items(&self) -> Vec<&'a Item> {
        // Depth relative to the shallowest list in the section.
        let min = self
            .items
            .iter()
            .filter_map(|i| match &i.kind {
                ItemKind::ListItem { depth, .. } => Some(*depth),
                _ => None,
            })
            .min();
        self.items
            .iter()
            .filter(|i| matches!(&i.kind, ItemKind::ListItem { depth, .. } if Some(*depth) == min))
            .collect()
    }

    /// The plain text of every item, joined (for keyword searches).
    pub fn text(&self) -> String {
        let mut out = String::new();
        for i in self.items {
            match &i.kind {
                ItemKind::Paragraph { text }
                | ItemKind::ListItem { text, .. }
                | ItemKind::InlineCode { text }
                | ItemKind::Heading { text, .. }
                | ItemKind::Strong { text } => {
                    out.push_str(text);
                    out.push('\n');
                }
                ItemKind::Code { code, .. } => {
                    out.push_str(code);
                    out.push('\n');
                }
                _ => {}
            }
        }
        out
    }

    /// Number of figures (images or captioned text figures) in the section.
    pub fn figure_count(&self) -> usize {
        figure_count(self.items)
    }
}

fn sections_in(items: &[Item], level: u8) -> Vec<Section<'_>> {
    let mut out = Vec::new();
    let starts: Vec<usize> = items
        .iter()
        .enumerate()
        .filter(|(_, i)| matches!(&i.kind, ItemKind::Heading { level: l, .. } if *l == level))
        .map(|(n, _)| n)
        .collect();
    for (k, &s) in starts.iter().enumerate() {
        let ItemKind::Heading { text, level } = &items[s].kind else {
            unreachable!()
        };
        let end = items[s + 1..]
            .iter()
            .position(|i| matches!(&i.kind, ItemKind::Heading { level: l, .. } if *l <= *level))
            .map_or(items.len(), |p| s + 1 + p);
        let end = starts.get(k + 1).map_or(end, |n| end.min(*n));
        out.push(Section {
            title: text.as_str(),
            level: *level,
            line: items[s].line,
            items: &items[s + 1..end],
        });
    }
    out
}

/// Counts image figures and `Figure:`-captioned `text` code blocks.
pub fn figure_count(items: &[Item]) -> usize {
    let images = items
        .iter()
        .filter(|i| matches!(i.kind, ItemKind::Image { .. }))
        .count();
    let blocks: Vec<&Item> = items.iter().filter(|i| !i.inline).collect();
    let text_figs = blocks
        .windows(2)
        .filter(|w| {
            matches!(&w[0].kind, ItemKind::Paragraph { text } if text.trim_start().starts_with("Figure:"))
                && matches!(&w[1].kind, ItemKind::Code { lang: Some(l), .. } if l == "text")
        })
        .count();
    images + text_figs
}

impl Doc {
    pub fn parse(text: &str) -> Doc {
        let line_starts: Vec<usize> = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        let line_of = |off: usize| line_starts.partition_point(|s| *s <= off);

        let mut opts = Options::empty();
        opts.insert(Options::ENABLE_TABLES);
        opts.insert(Options::ENABLE_FOOTNOTES);
        opts.insert(Options::ENABLE_TASKLISTS);
        opts.insert(Options::ENABLE_STRIKETHROUGH);
        opts.insert(Options::ENABLE_HEADING_ATTRIBUTES);
        opts.insert(Options::ENABLE_GFM);

        let mut items: Vec<Item> = Vec::new();
        // Open containers collecting text: (item index, kind of container).
        let mut text_stack: Vec<usize> = Vec::new();
        let mut list_depth = 0usize;
        let mut in_code: Option<usize> = None;
        let mut in_strong: Option<usize> = None;
        let mut block_depth = 0usize;

        for (ev, range) in Parser::new_ext(text, opts).into_offset_iter() {
            let line = line_of(range.start);
            match ev {
                Event::Start(Tag::Heading { level, .. }) => {
                    items.push(Item {
                        kind: ItemKind::Heading {
                            level: heading_level(level),
                            text: String::new(),
                        },
                        line,
                        inline: false,
                    });
                    text_stack.push(items.len() - 1);
                }
                Event::End(TagEnd::Heading(_)) => {
                    text_stack.pop();
                }
                Event::Start(Tag::Paragraph) => {
                    let inline = list_depth > 0;
                    items.push(Item {
                        kind: ItemKind::Paragraph {
                            text: String::new(),
                        },
                        line,
                        inline,
                    });
                    text_stack.push(items.len() - 1);
                    block_depth += 1;
                }
                Event::End(TagEnd::Paragraph) => {
                    text_stack.pop();
                    block_depth = block_depth.saturating_sub(1);
                }
                Event::Start(Tag::List(_)) => list_depth += 1,
                Event::End(TagEnd::List(_)) => list_depth = list_depth.saturating_sub(1),
                Event::Start(Tag::Item) => {
                    items.push(Item {
                        kind: ItemKind::ListItem {
                            depth: list_depth,
                            text: String::new(),
                            links: vec![],
                        },
                        line,
                        inline: false,
                    });
                    text_stack.push(items.len() - 1);
                }
                Event::End(TagEnd::Item) => {
                    text_stack.pop();
                }
                Event::Start(Tag::CodeBlock(kind)) => {
                    let (lang, indented) = match kind {
                        CodeBlockKind::Fenced(info) => {
                            let first = info
                                .split(|c: char| c.is_whitespace() || c == ',')
                                .next()
                                .unwrap_or("");
                            (
                                (!first.is_empty()).then(|| first.to_ascii_lowercase()),
                                false,
                            )
                        }
                        CodeBlockKind::Indented => (Some("text".to_string()), true),
                    };
                    items.push(Item {
                        kind: ItemKind::Code {
                            lang,
                            code: String::new(),
                            indented,
                        },
                        line,
                        inline: list_depth > 0,
                    });
                    in_code = Some(items.len() - 1);
                }
                Event::End(TagEnd::CodeBlock) => in_code = None,
                Event::Start(Tag::Image { dest_url, .. }) => {
                    items.push(Item {
                        kind: ItemKind::Image {
                            dest: dest_url.to_string(),
                            alt: String::new(),
                        },
                        line,
                        inline: true,
                    });
                    text_stack.push(items.len() - 1);
                }
                Event::End(TagEnd::Image) => {
                    text_stack.pop();
                }
                Event::Start(Tag::Link { dest_url, .. }) => {
                    let dest = dest_url.to_string();
                    for &i in text_stack.iter().rev() {
                        if let ItemKind::ListItem { links, .. } = &mut items[i].kind {
                            links.push(dest.clone());
                            break;
                        }
                    }
                    items.push(Item {
                        kind: ItemKind::Link { dest },
                        line,
                        inline: true,
                    });
                }
                Event::Start(Tag::Strong) => {
                    items.push(Item {
                        kind: ItemKind::Strong {
                            text: String::new(),
                        },
                        line,
                        inline: true,
                    });
                    in_strong = Some(items.len() - 1);
                }
                Event::End(TagEnd::Strong) => in_strong = None,
                Event::Code(code) => {
                    items.push(Item {
                        kind: ItemKind::InlineCode {
                            text: code.to_string(),
                        },
                        line,
                        inline: true,
                    });
                    append_text(&mut items, &text_stack, &code);
                    if let Some(s) = in_strong {
                        push_str(&mut items[s].kind, &code);
                    }
                }
                Event::Text(t) => {
                    if let Some(c) = in_code {
                        if let ItemKind::Code { code, .. } = &mut items[c].kind {
                            code.push_str(&t);
                        }
                    } else {
                        append_text(&mut items, &text_stack, &t);
                        if let Some(s) = in_strong {
                            push_str(&mut items[s].kind, &t);
                        }
                    }
                }
                Event::SoftBreak | Event::HardBreak => append_text(&mut items, &text_stack, " "),
                _ => {}
            }
        }
        let _ = block_depth;
        Doc { items }
    }

    /// Top-level sections of the given heading level.
    pub fn sections(&self, level: u8) -> Vec<Section<'_>> {
        sections_in(&self.items, level)
    }

    pub fn section(&self, level: u8, title: &str) -> Option<Section<'_>> {
        self.sections(level)
            .into_iter()
            .find(|s| s.title.eq_ignore_ascii_case(title))
    }

    pub fn figure_count(&self) -> usize {
        figure_count(&self.items)
    }

    /// Every image reference with its line.
    pub fn images(&self) -> Vec<(&str, usize)> {
        self.items
            .iter()
            .filter_map(|i| match &i.kind {
                ItemKind::Image { dest, .. } => Some((dest.as_str(), i.line)),
                _ => None,
            })
            .collect()
    }

    /// Every code block: `(lang, code, line, indented)`.
    pub fn code_blocks(&self) -> Vec<(Option<&str>, &str, usize, bool)> {
        self.items
            .iter()
            .filter_map(|i| match &i.kind {
                ItemKind::Code {
                    lang,
                    code,
                    indented,
                } => Some((lang.as_deref(), code.as_str(), i.line, *indented)),
                _ => None,
            })
            .collect()
    }
}

fn push_str(kind: &mut ItemKind, s: &str) {
    match kind {
        ItemKind::Heading { text, .. }
        | ItemKind::Paragraph { text }
        | ItemKind::ListItem { text, .. }
        | ItemKind::Strong { text } => text.push_str(s),
        ItemKind::Image { alt, .. } => alt.push_str(s),
        _ => {}
    }
}

fn append_text(items: &mut [Item], stack: &[usize], s: &str) {
    // Text goes to every open container (a paragraph inside a list item feeds both).
    for &i in stack {
        push_str(&mut items[i].kind, s);
    }
}

fn heading_level(l: HeadingLevel) -> u8 {
    match l {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# Title\n\n## At a glance\n\nSome text with `code`.\n\n## In production\n\n- **Acme** uses it. [source](https://example.com/a)\n- **Globex** too.\n  - nested [x](https://example.com/n)\n\n### Sub\n\n```rust\nfn f() { todo!() }\n```\n\nFigure: The layout\n\n```text\n+--+\n```\n\n![Arch](diagrams/arch.svg)\n\n## Examples\n";

    #[test]
    fn sections_and_items() {
        let d = Doc::parse(SAMPLE);
        let secs = d.sections(2);
        assert_eq!(
            secs.iter().map(|s| s.title).collect::<Vec<_>>(),
            ["At a glance", "In production", "Examples"]
        );
        let prod = d.section(2, "in production").unwrap();
        assert_eq!(prod.line, 7);
        let items = prod.list_items();
        assert_eq!(items.len(), 2);
        let ItemKind::ListItem { links, .. } = &items[0].kind else {
            panic!()
        };
        assert_eq!(links, &["https://example.com/a"]);
        assert_eq!(items[0].line, 9);
        assert_eq!(prod.subsections(3).len(), 1);
        assert_eq!(prod.figure_count(), 2);
        assert_eq!(d.images(), vec![("diagrams/arch.svg", 25)]);
        let code = d.code_blocks();
        assert_eq!(code[0].0, Some("rust"));
        assert_eq!(code[0].2, 15);
        assert!(code[0].1.contains("todo!"));
    }
}
