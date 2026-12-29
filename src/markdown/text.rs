//! Laying out text with links and images in it.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use eframe::egui::text_selection::LabelSelectionState;
use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, FontId, Galley, Margin, Pos2, Rect, Response,
    Role, Sense, Stroke, TextFormat, Vec2, WidgetInfo, pos2, text::LayoutJob, vec2,
};

use super::document::{Inline, Link, Span, Style};
use super::icons;
use super::theme::{Theme, code_font, text_font};

/// Code is a little smaller than the text around it.
pub const CODE_SCALE: f32 = 0.85;

/// How the text of a block looks, apart from the styles inside it.
#[derive(Clone, Copy)]
pub struct Base {
    pub size: f32,
    pub line_height: f32,
    pub bold: bool,
    /// In headings, code is as large as the text.
    pub heading: bool,
    pub color: Color32,
}

/// Text that is ready to be shown.
pub struct Text {
    galley: Arc<Galley>,
    links: Vec<(Range<usize>, Rc<Link>)>,
    images: Vec<Image>,
}

/// An image takes the place of two characters.
struct Image {
    first_character: usize,
    size: Vec2,
    picture: Picture,
    description: String,
}

enum Picture {
    Shown(egui::Image<'static>),
    Loading,
    Broken(String),
}

/// What happened to a piece of text.
#[derive(Default)]
pub struct Clicks {
    pub link: Option<Rc<Link>>,
}

/// Lays out text at most this wide.
pub struct Layouter<'a> {
    pub theme: &'a Theme,
    /// Put in front of image links that don't say how to load them.
    pub image_scheme: &'a str,
    pub base: Base,
}

