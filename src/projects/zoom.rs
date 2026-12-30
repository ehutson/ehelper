//! How large an image or page is shown.

use eframe::egui::{self, Vec2, vec2};

/// Percentages that the + and − buttons step through.
const STEPS: [f32; 14] = [
    10.0, 25.0, 33.0, 50.0, 67.0, 75.0, 100.0, 125.0, 150.0, 200.0, 300.0, 400.0, 600.0, 800.0,
];
pub const MIN_PERCENT: f32 = 1.0;
pub const MAX_PERCENT: f32 = 1600.0;

/// How large images and pages are shown. It carries over from one file to the next.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Zoom {
    /// The whole image or page fits in the view.
    #[default]
    Fit,
    /// It is as wide as the view.
    Width,
    /// Percent of its own size.
    Percent(f32),
}

impl Zoom {
    /// The percentage to draw something at.
    pub fn percent(self, size: Vec2, view: Vec2) -> f32 {
        let to_width = view.x / size.x * 100.0;
        match self {
            Self::Fit => to_width.min(view.y / size.y * 100.0),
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

/// The buttons and field to change the size. `shown` is the percentage in use.
pub fn show_percent(ui: &mut egui::Ui, zoom: &mut Zoom, shown: f32) {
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
