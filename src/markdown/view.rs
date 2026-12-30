//! Showing a whole Markdown text.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, Galley, Id, OpenUrl, Rect, Role, Sense, Stroke,
    StrokeKind, UiBuilder, WidgetInfo, pos2, text::LayoutJob, vec2,
};

use super::code::{self, Kind};
use super::document::{Block, BlockQuoteKind, Document, Item, Span, Task};
use super::icons::{self, Icon};
use super::parse::{parse, plain, plain_text};
use super::table;
use super::text::{Base, CODE_SCALE, Clicks, Layouter, selectable};
use super::theme::{Theme, code_font};

/// Longer lines are hard to read.
const WIDEST: f32 = 980.0;
const TEXT_SIZE: f32 = 16.0;
/// Between paragraphs and most other blocks.
const GAP: f32 = 16.0;
const LIST_INDENT: f32 = 32.0;
const BAR: f32 = 4.0;

/// Shows a Markdown text, and remembers what it worked out about it.
#[derive(Default)]
pub struct MarkdownView {
    text: String,
    document: Document,
    colored_code: ColoredCode,
    /// The anchor to scroll to.
    destination: Option<String>,
}

/// How to show what this module knows nothing about.
pub struct Content<'a> {
    /// Put in front of image links that don't say how to load them.
    pub image_scheme: &'a str,
    /// Shows code of the given language in another way. Returns false to leave it to this module.
    pub special_code: &'a dyn Fn(&mut egui::Ui, &str, &str) -> bool,
}

/// By language and text, so that code is only colored again when it changes.
#[derive(Default)]
struct ColoredCode(HashMap<(String, String), Colored>);

struct Colored {
    parts: Rc<Vec<(Range<usize>, Kind)>>,
    in_use: bool,
}

impl MarkdownView {
    /// Fills the rest of `ui`. Returns whether a checkbox was ticked, which changes the text.
    pub fn show(&mut self, ui: &mut egui::Ui, text: &mut String, content: &Content<'_>) -> bool {
        if self.text != *text {
            self.text.clone_from(text);
            self.document = parse(text);
        }
        let theme = Theme::new(ui.visuals().dark_mode);
        ui.painter()
            .rect_filled(ui.available_rect_before_wrap(), 0.0, theme.background);

        let destination = self.destination.take();
        let mut page = Page {
            theme,
            content,
            colored_code: &mut self.colored_code,
            destination: destination.as_deref(),
            size: TEXT_SIZE,
            color: theme.text,
            list_depth: 0,
            clicks: Clicks::default(),
            ticked: None,
        };
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                ui.visuals_mut().hyperlink_color = theme.link;
                let space = ui.available_width();
                let padding = if space < 700.0 { 16.0 } else { 32.0 };
                let sides = padding + ((space - WIDEST) / 2.0 - padding).max(0.0);
                ui.add_space(padding);
                indent(ui, sides, sides, |ui| page.document(ui, &self.document));
                ui.add_space(padding);
            });
        let Page { clicks, ticked, .. } = page;
        self.colored_code.clean_up();

        if let Some(link) = clicks.link {
            if let Some(anchor) = link.target.strip_prefix('#') {
                let anchor = percent_encoding::percent_decode_str(anchor).decode_utf8_lossy();
                self.destination = Some(anchor.to_lowercase());
                ui.ctx().request_repaint();
            } else {
                ui.ctx().open_url(OpenUrl::same_tab(&link.target));
            }
        }
        let Some(task) = ticked else {
            return false;
        };
        text.replace_range(task.source, if task.done { "[ ]" } else { "[x]" });
        true
    }
}

impl ColoredCode {
    fn get(&mut self, language: &str, text: &str) -> Rc<Vec<(Range<usize>, Kind)>> {
        let key = (language.to_owned(), text.to_owned());
        let entry = self.0.entry(key).or_insert_with(|| Colored {
            parts: Rc::new(code::highlight(language, text)),
            in_use: true,
        });
        entry.in_use = true;
        entry.parts.clone()
    }

    /// Forgets the code that wasn't shown since the last call.
    fn clean_up(&mut self) {
        self.0.retain(|_, entry| std::mem::take(&mut entry.in_use));
    }
}

/// Shows the blocks of a text below each other.
struct Page<'a> {
    theme: &'static Theme,
    content: &'a Content<'a>,
    colored_code: &'a mut ColoredCode,
    destination: Option<&'a str>,
    size: f32,
    color: Color32,
    /// How many lists are around the current block.
    list_depth: usize,
    clicks: Clicks,
    ticked: Option<Task>,
}

