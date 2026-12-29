//! The page that sends a recording through the circuit and plays the result.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use eframe::egui;
use egui_plot::{HoverPosition, Legend, Line, Plot, PlotPoints, VLine};

use super::ngspice::{self, Error, Stop};
use super::player::Player;
use super::recording::{RATE, Recording, match_loudness, write_wav};
use super::runner::Run;
use super::setup::RecordingSetup;
use crate::{plots, units};

const MAX_LENGTH: f64 = 60.0;
const FIELD_WIDTH: f32 = 55.0;
const EXAMPLE: &str = "Example riff";

type Reading = Receiver<Result<Recording, String>>;

#[derive(Default)]
pub struct Listening {
    /// The recording that is ready, with its path. No path means the example.
    recording: Option<(Option<String>, Arc<Recording>)>,
    reading: Option<(Option<String>, Reading)>,
    problem: Option<String>,
    running: Option<Running>,
    take: Option<Take>,
    player: Option<Player>,
    /// Plays what comes out of the circuit, instead of the original.
    result: bool,
    /// The sample where playing starts.
    position: usize,
    choosing: Option<Receiver<Option<PathBuf>>>,
    saving: Option<Receiver<Result<(), String>>>,
}

/// What a result depends on.
#[derive(Clone, PartialEq)]
struct Job {
    path: Option<String>,
    start: f64,
    seconds: f64,
    peak: f64,
    deck: String,
    output: u32,
}

struct Running {
    result: Receiver<Result<Take, Error>>,
    stop: Stop,
    since: f64,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.stop();
    }
}

/// A recording that went through the circuit.
struct Take {
    job: Job,
    /// Equally loud, for playing: the original and the result.
    tracks: [Arc<[f32]>; 2],
    /// In volts, for the plot.
    outlines: [Vec<[f64; 2]>; 2],
}

impl Take {
    fn make(job: Job, recording: &Recording, run: &Run, stop: &Stop) -> Result<Self, Error> {
        let mut volts = recording.piece(job.start, job.seconds);
        volts.iter_mut().for_each(|v| *v *= job.peak as f32);
        let output = ngspice::play_through(&run.netlist, run.spread, &volts, stop)?;
        Ok(Self {
            job,
            outlines: [outline(&volts), outline(&output)],
            tracks: match_loudness([&volts, &output]).map(Into::into),
        })
    }
}

/// The lowest and highest sample of each short stretch, against seconds.
fn outline(samples: &[f32]) -> Vec<[f64; 2]> {
    const STRETCHES: usize = 1200;
    let length = samples.len().div_ceil(STRETCHES).max(1);
    let mut points = vec![];
    for (i, stretch) in samples.chunks(length).enumerate() {
        let time = (i * length) as f64 / f64::from(RATE);
        let low = stretch.iter().copied().fold(f32::MAX, f32::min);
        let high = stretch.iter().copied().fold(f32::MIN, f32::max);
        points.extend([[time, f64::from(low)], [time, f64::from(high)]]);
    }
    points
}