impl Layouter<'_> {
    pub fn lay_out(&self, ui: &egui::Ui, spans: &[Span], width: f32, align: Align) -> Text {
        let mut job = LayoutJob::default();
        job.wrap.max_width = width;
        job.halign = align;
        let (mut links, mut images) = (Vec::new(), Vec::new());
        let mut characters = 0;
        for span in spans {
            let start = characters;
            let mut add = |job: &mut LayoutJob, text: &str, format| {
                job.append(text, 0.0, format);
                characters += text.chars().count();
            };
            match &span.content {
                Inline::Text(text) => add(&mut job, text, self.format(ui, span)),
                Inline::Image { link, description } => {
                    let (picture, size) = self.load(ui, link, width);
                    for spacing in [0.0, 1.0] {
                        let mut format = TextFormat::simple(
                            // As narrow as possible, since the spacing is what counts.
                            text_font(1.0, false, false),
                            Color32::TRANSPARENT,
                        );
                        format.line_height = Some(size.y);
                        let character = metrics(ui, &format.font_id).space;
                        format.extra_letter_spacing = spacing * (size.x - 2.0 * character);
                        add(&mut job, "\u{a0}", format);
                    }
                    if matches!(picture, Picture::Broken(_)) {
                        let name = if description.is_empty() {
                            link
                        } else {
                            description
                        };
                        let mut format = self.format(ui, span);
                        if span.link.is_none() {
                            format.color = self.theme.muted;
                        }
                        add(&mut job, &format!(" {name}"), format);
                    }
                    images.push(Image {
                        first_character: start,
                        size,
                        picture,
                        description: description.clone(),
                    });
                }
            }
            if let Some(link) = &span.link {
                match links.last_mut() {
                    // A link can have several styles.
                    Some((range, last)) if Rc::ptr_eq(last, link) => {
                        let range: &mut Range<usize> = range;
                        range.end = characters;
                    }
                    _ => links.push((start..characters, link.clone())),
                }
            }
        }
        if job.is_empty() {
            // Even an empty table cell is as high as a line.
            job.append(" ", 0.0, self.text_format(ui, Style::default()));
        }
        Text {
            galley: ui.fonts_mut(|fonts| fonts.layout_job(job)),
            links,
            images,
        }
    }

    fn load(&self, ui: &egui::Ui, link: &str, width: f32) -> (Picture, Vec2) {
        let uri = if link.contains("://") || link.starts_with("data:") {
            link.to_owned()
        } else {
            format!("{}{link}", self.image_scheme)
        };
        let image = egui::Image::from_uri(uri)
            .fit_to_original_size(1.0)
            .max_width(width);
        let space = vec2(width, f32::INFINITY);
        match image.load_for_size(ui.ctx(), space) {
            Err(error) => (Picture::Broken(error.to_string()), Vec2::splat(icons::SIZE)),
            Ok(_) => match image.load_and_calc_size(ui, space) {
                Some(size) => (Picture::Shown(image), size),
                None => (Picture::Loading, Vec2::splat(icons::SIZE)),
            },
        }
    }

    fn format(&self, ui: &egui::Ui, span: &Span) -> TextFormat {
        let mut format = self.text_format(ui, span.style);
        if span.link.is_some() {
            format.color = self.theme.link;
        }
        let line = Stroke::new((self.base.size / 16.0).max(1.0), format.color);
        if span.style.strikethrough {
            format.strikethrough = line;
        }
        if span.style.underline {
            format.underline = line;
        }
        format
    }

    fn text_format(&self, ui: &egui::Ui, style: Style) -> TextFormat {
        let base = self.base;
        let bold = base.bold || style.bold;
        let small = style.raised || style.lowered;
        let size = base.size * if small { 0.75 } else { 1.0 };
        let mut format = TextFormat::default();
        let mut background_margin = Vec2::ZERO;
        if style.key {
            format.font_id = code_font(size * 11.0 / 16.0, bold);
            format.background = self.theme.shaded;
            format.background_stroke = Stroke::new(1.0, self.theme.border);
            background_margin = Vec2::splat(4.0);
        } else if style.code {
            let size = if base.heading {
                size
            } else {
                size * CODE_SCALE
            };
            format.font_id = code_font(size, bold);
            format.background = self.theme.code;
            background_margin = if base.heading {
                vec2(0.2, 0.0) * size
            } else {
                vec2(0.4, 0.2) * size
            };
        } else {
            format.font_id = text_font(size, bold, style.italic);
        }
        format.italics = style.italic && (style.code || style.key);
        format.color = base.color;
        format.expand_bg = 0.0;
        format.background_margin = Margin::from(background_margin);
        format.background_corner_radius = CornerRadius::same(6);

        // Put everything on the baseline of the normal text. The row can be higher than one line,
        // because of an image, so this is relative to its bottom.
        let normal = metrics(ui, &text_font(base.size, base.bold, false));
        let baseline = normal.ascent + (base.line_height - normal.height) / 2.0;
        let own = metrics(ui, &format.font_id);
        if style.raised {
            // From the top instead, or it would make the row higher.
            let baseline = baseline - size / 2.0;
            format.valign = Align::TOP;
            format.line_height = Some(2.0 * (baseline - own.ascent) + own.height);
        } else {
            let lowered = if style.lowered { size / 4.0 } else { 0.0 };
            let below = base.line_height - baseline - lowered;
            format.valign = Align::BOTTOM;
            format.line_height = Some(2.0 * (own.ascent + below) - own.height);
        }
        format
    }
}

#[derive(Clone, Copy)]
struct Metrics {
    ascent: f32,
    height: f32,
    space: f32,
}

fn metrics(ui: &egui::Ui, font: &FontId) -> Metrics {
    let galley = ui.fonts_mut(|fonts| {
        fonts.layout_no_wrap("\u{a0}".to_owned(), font.clone(), Color32::TRANSPARENT)
    });
    let glyph = galley.rows[0].glyphs[0];
    Metrics {
        ascent: glyph.font_ascent,
        height: glyph.font_height,
        space: glyph.advance_width,
    }
}

impl Text {
    pub fn size(&self) -> Vec2 {
        self.galley.size()
    }

    pub fn align(&self) -> Align {
        self.galley.job.halign
    }

    /// The width of the longest word or image. Only for text that was laid out on one line.
    pub fn longest_word(&self) -> f32 {
        let mut longest: f32 = 0.0;
        for row in &self.galley.rows {
            let mut start = None;
            for glyph in &row.glyphs {
                if glyph.chr == ' ' {
                    start = None;
                } else {
                    let start = *start.get_or_insert(glyph.pos.x);
                    longest = longest.max(glyph.max_x() - start);
                }
            }
        }
        // Rounded up, so that the word really fits.
        longest.ceil() + 1.0
    }

    /// Shows the text without letting the mouse do anything with it.
    pub fn paint(self, ui: &egui::Ui, position: Pos2) {
        ui.painter()
            .galley(position, self.galley, Color32::PLACEHOLDER);
    }

