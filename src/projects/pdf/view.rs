//! The view of a PDF: scrolling, zooming, and selecting text.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fs;
use std::ops::Range;
use std::path::Path;
use std::time::{Duration, SystemTime};

use eframe::egui::text_selection::LabelSelectionState;
use eframe::egui::{
    self, Align2, Color32, CursorIcon, Event, Id, Key, Modifiers, PointerButton, Pos2, Rect,
    RichText, Sense, Stroke, StrokeKind, TextStyle, Vec2, vec2,
};

use super::layout::{GAP, Layout, Place};
use super::loader::{Done, Job, Loader};
use super::page_text::PageText;
use super::tiles::{Tile, Tiles};
use crate::projects::files::ProjectFile;
use crate::projects::search::Query;
use crate::projects::zoom::{MAX_PERCENT, MIN_PERCENT, Zoom, show_percent};

/// Points on screen for a point on paper, at 100%.
const FULL_SIZE: f32 = 96.0 / 72.0;
/// How long, in seconds, the zoom must stay the same before pages are drawn for it.
const PATIENCE: f64 = 0.12;
/// Beyond this, marking matches on a page only makes it slow.
const MAX_MARKS: usize = 1_000;
/// Drawn over the text, so they must be see-through.
const SELECTED: Color32 = Color32::from_rgba_unmultiplied_const(40, 120, 255, 80);
const FOUND: Color32 = Color32::from_rgba_unmultiplied_const(255, 214, 0, 90);
const CHOSEN: Color32 = Color32::from_rgba_unmultiplied_const(255, 130, 0, 130);

pub struct PdfView {
    file: ProjectFile,
    version: Version,
    loader: Loader,
    pages: Option<Result<Vec<Vec2>, String>>,
    texts: HashMap<usize, Result<PageText, String>>,
    tiles: Tiles,
    selection: Option<Selection>,
    /// Text is copied once all pages of the selection were read.
    is_copying: bool,
    found: Option<Found>,
    /// What was on screen last.
    shown: Option<Shown>,
    next: Option<Move>,
}

/// Tells whether a file changed.
type Version = Option<(SystemTime, u64)>;

/// A place in the text: the page, and the byte in it.
type Spot = (usize, usize);

#[derive(Clone, Copy)]
struct Selection {
    start: Spot,
    /// Where the pointer is. This can be before the start.
    end: Spot,
}

/// What was searched for.
struct Found {
    query: Query,
    /// By page, as far as they were needed.
    matches: HashMap<usize, Vec<Range<usize>>>,
    /// The match that the user chose.
    chosen: Spot,
    /// Whether it still has to be brought into view.
    is_wanted: bool,
}

struct Shown {
    layout: Layout,
    /// The part of the layout in view.
    view: Rect,
    page: usize,
    zoomed_at: f64,
}

/// Where to scroll.
#[derive(Debug, Clone, Copy)]
enum Move {
    /// This place goes to the top.
    Top(Place),
    /// This place goes to the middle.
    Middle(Place),
    Down(f32),
}

impl PdfView {
    pub fn new(ctx: &egui::Context, file: ProjectFile) -> Self {
        // Goes back to where the user was before, if it was open earlier.
        let place = ctx.data(|data| data.get_temp(place_id(&file.path)));
        Self {
            version: version(&file.path),
            loader: Loader::new(ctx, file.path.clone()),
            file,
            pages: None,
            texts: HashMap::new(),
            tiles: Tiles::default(),
            selection: None,
            is_copying: false,
            found: None,
            shown: None,
            next: Some(Move::Top(place.unwrap_or_else(|| top_of(0)))),
        }
    }

    pub fn path(&self) -> &Path {
        &self.file.path
    }

    /// Reads the file again if it changed.
    pub fn refresh(&mut self, ctx: &egui::Context) {
        let version = version(&self.file.path);
        if self.version != version {
            *self = Self::new(ctx, self.file.clone());
        }
    }

