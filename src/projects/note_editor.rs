//! Editing and previewing a Markdown note.

use std::path::Path;

use eframe::egui::{self, RichText};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};

use super::autosave::Autosave;
use super::diagram_view::Diagrams;
use super::note_images::{self, NoteImages};
use super::search::Query;
use super::search::highlight::Highlight;
use super::text_file::TextFile;

pub struct NoteEditor {
    pub document: Autosave,
    mode: NoteMode,
    /// What was searched for, marked in the text.
    highlight: Option<Highlight>,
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
    images: NoteImages,
}

impl Preview {
    /// Reads the note's pictures again, in case they have changed.
    pub fn refresh_images(&self, ctx: &egui::Context) {
        self.images.refresh(ctx);
    }
}

impl NoteEditor {
    pub fn new(file: TextFile, mode: NoteMode) -> Self {
        Self {
            document: Autosave::new(file),
            mode,
            highlight: None,
        }
    }

    /// Shows the match nearest to byte `at` of the note's text.
    pub fn look_at(&mut self, query: Query, at: usize) {
        // The preview can't show where a match is.
        if self.mode == NoteMode::Preview {
            self.mode = NoteMode::Edit;
        }
        let text = &self.document.file.text;
        self.highlight = Some(Highlight::new(query, text, at));
    }

    pub fn clear_highlight(&mut self) {
        self.highlight = None;
    }

    /// `name` is the note's path inside the project.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        name: &str,
        project_folder: &Path,
        preview: &mut Preview,
    ) {
        let note = self.document.file.path();
        let note_folder = note.parent().unwrap_or(project_folder);
        preview
            .images
            .look_in(ui.ctx(), note_folder, project_folder);
        ui.horizontal(|ui| {
            ui.label(RichText::new(name).strong());
            ui.selectable_value(&mut self.mode, NoteMode::Edit, "Edit");
            ui.selectable_value(&mut self.mode, NoteMode::Split, "Both");
            ui.selectable_value(&mut self.mode, NoteMode::Preview, "Preview");
            self.document.show_status(ui);
        });
        let replaced = self.document.show_trouble(ui);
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
        if (edited || replaced)
            && let Some(highlight) = &mut self.highlight
        {
            highlight.text_changed(&self.document.file.text);
        }
        self.document.tick(ui, edited);
    }

    fn show_editor(&mut self, ui: &mut egui::Ui) -> bool {
        egui::ScrollArea::vertical()
            .id_salt("note-editor")
            .auto_shrink(false)
            .show(ui, |ui| {
                let size = ui.available_size();
                let Some(highlight) = &mut self.highlight else {
                    let editor = editor(&mut self.document.file.text);
                    return ui.add_sized(size, editor).changed();
                };
                let mut galley = None;
                let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, width: f32| {
                    let font = egui::TextStyle::Monospace.resolve(ui.style());
                    let laid_out = highlight.layout(ui, text.as_str(), font, width);
                    galley = Some(laid_out.clone());
                    laid_out
                };
                let editor = editor(&mut self.document.file.text).layouter(&mut layouter);
                let response = ui.add_sized(size, editor);
                if let Some(galley) = galley {
                    highlight.scroll_to_chosen(ui, &galley, response.rect.min);
                }
                response.changed()
            })
            .inner
    }

    /// Returns whether a checkbox in the note was ticked.
    fn show_preview(&mut self, ui: &mut egui::Ui, preview: &mut Preview) -> bool {
        let Preview {
            markdown, diagrams, ..
        } = preview;
        let shared = diagrams.clone();
        let show_diagram = move |ui: &mut egui::Ui, text: String| shared.show(ui, &text);
        let changed = egui::ScrollArea::vertical()
            .id_salt("note-preview")
            .auto_shrink(false)
            .show(ui, |ui| {
                CommonMarkViewer::new()
                    .default_implicit_uri_scheme(note_images::SCHEME)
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

fn editor(text: &mut String) -> egui::TextEdit<'_> {
    egui::TextEdit::multiline(text)
        .code_editor()
        .desired_width(f32::INFINITY)
}
