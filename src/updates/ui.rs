//! The page about updates of ehelper, KiCad and ngspice.

use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::Duration;

use eframe::egui::{self, RichText};
use tempfile::TempPath;

use super::check::Checker;
use super::install::{Installation, Outcome};
use super::installed::{Installed, Source};
use super::own;
use super::system::System;
use super::version::Version;
use super::{NGSPICE_THAT_WORKS, Offer, Tool, VIEWER_KNOWS_KICAD};

const WIDTH: f32 = 720.0;

pub struct UpdatesPage {
    system: Arc<dyn System>,
    checker: Checker,
    has_started: bool,
    download: Option<Download>,
    installation: Option<Installation>,
    problem: Option<String>,
    wants_restart: bool,
}

/// An installer on its way here, to be installed as soon as it is complete.
struct Download {
    offer: Offer,
    file: Receiver<Result<TempPath, String>>,
}

impl UpdatesPage {
    /// The file keeps the answers between starts.
    pub fn new(system: Arc<dyn System>, file: &Path) -> Self {
        Self {
            checker: Checker::new(Arc::clone(&system), file),
            system,
            has_started: false,
            download: None,
            installation: None,
            problem: None,
            wants_restart: false,
        }
    }

    /// Keeps the check and the installation going, whichever page is open.
    pub fn update(&mut self, ctx: &egui::Context) {
        if !self.has_started {
            self.has_started = true;
            self.checker.start(wake(ctx));
        }
        self.checker.receive();
        self.receive_download();
        if let Some(installation) = &mut self.installation {
            if installation.has_just_ended() {
                self.checker.look(false, wake(ctx));
            } else if installation.outcome.is_none() {
                ctx.request_repaint_after(Duration::from_millis(300));
            }
        }
    }

    /// Whether to start the new version once the window is closed.
    pub fn wants_restart(&self) -> bool {
        self.wants_restart
    }

    /// The window stays open after all.
    pub fn cancel_restart(&mut self) {
        self.wants_restart = false;
    }

    fn receive_download(&mut self) {
        let Some(download) = &self.download else {
            return;
        };
        let file = match download.file.try_recv() {
            Ok(file) => file,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("The download stopped".to_owned()),
        };
        let mut offer = self.download.take().expect("it was there above").offer;
        let start = || {
            let file = file?;
            if let Some(package) = &offer.package {
                offer.commands = own::commands(package, &file)?;
            }
            Installation::start(offer, Some(file)).map_err(|error| error.to_string())
        };
        match start() {
            Ok(installation) => self.installation = Some(installation),
            Err(problem) => self.problem = Some(problem),
        }
    }

