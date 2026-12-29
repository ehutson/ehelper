//! Marking what was found in a text.

use std::ops::Range;
use std::sync::Arc;

use eframe::egui::text::{CCursor, LayoutJob, TextFormat};
use eframe::egui::{self, Color32, FontId, Galley, Pos2, Rect};

use super::Query;

const MAX_MARKS: usize = 1_000;

/// The matches in a text that is on screen.
pub struct Highlight {
    query: Query,
    ranges: Vec<Range<usize>>,
    /// The match that the user chose, until the text changes.
    chosen: Option<usize>,
    scroll: bool,
}

impl Highlight {
    /// Marks all matches in `text`, and brings the one nearest to byte `at` into view.
    pub fn new(query: Query, text: &str, at: usize) -> Self {
        let ranges = query.find(text, MAX_MARKS);
        let nearest = (0..ranges.len()).min_by_key(|i| ranges[*i].start.abs_diff(at));
        Self {
            query,
            ranges,
            chosen: nearest,
            scroll: true,
        }
    }

    pub fn text_changed(&mut self, text: &str) {
        self.ranges = self.query.find(text, MAX_MARKS);
        self.chosen = None;
        self.scroll = false;
    }

    pub fn layout(&self, ui: &egui::Ui, text: &str, font: FontId, width: f32) -> Arc<Galley> {
        let plain = TextFormat::simple(font, ui.visuals().widgets.inactive.text_color());
        let mut job = LayoutJob::default();
        job.wrap.max_width = width;
        let mut done = 0;
        for (index, range) in self.ranges.iter().enumerate() {
            // The text can be newer than the ranges for one frame.
            let (Some(before), Some(found)) =
                (text.get(done..range.start), text.get(range.clone()))
            else {
                break;
            };
            job.append(before, 0.0, plain.clone());
            job.append(found, 0.0, mark(ui, &plain, self.chosen == Some(index)));
            done = range.end;
        }
        job.append(&text[done..], 0.0, plain);
        ui.fonts_mut(|fonts| fonts.layout_job(job))
    }

    /// Scrolls to the chosen match once. `origin` is where the text is on screen.
    pub fn scroll_to_chosen(&mut self, ui: &egui::Ui, galley: &Galley, origin: Pos2) {
        if !std::mem::take(&mut self.scroll) {
            return;
        }
        let Some(range) = self.chosen.and_then(|index| self.ranges.get(index)) else {
            return;
        };
        let characters = galley.text()[..range.start].chars().count();
        let place: Rect = galley.pos_from_cursor(CCursor::new(characters));
        let place = place.translate(origin.to_vec2());
        ui.scroll_to_rect(place, Some(egui::Align::Center));
    }
}

/// How a match looks, in a list of results and in the text itself.
pub fn mark(ui: &egui::Ui, plain: &TextFormat, is_chosen: bool) -> TextFormat {
    let (background, color) = match (is_chosen, ui.visuals().dark_mode) {
        (true, _) => (Color32::from_rgb(255, 200, 60), Color32::BLACK),
        (false, true) => (Color32::from_rgb(92, 74, 20), Color32::WHITE),
        (false, false) => (Color32::from_rgb(255, 236, 170), Color32::BLACK),
    };
    TextFormat {
        background,
        color,
        ..plain.clone()
    }
}
