//! The settings and plots of a simulation, next to the schematic.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::{fs, thread};

use eda_view::vector::NetId;
use eframe::egui::{self, Color32, RichText};
use egui_plot::{Bar, BarChart, Corner, HoverPosition, Legend, Line, Plot, PlotPoints, Points};

use super::circuit::{Circuit, Part};
use super::matching::{Choice, Device, Unsettled, ZENERS, identify, pin_jobs, usual_pins};
use super::models::{Family, Library, Model, ModelFile, Spread, zener};
use super::netlist::{self, Blocked, Netlist};
use super::ngspice::Error;
use super::recording_ui::Listening;
use super::results::Waveform;
use super::runner::{Results, Run, Runner};
use super::saved::Saved;
use super::setup::{Pick, Setup, Supply};
use crate::calculators::Curve;
use crate::{plots, units};

/// Model files are text. Something this large was picked by mistake.
const MAX_FILE: u64 = 10_000_000;
/// Where a pot is put to show what it does, in percent.
const POSITIONS: [u8; 5] = [0, 25, 50, 75, 100];
const FIELD_WIDTH: f32 = 70.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    Input,
    Output,
    Ground,
    Supply,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Response,
    Waveform,
    Distortion,
    Recording,
}

/// Simulates one schematic, again after every change.
pub struct Simulator {
    saved: Saved,
    schematic: PathBuf,
    circuit: Circuit,
    setup: Setup,
    /// The setup in the database.
    stored: Setup,
    /// Files that the user added.
    imported: Library,
    /// Those, and the ones that the schematic names.
    library: Library,
    file_problems: Vec<String>,
    /// What came of a setup.
    prepared: Option<(Setup, Result<Prepared, Blocked>)>,
    /// The circuit as it is set, once for each version of the JFETs.
    main: Runner,
    /// The same with one pot at several positions.
    sweep: Runner,
    listening: Listening,
    picking: Option<End>,
    tab: Tab,
    show_input: bool,
    problem: Option<String>,
    choosing_file: Option<Receiver<Option<PathBuf>>>,
}

/// The circuits to simulate.
struct Prepared {
    netlist: Netlist,
    main: Vec<Run>,
    sweep: Vec<Run>,
}

impl Prepared {
    fn new(circuit: &Circuit, setup: &Setup, library: &Library) -> Result<Self, Blocked> {
        let netlist = netlist::write(circuit, setup, library)?;
        let run = |spread: Spread| Run {
            key: spread as u8,
            netlist: netlist.clone(),
            spread,
        };
        let main = if netlist.has_jfets {
            Spread::ALL.into_iter().map(run).collect()
        } else {
            vec![run(setup.jfets)]
        };
        let mut sweep = vec![];
        if let Some(pot) = &setup.sweep
            && pots(circuit, setup, library).any(|part| part.reference == *pot)
        {
            for key in POSITIONS {
                let mut setup = setup.clone();
                setup.pots.insert(pot.clone(), f64::from(key) / 100.0);
                sweep.push(Run {
                    key,
                    netlist: netlist::write(circuit, &setup, library)?,
                    spread: setup.jfets,
                });
            }
        }
        Ok(Self {
            netlist,
            main,
            sweep,
        })
    }
}

/// The chosen spread first, then the others to compare it with.
fn spreads(chosen: Spread) -> Vec<Spread> {
    let mut spreads = Spread::ALL.to_vec();
    spreads.sort_by_key(|spread| *spread != chosen);
    spreads
}

fn pots<'a>(
    circuit: &'a Circuit,
    setup: &'a Setup,
    library: &'a Library,
) -> impl Iterator<Item = &'a Part> {
    let is_pot = |part: &&Part| matches!(identify(part, setup, library), Ok(Device::Pot { .. }));
    circuit.parts.iter().filter(is_pot)
}

impl Simulator {
    pub fn new(saved: Saved, schematic: &Path, circuit: Circuit) -> Self {
        let mut problem = None;
        let setup = saved.setup(schematic).unwrap_or_else(|error| {
            problem = Some(format!("The saved settings can't be read: {error}"));
            None
        });
        let setup = setup.unwrap_or_else(|| Setup::guess(&circuit));
        let mut simulator = Self {
            saved,
            schematic: schematic.to_owned(),
            circuit,
            stored: setup.clone(),
            setup,
            imported: Library::default(),
            library: Library::default(),
            file_problems: vec![],
            prepared: None,
            main: Runner::default(),
            sweep: Runner::default(),
            listening: Listening::default(),
            picking: None,
            tab: Tab::default(),
            show_input: false,
            problem,
            choosing_file: None,
        };
        simulator.read_library();
        simulator
    }