impl<'a> Page<'a> {
    fn document(&mut self, ui: &mut egui::Ui, document: &Document) {
        self.blocks(ui, &document.blocks);
        if document.footnotes.is_empty() {
            return;
        }
        ui.add_space(GAP);
        self.line(ui, self.theme.border);
        self.size = 12.0;
        self.color = self.theme.muted;
        for (index, note) in document.footnotes.iter().enumerate() {
            ui.add_space(GAP);
            self.scroll_to(ui, &note.anchor);
            let number = format!("{}.", index + 1);
            indent(ui, GAP, 0.0, |ui| {
                self.number(ui, &number);
                self.blocks(ui, &note.blocks);
            });
        }
    }

    fn blocks(&mut self, ui: &mut egui::Ui, blocks: &[Block]) {
        let mut gap_before = None;
        for block in blocks {
            // Like in a browser, the larger of the two gaps counts.
            let (above, below) = self.gaps(block);
            if let Some(gap) = gap_before {
                ui.add_space(above.max(gap));
            }
            self.block(ui, block);
            gap_before = Some(below);
        }
    }

    /// The space above and below a block.
    fn gaps(&self, block: &Block) -> (f32, f32) {
        match block {
            Block::Heading { .. } => (24.0, GAP),
            Block::Rule => (24.0, 24.0),
            Block::TightText(_) => (0.0, 0.0),
            Block::Term(_) => (GAP, 0.0),
            Block::List { items, .. } if self.list_depth > 0 => {
                let last = items.last().and_then(|item| item.blocks.last());
                (0.0, last.map_or(0.0, |block| self.gaps(block).1))
            }
            _ => (0.0, GAP),
        }
    }

    fn base(&self) -> Base {
        Base {
            size: self.size,
            line_height: self.size * 1.5,
            bold: false,
            heading: false,
            color: self.color,
        }
    }

