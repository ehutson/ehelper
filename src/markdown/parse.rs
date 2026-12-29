//! Reading Markdown, with GitHub's additions to it.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TextMergeWithOffset};

use super::document::{Block, Document, Footnote, Inline, Item, Link, Span, Style, Table, Task};

pub fn parse(markdown: &str) -> Document {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_DEFINITION_LIST
        | Options::ENABLE_GFM;
    let events = Parser::new_ext(markdown, options).into_offset_iter();
    let mut reader = Reader {
        events: TextMergeWithOffset::new(events),
        next: None,
        anchors: HashMap::new(),
        references: Vec::new(),
        notes: HashMap::new(),
        task: None,
    };
    reader.advance();
    let blocks = reader.blocks();
    let footnotes = reader.footnotes();
    Document { blocks, footnotes }
}

struct Reader<'a, I> {
    events: I,
    next: Option<(Event<'a>, Range<usize>)>,
    /// How often each heading's text was used so far.
    anchors: HashMap<String, usize>,
    /// The names of the footnotes that were referred to, and how often.
    references: Vec<(String, usize)>,
    notes: HashMap<String, Vec<Block>>,
    /// The checkbox of the list item being read.
    task: Option<Task>,
}

impl<'a, I: Iterator<Item = (Event<'a>, Range<usize>)>> Reader<'a, I> {
    fn advance(&mut self) -> Option<(Event<'a>, Range<usize>)> {
        std::mem::replace(&mut self.next, self.events.next())
    }

    /// Reads up to the end of the surrounding block, and past it.
    fn blocks(&mut self) -> Vec<Block> {
        let mut blocks = Vec::new();
        while let Some((event, _)) = &self.next {
            match event {
                Event::End(_) => {
                    self.advance();
                    break;
                }
                Event::Rule => {
                    self.advance();
                    blocks.push(Block::Rule);
                }
                Event::Start(tag) if is_block(tag) => {
                    let Some((Event::Start(tag), _)) = self.advance() else {
                        unreachable!("the next event is a start");
                    };
                    self.block(tag, &mut blocks);
                }
                _ => {
                    let text = self.spans();
                    if !is_blank(&text) {
                        blocks.push(Block::TightText(text));
                    }
                }
            }
        }
        blocks
    }

    /// Reads the block that starts with `tag`, and past its end.
    fn block(&mut self, tag: Tag<'a>, blocks: &mut Vec<Block>) {
        match tag {
            Tag::Paragraph => {
                let text = self.spans_to_end();
                if !is_blank(&text) {
                    blocks.push(Block::Paragraph(text));
                }
            }
            Tag::Heading { level, .. } => {
                let text = self.spans_to_end();
                let anchor = self.heading_anchor(&text);
                blocks.push(Block::Heading {
                    level: level as usize,
                    anchor,
                    text,
                });
            }
            Tag::BlockQuote(kind) => blocks.push(Block::Quote {
                kind,
                blocks: self.blocks(),
            }),
            Tag::CodeBlock(kind) => {
                let language = match kind {
                    // Only the first word is the language.
                    CodeBlockKind::Fenced(info) => info
                        .split([' ', ',', '{'])
                        .next()
                        .unwrap_or_default()
                        .to_owned(),
                    CodeBlockKind::Indented => String::new(),
                };
                let text = self.raw_text();
                blocks.push(Block::Code { language, text });
            }
            Tag::HtmlBlock => {
                let html = self.raw_text();
                let html = without_comments(&html);
                if !html.trim().is_empty() {
                    blocks.push(Block::Paragraph(vec![plain(html.trim().to_owned())]));
                }
            }
            Tag::List(start) => {
                let mut items = Vec::new();
                while let Some((Event::Start(Tag::Item), _)) = self.next {
                    self.advance();
                    // A list inside this item has checkboxes of its own.
                    let outer = self.task.take();
                    let blocks = self.blocks();
                    let task = std::mem::replace(&mut self.task, outer);
                    items.push(Item { task, blocks });
                }
                self.advance();
                blocks.push(Block::List { start, items });
            }
            Tag::Table(alignments) => {
                let mut rows = Vec::new();
                while let Some((Event::Start(Tag::TableHead | Tag::TableRow), _)) = self.next {
                    self.advance();
                    let mut row = Vec::new();
                    while let Some((Event::Start(Tag::TableCell), _)) = self.next {
                        self.advance();
                        row.push(self.spans_to_end());
                    }
                    self.advance();
                    rows.push(row);
                }
                self.advance();
                blocks.push(Block::Table(Table { alignments, rows }));
            }
            Tag::FootnoteDefinition(name) => {
                let note = self.blocks();
                // Only the first of two notes with the same name counts.
                self.notes.entry(name.to_string()).or_insert(note);
            }
            Tag::DefinitionListTitle => blocks.push(Block::Term(self.spans_to_end())),
            Tag::DefinitionListDefinition => blocks.push(Block::Definition(self.blocks())),
            // Definition lists only hold the two above. Nothing else is a block.
            _ => blocks.extend(self.blocks()),
        }
    }

    fn raw_text(&mut self) -> String {
        let mut all = String::new();
        while let Some((event, _)) = self.advance() {
            match event {
                Event::Text(text) | Event::Html(text) => all.push_str(&text),
                Event::End(_) => break,
                _ => {}
            }
        }
        all
    }

    fn spans_to_end(&mut self) -> Vec<Span> {
        let spans = self.spans();
        self.advance();
        spans
    }

    /// Reads text up to the end of the surrounding block or the start of another.
    fn spans(&mut self) -> Vec<Span> {
        let mut spans = Vec::new();
        self.add_spans(&mut spans, Style::default(), None);
        spans
    }

    fn add_spans(&mut self, spans: &mut Vec<Span>, mut style: Style, link: Option<&Rc<Link>>) {
        while let Some((event, _)) = &self.next {
            match event {
                Event::End(_) | Event::Rule => return,
                Event::Start(tag) if is_block(tag) => return,
                _ => {}
            }
            let Some((event, source)) = self.advance() else {
                return;
            };
            let mut add = |text: &str, style| {
                spans.push(Span {
                    content: Inline::Text(text.to_owned()),
                    style,
                    link: link.cloned(),
                });
            };
            match event {
                Event::Text(text) if link.is_none() && !style.code => {
                    add_with_links(spans, &text, style);
                }
                Event::Text(text) | Event::Html(text) => add(&text, style),
                Event::Code(text) => add(
                    &text,
                    Style {
                        code: true,
                        ..style
                    },
                ),
                Event::SoftBreak => add(" ", style),
                Event::HardBreak => add("\n", style),
                Event::InlineHtml(tag) => match html_tag(&tag) {
                    Some(HtmlTag::Break) => add("\n", style),
                    Some(HtmlTag::Comment) => {}
                    Some(HtmlTag::Style(change)) => change(&mut style),
                    None => add(&tag, style),
                },
                Event::TaskListMarker(done) => self.task = Some(Task { done, source }),
                Event::FootnoteReference(name) => {
                    let (number, times) = self.refer_to(&name);
                    let suffix = if times > 1 {
                        format!("-{times}")
                    } else {
                        String::new()
                    };
                    spans.push(Span {
                        content: Inline::Text(format!("[{number}]")),
                        style: Style {
                            raised: true,
                            ..style
                        },
                        link: Some(Rc::new(Link {
                            target: format!("#{}", footnote_anchor(number)),
                            anchor: Some(format!("{}{suffix}", reference_anchor(number))),
                        })),
                    });
                }
                Event::Start(tag) => {
                    match tag {
                        Tag::Emphasis => {
                            let style = Style {
                                italic: true,
                                ..style
                            };
                            self.add_spans(spans, style, link);
                        }
                        Tag::Strong => {
                            self.add_spans(
                                spans,
                                Style {
                                    bold: true,
                                    ..style
                                },
                                link,
                            );
                        }
                        Tag::Strikethrough => {
                            let style = Style {
                                strikethrough: true,
                                ..style
                            };
                            self.add_spans(spans, style, link);
                        }
                        Tag::Link { dest_url, .. } => {
                            let link = Rc::new(Link {
                                target: dest_url.to_string(),
                                anchor: None,
                            });
                            self.add_spans(spans, style, Some(&link));
                        }
                        Tag::Image { dest_url, .. } => {
                            let mut description = Vec::new();
                            self.add_spans(&mut description, style, link);
                            spans.push(Span {
                                content: Inline::Image {
                                    link: dest_url.to_string(),
                                    description: plain_text(&description),
                                },
                                style,
                                link: link.cloned(),
                            });
                        }
                        _ => self.add_spans(spans, style, link),
                    }
                    self.advance();
                }
                // Math isn't turned on, and the rest was handled above.
                _ => {}
            }
        }
    }

    /// Returns the footnote's number, and how often it was referred to.
    fn refer_to(&mut self, name: &str) -> (usize, usize) {
        let known = self.references.iter().position(|(known, _)| known == name);
        let index = known.unwrap_or_else(|| {
            self.references.push((name.to_owned(), 0));
            self.references.len() - 1
        });
        self.references[index].1 += 1;
        (index + 1, self.references[index].1)
    }

    fn footnotes(&mut self) -> Vec<Footnote> {
        let references = std::mem::take(&mut self.references);
        let notes = references.iter().enumerate().map(|(index, (name, _))| {
            let number = index + 1;
            let mut blocks = self.notes.remove(name).unwrap_or_default();
            let back = Span {
                content: Inline::Text("↩".to_owned()),
                style: Style::default(),
                link: Some(Rc::new(Link {
                    target: format!("#{}", reference_anchor(number)),
                    anchor: None,
                })),
            };
            if let Some(Block::Paragraph(text) | Block::TightText(text)) = blocks.last_mut() {
                text.extend([plain(" ".to_owned()), back]);
            } else {
                blocks.push(Block::Paragraph(vec![back]));
            }
            Footnote {
                anchor: footnote_anchor(number),
                blocks,
            }
        });
        notes.collect()
    }

    /// Makes the same anchors as GitHub.
    fn heading_anchor(&mut self, heading: &[Span]) -> String {
        let anchor: String = plain_text(heading)
            .trim()
            .to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
            .map(|c| if c == ' ' { '-' } else { c })
            .collect();
        let used = self.anchors.entry(anchor.clone()).or_default();
        *used += 1;
        match *used {
            1 => anchor,
            times => format!("{anchor}-{}", times - 1),
        }
    }
}

