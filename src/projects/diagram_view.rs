//! Showing the Mermaid diagrams of a note.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use eframe::egui::{self, RichText, vec2};

use super::diagram::{self, Drawing};

/// Makes a diagram's letters as large as the text around it.
const FULL_SCALE: f32 = 1.0;
/// Smaller letters would be hard to read, so wider diagrams scroll sideways.
const SMALLEST_SCALE: f32 = 0.6;

/// The diagrams on display, so that each is only drawn again when its text changes.
///
/// Clones share their contents, because the Markdown viewer needs a function that borrows nothing.
#[derive(Clone, Default)]
pub struct Diagrams(Rc<RefCell<Shared>>);

#[derive(Default)]
struct Shared {
    /// By text, and whether it is drawn for dark mode.
    entries: HashMap<(String, bool), Entry>,
    drawn: u64,
}

struct Entry {
    uri: String,
    drawing: Result<Drawing, String>,
    in_use: bool,
}

impl Diagrams {
    pub fn show(&self, ui: &mut egui::Ui, text: &str) {
        let Shared { entries, drawn } = &mut *self.0.borrow_mut();
        let entry = entries
            .entry((text.to_owned(), ui.visuals().dark_mode))
            .or_insert_with_key(|(text, dark)| {
                *drawn += 1;
                Entry {
                    uri: format!("bytes://mermaid/{drawn}.svg"),
                    drawing: diagram::draw(text, *dark),
                    in_use: true,
                }
            });
        entry.in_use = true;
        let shown = match &entry.drawing {
            Ok(drawing) => show_drawing(ui, &entry.uri, drawing),
            Err(error) => Err(error.clone()),
        };
        if let Err(error) = shown {
            ui.vertical(|ui| show_text(ui, text, &error));
        }
    }

    /// Forgets the diagrams that weren't shown since the last call.
    pub fn clean_up(&self, ctx: &egui::Context) {
        self.0.borrow_mut().entries.retain(|_, entry| {
            if !entry.in_use {
                ctx.forget_image(&entry.uri);
            }
            std::mem::take(&mut entry.in_use)
        });
    }
}

fn show_drawing(ui: &mut egui::Ui, uri: &str, drawing: &Drawing) -> Result<(), String> {
    let natural = vec2(drawing.width, drawing.height);
    // Larger pictures than this can't be shown at all.
    let limit = ui.input(|input| input.max_texture_side) as f32 / ui.ctx().pixels_per_point();
    let scale = (ui.available_width() / natural.x)
        .clamp(SMALLEST_SCALE, FULL_SCALE)
        .min((limit - 1.0) / natural.max_elem());
    let size = natural * scale;
    let image = egui::Image::from_bytes(uri.to_owned(), drawing.svg.clone().into_bytes())
        .alt_text("Diagram")
        .fit_to_exact_size(size);
    image
        .load_for_size(ui.ctx(), size)
        .map_err(|error| error.to_string())?;
    ui.push_id(ui.next_auto_id(), |ui| {
        egui::ScrollArea::horizontal().show(ui, |ui| ui.add(image));
    });
    Ok(())
}

fn show_text(ui: &mut egui::Ui, text: &str, error: &str) {
    ui.colored_label(
        ui.visuals().warn_fg_color,
        format!("Can't draw this diagram: {error}"),
    );
    egui::Frame::group(ui.style())
        .fill(ui.visuals().extreme_bg_color)
        .show(ui, |ui| {
            ui.label(RichText::new(text.trim_end()).monospace());
        });
}