    /// Goes to a match on a page, which starts at 1, at a byte of its text.
    pub fn look_at(&mut self, query: Query, page: usize, at: usize) {
        let page = page - 1;
        let same = self.found.take().filter(|found| found.query == query);
        self.found = Some(Found {
            query,
            matches: same.map(|found| found.matches).unwrap_or_default(),
            chosen: (page, at),
            is_wanted: true,
        });
        // The match itself is only known after the page is read.
        if self.shown.as_ref().is_none_or(|shown| shown.page != page) {
            self.next = Some(Move::Top(top_of(page)));
        }
    }

    pub fn clear_highlight(&mut self) {
        self.found = None;
    }

    /// Keys that go through the pages, and Ctrl+C.
    pub fn handle_keys(&mut self, ctx: &egui::Context) {
        let pressed = |key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        let has_selected = self.selection.is_some_and(|s| s.start != s.end);
        if has_selected
            && ctx.input(|i| i.events.contains(&Event::Copy))
            // The user may have selected the text of a label after that of the page.
            && !ctx.plugin::<LabelSelectionState>().lock().has_selection()
        {
            self.is_copying = true;
        }
        let (Some(shown), Some(Ok(pages))) = (&self.shown, &self.pages) else {
            return;
        };
        let (screen, last) = (0.9 * shown.view.height(), pages.len() - 1);
        let next = if pressed(Key::PageDown) {
            Move::Down(screen)
        } else if pressed(Key::PageUp) {
            Move::Down(-screen)
        } else if pressed(Key::Home) {
            Move::Top(top_of(0))
        } else if pressed(Key::End) {
            Move::Down(shown.layout.size.y)
        } else if pressed(Key::ArrowRight) {
            Move::Top(top_of((shown.page + 1).min(last)))
        } else if pressed(Key::ArrowLeft) {
            Move::Top(top_of(shown.page.saturating_sub(1)))
        } else {
            return;
        };
        self.next = Some(next);
    }

    /// `name` is the path inside the project. Returns the page, starting at 1, to open
    /// in the user's own PDF app if that was asked for.
    pub fn show(&mut self, ui: &mut egui::Ui, name: &str, zoom: &mut Zoom) -> Option<usize> {
        self.receive();
        ui.label(RichText::new(name).strong());
        let open = ui
            .horizontal_wrapped(|ui| self.show_controls(ui, zoom))
            .inner;
        ui.separator();
        match &self.pages {
            None => {
                self.loader.want(vec![Job::Sizes]);
                ui.spinner();
            }
            Some(Err(problem)) => {
                let problem = format!("This file {problem}.");
                ui.colored_label(ui.visuals().error_fg_color, problem);
            }
            Some(Ok(_)) => self.show_pages(ui, zoom),
        }
        open
    }

    fn receive(&mut self) {
        for done in self.loader.receive() {
            match done {
                Done::Sizes(sizes) => self.pages = Some(sizes),
                Done::Text(page, text) => {
                    self.texts.insert(page, text);
                }
                Done::Drawn(tile, texture) => self.tiles.add(tile, texture),
            }
        }
    }

    fn show_controls(&mut self, ui: &mut egui::Ui, zoom: &mut Zoom) -> Option<usize> {
        let page = self.shown.as_ref().map_or(0, |shown| shown.page);
        if let Some(Ok(pages)) = &self.pages {
            let count = pages.len();
            let mut target = None;
            let previous = ui.add_enabled(page > 0, egui::Button::new("Previous"));
            if previous
                .on_hover_text("Previous page (left arrow)")
                .clicked()
            {
                target = Some(page - 1);
            }
            let next = ui.add_enabled(page + 1 < count, egui::Button::new("Next"));
            if next.on_hover_text("Next page (right arrow)").clicked() {
                target = Some(page + 1);
            }
            let label = ui.label("Page");
            let mut typed = page + 1;
            let field = egui::DragValue::new(&mut typed)
                .range(1..=count)
                .update_while_editing(false);
            let size = vec2(44.0, ui.spacing().interact_size.y);
            let field = ui.add_sized(size, field).labelled_by(label.id);
            if field
                .on_hover_text("Click to type a page, or drag")
                .changed()
            {
                target = Some(typed - 1);
            }
            ui.label(format!("of {count}"));
            if let Some(target) = target {
                self.next = Some(Move::Top(top_of(target)));
            }
            ui.selectable_value(zoom, Zoom::Fit, "Fit");
            ui.selectable_value(zoom, Zoom::Width, "Fit width");
            let shown = self.shown.as_ref();
            let percent = shown.map_or(100.0, |shown| shown.layout.scale / FULL_SIZE * 100.0);
            show_percent(ui, zoom, percent);
        }
        let open = ui.button("Open in its own app").clicked();
        open.then_some(page + 1)
    }