impl Listening {
    /// `run` is the circuit as it is set now. `folder` is where file dialogs start.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        setup: &mut RecordingSetup,
        run: &Run,
        folder: &Path,
    ) {
        self.receive(ui.ctx(), setup);
        let job = self.show_settings(ui, setup, run, folder);
        if let Some(problem) = &self.problem {
            ui.colored_label(ui.visuals().error_fg_color, problem);
        }
        let Some(take) = &self.take else {
            if self.running.is_none() {
                ui.weak("Run it to hear what the circuit does to it. This takes about two seconds for each second.");
            }
            return;
        };
        let is_old = job.is_none_or(|job| job != take.job) && self.running.is_none();
        self.show_player(ui, folder, is_old);
        self.show_outlines(ui);
    }

    fn receive(&mut self, ctx: &egui::Context, setup: &mut RecordingSetup) {
        if let Some(chosen) = take_answer(&mut self.choosing)
            && let Some(path) = chosen
        {
            setup.path = Some(path.to_string_lossy().into_owned());
        }
        if let Some(Err(problem)) = take_answer(&mut self.saving) {
            self.problem = Some(format!("The file can't be saved: {problem}"));
        }
        if let Some((path, receiver)) = &self.reading {
            match receiver.try_recv() {
                Ok(Ok(recording)) => {
                    self.recording = Some((path.clone(), Arc::new(recording)));
                    self.reading = None;
                }
                Ok(Err(problem)) => {
                    self.problem = Some(problem);
                    self.recording = None;
                    // Kept, so that it isn't read again on every frame.
                    self.reading = Some((path.clone(), mpsc::channel().1));
                }
                Err(_) => {}
            }
        }
        let is_wanted = |path: &Option<String>| *path == setup.path;
        let is_known = self.recording.as_ref().is_some_and(|(p, _)| is_wanted(p))
            || self.reading.as_ref().is_some_and(|(p, _)| is_wanted(p));
        if !is_known {
            self.problem = None;
            self.recording = None;
            let path = setup.path.clone();
            let receiver = in_background(ctx, move || match path {
                Some(path) => Recording::read(Path::new(&path)),
                None => Ok(Recording::example()),
            });
            self.reading = Some((setup.path.clone(), receiver));
        }
        if let Some(running) = &self.running {
            match running.result.try_recv() {
                Ok(result) => {
                    self.running = None;
                    self.player = None;
                    match result {
                        Ok(take) => {
                            // Going on from the same place makes changes easy to hear.
                            if self.position >= take.tracks[0].len() {
                                self.position = 0;
                            }
                            self.take = Some(take);
                            self.result = true;
                        }
                        Err(error) => self.problem = Some(error.to_string()),
                    }
                }
                Err(TryRecvError::Disconnected) => self.running = None,
                Err(TryRecvError::Empty) => ctx.request_repaint_after_secs(0.5),
            }
        }
        if let (Some(player), Some(take)) = (&self.player, &self.take) {
            self.position = player.position();
            if self.position >= take.tracks[0].len() {
                self.player = None;
                self.position = 0;
            }
            ctx.request_repaint_after_secs(0.03);
        }
    }

    /// Returns what would run now.
    fn show_settings(
        &mut self,
        ui: &mut egui::Ui,
        setup: &mut RecordingSetup,
        run: &Run,
        folder: &Path,
    ) -> Option<Job> {
        ui.horizontal_wrapped(|ui| {
            let button = ui.add_enabled(self.choosing.is_none(), egui::Button::new("Choose a recording…"));
            if button
                .on_hover_text("WAV, FLAC, MP3, M4A, Ogg or AIFF. A guitar straight into the interface works best.")
                .clicked()
            {
                self.choosing = Some(choose_recording(ui.ctx(), folder));
            }
            match &setup.path {
                Some(path) => {
                    let name = Path::new(path).file_name().unwrap_or_default();
                    ui.label(name.to_string_lossy()).on_hover_text(path);
                    if ui.small_button("Use the example").clicked() {
                        setup.path = None;
                    }
                }
                None => {
                    ui.label(EXAMPLE);
                }
            }
            // Always there, or what follows would be a new widget once it's read.
            ui.weak(match &self.recording {
                Some((_, recording)) => format!("{:.1} s", recording.seconds()),
                None => "…".to_owned(),
            });
            ui.separator();
            for (name, value, unit, hint) in [
                ("Start", &mut setup.start, "s", "Where in the recording to start."),
                ("Length", &mut setup.length, "s", "At most 60 seconds."),
                (
                    "Loudest peak",
                    &mut setup.peak,
                    "V",
                    "What the loudest moment is at the input of the circuit. Strumming hard \
                     gives a few hundred millivolts with single coils, and up to a volt or \
                     more with humbuckers.",
                ),
            ] {
                let label = ui.label(name).on_hover_text(hint);
                ui.add(egui::TextEdit::singleline(value).desired_width(FIELD_WIDTH))
                    .labelled_by(label.id)
                    .on_hover_text(hint);
                ui.weak(unit);
            }
            let job = self.job(setup, run);
            if let Some(running) = &self.running {
                ui.spinner();
                ui.label(format!("{:.0} s", ui.input(|i| i.time) - running.since));
                if ui.button("Cancel").clicked() {
                    self.running = None;
                }
            } else {
                let button = ui.add_enabled(job.is_ok(), egui::Button::new("Run"));
                if button.clicked()
                    && let (Ok(job), Some((_, recording))) = (&job, &self.recording)
                {
                    self.problem = None;
                    let (job, recording, run) = (job.clone(), recording.clone(), run.clone());
                    let stop = Stop::default();
                    let stopped = stop.clone();
                    self.running = Some(Running {
                        result: in_background(ui.ctx(), move || {
                            Take::make(job, &recording, &run, &stopped)
                        }),
                        stop,
                        since: ui.input(|i| i.time),
                    });
                }
            }
            match job {
                Ok(job) => Some(job),
                Err(problem) => {
                    ui.colored_label(ui.visuals().warn_fg_color, problem);
                    None
                }
            }
        })
        .inner
    }

    fn job(&self, setup: &RecordingSetup, run: &Run) -> Result<Job, String> {
        let number = |name: &str, text: &str, unit| {
            units::parse(text, unit).map_err(|_| format!("{name}: “{text}” isn't a value"))
        };
        let start = number("Start", &setup.start, "s")?;
        let seconds = number("Length", &setup.length, "s")?;
        let peak = number("Loudest peak", &setup.peak, units::VOLT)?;
        if !(0.1..=MAX_LENGTH).contains(&seconds) {
            return Err("The length has to be between 0.1 and 60 seconds".to_owned());
        }
        if peak <= 0.0 {
            return Err("The loudest peak has to be more than 0 V".to_owned());
        }
        let Some((path, recording)) = &self.recording else {
            return Err(String::new());
        };
        if start < 0.0 || start + 0.05 > recording.seconds() {
            return Err("The recording is shorter than that start".to_owned());
        }
        Ok(Job {
            path: path.clone(),
            start,
            seconds,
            peak,
            deck: run.netlist.deck(run.spread).to_owned(),
            output: run.netlist.output,
        })
    }

    fn show_player(&mut self, ui: &mut egui::Ui, folder: &Path, is_old: bool) {
        let Some(take) = &self.take else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            let name = if self.player.is_some() {
                "Pause"
            } else {
                "Play"
            };
            if ui.button(name).clicked() && self.player.take().is_none() {
                match Player::start(take.tracks.clone(), self.position, self.result) {
                    Ok(player) => {
                        self.player = Some(player);
                        self.problem = None;
                    }
                    Err(problem) => self.problem = Some(problem),
                }
            }
            let before = self.result;
            ui.selectable_value(&mut self.result, false, "Original");
            ui.selectable_value(&mut self.result, true, "Through the circuit");
            if before != self.result
                && let Some(player) = &self.player
            {
                player.switch(self.result);
            }
            ui.weak("Equally loud").on_hover_text(
                "Both are played at the same loudness, because the louder one always seems \
                 to sound better. The plot shows the real voltages.",
            );
            ui.separator();
            let save = ui.add_enabled(self.saving.is_none(), egui::Button::new("Save the result…"));
            if save.clicked() {
                self.saving = Some(save_recording(ui.ctx(), folder, take.tracks[1].clone()));
            }
            if is_old {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "The settings changed. Run it again to hear them.",
                );
            }
        });
    }

    fn show_outlines(&mut self, ui: &mut egui::Ui) {
        let Some(take) = &self.take else {
            return;
        };
        let colors = [ui.visuals().weak_text_color(), plots::palette(ui)[0]];
        let place = self.position as f64 / f64::from(RATE);
        let cursor = ui.visuals().strong_text_color();
        let shown = Plot::new("simulation-recording")
            .height(ui.available_height().max(80.0))
            .allow_zoom(false)
            .allow_drag(false)
            .allow_scroll(false)
            .allow_boxed_zoom(false)
            .x_axis_label("Time (s), click to go there")
            .y_axis_label("Voltage (V)")
            .legend(Legend::default())
            .label_formatter(|position| {
                let (HoverPosition::NearDataPoint { position, .. }
                | HoverPosition::Elsewhere { position }) = position;
                Some(format!("{:.2} s", position.x))
            })
            .show(ui, |plot| {
                // The smaller one is drawn on top, or it couldn't be seen.
                let size = |i: usize| {
                    let points = take.outlines[i].iter();
                    points.fold(0f64, |size, point| size.max(point[1].abs()))
                };
                let order = if size(0) > size(1) { [0, 1] } else { [1, 0] };
                for i in order {
                    let points: PlotPoints = take.outlines[i].iter().copied().collect();
                    let name = ["Original", "Through the circuit"][i];
                    plot.line(Line::new(name, points).color(colors[i]));
                }
                plot.vline(VLine::new("", place).color(cursor));
                plot.pointer_coordinate()
            });
        if shown.response.clicked()
            && let Some(point) = shown.inner
        {
            let last = take.tracks[0].len().saturating_sub(1);
            self.position = ((point.x.max(0.0) * f64::from(RATE)) as usize).min(last);
            if let Some(player) = &self.player {
                player.go_to(self.position);
            }
        }
    }
}