fn is_block(tag: &Tag<'_>) -> bool {
    !matches!(
        tag,
        Tag::Emphasis
            | Tag::Strong
            | Tag::Strikethrough
            | Tag::Superscript
            | Tag::Subscript
            | Tag::Link { .. }
            | Tag::Image { .. }
    )
}

fn footnote_anchor(number: usize) -> String {
    format!("user-content-fn-{number}")
}

fn reference_anchor(number: usize) -> String {
    format!("user-content-fnref-{number}")
}

pub fn plain(text: String) -> Span {
    Span {
        content: Inline::Text(text),
        style: Style::default(),
        link: None,
    }
}

pub fn plain_text(spans: &[Span]) -> String {
    let texts = spans.iter().map(|span| match &span.content {
        Inline::Text(text) => text.as_str(),
        Inline::Image { description, .. } => description,
    });
    texts.collect()
}

fn is_blank(spans: &[Span]) -> bool {
    spans.iter().all(|span| match &span.content {
        Inline::Text(text) => text.trim().is_empty(),
        Inline::Image { .. } => false,
    })
}

enum HtmlTag {
    Break,
    Comment,
    Style(fn(&mut Style)),
}

/// The few HTML tags that are common in notes.
fn html_tag(tag: &str) -> Option<HtmlTag> {
    if tag.starts_with("<!--") {
        return Some(HtmlTag::Comment);
    }
    let name = tag.trim_start_matches('<').trim_end_matches('>');
    let name = name.trim_end_matches('/').trim().to_ascii_lowercase();
    Some(HtmlTag::Style(match name.as_str() {
        "br" => return Some(HtmlTag::Break),
        "sub" => |style| style.lowered = true,
        "/sub" => |style| style.lowered = false,
        "sup" => |style| style.raised = true,
        "/sup" => |style| style.raised = false,
        "kbd" => |style| style.key = true,
        "/kbd" => |style| style.key = false,
        "code" => |style| style.code = true,
        "/code" => |style| style.code = false,
        "b" | "strong" => |style| style.bold = true,
        "/b" | "/strong" => |style| style.bold = false,
        "i" | "em" => |style| style.italic = true,
        "/i" | "/em" => |style| style.italic = false,
        "s" | "del" => |style| style.strikethrough = true,
        "/s" | "/del" => |style| style.strikethrough = false,
        "u" | "ins" => |style| style.underline = true,
        "/u" | "/ins" => |style| style.underline = false,
        _ => return None,
    }))
}