    fn show_pages(&mut self, ui: &mut egui::Ui, zoom: &mut Zoom) {
        let Some(Ok(pages)) = &self.pages else {
            return;
        };
        let pages = pages.clone();
        // Room for the scroll bars, which would otherwise come and go with the zoom.
        let bar = Vec2::splat(ui.spacing().scroll.allocated_width());
        let area = ui.available_rect_before_wrap();
        let view = (area.size() - bar).max(vec2(1.0, 1.0));

        let pinch = ui.input(egui::InputState::zoom_delta);
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let pointer = pointer.filter(|at| ui.rect_contains_pointer(area) && area.contains(*at));
        let zoom_at = pointer.filter(|_| pinch != 1.0);
        if zoom_at.is_some()
            && let Some(shown) = &self.shown
        {
            let percent = shown.layout.scale / FULL_SIZE * 100.0 * pinch;
            *zoom = Zoom::Percent(percent.clamp(MIN_PERCENT, MAX_PERCENT));
        }
        let room = (view - Vec2::splat(2.0 * GAP)).max(vec2(1.0, 1.0));
        let percent = zoom.percent(usual_size(&pages) * FULL_SIZE, room);
        let layout = Layout::new(&pages, percent / 100.0 * FULL_SIZE, view.x);

        let now = ui.input(|i| i.time);
        let mut zoomed_at = self
            .shown
            .as_ref()
            .map_or(f64::MIN, |shown| shown.zoomed_at);
        if let Some(shown) = &self.shown
            && shown.layout.scale != layout.scale
        {
            zoomed_at = now;
        }
        let anchor = match (zoom_at, &zoom) {
            (Some(at), _) => at - area.min,
            (None, Zoom::Percent(_)) => view / 2.0,
            // The window may be changing size, which shouldn't move the text.
            (None, _) => vec2(view.x / 2.0, 0.0),
        };
        // It would look like a shadow on the white paper.
        ui.spacing_mut().scroll.fade.strength = 0.0;
        let mut scroll = egui::ScrollArea::both()
            .id_salt(&self.file.path)
            .auto_shrink(false);
        if let Some(offset) = self.offset(&layout, view, anchor) {
            let end = (layout.size - view).max(Vec2::ZERO);
            scroll = scroll.scroll_offset(offset.clamp(Vec2::ZERO, end));
        }
        let is_settled = now - zoomed_at >= PATIENCE;
        if !is_settled {
            let rest = Duration::from_secs_f64(PATIENCE);
            ui.ctx().request_repaint_after(rest);
        }
        let view = scroll
            .show_viewport(ui, |ui, view| {
                let size = layout.size.max(view.size());
                let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
                let origin = rect.min.to_vec2();
                self.select(ui, &response, &layout, origin);
                self.show_view(ui, &pages, &layout, view, origin, is_settled);
                view
            })
            .inner;

        let is_at_end = view.bottom() >= layout.size.y - 1.0 && view.top() > 0.0;
        let page = if is_at_end {
            pages.len() - 1
        } else {
            layout.page_at(view.top() + view.height() / 3.0)
        };
        let before = self.shown.as_ref();
        if before.is_none_or(|s| s.page != page || s.layout.scale != layout.scale) {
            // The controls above show the page and zoom, and were drawn already.
            ui.ctx().request_repaint();
        }
        let top = layout.place(view.min);
        ui.data_mut(|data| data.insert_temp(place_id(&self.file.path), top));
        self.shown = Some(Shown {
            layout,
            view,
            page,
            zoomed_at,
        });
        self.finish_copying(ui.ctx());
        self.tiles.clean_up();
    }

