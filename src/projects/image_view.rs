//! Showing an image from a project.

use std::path::{Path, PathBuf};

use eframe::egui::{self, RichText, Vec2, vec2};

/// Percentages that the + and − buttons step through.
const STEPS: [f32; 14] = [
    10.0, 25.0, 33.0, 50.0, 67.0, 75.0, 100.0, 125.0, 150.0, 200.0, 300.0, 400.0, 600.0, 800.0,
];
const MIN_PERCENT: f32 = 1.0;
const MAX_PERCENT: f32 = 1600.0;

/// How large images are shown. It carries over from one image to the next.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Zoom {
    /// The whole image fits in the view.
    #[default]
    Fit,
    /// The image is as wide as the view.
    Width,
    /// Percent of the image's own size.
    Percent(f32),
}

impl Zoom {
    /// The percentage to draw an image at.
    fn percent(self, image: Vec2, view: Vec2) -> f32 {
        let to_width = view.x / image.x * 100.0;
        match self {
            Self::Fit => to_width.min(view.y / image.y * 100.0),
            Self::Width => to_width,
            Self::Percent(percent) => percent,
        }
    }
}

fn step_up(percent: f32) -> f32 {
    // Half a percent of slack, so that a rounded value doesn't step to itself.
    let next = STEPS.into_iter().find(|step| *step > percent + 0.5);
    next.unwrap_or(percent.max(STEPS[STEPS.len() - 1]))
}

fn step_down(percent: f32) -> f32 {
    let next = STEPS.into_iter().rev().find(|step| *step < percent - 0.5);
    next.unwrap_or(percent.min(STEPS[0]))
}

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

fn show_percent(ui: &mut egui::Ui, zoom: &mut Zoom, shown: f32) {
    if ui.button("−").on_hover_text("Smaller").clicked() {
        *zoom = Zoom::Percent(step_down(shown));
    }
    let mut typed = shown;
    let field = egui::DragValue::new(&mut typed)
        .range(MIN_PERCENT..=MAX_PERCENT)
        .fixed_decimals(0)
        .update_while_editing(false)
        .suffix("%");
    // A fixed width keeps the + button in place while it is clicked repeatedly.
    let size = vec2(56.0, ui.spacing().interact_size.y);
    if ui
        .add_sized(size, field)
        .on_hover_text("Click to type a size, or drag")
        .changed()
    {
        *zoom = Zoom::Percent(typed);
    }
    if ui.button("+").on_hover_text("Larger").clicked() {
        *zoom = Zoom::Percent(step_up(shown));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_the_whole_image_or_only_its_width() {
        let (tall, view) = (vec2(400.0, 1000.0), vec2(800.0, 500.0));
        assert_eq!(Zoom::Fit.percent(tall, view), 50.0);
        assert_eq!(Zoom::Width.percent(tall, view), 200.0);
        assert_eq!(Zoom::Percent(75.0).percent(tall, view), 75.0);
    }

    #[test]
    fn steps_from_any_size() {
        assert_eq!(step_up(100.0), 125.0);
        assert_eq!(step_up(87.3), 100.0);
        assert_eq!(step_up(99.8), 125.0);
        assert_eq!(step_up(900.0), 900.0);
        assert_eq!(step_down(100.0), 75.0);
        assert_eq!(step_down(87.3), 75.0);
        assert_eq!(step_down(5.0), 5.0);
    }
}
