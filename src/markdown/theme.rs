//! GitHub's colors and fonts.

use std::sync::Arc;

use eframe::egui::{Color32, FontData, FontDefinitions, FontFamily, FontId};

use super::code::Kind;
use super::document::BlockQuoteKind;

pub struct Theme {
    pub text: Color32,
    pub muted: Color32,
    pub background: Color32,
    /// Behind code blocks and every other table row.
    pub shaded: Color32,
    /// Behind code inside a sentence.
    pub code: Color32,
    pub border: Color32,
    /// Below large headings.
    pub faint_border: Color32,
    pub link: Color32,
    pub checked: Color32,
    note: Accent,
    tip: Accent,
    important: Accent,
    warning: Accent,
    caution: Accent,
    comment: Color32,
    string: Color32,
    constant: Color32,
    keyword: Color32,
    function: Color32,
    tag: Color32,
}

#[derive(Clone, Copy)]
pub struct Accent {
    pub text: Color32,
    pub border: Color32,
}

const DARK: Theme = Theme {
    text: rgb(0xf0f6fc),
    muted: rgb(0x9198a1),
    background: rgb(0x0d1117),
    shaded: rgb(0x151b23),
    // The style sheet has see-through colors here. These are what they look like on the page.
    code: rgb(0x1f242a),
    border: rgb(0x3d444d),
    faint_border: rgb(0x2f353d),
    link: rgb(0x4493f8),
    checked: rgb(0x1f6feb),
    note: accent(0x4493f8, 0x1f6feb),
    tip: accent(0x3fb950, 0x238636),
    important: accent(0xab7df8, 0x8957e5),
    warning: accent(0xd29922, 0x9e6a03),
    caution: accent(0xf85149, 0xda3633),
    comment: rgb(0x9198a1),
    string: rgb(0xa5d6ff),
    constant: rgb(0x79c0ff),
    keyword: rgb(0xff7b72),
    function: rgb(0xd2a8ff),
    tag: rgb(0x7ee787),
};

const LIGHT: Theme = Theme {
    text: rgb(0x1f2328),
    muted: rgb(0x59636e),
    background: rgb(0xffffff),
    shaded: rgb(0xf6f8fa),
    code: rgb(0xeff1f3),
    border: rgb(0xd1d9e0),
    faint_border: rgb(0xdfe4e9),
    link: rgb(0x0969da),
    checked: rgb(0x0969da),
    note: accent(0x0969da, 0x0969da),
    tip: accent(0x1a7f37, 0x1a7f37),
    important: accent(0x8250df, 0x8250df),
    warning: accent(0x9a6700, 0x9a6700),
    caution: accent(0xd1242f, 0xcf222e),
    comment: rgb(0x59636e),
    string: rgb(0x0a3069),
    constant: rgb(0x0550ae),
    keyword: rgb(0xcf222e),
    function: rgb(0x6639ba),
    tag: rgb(0x0550ae),
};

const fn rgb(hex: u32) -> Color32 {
    let [_, r, g, b] = hex.to_be_bytes();
    Color32::from_rgb(r, g, b)
}

const fn accent(text: u32, border: u32) -> Accent {
    Accent {
        text: rgb(text),
        border: rgb(border),
    }
}

impl Theme {
    pub fn new(dark: bool) -> &'static Self {
        if dark { &DARK } else { &LIGHT }
    }

    pub fn accent(&self, kind: BlockQuoteKind) -> Accent {
        match kind {
            BlockQuoteKind::Note => self.note,
            BlockQuoteKind::Tip => self.tip,
            BlockQuoteKind::Important => self.important,
            BlockQuoteKind::Warning => self.warning,
            BlockQuoteKind::Caution => self.caution,
        }
    }

    pub fn code_color(&self, kind: Kind) -> Color32 {
        match kind {
            Kind::Plain => self.text,
            Kind::Comment => self.comment,
            Kind::String => self.string,
            Kind::Constant => self.constant,
            Kind::Keyword => self.keyword,
            Kind::Function => self.function,
            Kind::Tag => self.tag,
        }
    }
}

/// The names of our fonts, and the files. GitHub asks for these two on Linux.
const FONTS: [(&str, &[u8]); 6] = [
    (
        "markdown",
        include_bytes!("../../assets/fonts/NotoSans-Regular.ttf"),
    ),
    (
        "markdown-italic",
        include_bytes!("../../assets/fonts/NotoSans-Italic.ttf"),
    ),
    (
        "markdown-bold",
        include_bytes!("../../assets/fonts/NotoSans-SemiBold.ttf"),
    ),
    (
        "markdown-bold-italic",
        include_bytes!("../../assets/fonts/NotoSans-SemiBoldItalic.ttf"),
    ),
    (
        "markdown-code",
        include_bytes!("../../assets/fonts/LiberationMono-Regular.ttf"),
    ),
    (
        "markdown-code-bold",
        include_bytes!("../../assets/fonts/LiberationMono-Bold.ttf"),
    ),
];

pub fn text_font(size: f32, bold: bool, italic: bool) -> FontId {
    let name = match (bold, italic) {
        (false, false) => "markdown",
        (false, true) => "markdown-italic",
        (true, false) => "markdown-bold",
        (true, true) => "markdown-bold-italic",
    };
    FontId::new(size, FontFamily::Name(name.into()))
}

pub fn code_font(size: f32, bold: bool) -> FontId {
    let name = if bold {
        "markdown-code-bold"
    } else {
        "markdown-code"
    };
    FontId::new(size, FontFamily::Name(name.into()))
}

/// The app's fonts and the ones that Markdown is shown with.
pub fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    for (name, file) in FONTS {
        let fallback = if name.starts_with("markdown-code") {
            FontFamily::Monospace
        } else {
            FontFamily::Proportional
        };
        let mut family = vec![name.to_owned()];
        // These have the symbols that ours lack.
        family.extend(fonts.families[&fallback].iter().cloned());
        fonts
            .font_data
            .insert(name.to_owned(), Arc::new(FontData::from_static(file)));
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    fonts
}