    /// Where to scroll to, if anywhere. `anchor` is what stays in place while zooming.
    fn offset(&mut self, layout: &Layout, view: Vec2, anchor: Vec2) -> Option<Vec2> {
        let shown = self.shown.as_ref();
        // Starts in the middle, because a few pages can be wider than the view.
        let middle = vec2((layout.size.x - view.x) / 2.0, 0.0);
        let mut offset = shown.map_or(middle, |shown| shown.view.min.to_vec2());
        let zoomed = shown.filter(|shown| shown.layout.scale != layout.scale);
        if let Some(shown) = zoomed {
            let place = shown.layout.place((offset + anchor).to_pos2());
            offset = layout.position(place).to_vec2() - anchor;
        }
        match self.next.take() {
            None if zoomed.is_none() => return None,
            None => {}
            Some(Move::Down(distance)) => offset.y += distance,
            Some(Move::Top(place)) => offset.y = layout.position(place).y,
            Some(Move::Middle(place)) => {
                let place = layout.position(place).to_vec2();
                offset.y = place.y - view.y / 2.0;
                if place.x < offset.x || place.x > offset.x + view.x {
                    offset.x = place.x - view.x / 2.0;
                }
            }
        }
        Some(offset)
    }

    /// Paints what is in `view`, and asks for what is missing. `origin` is where the
    /// layout starts on screen.
    fn show_view(
        &mut self,
        ui: &egui::Ui,
        pages: &[Vec2],
        layout: &Layout,
        view: Rect,
        origin: Vec2,
        is_settled: bool,
    ) {
        let density = ui.ctx().pixels_per_point();
        let covering = |page: usize, part: Rect| {
            let corner = layout.page(page).min;
            let on_paper = |at: Pos2| ((at - corner) / layout.scale).to_pos2();
            let part = Rect::from_min_max(on_paper(part.min), on_paper(part.max));
            Tile::covering(page, pages[page], layout.scale * density, part)
        };
        let (mut first, mut later) = (vec![], vec![]);
        let painter = ui.painter();
        let visible = layout.between(view.top(), view.bottom());
        for page in visible.clone() {
            let rect = layout.page(page).translate(origin);
            // Whole pixels, so that the letters stay sharp.
            let corner = (rect.min.to_vec2() * density).round() / density;
            let rect = Rect::from_min_size(corner.to_pos2(), rect.size());
            painter.rect_filled(rect, 0.0, Color32::WHITE);
            let tiles = covering(page, view);
            let is_shown = self.tiles.paint(painter, rect, layout.scale, &tiles);
            let in_view = rect.intersect(painter.clip_rect());
            if let Some(problem) = self.tiles.problem(&tiles) {
                let font = TextStyle::Body.resolve(ui.style());
                let text = format!("This page {problem}.");
                let color = Color32::DARK_RED;
                painter.text(in_view.center(), Align2::CENTER_CENTER, text, font, color);
            } else if !is_shown && in_view.is_positive() {
                let place = Rect::from_center_size(in_view.center(), Vec2::splat(24.0));
                egui::Spinner::new()
                    .color(Color32::GRAY)
                    .paint_at(ui, place);
            }
            let border = Stroke::new(1.0, ui.visuals().weak_text_color());
            painter.rect_stroke(rect, 0.0, border, StrokeKind::Outside);
            self.mark(painter, page, layout, origin);

            first.extend(tiles.into_iter().map(Job::Draw));
            first.push(Job::Text(page));
        }
        // What the user is likely to scroll to next.
        let near = view.expand2(vec2(0.0, view.height()));
        for page in layout.between(near.top(), near.bottom()) {
            later.extend(covering(page, near).into_iter().map(Job::Draw));
            later.push(Job::Text(page));
        }
        if let Some(selection) = self.selection.filter(|_| self.is_copying) {
            let (start, end) = selection.sorted();
            first.extend((start.0..=end.0).map(Job::Text));
        }
        let mut jobs = first;
        for job in later {
            if !jobs.contains(&job) {
                jobs.push(job);
            }
        }
        jobs.retain(|job| match job {
            Job::Draw(tile) => self.tiles.is_missing(tile) && is_settled,
            Job::Text(page) => !self.texts.contains_key(page),
            Job::Sizes => false,
        });
        self.loader.want(jobs);
        self.reveal_found(ui.ctx(), layout, view);
    }