    /// Takes a newer version of the schematic.
    pub fn set_circuit(&mut self, circuit: Circuit) {
        self.circuit = circuit;
        self.read_library();
    }

    fn read_library(&mut self) {
        match self.saved.library() {
            Ok(library) => self.imported = library,
            Err(error) => self.problem = Some(format!("The model files can't be read: {error}")),
        }
        self.library = self.imported.clone();
        self.file_problems.clear();
        let folder = self.schematic.parent().unwrap_or(Path::new(""));
        for part in &self.circuit.parts {
            let Some(name) = part.field("Sim.Library") else {
                continue;
            };
            if self.library.files.iter().any(|file| file.name == name) {
                continue;
            }
            match read_file(&kicad_path(folder, name)) {
                Ok(contents) => match ModelFile::read(name, &contents) {
                    Ok(file) => self.library.files.push(file),
                    Err(problem) => self.file_problems.push(problem),
                },
                Err(problem) => self.file_problems.push(format!("{name}: {problem}")),
            }
        }
        self.file_problems.dedup();
        self.prepared = None;
    }

    /// Whether the next net that is clicked is meant for the simulation.
    pub fn is_picking(&self) -> bool {
        self.picking.is_some()
    }

    /// Uses a net for what the user was asked to pick.
    pub fn pick(&mut self, net: NetId) {
        let (Some(end), Some(name)) = (self.picking.take(), self.circuit.nets.get(&net)) else {
            return;
        };
        let name = name.clone();
        match end {
            End::Input => self.setup.input = Some(name),
            End::Output => self.setup.output = Some(name),
            End::Ground => self.setup.ground = Some(name),
            End::Supply => {
                if !self.setup.supplies.iter().any(|supply| supply.net == name) {
                    let volts = "9".to_owned();
                    self.setup.supplies.push(Supply { net: name, volts });
                }
            }
        }
    }

    /// What to write next to a net on the drawing.
    pub fn label(&self, net: NetId) -> Option<String> {
        // Not worth a label if nothing meets there.
        self.circuit.pins_on(net).nth(1)?;
        let name = self.circuit.nets.get(&net)?;
        let end = if self.setup.input.as_ref() == Some(name) {
            "Input "
        } else if self.setup.output.as_ref() == Some(name) {
            "Output "
        } else {
            ""
        };
        let volts = self
            .main
            .results
            .bias
            .get(&(self.setup.jfets as u8))?
            .get(&net)?;
        // Microvolts are only what ngspice's rounding leaves.
        let volts = if volts.abs() < 1e-4 { 0.0 } else { *volts };
        Some(format!("{end}{}", units::format(volts, units::VOLT)))
    }

    /// Keeps the results up to date. Call this on every frame.
    pub fn update(&mut self, ctx: &egui::Context) {
        self.receive_file();
        let is_current = self
            .prepared
            .as_ref()
            .is_some_and(|(setup, _)| *setup == self.setup);
        if !is_current {
            let result = Prepared::new(&self.circuit, &self.setup, &self.library);
            self.prepared = Some((self.setup.clone(), result));
        }
        let (main, sweep) = match &self.prepared {
            Some((_, Ok(prepared))) => (&prepared.main[..], &prepared.sweep[..]),
            _ => (&[][..], &[][..]),
        };
        let now = ctx.input(|i| i.time);
        for (runner, runs) in [(&mut self.main, main), (&mut self.sweep, sweep)] {
            let wake = ctx.clone();
            if runner.update(runs, now, move || wake.request_repaint()) {
                ctx.request_repaint_after_secs(0.02);
            }
        }
        // Not on every step of a slider.
        if self.setup != self.stored && !ctx.input(|i| i.pointer.any_down()) {
            if let Err(error) = self.saved.save_setup(&self.schematic, &self.setup) {
                self.problem = Some(format!("The settings can't be saved: {error}"));
            }
            self.stored = self.setup.clone();
        }
    }

