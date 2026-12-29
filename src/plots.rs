//! Plots that more than one feature uses.

use eframe::egui::{self, Color32};
use egui_plot::{
    Corner, GridMark, HoverPosition, Legend, Line, Plot, PlotPoints, uniform_grid_spacer,
};

use crate::calculators::Curve;
use crate::units;

/// Draws gain in dB over frequency. The plot's x axis holds log₁₀ of the frequency.
pub fn show_response(
    ui: &mut egui::Ui,
    id: &str,
    curves: &[Curve],
    colors: &[Color32],
    height: f32,
) {
    let levels = curves.iter().flat_map(|c| &c.points).map(|p| p[1]);
    let (low, high) = levels.fold((f64::MAX, f64::MIN), |(low, high), level| {
        (low.min(level), high.max(level))
    });
    // Keeps a nearly flat response looking flat.
    let padding = ((12.0 - (high - low)) / 2.0).max(1.0);
    let db_per_line = match high - low {
        ..=16.0 => 2.0,
        ..=40.0 => 5.0,
        _ => 10.0,
    };

    let mut plot = Plot::new((id, "response"))
        .height(height)
        .width(ui.available_width().max(300.0))
        .allow_zoom(false)
        .allow_drag(false)
        .allow_scroll(false)
        .allow_boxed_zoom(false)
        .include_y(low - padding)
        .include_y(high + padding)
        .x_axis_label("Frequency (Hz)")
        .y_axis_label("Gain (dB)")
        .x_grid_spacer(|_| frequency_marks())
        .y_grid_spacer(uniform_grid_spacer(move |_| [db_per_line; 3]))
        .x_axis_formatter(|mark, _| frequency_label(mark.value))
        .label_formatter(|position| {
            let (HoverPosition::NearDataPoint { position, .. }
            | HoverPosition::Elsewhere { position }) = position;
            Some(format!(
                "{}\n{:.1} dB",
                units::format(10f64.powf(position.x), units::HERTZ),
                position.y
            ))
        });
    if curves.len() > 1 {
        plot = plot.legend(
            Legend::default()
                .follow_insertion_order(true)
                .position(Corner::LeftBottom),
        );
    }

    plot.show(ui, |plot| {
        let colored: Vec<_> = curves.iter().zip(colors.iter().cycle()).collect();
        // The first one is the most important, so it's drawn last, on top.
        for (curve, color) in colored.into_iter().rev() {
            let points: PlotPoints = curve
                .points
                .iter()
                .map(|[frequency, db]| [frequency.log10(), *db])
                .collect();
            plot.line(
                Line::new(curve.name.clone(), points)
                    .color(*color)
                    .width(2.0),
            );
        }
    });
}

/// Grid lines at 1 to 9 times each power of ten, with the powers standing out.
fn frequency_marks() -> Vec<GridMark> {
    (1..=4)
        .flat_map(|decade| {
            (1..=9).map(move |digit| GridMark {
                value: f64::from(decade) + f64::from(digit).log10(),
                step_size: if digit == 1 { 1.0 } else { 0.1 },
            })
        })
        .collect()
}

fn frequency_label(log_frequency: f64) -> String {
    let frequency = 10f64.powf(log_frequency).round();
    match frequency as u32 {
        10 => "10".into(),
        100 => "100".into(),
        1_000 => "1k".into(),
        10_000 => "10k".into(),
        _ => String::new(),
    }
}

/// Steps of one color, from faint to strong.
pub fn shades(ui: &egui::Ui) -> [Color32; 5] {
    let (faint, strong) = if ui.visuals().dark_mode {
        (
            Color32::from_rgb(24, 79, 149),
            Color32::from_rgb(205, 226, 251),
        )
    } else {
        (
            Color32::from_rgb(134, 182, 239),
            Color32::from_rgb(13, 54, 107),
        )
    };
    [0.0, 0.25, 0.5, 0.75, 1.0].map(|share| faint.lerp_to_gamma(strong, share))
}

/// Colors that can be told apart, in the order to use them.
pub fn palette(ui: &egui::Ui) -> [Color32; 3] {
    if ui.visuals().dark_mode {
        [
            Color32::from_rgb(57, 135, 229),
            Color32::from_rgb(230, 103, 103),
            Color32::from_rgb(25, 158, 112),
        ]
    } else {
        [
            Color32::from_rgb(42, 120, 214),
            Color32::from_rgb(208, 59, 59),
            Color32::from_rgb(20, 130, 90),
        ]
    }
}
