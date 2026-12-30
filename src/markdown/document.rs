//! What a Markdown text consists of.

use std::ops::Range;
use std::rc::Rc;

pub use pulldown_cmark::{Alignment, BlockQuoteKind};

#[derive(Debug, Default)]
pub struct Document {
    pub blocks: Vec<Block>,
    /// In the order in which the text refers to them.
    pub footnotes: Vec<Footnote>,
}

#[derive(Debug)]
pub enum Block {
    Heading {
        level: usize,
        /// What a link like `#power-supply` refers to.
        anchor: String,
        text: Vec<Span>,
    },
    Paragraph(Vec<Span>),
    /// The text of a list item without empty lines around it.
    TightText(Vec<Span>),
    Code {
        language: String,
        text: String,
    },
    Quote {
        kind: Option<BlockQuoteKind>,
        blocks: Vec<Block>,
    },
    List {
        /// The first number, or `None` for bullets.
        start: Option<u64>,
        items: Vec<Item>,
    },
    Table(Table),
    Rule,
    /// A term with its explanation below it.
    Term(Vec<Span>),
    Definition(Vec<Block>),
}

#[derive(Debug)]
pub struct Item {
    pub task: Option<Task>,
    pub blocks: Vec<Block>,
}

/// A checkbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub done: bool,
    /// Where `[ ]` or `[x]` is in the Markdown text.
    pub source: Range<usize>,
}

#[derive(Debug)]
pub struct Table {
    pub alignments: Vec<Alignment>,
    /// The first row is the header.
    pub rows: Vec<Vec<Vec<Span>>>,
}

#[derive(Debug)]
pub struct Footnote {
    /// What the links to it refer to.
    pub anchor: String,
    pub blocks: Vec<Block>,
}

/// Some text in one style, or an image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub content: Inline,
    pub style: Style,
    pub link: Option<Rc<Link>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inline {
    Text(String),
    Image { link: String, description: String },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
    pub underline: bool,
    pub code: bool,
    pub key: bool,
    pub raised: bool,
    pub lowered: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Link {
    pub target: String,
    /// Lets another link lead back to this one.
    pub anchor: Option<String>,
}