    fn receive_file(&mut self) {
        match self.choosing_file.as_ref().map(Receiver::try_recv) {
            Some(Ok(chosen)) => {
                self.choosing_file = None;
                if let Some(path) = chosen {
                    self.add_file(&path);
                }
            }
            Some(Err(TryRecvError::Disconnected)) => self.choosing_file = None,
            Some(Err(TryRecvError::Empty)) | None => {}
        }
    }

    /// Adds a maker's models for use in every schematic.
    pub fn add_file(&mut self, path: &Path) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let added = read_file(path)
            .and_then(|contents| ModelFile::read(&name, &contents))
            .and_then(|file| self.saved.add_file(&file).map_err(|e| e.to_string()));
        self.problem = added.err();
        if self.problem.is_none() {
            self.read_library();
        }
    }

    // --- Settings ---------------------------------------------------------------------

    pub fn show_settings(&mut self, ui: &mut egui::Ui) {
        if let Some(problem) = &self.problem {
            ui.colored_label(ui.visuals().error_fg_color, problem);
            if ui.small_button("Dismiss").clicked() {
                self.problem = None;
            }
        }
        for problem in &self.file_problems {
            ui.colored_label(ui.visuals().warn_fg_color, problem);
        }
        self.show_blocked(ui);
        self.show_ends(ui);
        ui.add_space(8.0);
        self.show_controls(ui);
        self.show_models(ui);
        if let Some((_, Ok(prepared))) = &self.prepared {
            for note in &prepared.netlist.notes {
                ui.add_space(4.0);
                ui.weak(note);
            }
        }
    }

    fn show_blocked(&mut self, ui: &mut egui::Ui) {
        let Some((_, Err(blocked))) = &self.prepared else {
            return;
        };
        let blocked = blocked.clone();
        ui.strong("Before this can run");
        for missing in &blocked.missing {
            ui.colored_label(ui.visuals().warn_fg_color, missing);
        }
        for unsettled in &blocked.parts {
            ui.push_id(&unsettled.reference, |ui| {
                self.show_unsettled(ui, unsettled)
            });
        }
        if blocked.parts.len() > 1 && ui.button("Leave all of these out").clicked() {
            for part in &blocked.parts {
                self.setup
                    .picks
                    .insert(part.reference.clone(), Pick::LeaveOut);
            }
        }
        ui.separator();
    }

    fn show_unsettled(&mut self, ui: &mut egui::Ui, unsettled: &Unsettled) {
        ui.horizontal_wrapped(|ui| {
            ui.strong(&unsettled.reference);
            ui.label(&unsettled.problem);
        });
        match unsettled.choice {
            Choice::Value(unit) => {
                let reference = &unsettled.reference;
                ui.horizontal(|ui| {
                    let mut value = match self.setup.picks.get(reference) {
                        Some(Pick::Value(value)) => value.clone(),
                        _ => String::new(),
                    };
                    let label = ui.label(format!("Value for {reference}"));
                    let edit = egui::TextEdit::singleline(&mut value).desired_width(FIELD_WIDTH);
                    if ui.add(edit).labelled_by(label.id).changed() {
                        let pick = Pick::Value(value);
                        self.setup.picks.insert(reference.clone(), pick);
                    }
                    ui.weak(unit);
                    if ui.button("Leave out").clicked() {
                        self.setup.picks.insert(reference.clone(), Pick::LeaveOut);
                    }
                });
            }
            Choice::Model(_) => {
                let parts = &self.circuit.parts;
                let part = parts.iter().find(|p| p.reference == unsettled.reference);
                if let Some(part) = part {
                    show_model_choice(ui, part, &mut self.setup, &self.library, "Choose a model");
                }
            }
        }
        ui.add_space(4.0);
    }

    fn show_ends(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if self.picking.is_none() {
                ui.strong("Signal and supply");
                return;
            }
            ui.colored_label(ui.visuals().warn_fg_color, "Click a wire or pin");
            if ui.small_button("Cancel").clicked() {
                self.picking = None;
            }
        });
        let has_ground = self.setup.ground.is_some();
        let circuit = &self.circuit;
        let mut picking = self.picking;
        egui::Grid::new("simulation-ends")
            .num_columns(3)
            .spacing([8.0, 4.0])
            .show(ui, |ui| {
                let mut row = |ui: &mut egui::Ui, name: &str, net: &Option<String>, end| {
                    ui.label(name);
                    match net {
                        Some(net) => ui.add(egui::Label::new(describe(circuit, net)).truncate()),
                        None => ui.weak("Not picked"),
                    };
                    let button = ui.selectable_label(picking == Some(end), "Pick");
                    if button
                        .on_hover_text("Then click it on the drawing")
                        .clicked()
                    {
                        picking = if picking == Some(end) {
                            None
                        } else {
                            Some(end)
                        };
                    }
                    ui.end_row();
                };
                row(ui, "Input", &self.setup.input, End::Input);
                row(ui, "Output", &self.setup.output, End::Output);
                if !has_ground {
                    row(ui, "Ground", &self.setup.ground, End::Ground);
                }
                let mut removed = None;
                for (index, supply) in self.setup.supplies.iter_mut().enumerate() {
                    let label = ui.label(net_name(&supply.net));
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut supply.volts)
                                .desired_width(FIELD_WIDTH),
                        )
                        .labelled_by(label.id);
                        ui.weak("V");
                    });
                    if ui.small_button("Remove").clicked() {
                        removed = Some(index);
                    }
                    ui.end_row();
                }
                if let Some(index) = removed {
                    self.setup.supplies.remove(index);
                }
            });
        if ui
            .button("Add a supply")
            .on_hover_text("Then click the net it feeds")
            .clicked()
        {
            picking = Some(End::Supply);
        }
        self.picking = picking;
        ui.add_space(4.0);
        egui::Grid::new("simulation-signal")
            .num_columns(3)
            .spacing([8.0, 4.0])
            .show(ui, |ui| {
                let setup = &mut self.setup;
                for (name, value, unit, hint) in [
                    (
                        "Level",
                        &mut setup.level,
                        "V peak",
                        "How strong the test signal is. A guitar gives about 100 mV, \
                         and much more when strummed hard.",
                    ),
                    (
                        "Frequency",
                        &mut setup.frequency,
                        "Hz",
                        "For the waveform and the distortion.",
                    ),
                    (
                        "Source",
                        &mut setup.source,
                        "Ω",
                        "The resistance of what drives the input. About 10k for a guitar, \
                         1k or less for another pedal.",
                    ),
                    (
                        "Load",
                        &mut setup.load,
                        "Ω",
                        "The input resistance of what comes next. About 1M for an amp.",
                    ),
                ] {
                    let label = ui.label(name).on_hover_text(hint);
                    ui.add(egui::TextEdit::singleline(value).desired_width(FIELD_WIDTH))
                        .labelled_by(label.id)
                        .on_hover_text(hint);
                    ui.weak(unit);
                    ui.end_row();
                }
            });
    }

    /// Knobs, switches and the spread of the JFETs.
    fn show_controls(&mut self, ui: &mut egui::Ui) {
        for part in &self.circuit.parts {
            match identify(part, &self.setup, &self.library) {
                Ok(Device::Pot { taper, .. }) => {
                    let label = ui
                        .horizontal(|ui| {
                            let label = ui.strong(&part.reference);
                            ui.label(&part.value);
                            ui.weak(taper.name());
                            label
                        })
                        .inner;
                    let mut percent = (self.setup.pot(&part.reference) * 100.0).round();
                    ui.spacing_mut().slider_width = 170.0;
                    let slider = egui::Slider::new(&mut percent, 0.0..=100.0)
                        .step_by(1.0)
                        .suffix("%");
                    let slider = ui.add(slider).labelled_by(label.id).on_hover_text(
                        "Turned from pin 1 to pin 3, which is clockwise on most pots",
                    );
                    if slider.changed() {
                        let turned = percent / 100.0;
                        self.setup.pots.insert(part.reference.clone(), turned);
                    }
                }
                Ok(Device::Switch) => {
                    let second = self.setup.switches.get(&part.reference) == Some(&true);
                    let number = |i: usize| part.pins.get(i).map_or("", |pin| &pin.number);
                    let names = if part.pins.len() == 2 {
                        ["Open".to_owned(), "Closed".to_owned()]
                    } else {
                        [0, 2].map(|i| format!("{} to {}", number(1), number(i)))
                    };
                    ui.horizontal(|ui| {
                        ui.strong(&part.reference);
                        ui.label(&part.value);
                        for (name, value) in names.into_iter().zip([false, true]) {
                            if ui.selectable_label(second == value, name).clicked() {
                                self.setup.switches.insert(part.reference.clone(), value);
                            }
                        }
                    });
                }
                _ => {}
            }
        }
        if matches!(&self.prepared, Some((_, Ok(prepared))) if prepared.netlist.has_jfets) {
            ui.horizontal(|ui| {
                ui.strong("JFETs").on_hover_text(
                    "JFETs of one type differ a lot. Low and high are the ends of the \
                     datasheet's range, and typical is between them.",
                );
                for spread in Spread::ALL {
                    ui.selectable_value(&mut self.setup.jfets, spread, spread.name());
                }
            });
        }
    }

    fn show_models(&mut self, ui: &mut egui::Ui) {
        let mut removed = None;
        egui::CollapsingHeader::new("Models").show(ui, |ui| {
            for part in &self.circuit.parts {
                let current = match identify(part, &self.setup, &self.library) {
                    Ok(Device::Active(active)) => {
                        let hint = [Some(active.model.summary()), active.model.note.clone()];
                        let hint: Vec<String> = hint
                            .into_iter()
                            .flatten()
                            .filter(|t| !t.is_empty())
                            .collect();
                        (active.model.name, hint.join("\n"))
                    }
                    Ok(Device::LeftOut(_)) if self.setup.picks.contains_key(&part.reference) => {
                        ("Left out".to_owned(), String::new())
                    }
                    _ => continue,
                };
                ui.push_id(&part.reference, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong(&part.reference);
                        ui.label(&part.value);
                    });
                    show_model_choice(ui, part, &mut self.setup, &self.library, &current.0);
                    if !current.1.is_empty() {
                        ui.weak(&current.1);
                    }
                });
            }
            ui.add_space(6.0);
            let add = ui.add_enabled(
                self.choosing_file.is_none(),
                egui::Button::new("Add a model file…"),
            );
            if add
                .on_hover_text(
                    "A SPICE file from the maker of a part. You can use it in every schematic.",
                )
                .clicked()
            {
                self.choosing_file = Some(choose_file(ui.ctx()));
            }
            for file in &self.imported.files {
                ui.horizontal(|ui| {
                    ui.label(&file.name);
                    ui.weak(match file.models.len() {
                        1 => "1 model".to_owned(),
                        count => format!("{count} models"),
                    });
                    if ui.small_button("Remove").clicked() {
                        removed = Some(file.name.clone());
                    }
                });
            }
        });
        if let Some(name) = removed {
            self.problem = self.saved.remove_file(&name).err().map(|e| e.to_string());
            self.read_library();
        }
    }

    // --- Results ----------------------------------------------------------------------

    pub fn show_results(&mut self, ui: &mut egui::Ui) {
        // Otherwise the panel shrinks to its contents, and stays small.
        ui.set_min_height(ui.available_height());
        ui.horizontal(|ui| {
            for (tab, name) in [
                (Tab::Response, "Frequency response"),
                (Tab::Waveform, "Waveform"),
                (Tab::Distortion, "Distortion"),
                (Tab::Recording, "Recording"),
            ] {
                ui.selectable_value(&mut self.tab, tab, name);
            }
            if self.tab == Tab::Waveform {
                ui.separator();
                ui.checkbox(&mut self.show_input, "Show the input");
            }
            if self.tab != Tab::Recording {
                self.show_sweep_choice(ui);
            }
            if self.main.is_running() || self.sweep.is_running() {
                ui.spinner();
            }
        });
        let errors = &self.main.results.errors;
        let error = errors.get(&(self.setup.jfets as u8));
        let others = errors.values().chain(self.sweep.results.errors.values());
        if let Some(error) = error.or(others.into_iter().next()) {
            ui.colored_label(ui.visuals().error_fg_color, error.to_string());
            if *error == Error::NotInstalled {
                const COMMAND: &str = "sudo apt install ngspice";
                ui.label("The app needs it to simulate. Install it on the Updates page, or in a terminal with:");
                ui.horizontal(|ui| {
                    ui.code(COMMAND);
                    if ui.button("Copy").clicked() {
                        ui.ctx().copy_text(COMMAND.to_owned());
                    }
                    if ui.button("Try again").clicked() {
                        self.main.retry();
                        self.sweep.retry();
                    }
                });
                return;
            }
        }
        if matches!(&self.prepared, Some((_, Err(_)))) {
            ui.weak("The simulation starts once everything on the right is settled.");
            return;
        }
        match self.tab {
            Tab::Response => self.show_response(ui),
            Tab::Waveform => self.show_waveform(ui),
            Tab::Distortion if self.swept().is_some() => self.show_distortion_sweep(ui),
            Tab::Distortion => self.show_distortion(ui),
            Tab::Recording => {
                if let Some((_, Ok(prepared))) = &self.prepared {
                    let folder = self.schematic.parent().unwrap_or(Path::new("/"));
                    let setup = &mut self.setup.recording;
                    let chosen = self.setup.jfets as u8;
                    if let Some(run) = prepared.main.iter().find(|run| run.key == chosen) {
                        self.listening.show(ui, setup, run, folder);
                    }
                }
            }
        }
    }

    /// The pot that is swept, if there is one.
    fn swept(&self) -> Option<&str> {
        match &self.prepared {
            Some((_, Ok(prepared))) if !prepared.sweep.is_empty() => self.setup.sweep.as_deref(),
            _ => None,
        }
    }

    fn show_sweep_choice(&mut self, ui: &mut egui::Ui) {
        let pots = pots(&self.circuit, &self.setup, &self.library);
        let pots: Vec<_> = pots
            .map(|part| {
                (
                    part.reference.clone(),
                    format!("{} {}", part.reference, part.value),
                )
            })
            .collect();
        if pots.is_empty() {
            return;
        }
        ui.separator();
        let label = ui.label("Sweep");
        let current = self.setup.sweep.as_ref();
        let current = pots
            .iter()
            .find(|(reference, _)| Some(reference) == current);
        egui::ComboBox::from_id_salt("sweep")
            .selected_text(current.map_or("No pot", |(_, name)| name))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.setup.sweep, None, "No pot");
                for (reference, name) in pots {
                    ui.selectable_value(&mut self.setup.sweep, Some(reference), name);
                }
            })
            .response
            .labelled_by(label.id)
            .on_hover_text("Shows the circuit with this pot at 0, 25, 50, 75 and 100%");
    }

    /// What the plots compare: names, colors, and the results by key. The most important
    /// one comes first.
    fn compared(&self, ui: &egui::Ui) -> (Vec<(String, Color32, u8)>, &Results) {
        if let Some(pot) = self.swept() {
            let shades = POSITIONS.into_iter().zip(plots::shades(ui));
            let names = shades.map(|(key, color)| (format!("{pot} at {key}%"), color, key));
            return (names.collect(), &self.sweep.results);
        }
        let names = spreads(self.setup.jfets)
            .into_iter()
            .zip(plots::palette(ui))
            .map(|(spread, color)| (spread.name().to_owned(), color, spread as u8));
        (names.collect(), &self.main.results)
    }

    fn show_response(&self, ui: &mut egui::Ui) {
        let (compared, results) = self.compared(ui);
        let (curves, colors): (Vec<Curve>, Vec<Color32>) = compared
            .into_iter()
            .filter_map(|(name, color, key)| {
                let points = results.response.get(&key)?.clone();
                Some((Curve { name, points }, color))
            })
            .unzip();
        if !curves.is_empty() {
            let height = ui.available_height().max(100.0);
            plots::show_response(ui, "simulation", &curves, &colors, height);
        }
    }

    fn show_waveform(&self, ui: &mut egui::Ui) {
        let gray = ui.visuals().weak_text_color();
        let (compared, results) = self.compared(ui);
        let mut lines: Vec<(String, Color32, &Waveform)> = vec![];
        for (name, color, key) in compared {
            if let Some(waves) = results.waves.get(&key) {
                if lines.is_empty() && self.show_input {
                    lines.push(("Input".to_owned(), gray, &waves.input));
                }
                let name = match (self.swept(), results.waves.len()) {
                    (Some(_), _) => name,
                    (None, 1) => "Output".to_owned(),
                    (None, _) => format!("Output, {}", name.to_lowercase()),
                };
                lines.push((name, color, &waves.output));
            }
        }
        if lines.is_empty() {
            return;
        }
        let mut plot = Plot::new("simulation-waveform")
            .height(ui.available_height().max(100.0))
            .allow_zoom(false)
            .allow_drag(false)
            .allow_scroll(false)
            .allow_boxed_zoom(false)
            .x_axis_label("Time (ms)")
            .y_axis_label("Voltage (V)")
            .label_formatter(|position| {
                let (HoverPosition::NearDataPoint { position, .. }
                | HoverPosition::Elsewhere { position }) = position;
                Some(format!(
                    "{:.3} ms\n{}",
                    position.x,
                    units::format(position.y, units::VOLT)
                ))
            });
        if lines.len() > 1 {
            plot = plot.legend(
                Legend::default()
                    .follow_insertion_order(true)
                    .position(Corner::RightTop),
            );
        }
        plot.show(ui, |plot| {
            // The first one is the most important, so it's drawn last, on top.
            for (name, color, wave) in lines.iter().rev() {
                let points: PlotPoints = wave.points.iter().map(|[t, v]| [t * 1e3, *v]).collect();
                plot.line(Line::new(name.clone(), points).color(*color).width(2.0));
            }
        });
    }

    fn show_distortion(&self, ui: &mut egui::Ui) {
        let Some(waves) = self.main.results.waves.get(&(self.setup.jfets as u8)) else {
            return;
        };
        let Some(found) = &waves.distortion else {
            ui.label("No signal reaches the output.");
            return;
        };
        ui.horizontal(|ui| {
            ui.label("Total harmonic distortion");
            ui.strong(percent(found.total()));
            ui.separator();
            ui.label("Output");
            let [low, high] = waves.output.range();
            ui.strong(format!(
                "{} peak to peak",
                units::format(high - low, units::VOLT)
            ));
        });
        let color = plots::palette(ui)[0];
        let bars = found
            .harmonics
            .iter()
            .zip(2..)
            .map(|(share, n)| {
                Bar::new(f64::from(n), share * 100.0)
                    .width(0.6)
                    .name(format!("Harmonic {n}: {}", percent(*share)))
            })
            .collect();
        Plot::new("simulation-distortion")
            .height(ui.available_height().max(100.0))
            .allow_zoom(false)
            .allow_drag(false)
            .allow_scroll(false)
            .allow_boxed_zoom(false)
            .include_x(1.4)
            .include_x(10.6)
            .x_axis_label("Harmonic")
            .y_axis_label("Share of the note (%)")
            .show(ui, |plot| {
                plot.bar_chart(
                    BarChart::new("Harmonics", bars)
                        .color(color)
                        .element_formatter(Box::new(|bar, _| bar.name.clone())),
                );
            });
    }

    fn show_distortion_sweep(&self, ui: &mut egui::Ui) {
        let results = &self.sweep.results;
        let points: Vec<[f64; 2]> = results
            .waves
            .iter()
            .filter_map(|(key, waves)| {
                let total = waves.distortion.as_ref()?.total();
                Some([f64::from(*key), total * 100.0])
            })
            .collect();
        if points.is_empty() {
            if !self.sweep.is_running() {
                ui.label("No signal reaches the output.");
            }
            return;
        }
        let color = plots::palette(ui)[0];
        let pot = self.swept().unwrap_or_default();
        Plot::new("simulation-distortion-sweep")
            .height(ui.available_height().max(100.0))
            .allow_zoom(false)
            .allow_drag(false)
            .allow_scroll(false)
            .allow_boxed_zoom(false)
            .include_x(0.0)
            .include_x(100.0)
            .include_y(0.0)
            .x_axis_label(format!("{pot} (%)"))
            .y_axis_label("Total harmonic distortion (%)")
            .label_formatter(|position| {
                let (HoverPosition::NearDataPoint { position, .. }
                | HoverPosition::Elsewhere { position }) = position;
                Some(format!(
                    "At {:.0}%\n{:.2}% distortion",
                    position.x, position.y
                ))
            })
            .show(ui, |plot| {
                let line = PlotPoints::from(points.clone());
                plot.line(Line::new("Distortion", line).color(color).width(2.0));
                plot.points(Points::new("", points).color(color).radius(4.0));
            });
    }
}