    /// Marks what is selected and what was searched for on a page.
    fn mark(&mut self, painter: &egui::Painter, page: usize, layout: &Layout, origin: Vec2) {
        let Some(Ok(text)) = self.texts.get(&page) else {
            return;
        };
        let fill = |range: &Range<usize>, color| {
            for rect in text.rects(range) {
                let rect = layout.rect(page, rect).translate(origin);
                painter.rect_filled(rect, 0.0, color);
            }
        };
        if let Some(found) = &mut self.found {
            let chosen = found.chosen_on(page, text);
            for (index, range) in found.on(page, text).iter().enumerate() {
                fill(range, if chosen == Some(index) { CHOSEN } else { FOUND });
            }
        }
        if let Some(selection) = &self.selection {
            fill(&selection.on(page, text), SELECTED);
        }
    }

    /// Scrolls to the chosen match once its page is read, unless it is in view already.
    fn reveal_found(&mut self, ctx: &egui::Context, layout: &Layout, view: Rect) {
        let Some(found) = self.found.as_mut().filter(|found| found.is_wanted) else {
            return;
        };
        let page = found.chosen.0;
        let Some(text) = self.texts.get(&page) else {
            return;
        };
        found.is_wanted = false;
        let Ok(text) = text else {
            return;
        };
        let rects = found
            .chosen_on(page, text)
            .map(|index| text.rects(&found.on(page, text)[index]));
        if let Some(rect) = rects.and_then(|rects| rects.first().copied())
            && !view.shrink(30.0).contains_rect(layout.rect(page, rect))
        {
            let at = rect.center();
            self.next = Some(Move::Middle(Place { page, at }));
            ctx.request_repaint();
        }
    }

    fn select(&mut self, ui: &egui::Ui, response: &egui::Response, layout: &Layout, origin: Vec2) {
        let text_at = |at: Pos2| {
            let place = layout.place(at - origin);
            let text = self.texts.get(&place.page)?.as_ref().ok()?;
            Some((place, text))
        };
        let spot = |at| text_at(at).map(|(place, text)| (place.page, text.nearest(place.at)));
        let whole = |part: fn(&PageText, Pos2) -> Range<usize>| {
            let (place, text) = text_at(response.interact_pointer_pos()?)?;
            let range = part(text, place.at);
            Some(Selection {
                start: (place.page, range.start),
                end: (place.page, range.end),
            })
        };
        let is_on_word = |at| text_at(at).is_some_and(|(place, text)| text.is_on_word(place.at));
        if response.hover_pos().is_some_and(is_on_word) {
            ui.ctx().set_cursor_icon(CursorIcon::Text);
        }

        if response.drag_started_by(PointerButton::Primary) {
            let start = ui.input(|i| i.pointer.press_origin()).and_then(spot);
            self.selection = start.map(|start| Selection { start, end: start });
        }
        if response.dragged_by(PointerButton::Primary) {
            if let Some(at) = ui.input(|i| i.pointer.latest_pos()) {
                if let (Some(selection), Some(end)) = (&mut self.selection, spot(at)) {
                    selection.end = end;
                }
                // Beyond the edge, the pages move along.
                let edge = ui.clip_rect();
                let beyond = at - edge.clamp(at);
                if beyond != Vec2::ZERO {
                    // Points per second. A maximized window leaves little room to go beyond.
                    let speed = 8.0 * beyond + 200.0 * beyond.normalized();
                    let step = speed * ui.input(|i| i.stable_dt).min(0.1);
                    ui.scroll_with_delta_animation(-step, egui::style::ScrollAnimation::none());
                    ui.ctx().request_repaint();
                }
            }
        } else if response.triple_clicked() {
            self.selection = whole(PageText::line);
        } else if response.double_clicked() {
            self.selection = whole(PageText::word);
        } else if response.clicked() {
            self.selection = None;
        }

        let has_selected = self.selection.is_some_and(|s| s.start != s.end);
        response.context_menu(|ui| {
            let copy = egui::Button::new("Copy").shortcut_text("Ctrl+C");
            if ui.add_enabled(has_selected, copy).clicked() {
                self.is_copying = true;
                ui.close();
            }
        });
    }

