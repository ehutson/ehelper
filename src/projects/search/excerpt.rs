//! The text around a match, for files that the app can't show itself.

use std::ops::Range;

use eframe::egui::{self, TextStyle};

use super::highlight::Highlight;
use super::{FileMatches, Match, Query};
use crate::projects::files::ProjectFile;

/// How much to show on each side of the match, in bytes.
const MARGIN: usize = 20_000;

pub struct Excerpt {
    pub file: ProjectFile,
    place: String,
    text: String,
    is_cut: bool,
    highlight: Highlight,
}

impl Excerpt {
    pub fn new(query: Query, file: &FileMatches, found: &Match) -> Self {
        let section = file.section(found);
        let shown = around(&section.text, &found.range);
        let text = section.text[shown.clone()].replace('\t', "    ");
        // The replaced tabs move the match, but another one is rarely nearer.
        let tabs = section.text[shown.start..found.range.start]
            .matches('\t')
            .count();
        let at = found.range.start - shown.start + 3 * tabs;
        Self {
            file: file.file.clone(),
            place: found.place.clone(),
            is_cut: shown.len() < section.text.len(),
            highlight: Highlight::new(query, &text, at),
            text,
        }
    }

    /// Returns whether the user wants to open the file in its own app.
    pub fn show(&mut self, ui: &mut egui::Ui) -> bool {
        ui.heading(&self.file.name);
        let open = ui.horizontal(|ui| {
            let open = ui.button("Open in its own app").clicked();
            ui.weak(&self.place);
            open
        });
        ui.weak(if self.is_cut {
            "Part of the text in this file."
        } else {
            "The text in this file."
        });
        ui.separator();
        egui::ScrollArea::both()
            .id_salt((&self.file.path, &self.place))
            .auto_shrink(false)
            .show(ui, |ui| {
                let font = TextStyle::Monospace.resolve(ui.style());
                let width = ui.available_width();
                let galley = self.highlight.layout(ui, &self.text, font, width);
                let label = egui::Label::new(galley.clone()).selectable(true);
                let label = ui.add(label.extend());
                self.highlight.scroll_to_chosen(ui, &galley, label.rect.min);
            });
        open.inner
    }
}

/// Whole lines around a match, but no more than can be drawn quickly.
fn around(text: &str, found: &Range<usize>) -> Range<usize> {
    let start = text.floor_char_boundary(found.start.saturating_sub(MARGIN));
    let end = text.ceil_char_boundary((found.end + MARGIN).min(text.len()));
    let start = match text[start..found.start].find('\n') {
        Some(line) if start > 0 => start + line + 1,
        _ => start,
    };
    let end = match text[found.end..end].rfind('\n') {
        Some(line) if end < text.len() => found.end + line,
        _ => end,
    };
    start..end
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_text_is_cut_at_whole_lines() {
        assert_eq!(around("a\nb\nc", &(2..3)), 0..5);
        let text = "Ωx\n".repeat(20_000);
        let shown = around(&text, &(40_000..40_002));
        assert!(shown.start > 0 && shown.end < text.len());
        assert!(text[shown.clone()].starts_with("Ωx\n"));
        assert!(text[shown].ends_with("Ωx"));
    }
}