/// Lets the user choose a model for a part, and how a maker's model is connected.
fn show_model_choice(
    ui: &mut egui::Ui,
    part: &Part,
    setup: &mut Setup,
    library: &Library,
    current: &str,
) {
    let Some((family, jobs)) = pin_jobs(part) else {
        return;
    };
    let mut pick = setup.picks.get(&part.reference).cloned();
    egui::ComboBox::from_id_salt("model")
        .selected_text(current)
        .width(200.0)
        .show_ui(ui, |ui| {
            let mut option = |ui: &mut egui::Ui, name: &str, value: Option<Pick>| {
                if ui.selectable_label(pick == value, name).clicked() {
                    pick = value;
                }
            };
            option(ui, "Use the part number", None);
            option(ui, "Leave it out", Some(Pick::LeaveOut));
            ui.separator();
            let fits = |model: &&Model| {
                model.family == family || family == Family::Other || model.family == Family::Other
            };
            for model in library.models().filter(fits) {
                let name = model.name.clone();
                let label = match model.file() {
                    Some(file) => format!("{name} ({file})"),
                    None => name.clone(),
                };
                let pins = usual_pins(model, family);
                option(ui, &label, Some(Pick::Model { name, pins }));
            }
            if family == Family::Diode {
                for volts in ZENERS {
                    let name = zener(volts).name;
                    let pins = vec![];
                    option(ui, &name.clone(), Some(Pick::Model { name, pins }));
                }
            }
        })
        .response
        .on_hover_text("Choose a model");
    if let Some(Pick::Model { name, pins }) = &mut pick
        && let Some(model) = library.named(name)
        && (model.file().is_some() || family == Family::Other)
        && pins.len() == model.nodes.len()
    {
        ui.weak("What each node of the model connects to:");
        egui::Grid::new("nodes").num_columns(2).show(ui, |ui| {
            for (node, pin) in model.nodes.iter().zip(pins) {
                ui.label(node);
                egui::ComboBox::from_id_salt(node)
                    .selected_text(pin.as_str())
                    .show_ui(ui, |ui| {
                        for job in &jobs {
                            ui.selectable_value(pin, job.clone(), job_label(part, job));
                        }
                    });
                ui.end_row();
            }
        });
    }
    if pick != setup.picks.get(&part.reference).cloned() {
        match pick {
            Some(pick) => {
                setup.picks.insert(part.reference.clone(), pick);
            }
            None => {
                setup.picks.remove(&part.reference);
            }
        }
    }
}