    fn finish_copying(&mut self, ctx: &egui::Context) {
        let Some(selection) = self.selection.filter(|_| self.is_copying) else {
            self.is_copying = false;
            return;
        };
        let (start, end) = selection.sorted();
        let mut parts = vec![];
        for page in start.0..=end.0 {
            match self.texts.get(&page) {
                Some(Ok(text)) => parts.push(text.text[selection.on(page, text)].trim_end()),
                Some(Err(_)) => {}
                // Asked for already, and tried again when it is there.
                None => return,
            }
        }
        ctx.copy_text(parts.join("\n"));
        self.is_copying = false;
    }
}

impl Selection {
    fn sorted(&self) -> (Spot, Spot) {
        (self.start.min(self.end), self.start.max(self.end))
    }

    /// The part of a page's text that is selected.
    fn on(&self, page: usize, text: &PageText) -> Range<usize> {
        let (start, end) = self.sorted();
        if page < start.0 || page > end.0 {
            return 0..0;
        }
        let from = if page == start.0 { start.1 } else { 0 };
        let to = if page == end.0 {
            end.1
        } else {
            text.text.len()
        };
        from..to
    }
}

impl Found {
    fn on(&mut self, page: usize, text: &PageText) -> &[Range<usize>] {
        match self.matches.entry(page) {
            Entry::Occupied(matches) => matches.into_mut(),
            Entry::Vacant(entry) => entry.insert(self.query.find(&text.text, MAX_MARKS)),
        }
    }

    /// Which match on a page is the chosen one. The search reads the whole file at once,
    /// so in rare cases its places differ a little from those in the page's own text.
    fn chosen_on(&mut self, page: usize, text: &PageText) -> Option<usize> {
        let (chosen, at) = self.chosen;
        if chosen != page {
            return None;
        }
        let matches = self.on(page, text);
        (0..matches.len()).min_by_key(|index| matches[*index].start.abs_diff(at))
    }
}

fn top_of(page: usize) -> Place {
    let at = Pos2::ZERO;
    Place { page, at }
}

/// The size of most pages. Datasheets often have a few drawings on wider ones, and
/// all others would be hard to read if those had to fit.
fn usual_size(pages: &[Vec2]) -> Vec2 {
    let mut counts: HashMap<[i32; 2], usize> = HashMap::new();
    let rounded = |size: &Vec2| [size.x.round() as i32, size.y.round() as i32];
    for page in pages {
        *counts.entry(rounded(page)).or_default() += 1;
    }
    // The first of equally common sizes.
    let usual = pages.iter().rev().max_by_key(|page| counts[&rounded(page)]);
    usual.copied().unwrap_or(vec2(1.0, 1.0))
}

fn place_id(path: &Path) -> Id {
    Id::unique(("pdf-place", path))
}

fn version(path: &Path) -> Version {
    let metadata = fs::metadata(path).ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_few_wide_pages_do_not_shrink_the_others() {
        let (tall, wide) = (vec2(612.0, 792.0), vec2(842.0, 595.0));
        assert_eq!(
            usual_size(&[wide, tall, vec2(611.7, 792.3)]).x.round(),
            612.0
        );
        assert_eq!(usual_size(&[tall, wide]), tall);
    }
}
