//! Editing and previewing a Markdown note.

use eframe::egui::{self, RichText};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};

use super::autosave::Autosave;
use super::diagram_view::Diagrams;
use super::text_file::TextFile;

pub struct NoteEditor {
    pub document: Autosave,
    mode: NoteMode,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NoteMode {
    Edit,
    Split,
    Preview,
}

/// What the preview has worked out about the note on display.
#[derive(Default)]
pub struct Preview {
    markdown: CommonMarkCache,
    diagrams: Diagrams,
}

impl NoteEditor {
    pub fn new(file: TextFile, mode: NoteMode) -> Self {
        Self {
            document: Autosave::new(file),
            mode,
        }
    }

    /// `name` is the note's path inside the project.
    pub fn show(&mut self, ui: &mut egui::Ui, name: &str, preview: &mut Preview) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(name).strong());
            ui.selectable_value(&mut self.mode, NoteMode::Edit, "Edit");
            ui.selectable_value(&mut self.mode, NoteMode::Split, "Both");
            ui.selectable_value(&mut self.mode, NoteMode::Preview, "Preview");
            self.document.show_status(ui);
        });
        self.document.show_trouble(ui);
        ui.separator();

        let edited = match self.mode {
            NoteMode::Edit => self.show_editor(ui),
            NoteMode::Preview => self.show_preview(ui, preview),
            NoteMode::Split => ui.columns(2, |columns| {
                let edited = self.show_editor(&mut columns[0]);
                let ticked = self.show_preview(&mut columns[1], preview);
                edited || ticked
            }),
        };
        self.document.tick(ui, edited);
    }

    fn show_editor(&mut self, ui: &mut egui::Ui) -> bool {
        egui::ScrollArea::vertical()
            .id_salt("note-editor")
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.add_sized(
                    ui.available_size(),
                    egui::TextEdit::multiline(&mut self.document.file.text)
                        .code_editor()
                        .desired_width(f32::INFINITY),
                )
                .changed()
            })
            .inner
    }

    /// Returns whether a checkbox in the note was ticked.
    fn show_preview(&mut self, ui: &mut egui::Ui, preview: &mut Preview) -> bool {
        let Preview { markdown, diagrams } = preview;
        let shared = diagrams.clone();
        let show_diagram = move |ui: &mut egui::Ui, text: String| shared.show(ui, &text);
        let changed = egui::ScrollArea::vertical()
            .id_salt("note-preview")
            .auto_shrink(false)
            .show(ui, |ui| {
                CommonMarkViewer::new()
                    .render_codeblock_fn("mermaid", Some(&show_diagram))
                    .show_mut(ui, markdown, &mut self.document.file.text)
                    .response
                    .changed()
            })
            .inner;
        diagrams.clean_up(ui.ctx());
        changed
    }
}
