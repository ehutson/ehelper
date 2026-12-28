//! The calculators page. It draws any [`Calculator`] from its description.

use std::collections::HashMap;

use eframe::egui::{self, Color32, RichText};
use egui_plot::{
    Corner, GridMark, HoverPosition, Legend, Line, Plot, PlotPoints, uniform_grid_spacer,
};

use super::circuit_ui;
use super::engine::{Calculator, Curve, Field, FieldKind, InputError, Inputs, Outcome};
use super::{ALL, ResultLine};
use crate::units;

const INPUT_WIDTH: f32 = 130.0;
const COLUMN_WIDTH: f32 = 400.0;

/// What the user asked to save. The app stores it and reports back.
pub struct SaveRequest {
    pub project_id: i64,
    /// The saved calculation to replace, or `None` for a new one.
    pub replace: Option<i64>,
    pub calculator: &'static str,
    pub title: String,
    pub inputs: Inputs,
    pub results: Vec<ResultLine>,
}

pub struct CalculatorsPage {
    selected: &'static Calculator,
    /// What was typed into each calculator, so that switching loses nothing.
    inputs: HashMap<&'static str, Inputs>,
    title: String,
    project_id: Option<i64>,
    /// The saved calculation these inputs came from.
    editing: Option<i64>,
}

impl Default for CalculatorsPage {
    fn default() -> Self {
        Self {
            selected: &ALL[0],
            inputs: HashMap::new(),
            title: String::new(),
            project_id: None,
            editing: None,
        }
    }
}

impl CalculatorsPage {
    /// Makes `project_id` the project that results are saved to.
    pub fn save_to(&mut self, project_id: i64) {
        self.project_id = Some(project_id);
    }

    /// Loads a saved calculation for more work.
    pub fn open_saved(
        &mut self,
        calculator: &'static Calculator,
        inputs: &Inputs,
        saved_id: i64,
        title: &str,
        project_id: i64,
    ) {
        self.select(calculator);
        self.inputs
            .insert(calculator.id, calculator.restore(inputs));
        self.editing = Some(saved_id);
        self.title = title.to_owned();
        self.project_id = Some(project_id);
    }

    /// Links the page to the calculation that was just stored.
    pub fn saved_as(&mut self, saved_id: i64) {
        self.editing = Some(saved_id);
    }

    /// Stops linking to a saved calculation, for example once it is deleted.
    pub fn forget_saved(&mut self) {
        self.editing = None;
    }

    fn select(&mut self, calculator: &'static Calculator) {
        self.selected = calculator;
        self.editing = None;
        self.title.clear();
    }

    /// `projects` holds the id and name of each project that results can go to.
    pub fn show(&mut self, ui: &mut egui::Ui, projects: &[(i64, &str)]) -> Option<SaveRequest> {
        egui::Panel::left("calculator-list")
            .default_size(250.0)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| self.show_list(ui));
            });
        egui::CentralPanel::default()
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt(self.selected.id)
                    .auto_shrink(false)
                    .show(ui, |ui| self.show_calculator(ui, projects))
                    .inner
            })
            .inner
    }

    fn show_list(&mut self, ui: &mut egui::Ui) {
        for group in ALL.chunk_by(|a, b| a.category == b.category) {
            ui.add_space(8.0);
            ui.label(RichText::new(group[0].category).weak());
            for calculator in group {
                let is_selected = calculator.id == self.selected.id;
                if ui.selectable_label(is_selected, calculator.name).clicked() && !is_selected {
                    self.select(calculator);
                }
            }
        }
    }

    fn show_calculator(
        &mut self,
        ui: &mut egui::Ui,
        projects: &[(i64, &str)],
    ) -> Option<SaveRequest> {
        let calculator = self.selected;
        let inputs = self
            .inputs
            .entry(calculator.id)
            .or_insert_with(|| calculator.defaults());

        ui.heading(calculator.name);
        ui.label(calculator.summary);
        ui.add_space(8.0);

        let mut request = None;
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(COLUMN_WIDTH.min(ui.available_width()));
                show_starting_points(ui, calculator, inputs);
                // Computed before drawing so that an error shows next to its field.
                let error = (calculator.compute)(inputs).err();
                let focused = show_fields(ui, calculator, inputs, error.as_ref());
                if let Some(circuit) = calculator.circuit {
                    ui.add_space(12.0);
                    let outcome = (calculator.compute)(inputs).ok();
                    circuit_ui::show(
                        ui,
                        calculator,
                        &circuit(inputs),
                        inputs,
                        outcome.as_ref(),
                        focused,
                    );
                }
            });
            ui.separator();
            ui.vertical(|ui| {
                // Computed again so that the results match what was just typed.
                match (calculator.compute)(inputs) {
                    Ok(outcome) => {
                        show_outcome(ui, calculator, &outcome);
                        ui.add_space(12.0);
                        request = show_saving(
                            ui,
                            projects,
                            &mut self.project_id,
                            &mut self.title,
                            self.editing,
                            calculator,
                        )
                        .map(|(project_id, replace)| SaveRequest {
                            project_id,
                            replace,
                            calculator: calculator.id,
                            title: match self.title.trim() {
                                "" => calculator.name.to_owned(),
                                title => title.to_owned(),
                            },
                            inputs: inputs.clone(),
                            results: outcome.results,
                        });
                    }
                    Err(_) => {
                        ui.weak("Fix the marked value to see the results.");
                    }
                }
            });
        });
        request
    }
}