/// A pin number with the pin's name, if it has one.
fn job_label(part: &Part, job: &str) -> RichText {
    let pin = part.pins.iter().find(|pin| pin.number == job);
    let name = pin.map_or("", |pin| pin.name.as_str());
    if name.is_empty() || name == "~" {
        RichText::new(job)
    } else {
        RichText::new(format!("{job} {name}"))
    }
}

fn percent(share: f64) -> String {
    let percent = share * 100.0;
    if percent < 0.01 {
        "below 0.01%".to_owned()
    } else {
        units::format(percent, units::PERCENT)
    }
}

/// A net's name, or what it connects if KiCad made its name up.
fn describe(circuit: &Circuit, name: &str) -> String {
    if !name.starts_with("Net-(") {
        return net_name(name);
    }
    let Some(net) = circuit.net(name) else {
        return net_name(name);
    };
    let mut parts: Vec<_> = circuit
        .pins_on(net)
        .map(|(part, _)| part.reference.as_str())
        .collect();
    parts.dedup();
    parts.join(", ")
}

/// KiCad writes `{slash}` in names, and shows `/`.
fn net_name(net: &str) -> String {
    net.replace("{slash}", "/")
}

fn read_file(path: &Path) -> Result<String, String> {
    let size = fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MAX_FILE {
        return Err("The file is too large for a model".to_owned());
    }
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    // Older files from makers aren't always UTF-8.
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Where KiCad looks for a model file.
fn kicad_path(folder: &Path, name: &str) -> PathBuf {
    if let Some(rest) = name.strip_prefix("${KIPRJMOD}/") {
        return folder.join(rest);
    }
    if name.starts_with("${KICAD")
        && let Some((_, rest)) = name.split_once("_SYMBOL_DIR}/")
    {
        return Path::new("/usr/share/kicad/symbols").join(rest);
    }
    folder.join(name)
}

fn choose_file(ctx: &egui::Context) -> Receiver<Option<PathBuf>> {
    let (sender, receiver) = mpsc::channel();
    let ctx = ctx.clone();
    thread::spawn(move || {
        let file = rfd::FileDialog::new()
            .set_title("Add a model file")
            .add_filter(
                "SPICE models",
                &[
                    "lib", "mod", "cir", "sub", "spi", "sp", "mdl", "txt", "LIB", "MOD", "CIR",
                ],
            )
            .add_filter("All files", &["*"])
            .pick_file();
        // Nobody is listening if another file was opened meanwhile.
        if sender.send(file).is_ok() {
            ctx.request_repaint();
        }
    });
    receiver
}
