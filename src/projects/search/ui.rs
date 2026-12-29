//! The list of what was found.

use std::path::{Path, PathBuf};

use eframe::egui::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{self, TextStyle};

use super::highlight::mark;
use super::{FileMatches, MAX_PER_FILE, Match, Search};

/// Drawing more rows than this would be slow, and nobody reads them.
const MAX_ROWS: usize = 500;

/// A match by its file and its place in that file's matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chosen {
    pub path: PathBuf,
    pub index: usize,
}

impl Chosen {
    pub fn is(&self, path: &Path, index: usize) -> bool {
        self.index == index && self.path == path
    }

    pub fn find<'a>(&self, search: &'a Search) -> Option<(&'a FileMatches, &'a Match)> {
        let (_, file) = search
            .files
            .iter()
            .find(|(_, f)| f.file.path == self.path)?;
        Some((file, file.matches.get(self.index)?))
    }
}

/// All results, in the order they are shown.
pub fn all(search: &Search) -> impl Iterator<Item = Chosen> {
    search.files.iter().flat_map(|(_, file)| {
        (0..file.matches.len()).map(|index| Chosen {
            path: file.file.path.clone(),
            index,
        })
    })
}

/// Shows the results and returns the match that was clicked.
///
/// `reveal` brings the chosen match into view.
pub fn show(
    ui: &mut egui::Ui,
    search: &Search,
    chosen: Option<&Chosen>,
    reveal: bool,
) -> Option<Chosen> {
    let count: usize = search.files.iter().map(|(_, f)| f.matches.len()).sum();
    ui.horizontal(|ui| {
        ui.strong("In documents");
        if !search.is_done {
            ui.spinner();
            ui.weak("Searching…");
        } else if count == 0 {
            ui.weak("Nothing found");
        }
    });
    let mut clicked = None;
    let mut rows = 0;
    for (_, file) in &search.files {
        if rows >= MAX_ROWS {
            ui.weak("There is more. Type more words to narrow it down.");
            break;
        }
        rows += file.matches.len();
        let path = &file.file.path;
        let is_here = chosen.is_some_and(|chosen| chosen.path == *path);
        let more = if file.matches.len() == MAX_PER_FILE {
            "+"
        } else {
            ""
        };
        egui::CollapsingHeader::new(format!("{} ({}{more})", file.file.name, file.matches.len()))
            .id_salt(("found-in", path))
            .default_open(true)
            .open((reveal && is_here).then_some(true))
            .show(ui, |ui| {
                for (index, found) in file.matches.iter().enumerate() {
                    let selected = chosen.is_some_and(|chosen| chosen.is(path, index));
                    // As wide as the list, because a net can have a very short name.
                    let rows = egui::Layout::top_down_justified(egui::Align::Min);
                    let row = ui.with_layout(rows, |ui| {
                        ui.selectable_label(selected, row_text(ui, found))
                    });
                    let row = row.inner;
                    if selected && reveal {
                        row.scroll_to_me(None);
                    }
                    if row.clicked() {
                        clicked = Some(Chosen {
                            path: path.clone(),
                            index,
                        });
                    }
                }
            });
    }
    show_unsearched(ui, search);
    clicked
}

fn row_text(ui: &egui::Ui, found: &Match) -> std::sync::Arc<egui::Galley> {
    let font = TextStyle::Body.resolve(ui.style());
    let plain = TextFormat::simple(font.clone(), ui.visuals().text_color());
    let weak = TextFormat::simple(font, ui.visuals().weak_text_color());
    let mut job = LayoutJob {
        wrap: TextWrapping {
            max_width: ui.available_width() - 2.0 * ui.spacing().button_padding.x,
            max_rows: 2,
            ..TextWrapping::default()
        },
        ..LayoutJob::default()
    };
    if !found.place.is_empty() {
        job.append(&format!("{}  ", found.place), 0.0, weak);
    }
    job.append(&found.snippet.before, 0.0, plain.clone());
    job.append(&found.snippet.found, 0.0, mark(ui, &plain, false));
    job.append(&found.snippet.after, 0.0, plain);
    ui.fonts_mut(|fonts| fonts.layout_job(job))
}

fn show_unsearched(ui: &mut egui::Ui, search: &Search) {
    if search.unsearched.is_empty() {
        return;
    }
    let title = match search.unsearched.len() {
        1 => "1 document can't be searched".to_owned(),
        count => format!("{count} documents can't be searched"),
    };
    egui::CollapsingHeader::new(egui::RichText::new(title).weak())
        .id_salt("unsearched")
        .show(ui, |ui| {
            for (_, problem) in &search.unsearched {
                ui.label(format!("{} {}", problem.name, problem.reason));
            }
        });
}
