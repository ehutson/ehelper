//! The part identification page.

use eframe::egui::{self, Align2, Color32, FontId, RichText, Sense, Stroke, StrokeKind, vec2};

use super::resistor_bands::{self, Color, Role};
use super::{capacitor, smd};
use crate::calculators::Series;
use crate::inventory::ui::show_value_levels;
use crate::inventory::{Entry, Stock};
use crate::units::{self, FARAD, OHM, VOLT};

const FIELD_WIDTH: f32 = 130.0;

pub struct IdentifyPage {
    bands: Vec<Color>,
    resistor_value: String,
    resistor_error: Option<String>,
    capacitor_marking: String,
    capacitor_value: String,
    smd_code: String,
    smd_value: String,
}

impl Default for IdentifyPage {
    fn default() -> Self {
        Self {
            bands: vec![Color::Yellow, Color::Violet, Color::Red, Color::Gold],
            resistor_value: "4.7k".into(),
            resistor_error: None,
            capacitor_marking: "104K".into(),
            capacitor_value: "47n".into(),
            smd_code: "472".into(),
            smd_value: "10k".into(),
        }
    }
}

impl IdentifyPage {
    pub fn show(&mut self, ui: &mut egui::Ui, stock: &mut Stock) {
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(520.0);
                            self.show_resistor(ui, stock);
                        });
                        ui.add_space(24.0);
                        ui.vertical(|ui| {
                            self.show_capacitor(ui, stock);
                            ui.add_space(24.0);
                            self.show_smd(ui, stock);
                        });
                    });
                });
        });
    }

    fn show_resistor(&mut self, ui: &mut egui::Ui, stock: &mut Stock) {
        ui.heading("Resistor color bands");
        ui.label("Pick the bands to read a value, or type a value to see its bands.");
        ui.add_space(8.0);

        ui.horizontal(|ui| {
            for count in 3..=6 {
                let selected = self.bands.len() == count;
                if ui
                    .selectable_label(selected, format!("{count} bands"))
                    .clicked()
                {
                    self.set_band_count(count);
                }
            }
        });
        ui.horizontal(|ui| {
            let label = ui.label("Value");
            let edit = ui
                .add(
                    egui::TextEdit::singleline(&mut self.resistor_value).desired_width(FIELD_WIDTH),
                )
                .labelled_by(label.id);
            ui.weak(OHM);
            if edit.changed() {
                self.apply_typed_value();
            }
        });
        if let Some(error) = &self.resistor_error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        ui.add_space(8.0);
        draw_resistor(ui, &self.bands);
        self.show_reading(ui, stock);
        ui.add_space(8.0);
        if show_band_table(ui, &mut self.bands) {
            self.resistor_error = None;
            if let Some(reading) = resistor_bands::decode(&self.bands) {
                self.resistor_value = units::format(reading.ohms, OHM);
            }
        }
    }

    fn show_reading(&self, ui: &mut egui::Ui, stock: &mut Stock) {
        // Bands that no longer match the typed value would read as a wrong answer.
        if self.resistor_error.is_some() {
            return;
        }
        let Some(reading) = resistor_bands::decode(&self.bands) else {
            return;
        };
        ui.label(
            RichText::new(format!(
                "{} ±{}%",
                units::format(reading.ohms, OHM),
                reading.tolerance
            ))
            .size(22.0)
            .strong(),
        );
        show_value(ui, stock, reading.ohms, OHM);
        if reading.ohms == 0.0 {
            return;
        }
        let spread = reading.ohms * reading.tolerance / 100.0;
        ui.weak(format!(
            "Measures {} to {}",
            units::format(reading.ohms - spread, OHM),
            units::format(reading.ohms + spread, OHM)
        ));
        if let Some(coefficient) = reading.temperature_coefficient {
            ui.weak(format!("Temperature coefficient {coefficient} ppm/K"));
        }
        if !is_standard(reading.ohms) {
            let reversed: Vec<_> = self.bands.iter().rev().copied().collect();
            let other_way = resistor_bands::decode(&reversed).filter(|r| is_standard(r.ohms));
            ui.label(match other_way {
                Some(other) => format!(
                    "⚠ Not a standard value. Read from the other end it is {} ±{}%.",
                    units::format(other.ohms, OHM),
                    other.tolerance
                ),
                None => "⚠ Not a standard value, so check the colors.".to_owned(),
            });
        }
    }

    fn set_band_count(&mut self, count: usize) {
        let value = resistor_bands::decode(&self.bands).map_or(0.0, |r| r.ohms);
        let mut bands: Vec<Color> = resistor_bands::roles(count)
            .iter()
            .map(|role| match role {
                Role::Digit | Role::Multiplier => Color::Black,
                Role::Tolerance if count == 4 => Color::Gold,
                Role::Tolerance | Role::TemperatureCoefficient => Color::Brown,
            })
            .collect();
        match resistor_bands::set_value(&mut bands, value) {
            Ok(()) => {
                self.bands = bands;
                self.resistor_error = None;
                self.resistor_value = units::format(value, OHM);
            }
            Err(error) => self.resistor_error = Some(error.to_string()),
        }
    }

    fn apply_typed_value(&mut self) {
        self.resistor_error = match units::parse(&self.resistor_value, OHM) {
            Ok(ohms) => resistor_bands::set_value(&mut self.bands, ohms)
                .err()
                .map(|e| e.to_string()),
            Err(error) => Some(error.to_string()),
        };
    }

    fn show_capacitor(&mut self, ui: &mut egui::Ui, stock: &mut Stock) {
        ui.heading("Capacitor markings");
        ui.label("Reads codes such as 104K, 2A473J, 4n7 and .047.");
        ui.add_space(8.0);
        labelled_edit(ui, "Marking", &mut self.capacitor_marking);
        if !self.capacitor_marking.trim().is_empty() {
            match capacitor::decode(&self.capacitor_marking) {
                Some(reading) => {
                    let mut text = units::format(reading.farads, FARAD);
                    if let Some(tolerance) = reading.tolerance {
                        text = format!("{text} {tolerance}");
                    }
                    if let Some(volts) = reading.volts {
                        text = format!("{text}, {}", units::format(volts, VOLT));
                    }
                    ui.label(RichText::new(text).size(22.0).strong());
                    ui.weak(capacitor::equivalents(reading.farads));
                    show_value(ui, stock, reading.farads, FARAD);
                    if let Some(caution) = reading.caution {
                        ui.label(format!("⚠ {caution}"));
                    }
                }
                None => {
                    ui.weak("Not a marking I know. Type only the value part of the print.");
                }
            }
        }
        ui.add_space(12.0);
        labelled_edit(ui, "Value to code", &mut self.capacitor_value);
        match capacitor::parse_value(&self.capacitor_value) {
            Ok(farads) => {
                match capacitor::code_for(farads) {
                    Some(code) => ui.label(RichText::new(code).size(22.0).strong()),
                    None => ui.label("No three-digit code fits this value."),
                };
                ui.weak(capacitor::equivalents(farads));
            }
            Err(error) => {
                ui.weak(error);
            }
        }
    }

    fn show_smd(&mut self, ui: &mut egui::Ui, stock: &mut Stock) {
        ui.heading("SMD resistor codes");
        ui.label("Reads codes such as 472, 4701, 4R7 and 01C.");
        ui.add_space(8.0);
        labelled_edit(ui, "Code", &mut self.smd_code);
        if !self.smd_code.trim().is_empty() {
            match smd::decode(&self.smd_code) {
                Some(reading) => {
                    let value = units::format(reading.ohms, OHM);
                    ui.label(RichText::new(value).size(22.0).strong());
                    ui.weak(reading.style);
                    show_value(ui, stock, reading.ohms, OHM);
                }
                None => {
                    ui.weak("Not a resistor code I know.");
                }
            }
        }
        ui.add_space(12.0);
        labelled_edit(ui, "Value to code", &mut self.smd_value);
        match units::parse(&self.smd_value, OHM) {
            Ok(ohms) if ohms >= 0.0 => {
                let codes = smd::codes_for(ohms);
                if codes.is_empty() {
                    ui.label("No standard code fits this value.");
                }
                egui::Grid::new("smd-codes")
                    .spacing([16.0, 4.0])
                    .show(ui, |ui| {
                        for (style, code) in codes {
                            ui.label(style);
                            ui.strong(code);
                            ui.end_row();
                        }
                    });
            }
            Ok(_) => {
                ui.weak("Can't be negative");
            }
            Err(error) => {
                ui.weak(error.to_string());
            }
        }
    }
}