    /// The name of the page, which tells when there is something to update.
    pub fn title(&self) -> String {
        match self.checker.updates() {
            0 => "Updates".to_owned(),
            count => format!("Updates ({count})"),
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| {
                    ui.set_max_width(WIDTH);
                    ui.heading("Updates");
                    ui.add_space(4.0);
                    self.show_check(ui);
                    for tool in Tool::ALL {
                        ui.add_space(12.0);
                        ui.group(|ui| {
                            ui.set_width(ui.available_width());
                            self.show_tool(ui, tool);
                        });
                    }
                });
        });
    }

    fn show_check(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let is_free = !self.checker.is_running() && !self.is_busy();
            if ui
                .add_enabled(is_free, egui::Button::new("Check now"))
                .clicked()
            {
                self.checker.look(true, wake(ui.ctx()));
            }
            if self.checker.is_running() {
                ui.spinner();
                ui.label("Checking…");
            } else {
                ui.weak(match self.checker.age() {
                    None => "Not checked for newer versions yet".to_owned(),
                    Some(0) => "Checked less than an hour ago".to_owned(),
                    Some(1) => "Checked an hour ago".to_owned(),
                    Some(hours @ ..48) => format!("Checked {hours} hours ago"),
                    Some(hours) => format!("Checked {} days ago", hours / 24),
                });
            }
        });
        let automatic = ui.checkbox(
            &mut self.checker.saved.automatic,
            "Check once a day when ehelper starts",
        );
        if automatic
            .on_hover_text(
                "Asks github.com, gitlab.com, launchpad.net and sourceforge.net for version numbers",
            )
            .changed()
        {
            self.problem = self.checker.save().err().map(|error| error.to_string());
        }
        let color = ui.visuals().error_fg_color;
        for problem in self.checker.problems.iter().chain(&self.problem) {
            ui.colored_label(color, problem);
        }
    }

    fn show_tool(&mut self, ui: &mut egui::Ui, tool: Tool) {
        ui.label(RichText::new(tool.name()).strong().size(18.0));
        let Some(installed) = self.checker.installed(tool) else {
            ui.weak("Looking for it on this computer…");
            return;
        };
        let latest = self.checker.latest(tool);
        egui::Grid::new(tool.name())
            .num_columns(2)
            .spacing([16.0, 4.0])
            .show(ui, |ui| {
                ui.label("Installed");
                match installed.copies.first() {
                    Some(copy) => {
                        ui.label(format!("{} ({})", copy.version, copy.source.name()));
                    }
                    None if tool == Tool::Ehelper => {
                        ui.label(format!("{} (not from a package)", own::running()));
                    }
                    None => {
                        ui.label("No");
                    }
                }
                ui.end_row();
                ui.label("Newest release");
                ui.horizontal(|ui| {
                    ui.label(latest.map_or("Unknown".to_owned(), ToString::to_string));
                    ui.hyperlink_to("Website", tool.website());
                });
                ui.end_row();
            });
        for copy in installed.copies.iter().skip(1) {
            ui.label(format!(
                "{} is also installed ({}).",
                copy.version,
                copy.source.name()
            ));
        }
        ui.add_space(4.0);

        let mut needs_restart = false;
        if tool == Tool::Ehelper
            && let Some(copy) = installed.copies.first()
            && copy.version > own::running()
        {
            needs_restart = true;
            ui.horizontal(|ui| {
                ui.label(format!(
                    "{} is ready. You are still using {}.",
                    copy.version,
                    own::running()
                ));
                if ui.button("Restart ehelper").clicked() {
                    self.wants_restart = true;
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
        }

        let offer = self.checker.offer(tool);
        if !needs_restart && let Some(advice) = advice(tool, installed, latest, offer.as_ref()) {
            ui.label(advice);
        }
        let is_this = |i: &&Installation| i.offer.tool == tool;
        let is_running = self.is_installing();
        if let Some(offer) = offer
            && !(is_running && self.installation.as_ref().is_some_and(|i| is_this(&i)))
        {
            let version = installed.copies.first().map(|copy| copy.version.clone());
            self.show_offer(ui, offer, version);
        }
        if let Some(installation) = self.installation.as_ref().filter(is_this) {
            show_installation(ui, installation, self.checker.installed(tool));
        }
    }

    fn show_offer(&mut self, ui: &mut egui::Ui, offer: Offer, installed: Option<Version>) {
        let verb = if installed.is_none() {
            "Install"
        } else {
            "Update to"
        };
        if offer.tool == Tool::Kicad {
            if offer.version.major() > VIEWER_KNOWS_KICAD {
                ui.label(format!(
                    "ehelper's KiCad viewer was only checked with files up to KiCad \
                     {VIEWER_KNOWS_KICAD}, so it may not show newer ones correctly."
                ));
            }
            if installed.is_some_and(|version| version.major() < offer.version.major()) {
                ui.weak(
                    "An older major version of KiCad can't open files saved by a newer one, \
                     so keep a copy of your projects.",
                );
            }
        }
        if self.is_downloading() && offer.package.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(format!("Downloading ehelper {}…", offer.version));
            });
            return;
        }
        let is_free = !self.is_busy() && !self.checker.is_running();
        let name = format!("{verb} {} {}", offer.tool.name(), offer.version);
        let button = ui.add_enabled(is_free, egui::Button::new(name));
        if let Some(package) = offer.package.clone() {
            ui.weak("Downloads it from GitHub. Then Ubuntu asks for your password to install it.");
            if button.clicked() {
                self.start_download(ui.ctx(), offer, package);
            }
            return;
        }
        let commands: Vec<String> = offer.commands.iter().map(|c| format!("sudo {c}")).collect();
        let commands = commands.join("\n");
        ui.push_id(offer.tool.name(), |ui| {
            ui.collapsing("What this runs", |ui| {
                ui.label("Ubuntu asks for your password first. You can also use a terminal:");
                ui.code(&commands);
                if ui.button("Copy").clicked() {
                    ui.ctx().copy_text(commands.clone());
                }
            });
        });
        if button.clicked() {
            match Installation::start(offer, None) {
                Ok(installation) => {
                    self.installation = Some(installation);
                    self.problem = None;
                }
                Err(error) => self.problem = Some(error.to_string()),
            }
        }
    }

    fn start_download(&mut self, ctx: &egui::Context, offer: Offer, package: own::Package) {
        let (sender, file) = mpsc::channel();
        let system = Arc::clone(&self.system);
        let wake = wake(ctx);
        thread::spawn(move || {
            // Fails when the app was closed.
            let _ = sender.send(own::download(&package, &*system));
            wake();
        });
        self.download = Some(Download { offer, file });
        self.installation = None;
        self.problem = None;
    }

    fn is_busy(&self) -> bool {
        self.is_downloading() || self.is_installing()
    }

    fn is_downloading(&self) -> bool {
        self.download.is_some()
    }

    fn is_installing(&self) -> bool {
        let installation = self.installation.as_ref();
        installation.is_some_and(|installation| installation.outcome.is_none())
    }
}

