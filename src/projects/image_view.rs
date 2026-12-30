//! Showing an image from a project.

use std::path::{Path, PathBuf};

use eframe::egui::{self, RichText, vec2};

use super::zoom::{Zoom, show_percent};

/// A request to leave this image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageAction {
    Previous,
    Next,
    OpenExternally,
}

pub struct ImageView {
    path: PathBuf,
    uri: String,
    bytes: egui::load::Bytes,
}

impl ImageView {
    pub fn open(path: &Path) -> std::io::Result<Self> {
        Ok(Self {
            path: path.to_owned(),
            uri: format!("bytes://{}", path.display()),
            bytes: std::fs::read(path)?.into(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Frees the decoded image. A changed file is then also read afresh.
    pub fn close(&self, ctx: &egui::Context) {
        ctx.forget_image(&self.uri);
    }

    /// `name` is the image's path inside the project.
    pub fn show(&self, ui: &mut egui::Ui, name: &str, zoom: &mut Zoom) -> Option<ImageAction> {
        let image = egui::Image::from_bytes(self.uri.clone(), self.bytes.clone());
        // Unknown until the image is decoded, and for files that can't be.
        let size = image
            .load_for_size(ui.ctx(), ui.available_size())
            .ok()
            .and_then(|loaded| loaded.size())
            .filter(|size| size.x > 0.0 && size.y > 0.0);

        let mut action = None;
        ui.label(RichText::new(name).strong());
        // The view below is as wide as this row, and the height is known only afterwards.
        let controls = ui.horizontal_wrapped(|ui| {
            for (label, hint, request) in [
                (
                    "Previous",
                    "Previous image (left arrow)",
                    ImageAction::Previous,
                ),
                ("Next", "Next image (right arrow)", ImageAction::Next),
            ] {
                if ui.button(label).on_hover_text(hint).clicked() {
                    action = Some(request);
                }
            }
            ui.selectable_value(zoom, Zoom::Fit, "Fit");
            ui.selectable_value(zoom, Zoom::Width, "Fit width");
            let id = ui.scope_id().with("percent");
            // The percentage in use was worked out when the image was last drawn.
            let shown = ui.data(|data| data.get_temp::<f32>(id)).unwrap_or(100.0);
            show_percent(ui, zoom, shown);
            if ui.button("Open in its own app").clicked() {
                action = Some(ImageAction::OpenExternally);
            }
            id
        });
        ui.separator();

        let Some(size) = size else {
            // Shows a spinner, or what is wrong with the file.
            ui.add(image.max_size(ui.available_size()));
            return action;
        };
        let view = match zoom {
            // Room for the scroll bar that a tall image needs.
            Zoom::Width => {
                let bar = ui.spacing().scroll.allocated_width();
                (ui.available_size() - vec2(bar, 0.0)).max(vec2(1.0, 1.0))
            }
            _ => ui.available_size().max(vec2(1.0, 1.0)),
        };
        let percent = zoom.percent(size, view);
        let previous = ui.data_mut(|data| {
            let previous = data.get_temp::<f32>(controls.inner);
            data.insert_temp(controls.inner, percent);
            previous
        });
        if previous != Some(percent) {
            ui.ctx().request_repaint();
        }
        egui::ScrollArea::both()
            .id_salt(&self.uri)
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.add(image.fit_to_exact_size(size * percent / 100.0));
            });
        action
    }
}
