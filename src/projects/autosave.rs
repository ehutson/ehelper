//! Saving an open file while the user works on it.

use std::time::Duration;

use eframe::egui;

use super::text_file::{SaveOutcome, TextFile};

/// How long, in seconds, the user must pause before a file is saved.
const DELAY: f64 = 1.0;

/// An open file, and whatever stops it from being saved.
pub struct Autosave {
    pub file: TextFile,
    last_edit: f64,
    trouble: Option<Trouble>,
}

enum Trouble {
    ChangedOnDisk,
    Failed(String),
}

impl Autosave {
    pub fn new(file: TextFile) -> Self {
        Self {
            file,
            last_edit: 0.0,
            trouble: None,
        }
    }

    /// Returns whether the file is safely on disk.
    pub fn save(&mut self) -> bool {
        self.trouble = match self.file.save() {
            Ok(SaveOutcome::Saved) => None,
            Ok(SaveOutcome::ChangedOnDisk) => Some(Trouble::ChangedOnDisk),
            Err(error) => Some(Trouble::Failed(error.to_string())),
        };
        self.trouble.is_none()
    }

    /// Reads the file again, unless there are edits to lose.
    ///
    /// Returns whether the text was replaced.
    pub fn refresh(&mut self) -> bool {
        // A deleted file stays on screen, and saving it reports the problem.
        !self.file.is_changed() && self.trouble.is_none() && self.file.reload().is_ok()
    }

    /// Call once per frame, after editing. Saves when the user has paused.
    pub fn tick(&mut self, ui: &egui::Ui, edited: bool) {
        let now = ui.input(|i| i.time);
        if edited {
            self.last_edit = now;
        }
        if self.file.is_changed() && self.trouble.is_none() {
            let remaining = self.last_edit + DELAY - now;
            if remaining <= 0.0 {
                self.save();
            } else {
                ui.ctx()
                    .request_repaint_after(Duration::from_secs_f64(remaining));
            }
        }
    }

    pub fn show_status(&self, ui: &mut egui::Ui) {
        ui.weak(if self.file.is_changed() {
            "Not saved yet"
        } else {
            "Saved"
        });
    }

    /// Lets the user settle a problem. Returns whether the text was replaced.
    pub fn show_trouble(&mut self, ui: &mut egui::Ui) -> bool {
        let message = match &self.trouble {
            None => return false,
            Some(Trouble::ChangedOnDisk) => {
                "Another program changed or deleted this file. Which version do you want?"
                    .to_owned()
            }
            Some(Trouble::Failed(error)) => format!("Can't save this file: {error}"),
        };
        ui.colored_label(ui.visuals().error_fg_color, message);
        ui.horizontal(|ui| {
            if !matches!(self.trouble, Some(Trouble::ChangedOnDisk)) {
                if ui.button("Try again").clicked() {
                    self.save();
                }
                return false;
            }
            let (result, reloaded) = if ui.button("Keep what's here").clicked() {
                (self.file.overwrite(), false)
            } else if ui.button("Load the file from disk").clicked() {
                (self.file.reload(), true)
            } else {
                return false;
            };
            let replaced = reloaded && result.is_ok();
            self.trouble = result.err().map(|e| Trouble::Failed(e.to_string()));
            replaced
        })
        .inner
    }
}