fn wake(ctx: &egui::Context) -> impl Fn() + Send + 'static {
    let ctx = ctx.clone();
    move || ctx.request_repaint()
}

/// Says why there is nothing to install, or why it isn't the newest release.
fn advice(
    tool: Tool,
    installed: &Installed,
    latest: Option<&Version>,
    offer: Option<&Offer>,
) -> Option<String> {
    let latest = latest?;
    // Those without an installer aren't looked at, and no offer means it is the newest.
    if tool == Tool::Ehelper {
        return offer.is_none().then(|| "Up to date.".to_owned());
    }
    let name = tool.name();
    let copy = installed.copies.first();
    if copy.is_some_and(|copy| copy.version >= *latest) {
        return Some("Up to date.".to_owned());
    }
    if offer.is_some_and(|offer| offer.version >= *latest) {
        return None;
    }
    Some(match copy.map(|copy| copy.source) {
        None | Some(Source::Apt) => {
            let mut text = format!("There is no Ubuntu package of {name} {latest} for you yet.");
            if tool == Tool::Ngspice
                && copy.is_some_and(|copy| copy.version.major() >= NGSPICE_THAT_WORKS)
            {
                text += " Your version works with ehelper, so there is nothing you need to do.";
            }
            text
        }
        Some(source @ (Source::Snap | Source::Flatpak)) => format!(
            "{name} {latest} isn't available as a {0} yet. To use KiCad's own Ubuntu packages \
             instead, remove the {0} and check again.",
            source.name()
        ),
        Some(Source::Other) => format!(
            "{name} {latest} is out. You installed yours by hand, so update it the same way."
        ),
    })
}

fn show_installation(ui: &mut egui::Ui, installation: &Installation, found: Option<&Installed>) {
    let name = installation.offer.tool.name();
    let wanted = &installation.offer.version;
    let log = installation.log();
    match &installation.outcome {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(format!("Installing {name} {wanted}…"));
            });
            if installation.offer.tool == Tool::Kicad {
                ui.weak("KiCad and its libraries are large, so this can take a while.");
            }
            let last = log.lines().rev().find(|line| !line.trim().is_empty());
            ui.add(egui::Label::new(RichText::new(last.unwrap_or_default()).weak()).truncate());
        }
        Some(Outcome::Done) => {
            let copy = found.and_then(|found| found.copies.first());
            match copy.filter(|copy| copy.version < *wanted) {
                // Such as when the package source couldn't be reached.
                Some(copy) => ui.colored_label(
                    ui.visuals().error_fg_color,
                    format!(
                        "Ubuntu installed {name} {}, not {wanted}. The details say more.",
                        copy.version
                    ),
                ),
                None => ui.label(format!("{name} is installed.")),
            };
        }
        Some(Outcome::NotAllowed) => {
            ui.label("Nothing was installed, because the password wasn't given.");
        }
        Some(Outcome::Failed) => {
            ui.colored_label(
                ui.visuals().error_fg_color,
                format!("{name} couldn't be installed. The details say why."),
            );
        }
    }
    if !log.is_empty() {
        ui.push_id((name, "log"), |ui| {
            ui.collapsing("Details", |ui| {
                egui::ScrollArea::vertical()
                    .max_height(240.0)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        ui.add(egui::Label::new(RichText::new(log).monospace()).wrap());
                    });
            });
        });
    }
}