    /// Shows the text below what is already there.
    pub fn show(self, ui: &mut egui::Ui, anchor: Option<&str>, clicks: &mut Clicks) -> Rect {
        let size = vec2(ui.available_width(), self.size().y);
        let (rect, response) = ui.allocate_exact_size(size, selectable());
        self.show_at(ui, &response, rect.min, anchor, clicks);
        rect
    }

    /// Shows the text in the place of `response`. If a link in it has this anchor, scrolls there.
    pub fn show_at(
        self,
        ui: &mut egui::Ui,
        response: &Response,
        position: Pos2,
        anchor: Option<&str>,
        clicks: &mut Clicks,
    ) {
        let offset = position.to_vec2();
        let words = self.galley.text().replace('\u{a0}', " ");
        let words = words.trim();
        if !words.is_empty() {
            response.widget_info(|| WidgetInfo::labeled(Role::Label, ui.is_enabled(), words));
        }
        if ui.is_rect_visible(response.rect) {
            LabelSelectionState::label_text_selection(
                ui,
                response,
                position,
                self.galley.clone(),
                Color32::PLACEHOLDER,
                Stroke::NONE,
            );
        }

        for (index, image) in self.images.iter().enumerate() {
            let place = image.first_character..image.first_character + 2;
            let Some((place, _)) = self.places(place).pop() else {
                continue;
            };
            let place = place.translate(offset);
            let rect = Rect::from_min_size(place.right_bottom() - image.size, image.size);
            let id = response.id.with(("image", index));
            let shown = ui.interact(rect, id, Sense::hover());
            match &image.picture {
                Picture::Shown(picture) => {
                    picture.paint_at(ui, rect);
                    let description = &image.description;
                    shown.widget_info(|| {
                        WidgetInfo::labeled(Role::Image, ui.is_enabled(), description)
                    });
                }
                Picture::Loading => egui::Spinner::new().paint_at(ui, rect),
                Picture::Broken(error) => {
                    icons::WARNING.paint(ui, rect, ui.visuals().warn_fg_color);
                    shown.on_hover_text(error);
                }
            }
        }

        for (index, (range, link)) in self.links.iter().enumerate() {
            let places = self.places(range.clone());
            let id = response.id.with(("link", index));
            let responses = places.iter().enumerate().map(|(row, (place, _))| {
                ui.interact(place.translate(offset), id.with(row), Sense::click())
            });
            let Some(shown) = responses.reduce(|all, row| all | row) else {
                continue;
            };
            let text = self.galley.text().chars();
            let text: String = text.skip(range.start).take(range.len()).collect();
            shown.widget_info(|| WidgetInfo::labeled(Role::Link, ui.is_enabled(), &text));
            if anchor.is_some() && link.anchor.as_deref() == anchor {
                shown.scroll_to_me(Some(Align::Center));
            }
            if shown.hovered() || shown.has_focus() {
                for (place, baseline) in &places {
                    let y = position.y + baseline + 3.0;
                    let x = place.translate(offset).x_range();
                    let color = ui.visuals().hyperlink_color;
                    ui.painter().hline(x, y, Stroke::new(1.0, color));
                }
            }
            if shown.clicked() {
                clicks.link = Some(link.clone());
            }
            let shown = shown.on_hover_cursor(CursorIcon::PointingHand);
            if link.target != text && !link.target.starts_with('#') {
                shown.on_hover_text(&link.target);
            }
        }
    }

    /// Where these characters are, for each row, and the baseline there.
    fn places(&self, characters: Range<usize>) -> Vec<(Rect, f32)> {
        let mut places = Vec::new();
        let mut row_start = 0;
        for row in &self.galley.rows {
            let count = row.glyphs.len();
            let from = characters.start.clamp(row_start, row_start + count) - row_start;
            let to = characters.end.clamp(row_start, row_start + count) - row_start;
            if from < to {
                let (first, last) = (&row.glyphs[from], &row.glyphs[to - 1]);
                let rect = Rect::from_min_max(
                    pos2(row.pos.x + first.pos.x, row.pos.y),
                    pos2(row.pos.x + last.max_x(), row.pos.y + row.size.y),
                );
                places.push((rect, row.pos.y + first.pos.y));
            }
            row_start += count + usize::from(row.ends_with_newline);
        }
        places
    }
}

/// Lets the mouse select text without the Tab key stopping there.
pub fn selectable() -> Sense {
    Sense::click_and_drag() - Sense::FOCUSABLE
}