fn show_starting_points(ui: &mut egui::Ui, calculator: &Calculator, inputs: &mut Inputs) {
    ui.horizontal(|ui| {
        if !calculator.presets.is_empty() {
            ui.menu_button("Start from a circuit…", |ui| {
                for preset in calculator.presets {
                    if ui.button(preset.name).clicked() {
                        for (key, value) in preset.values {
                            inputs.set(key, *value);
                        }
                    }
                }
            });
        }
        if ui.button("Reset").clicked() {
            *inputs = calculator.defaults();
        }
    });
    ui.add_space(8.0);
}

/// Returns the key of the field being typed in.
fn show_fields(
    ui: &mut egui::Ui,
    calculator: &Calculator,
    inputs: &mut Inputs,
    error: Option<&InputError>,
) -> Option<&'static str> {
    let mut focused = None;
    egui::Grid::new(calculator.id)
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            for field in calculator.fields {
                if !field.is_shown(inputs) {
                    continue;
                }
                let label = ui
                    .horizontal(|ui| {
                        let label = ui.label(field.label);
                        if !field.hint.is_empty() {
                            ui.weak("(?)").on_hover_text(field.hint);
                        }
                        label
                    })
                    .inner;
                let message = error
                    .filter(|error| error.field == field.key)
                    .map(|error| error.message.as_str());
                if show_field(ui, field, inputs, label.id, message) {
                    focused = Some(field.key);
                }
                ui.end_row();
            }
        });
    focused
}

/// Returns whether the field is being typed in.
fn show_field(
    ui: &mut egui::Ui,
    field: &Field,
    inputs: &mut Inputs,
    label: egui::Id,
    error: Option<&str>,
) -> bool {
    match &field.kind {
        FieldKind::Choice(options) => {
            let current = inputs.choice(field.key);
            let name = options
                .iter()
                .find(|(key, _)| *key == current)
                .map_or("", |(_, name)| *name);
            egui::ComboBox::from_id_salt(field.key)
                .selected_text(name)
                .width(INPUT_WIDTH + 40.0)
                .show_ui(ui, |ui| {
                    for (key, name) in *options {
                        ui.selectable_value(inputs.text_mut(field.key), (*key).to_owned(), *name);
                    }
                })
                .response
                .labelled_by(label);
            false
        }
        FieldKind::Quantity { unit } => {
            ui.vertical(|ui| {
                let row = ui.horizontal(|ui| {
                    let mut edit = egui::TextEdit::singleline(inputs.text_mut(field.key))
                        .desired_width(INPUT_WIDTH);
                    if error.is_some() {
                        edit = edit.text_color(ui.visuals().error_fg_color);
                    }
                    let edit = ui.add(edit).labelled_by(label);
                    ui.weak(*unit);
                    edit.has_focus()
                });
                if let Some(error) = error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                row.inner
            })
            .inner
        }
    }
}

fn show_outcome(ui: &mut egui::Ui, calculator: &Calculator, outcome: &Outcome) {
    egui::Grid::new((calculator.id, "results"))
        .num_columns(2)
        .spacing([24.0, 6.0])
        .striped(true)
        .show(ui, |ui| {
            for line in &outcome.results {
                ui.label(&line.label);
                ui.strong(&line.value);
                ui.end_row();
            }
        });
    for note in &outcome.notes {
        ui.add_space(4.0);
        ui.weak(note);
    }
    if !outcome.response.is_empty() {
        ui.add_space(8.0);
        show_response(ui, calculator.id, &outcome.response);
    }
}

/// Draws gain in dB over frequency. The plot's x axis holds log₁₀ of the frequency.
fn show_response(ui: &mut egui::Ui, id: &str, curves: &[Curve]) {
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
        .height(280.0)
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
        plot = plot.legend(Legend::default().position(Corner::LeftBottom));
    }

    let palette = if ui.visuals().dark_mode {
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
    };
    plot.show(ui, |plot| {
        for (curve, color) in curves.iter().zip(palette.into_iter().cycle()) {
            let points: PlotPoints = curve
                .points
                .iter()
                .map(|[frequency, db]| [frequency.log10(), *db])
                .collect();
            plot.line(
                Line::new(curve.name.clone(), points)
                    .color(color)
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

/// Returns the project to save to and the saved calculation to replace, if any.
fn show_saving(
    ui: &mut egui::Ui,
    projects: &[(i64, &str)],
    project_id: &mut Option<i64>,
    title: &mut String,
    editing: Option<i64>,
    calculator: &Calculator,
) -> Option<(i64, Option<i64>)> {
    ui.separator();
    if projects.is_empty() {
        ui.weak("Add a project to save results to it.");
        return None;
    }
    let (selected, name) = *projects
        .iter()
        .find(|(id, _)| Some(*id) == *project_id)
        .unwrap_or(&projects[0]);
    *project_id = Some(selected);

    let mut request = None;
    ui.horizontal_wrapped(|ui| {
        let label = ui.label("Save as");
        ui.add(
            egui::TextEdit::singleline(title)
                .hint_text(calculator.name)
                .desired_width(180.0),
        )
        .labelled_by(label.id);
        ui.label("in");
        // A saved calculation stays in its project while it is being changed.
        ui.add_enabled_ui(editing.is_none(), |ui| {
            egui::ComboBox::from_id_salt("save-to-project")
                .selected_text(name)
                .show_ui(ui, |ui| {
                    for (id, name) in projects {
                        ui.selectable_value(project_id, Some(*id), *name);
                    }
                });
        });
        if let Some(saved_id) = editing {
            if ui.button("Update").clicked() {
                request = Some((selected, Some(saved_id)));
            }
            if ui.button("Save as new").clicked() {
                request = Some((selected, None));
            }
        } else if ui.button("Save").clicked() {
            request = Some((selected, None));
        }
    });
    request
}