    fn layouter(&self, base: Base) -> Layouter<'a> {
        Layouter {
            theme: self.theme,
            image_scheme: self.content.image_scheme,
            base,
        }
    }

    fn block(&mut self, ui: &mut egui::Ui, block: &Block) {
        match block {
            Block::Heading {
                level,
                anchor,
                text,
            } => {
                self.scroll_to(ui, anchor);
                self.heading(ui, *level, text);
            }
            Block::Paragraph(text) | Block::TightText(text) => self.text(ui, text, self.base()),
            Block::Code { language, text } => {
                if !(self.content.special_code)(ui, language, text) {
                    self.code(ui, language, text);
                }
            }
            Block::Quote { kind, blocks } => self.quote(ui, *kind, blocks),
            Block::List { start, items } => self.list(ui, *start, items),
            Block::Table(table) => {
                // Each table needs its own name for the scroll bar and the cells.
                ui.push_id(ui.next_auto_id(), |ui| {
                    let layouter = self.layouter(self.base());
                    table::show(ui, &layouter, table, self.destination, &mut self.clicks);
                });
            }
            Block::Rule => {
                let size = vec2(ui.available_width(), 4.0);
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                ui.painter().rect_filled(rect, 0.0, self.theme.border);
            }
            Block::Term(text) => {
                let base = Base {
                    bold: true,
                    ..self.base()
                };
                self.text(ui, text, base);
            }
            Block::Definition(blocks) => {
                indent(ui, GAP, 0.0, |ui| self.blocks(ui, blocks));
            }
        }
    }

    fn text(&mut self, ui: &mut egui::Ui, spans: &[Span], base: Base) {
        self.layouter(base)
            .lay_out(ui, spans, ui.available_width(), Align::LEFT)
            .show(ui, self.destination, &mut self.clicks);
    }

    fn heading(&mut self, ui: &mut egui::Ui, level: usize, text: &[Span]) {
        let scale = match level {
            1 => 2.0,
            2 => 1.5,
            3 => 1.25,
            4 => 1.0,
            5 => 0.875,
            _ => 0.85,
        };
        let size = self.size * scale;
        let base = Base {
            size,
            line_height: size * 1.25,
            bold: true,
            heading: true,
            color: if level == 6 {
                self.theme.muted
            } else {
                self.color
            },
        };
        self.text(ui, text, base);
        if level <= 2 {
            ui.add_space(size * 0.3);
            self.line(ui, self.theme.faint_border);
        }
    }

    fn line(&self, ui: &mut egui::Ui, color: Color32) {
        let size = vec2(ui.available_width(), 1.0);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter().rect_filled(rect, 0.0, color);
    }

    fn scroll_to(&self, ui: &mut egui::Ui, anchor: &str) {
        if self.destination == Some(anchor) {
            ui.scroll_to_cursor(Some(Align::TOP));
        }
    }

    fn quote(&mut self, ui: &mut egui::Ui, kind: Option<BlockQuoteKind>, blocks: &[Block]) {
        let left = ui.cursor().left_top();
        let accent = kind.map(|kind| (kind, self.theme.accent(kind)));
        indent(ui, BAR + GAP, GAP, |ui| {
            if let Some((kind, accent)) = accent {
                ui.add_space(8.0);
                self.alert_title(ui, kind, accent.text);
                ui.add_space(GAP);
                self.blocks(ui, blocks);
                ui.add_space(8.0);
            } else {
                let color = std::mem::replace(&mut self.color, self.theme.muted);
                self.blocks(ui, blocks);
                self.color = color;
            }
        });
        let bar = Rect::from_min_max(left, pos2(left.x + BAR, ui.min_rect().bottom()));
        let color = accent.map_or(self.theme.border, |(_, accent)| accent.border);
        ui.painter().rect_filled(bar, 0.0, color);
    }

    fn alert_title(&mut self, ui: &mut egui::Ui, kind: BlockQuoteKind, color: Color32) {
        let (icon, title): (&Icon, _) = match kind {
            BlockQuoteKind::Note => (&icons::NOTE, "Note"),
            BlockQuoteKind::Tip => (&icons::TIP, "Tip"),
            BlockQuoteKind::Important => (&icons::IMPORTANT, "Important"),
            BlockQuoteKind::Warning => (&icons::WARNING, "Warning"),
            BlockQuoteKind::Caution => (&icons::CAUTION, "Caution"),
        };
        let place = Rect::from_min_size(ui.cursor().min, egui::Vec2::splat(icons::SIZE));
        icon.paint(ui, place, color);
        indent(ui, icons::SIZE + 8.0, 0.0, |ui| {
            let base = Base {
                line_height: icons::SIZE,
                bold: true,
                color,
                ..self.base()
            };
            self.text(ui, &[plain(title.to_owned())], base);
        });
    }

    fn list(&mut self, ui: &mut egui::Ui, start: Option<u64>, items: &[Item]) {
        let depth = self.list_depth;
        self.list_depth += 1;
        let mut gap_before = None;
        for (index, item) in items.iter().enumerate() {
            let gaps = |block: Option<&Block>| block.map_or((0.0, 0.0), |block| self.gaps(block));
            if let Some(gap) = gap_before {
                let above = gaps(item.blocks.first()).0;
                ui.add_space(above.max(gap).max(4.0));
            }
            gap_before = Some(gaps(item.blocks.last()).1);

            indent(ui, LIST_INDENT, 0.0, |ui| {
                if let Some(task) = &item.task {
                    self.checkbox(ui, task, item);
                } else if let Some(start) = start {
                    let number = start.saturating_add(index as u64);
                    self.number(ui, &format!("{}.", number_text(number, depth)));
                } else {
                    self.bullet(ui, depth);
                }
                if item.blocks.is_empty() {
                    ui.add_space(self.base().line_height);
                }
                self.blocks(ui, &item.blocks);
            });
        }
        self.list_depth = depth;
    }

    fn bullet(&self, ui: &egui::Ui, depth: usize) {
        let scale = self.size / TEXT_SIZE;
        let center = ui.cursor().min + vec2(-15.0, 13.0) * scale;
        let size = 6.0 * scale;
        match depth {
            0 => {
                ui.painter().circle_filled(center, size / 2.0, self.color);
            }
            1 => {
                let line = Stroke::new(1.0, self.color);
                ui.painter().circle_stroke(center, size / 2.0 - 0.5, line);
            }
            _ => {
                let square = Rect::from_center_size(center, egui::Vec2::splat(size));
                ui.painter().rect_filled(square, 0.0, self.color);
            }
        }
    }

    /// Puts the number left of the text that comes next.
    fn number(&self, ui: &egui::Ui, number: &str) {
        let layouter = self.layouter(self.base());
        let number = plain(number.to_owned());
        let position = ui.cursor().min - vec2(self.size / 4.0, 0.0);
        layouter
            .lay_out(ui, &[number], f32::INFINITY, Align::RIGHT)
            .paint(ui, position);
    }

    fn checkbox(&mut self, ui: &egui::Ui, task: &Task, item: &Item) {
        let corner = ui.cursor().min + vec2(-22.0, 5.0);
        let rect = Rect::from_min_size(corner, egui::Vec2::splat(13.0));
        let response = ui.interact(
            rect.expand(3.0),
            // The place in the text is different for every checkbox.
            ui.scope_id().with(("task", task.source.start)),
            Sense::click(),
        );
        response.widget_info(|| {
            let label = match item.blocks.first() {
                Some(Block::Paragraph(text) | Block::TightText(text)) => plain_text(text),
                _ => String::new(),
            };
            WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), task.done, label.trim())
        });
        let corners = CornerRadius::same(2);
        let border = if task.done {
            self.theme.checked
        } else {
            self.theme.muted
        };
        let fill = if task.done {
            self.theme.checked
        } else {
            self.theme.background
        };
        ui.painter().rect(
            rect,
            corners,
            fill,
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
        if task.done {
            icons::CHECK.paint(ui, rect, Color32::WHITE);
        }
        if response.has_focus() {
            let line = Stroke::new(2.0, self.theme.link);
            ui.painter()
                .rect_stroke(rect.expand(2.0), corners, line, StrokeKind::Outside);
        }
        if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.ticked = Some(task.clone());
        }
    }

    fn code(&mut self, ui: &mut egui::Ui, language: &str, text: &str) {
        let text = text.strip_suffix('\n').unwrap_or(text);
        let size = self.size * CODE_SCALE;
        let mut job = LayoutJob::default();
        job.wrap.max_width = f32::INFINITY;
        for (range, kind) in self.colored_code.get(language, text).iter() {
            let format = egui::TextFormat {
                line_height: Some(size * 1.45),
                ..egui::TextFormat::simple(code_font(size, false), self.theme.code_color(*kind))
            };
            job.append(&text[range.clone()], 0.0, format);
        }
        let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));

        let outside = vec2(ui.available_width(), galley.size().y + 2.0 * GAP);
        let (rect, response) = ui.allocate_exact_size(outside, Sense::hover());
        ui.painter().rect_filled(rect, 6.0, self.theme.shaded);
        ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
            egui::ScrollArea::horizontal()
                .id_salt(response.id)
                .auto_shrink(false)
                .show(ui, |ui| show_code(ui, galley));
        });
        if ui.rect_contains_pointer(rect) {
            self.copy_button(ui, rect, response.id.with("copy"), text);
        }
    }

    fn copy_button(&self, ui: &egui::Ui, code: Rect, id: Id, text: &str) {
        let size = egui::Vec2::splat(28.0);
        let place = Rect::from_min_size(code.right_top() + vec2(-8.0 - size.x, 8.0), size);
        let response = ui.interact(place, id, Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), "Copy"));
        if response.clicked() {
            ui.ctx().copy_text(text.to_owned());
            ui.data_mut(|data| data.insert_temp(id, true));
        }
        // The check mark stays until the mouse leaves.
        let copied = ui.data(|data| data.get_temp(id)).unwrap_or(false);
        if copied && !response.hovered() {
            ui.data_mut(|data| data.insert_temp(id, false));
        }
        let fill = if response.hovered() {
            self.theme.code
        } else {
            self.theme.shaded
        };
        let border = Stroke::new(1.0, self.theme.border);
        ui.painter()
            .rect(place, 6.0, fill, border, StrokeKind::Inside);
        let (icon, color) = if copied {
            (&icons::CHECK, self.theme.accent(BlockQuoteKind::Tip).text)
        } else {
            (&icons::COPY, self.theme.muted)
        };
        let middle = egui::Vec2::splat(icons::SIZE);
        icon.paint(ui, Rect::from_center_size(place.center(), middle), color);
        response.on_hover_text("Copy");
    }
}