/// Whether a value is in your parts.
fn show_value(ui: &mut egui::Ui, stock: &mut Stock, value: f64, unit: &str) {
    if let Some(entry) = Entry::read(&units::format(value, unit)) {
        show_value_levels(ui, stock, &entry);
    }
}

fn is_standard(ohms: f64) -> bool {
    Series::E24.contains(ohms) || Series::E96.contains(ohms)
}

fn labelled_edit(ui: &mut egui::Ui, label: &str, text: &mut String) {
    ui.horizontal(|ui| {
        let label = ui.label(label);
        ui.add(egui::TextEdit::singleline(text).desired_width(FIELD_WIDTH))
            .labelled_by(label.id);
    });
}

fn paint(color: Color) -> Color32 {
    match color {
        Color::Black => Color32::from_rgb(20, 20, 20),
        Color::Brown => Color32::from_rgb(121, 66, 30),
        Color::Red => Color32::from_rgb(204, 32, 32),
        Color::Orange => Color32::from_rgb(243, 125, 24),
        Color::Yellow => Color32::from_rgb(247, 214, 32),
        Color::Green => Color32::from_rgb(36, 138, 61),
        Color::Blue => Color32::from_rgb(33, 84, 200),
        Color::Violet => Color32::from_rgb(134, 65, 176),
        Color::Grey => Color32::from_rgb(130, 130, 130),
        Color::White => Color32::from_rgb(245, 245, 245),
        Color::Gold => Color32::from_rgb(190, 148, 54),
        Color::Silver => Color32::from_rgb(192, 196, 202),
    }
}