fn without_comments(html: &str) -> String {
    let mut kept = String::new();
    let mut rest = html;
    while let Some((before, comment)) = rest.split_once("<!--") {
        kept.push_str(before);
        rest = comment.split_once("-->").map_or("", |(_, after)| after);
    }
    kept + rest
}

/// Turns web addresses in the text into links.
fn add_with_links(spans: &mut Vec<Span>, text: &str, style: Style) {
    let mut add = |text: &str, link: Option<String>| {
        if !text.is_empty() {
            spans.push(Span {
                content: Inline::Text(text.to_owned()),
                style,
                link: link.map(|target| {
                    Rc::new(Link {
                        target,
                        anchor: None,
                    })
                }),
            });
        }
    };
    let mut done = 0;
    while let Some(address) = next_address(text, done) {
        add(&text[done..address.start], None);
        let shown = &text[address.clone()];
        let target = if shown.starts_with("www.") {
            format!("http://{shown}")
        } else {
            shown.to_owned()
        };
        add(shown, Some(target));
        done = address.end;
    }
    add(&text[done..], None);
}

fn next_address(text: &str, from: usize) -> Option<Range<usize>> {
    const STARTS: [&str; 3] = ["https://", "http://", "www."];
    let mut search = from;
    loop {
        let found = STARTS
            .iter()
            .filter_map(|start| Some((search + text[search..].find(start)?, start.len())));
        let (start, prefix) = found.min()?;
        let length = text[start..]
            .find(|c: char| c.is_whitespace() || c == '<')
            .unwrap_or(text.len() - start);
        let mut address = &text[start..start + length];
        // Punctuation at the end belongs to the sentence around the address.
        loop {
            let unopened = address.ends_with(')')
                && address.matches(')').count() > address.matches('(').count();
            let shorter =
                address.trim_end_matches(['?', '!', '.', ',', ':', ';', '*', '_', '~', '\'', '"']);
            if unopened {
                address = &address[..address.len() - 1];
            } else if shorter.len() < address.len() {
                address = shorter;
            } else {
                break;
            }
        }
        let starts_a_word = !text[..start].ends_with(char::is_alphanumeric);
        if starts_a_word && address.len() > prefix {
            return Some(start..start + address.len());
        }
        search = start + prefix;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The links in a text, each with what it leads to.
    fn links(markdown: &str) -> Vec<(String, String)> {
        let document = parse(markdown);
        let [Block::Paragraph(spans)] = document.blocks.as_slice() else {
            panic!("{document:?}");
        };
        let links = spans.iter().filter_map(|span| {
            let link = span.link.as_ref()?;
            Some((plain_text(std::slice::from_ref(span)), link.target.clone()))
        });
        links.collect()
    }

    #[test]
    fn web_addresses_become_links() {
        for (text, address) in [
            (
                "See https://ti.com/lit/ds/tl_072.pdf.",
                "https://ti.com/lit/ds/tl_072.pdf",
            ),
            ("(https://a.org/x_(y))", "https://a.org/x_(y)"),
            ("<https://a.org>", "https://a.org"),
            ("**http://a.org/?a=1&b=2**, ok", "http://a.org/?a=1&b=2"),
        ] {
            let expected = (address.to_owned(), address.to_owned());
            assert_eq!(links(text), [expected], "{text}");
        }
        let www = ("www.a.org".to_owned(), "http://www.a.org".to_owned());
        assert_eq!(links("At www.a.org, too"), [www]);
        let own = ("https://b.org".to_owned(), "https://a.org".to_owned());
        assert_eq!(links("[https://b.org](https://a.org)"), [own]);
        for text in ["https://", "xhttps://a.org", "`https://a.org`", "www."] {
            assert_eq!(links(text), [], "{text}");
        }
    }

    #[test]
    fn headings_have_the_same_anchors_as_on_github() {
        let document = parse("# Parts & *Tools*, v1.2\n# Größe\n## `TL072` pins\n# Größe\n");
        let anchors: Vec<_> = document
            .blocks
            .iter()
            .map(|block| match block {
                Block::Heading { anchor, .. } => anchor.as_str(),
                _ => panic!("{block:?}"),
            })
            .collect();
        assert_eq!(
            anchors,
            ["parts--tools-v12", "größe", "tl072-pins", "größe-1"]
        );
    }

    #[test]
    fn checkboxes_know_their_place_in_the_text() {
        let text = "- [ ] é\n  - [x] inner\n- none\n\n1. [X] loose\n\n   more\n";
        let document = parse(text);
        let [
            Block::List { items: first, .. },
            Block::List { items: second, .. },
        ] = document.blocks.as_slice()
        else {
            panic!("{document:?}");
        };
        let task = |item: &Item| {
            let task = item.task.as_ref()?;
            Some((task.done, text[task.source.clone()].to_owned()))
        };
        assert_eq!(task(&first[0]), Some((false, "[ ]".to_owned())));
        assert_eq!(task(&first[1]), None);
        assert_eq!(task(&second[0]), Some((true, "[X]".to_owned())));
        let Some(Block::List { items: inner, .. }) = first[0].blocks.last() else {
            panic!("{document:?}");
        };
        assert_eq!(task(&inner[0]), Some((true, "[x]".to_owned())));
    }

    #[test]
    fn footnotes_are_numbered_as_they_are_used() {
        let document = parse("One[^b], two[^a], again[^b].\n\n[^a]: A\n[^b]: B\n[^c]: unused\n");
        let texts: Vec<_> = document
            .footnotes
            .iter()
            .map(|note| match note.blocks.as_slice() {
                [Block::Paragraph(text)] => plain_text(text),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(texts, ["B ↩", "A ↩"]);
        assert_eq!(document.blocks.len(), 1);
    }

    #[test]
    fn common_html_becomes_text_and_comments_disappear() {
        let document =
            parse("<!-- hidden -->\n\nV<sub>CC</sub> <!-- x -->is 9 V<br>H<abbr>\n\n<div>\n");
        let [Block::Paragraph(first), Block::Paragraph(second)] = document.blocks.as_slice() else {
            panic!("{document:?}");
        };
        assert_eq!(plain_text(first), "VCC is 9 V\nH<abbr>");
        assert!(first[1].style.lowered && !first[2].style.lowered);
        assert_eq!(plain_text(second), "<div>");
    }
}