fn show_code(ui: &mut egui::Ui, galley: std::sync::Arc<Galley>) {
    let size = galley.size() + egui::Vec2::splat(2.0 * GAP);
    let (rect, response) = ui.allocate_exact_size(size, selectable());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, ui.is_enabled(), galley.text()));
    egui::text_selection::LabelSelectionState::label_text_selection(
        ui,
        &response,
        rect.min + egui::Vec2::splat(GAP),
        galley,
        Color32::PLACEHOLDER,
        Stroke::NONE,
    );
}

/// Shows something with space on both sides.
fn indent<R>(ui: &mut egui::Ui, left: f32, right: f32, show: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let mut rect = ui.available_rect_before_wrap();
    rect.min.x += left;
    rect.max.x = (rect.max.x - right).max(rect.min.x);
    ui.scope_builder(UiBuilder::new().max_rect(rect), show)
        .inner
}

/// Lists inside lists count with roman numerals, and then with letters.
fn number_text(number: u64, depth: usize) -> String {
    match depth {
        1 if (1..4000).contains(&number) => roman(number),
        2.. if number > 0 => letters(number),
        _ => number.to_string(),
    }
}

fn roman(mut number: u64) -> String {
    const NUMERALS: [(u64, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut text = String::new();
    for (value, numeral) in NUMERALS {
        while number >= value {
            text.push_str(numeral);
            number -= value;
        }
    }
    text
}

fn letters(mut number: u64) -> String {
    let mut text = String::new();
    while number > 0 {
        number -= 1;
        text.insert(0, char::from(b'a' + (number % 26) as u8));
        number /= 26;
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inner_lists_count_in_their_own_way() {
        for (number, depth, text) in [
            (12, 0, "12"),
            (4, 1, "iv"),
            (1999, 1, "mcmxcix"),
            (0, 1, "0"),
            (1, 2, "a"),
            (26, 2, "z"),
            (27, 3, "aa"),
            (0, 2, "0"),
        ] {
            assert_eq!(number_text(number, depth), text);
        }
    }
}