/// What a background thread sent, if it did. Forgets the thread then.
fn take_answer<T>(waiting: &mut Option<Receiver<T>>) -> Option<T> {
    let answer = waiting.as_ref()?.try_recv();
    if !matches!(answer, Err(TryRecvError::Empty)) {
        *waiting = None;
    }
    answer.ok()
}

fn in_background<T: Send + 'static>(
    ctx: &egui::Context,
    work: impl FnOnce() -> T + Send + 'static,
) -> Receiver<T> {
    let (sender, receiver) = mpsc::channel();
    let ctx = ctx.clone();
    thread::spawn(move || {
        // Nobody is listening if the user went on to something else.
        if sender.send(work()).is_ok() {
            ctx.request_repaint();
        }
    });
    receiver
}

fn choose_recording(ctx: &egui::Context, folder: &Path) -> Receiver<Option<PathBuf>> {
    let folder = folder.to_owned();
    in_background(ctx, move || {
        rfd::FileDialog::new()
            .set_title("Choose a recording")
            .set_directory(folder)
            .add_filter(
                "Recordings",
                &[
                    "wav", "flac", "mp3", "m4a", "mp4", "aac", "ogg", "aif", "aiff", "WAV", "FLAC",
                    "MP3", "M4A", "AIF", "AIFF",
                ],
            )
            .add_filter("All files", &["*"])
            .pick_file()
    })
}

fn save_recording(
    ctx: &egui::Context,
    folder: &Path,
    samples: Arc<[f32]>,
) -> Receiver<Result<(), String>> {
    let folder = folder.to_owned();
    in_background(ctx, move || {
        let path = rfd::FileDialog::new()
            .set_title("Save the result")
            .set_directory(folder)
            .set_file_name("through-the-circuit.wav")
            .add_filter("WAV", &["wav"])
            .save_file();
        path.map_or(Ok(()), |path| write_wav(&path, &samples))
    })
}