fn text_on(color: Color) -> Color32 {
    match color {
        Color::Yellow | Color::White | Color::Silver | Color::Orange | Color::Gold => {
            Color32::BLACK
        }
        _ => Color32::WHITE,
    }
}

fn draw_resistor(ui: &mut egui::Ui, bands: &[Color]) {
    let (area, _) = ui.allocate_exact_size(vec2(420.0, 80.0), Sense::hover());
    let painter = ui.painter_at(area);
    let lead = Stroke::new(4.0, Color32::from_gray(150));
    painter.hline(area.x_range(), area.center().y, lead);
    let body = area.shrink2(vec2(60.0, 10.0));
    painter.rect_filled(body, 16.0, Color32::from_rgb(214, 190, 150));

    // The last value band is followed by a wider gap, as on the real part.
    let after_gap = bands.len() - if bands.len() > 3 { 1 } else { 0 };
    let step = 36.0;
    for (index, band) in bands.iter().enumerate() {
        let gap = if index >= after_gap { 24.0 } else { 0.0 };
        let left = body.left() + 32.0 + index as f32 * step + gap;
        let stripe =
            egui::Rect::from_min_size(egui::pos2(left, body.top()), vec2(18.0, body.height()));
        painter.rect_filled(stripe, 0.0, paint(*band));
    }
}

/// One column of colors per band. Returns whether a color was picked.
fn show_band_table(ui: &mut egui::Ui, bands: &mut [Color]) -> bool {
    let mut picked = false;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let roles = resistor_bands::roles(bands.len());
        for (index, (band, role)) in bands.iter_mut().zip(roles).enumerate() {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.weak(match role {
                    Role::Digit => format!("Digit {}", index + 1),
                    Role::TemperatureCoefficient => "ppm/K".to_owned(),
                    other => other.name().to_owned(),
                });
                for color in Color::ALL {
                    if color_cell(ui, color, *role, color == *band, index) {
                        *band = color;
                        picked = true;
                    }
                }
            });
        }
    });
    picked
}

fn color_cell(ui: &mut egui::Ui, color: Color, role: Role, selected: bool, band: usize) -> bool {
    let (area, response) = ui.allocate_exact_size(vec2(80.0, 22.0), Sense::click());
    // Leaving a gap keeps every color on the same row in each column.
    if !role.allows(color) {
        return false;
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::RadioButton,
            true,
            selected,
            format!("Band {}: {}", band + 1, color.name()),
        )
    });
    let painter = ui.painter();
    painter.rect_filled(area, 3.0, paint(color));
    painter.text(
        area.center(),
        Align2::CENTER_CENTER,
        color.name(),
        FontId::proportional(13.0),
        text_on(color),
    );
    // A thin outline keeps black and white visible on a background of the same color.
    let outline = if selected {
        Stroke::new(3.0, ui.visuals().strong_text_color())
    } else if response.hovered() || response.has_focus() {
        Stroke::new(1.0, ui.visuals().strong_text_color())
    } else {
        Stroke::new(1.0, Color32::from_gray(110))
    };
    painter.rect_stroke(area, 3.0, outline, StrokeKind::Inside);
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_the_band_count_keeps_the_value() {
        let mut page = IdentifyPage::default();
        for count in [5, 6, 3, 4] {
            page.set_band_count(count);
            assert_eq!(page.bands.len(), count);
            assert_eq!(resistor_bands::decode(&page.bands).unwrap().ohms, 4700.0);
        }
    }

    #[test]
    fn keeps_five_bands_when_four_cannot_show_the_value() {
        let mut page = IdentifyPage::default();
        page.set_band_count(5);
        page.resistor_value = "4.99k".into();
        page.apply_typed_value();
        assert_eq!(page.resistor_error, None);
        page.set_band_count(4);
        assert_eq!(page.bands.len(), 5);
        assert!(page.resistor_error.is_some());
    }
}
