//! Shows a schematic or board inside a project.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use eda_view::vector::{
    BBox, Group, GroupId, GroupKind, Layer, LayerKind, NetId, Point, Prim, Role, Scene, Side,
    schematic,
};
use eframe::egui::{self, Color32, RichText};

use super::canvas::{Canvas, Contents, Fit, Meshes};
use super::details::{self, Index, Selection, Target};
use super::picture::{self, Picture};
use super::texts::Place;
use super::{Drawing, Kind, page_of, prop};
use crate::inventory::needs::Needs;
use crate::inventory::{Stock, needs_ui};
use crate::parts::{self, Part};
use crate::simulation::circuit::Circuit;
use crate::simulation::saved::Saved;
use crate::simulation::ui::Simulator;

/// Seconds between looks at the files, to notice when KiCad saves them.
const CHECK_INTERVAL: f64 = 2.0;
const ZOOM_STEP: f64 = 1.4;

pub struct Viewer {
    path: PathBuf,
    folder: PathBuf,
    loaded: Option<Loaded>,
    loading: Option<Receiver<Result<Loaded, String>>>,
    problem: Option<String>,
    last_check: f64,
    /// The sheet in front.
    page: String,
    canvas: Canvas,
    selection: Option<Selection>,
    search: String,
    /// Names of layers that aren't shown.
    hidden: HashSet<String>,
    simulations: Saved,
    /// Made when the user first simulates this schematic.
    simulator: Option<Simulator>,
    is_simulating: bool,
    /// Compares the parts with the inventory. Never together with the simulation.
    is_comparing: bool,
    /// Shows the details while simulating.
    show_details: bool,
    /// A search result to go to once the drawing is on screen.
    look_at: Option<Place>,
}

/// A drawing with all the work that doesn't need the screen done.
struct Loaded {
    drawing: Drawing,
    index: Index,
    meshes: Meshes,
    pictures: Vec<Picture>,
    /// For each page, a place on every net to write its voltage.
    net_places: Vec<(String, NetId, Point)>,
    /// With the list of parts it was made with, which changes when the user edits a part.
    needs: Option<(&'static [&'static Part], Needs)>,
}

impl Loaded {
    fn read(path: &Path, folder: &Path) -> Result<Self, String> {
        let mut drawing = super::load(path, folder).map_err(|e| e.to_string())?;
        let mut pictures = vec![];
        for image in std::mem::take(&mut drawing.scene.images) {
            match picture::decode(&image) {
                Some(picture) => pictures.push(picture),
                None => drawing
                    .warnings
                    .push("A picture on this schematic can't be shown".to_owned()),
            }
        }
        Ok(Self {
            net_places: net_places(&drawing.scene),
            // Not here: the part list with the user's changes is only on the window's thread.
            needs: None,
            index: Index::new(&drawing.scene),
            meshes: Meshes::new(&drawing.scene),
            pictures,
            drawing,
        })
    }
}

impl Loaded {
    fn needs(&mut self) -> &Needs {
        self.needs
            .take_if(|(list, _)| !std::ptr::eq(*list, parts::all()));
        let circuit = || Circuit::from_scene(&self.drawing.scene);
        let (_, needs) = self
            .needs
            .get_or_insert_with(|| (parts::all(), Needs::of(&circuit())));
        needs
    }
}

impl Viewer {
    /// Starts to read a file. `folder` is the project it is in.
    pub fn open(ctx: &egui::Context, path: &Path, folder: &Path, simulations: Saved) -> Self {
        let mut viewer = Self {
            path: path.to_owned(),
            folder: folder.to_owned(),
            loaded: None,
            loading: None,
            problem: None,
            last_check: 0.0,
            page: String::new(),
            canvas: Canvas::default(),
            selection: None,
            search: String::new(),
            hidden: HashSet::new(),
            simulations,
            simulator: None,
            is_simulating: false,
            is_comparing: false,
            show_details: false,
            look_at: None,
        };
        viewer.load(ctx);
        viewer
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Brings a search result into view, as soon as the drawing is there.
    pub fn look_at(&mut self, place: Place) {
        self.look_at = Some(place);
    }

    fn go_to_place(&mut self, place: &Place) {
        let Some(loaded) = &self.loaded else {
            return;
        };
        // The file that was opened is one sheet. The others can have the same places.
        let page = loaded.drawing.page.clone();
        let scene = &loaded.drawing.scene;
        let same_id = |props| place.uuid.is_some() && prop(props, "uuid") == place.uuid.as_deref();
        let on_page = |group: &&Group| {
            let place = loaded.index.place(group.id);
            place.is_some_and(|(on, _)| on == page)
        };
        let mut groups = scene.groups.iter().filter(|group| same_id(&group.props));
        if let Some(group) = groups.find(on_page) {
            self.go_to(details::target(group));
            return;
        }
        // A label also shows its net, but the whole net can be much larger.
        let label = scene
            .items
            .iter()
            .find(|item| page_of(item) == page && item.net.is_some() && same_id(&item.props));
        self.selection = label
            .and_then(|item| item.net)
            .map(|net| Target::Net(net).into());
        self.open_page(page);
        if let Some(at) = place.at {
            let mut around = BBox::EMPTY;
            around.include_padded(at, 5.0);
            self.canvas.go_to(&around);
        }
    }

    /// The file to open in KiCad. That is the main schematic, also for the other sheets,
    /// which KiCad would take for schematics of their own.
    pub fn root(&self) -> &Path {
        let loaded = self.loaded.as_ref();
        loaded.map_or(&self.path, |loaded| loaded.drawing.root())
    }

    fn load(&mut self, ctx: &egui::Context) {
        let (sender, receiver) = mpsc::channel();
        let (path, folder, ctx) = (self.path.clone(), self.folder.clone(), ctx.clone());
        thread::spawn(move || {
            // Nobody is listening if another file was opened meanwhile.
            if sender.send(Loaded::read(&path, &folder)).is_ok() {
                ctx.request_repaint();
            }
        });
        self.loading = Some(receiver);
    }

    fn receive(&mut self) {
        let Some(loading) = &self.loading else {
            return;
        };
        let result = match loading.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(result) => result,
            Err(TryRecvError::Disconnected) => {
                Err("This file can't be shown. It may be damaged.".to_owned())
            }
        };
        self.loading = None;
        match result {
            Ok(loaded) => self.replace(loaded),
            Err(problem) => self.problem = Some(problem),
        }
    }

    /// Shows a first or newer version. What the user was looking at stays.
    fn replace(&mut self, loaded: Loaded) {
        self.problem = None;
        self.canvas.reset();
        let scene = &loaded.drawing.scene;
        if let Some(before) = &self.loaded {
            let old = &before.drawing.scene;
            self.selection = self
                .selection
                .take()
                .and_then(|selection| same(old, scene, &selection.target))
                .map(Selection::from);
            if !schematic::pages(scene).iter().any(|p| p.path == self.page) {
                self.page.clone_from(&loaded.drawing.page);
            }
        } else {
            self.page.clone_from(&loaded.drawing.page);
            let hidden = scene.layers.iter().filter(|layer| !layer.visible);
            self.hidden = hidden.map(|layer| layer.name.clone()).collect();
        }
        if let Some(simulator) = &mut self.simulator {
            simulator.set_circuit(Circuit::from_scene(scene));
        }
        self.loaded = Some(loaded);
    }

    fn check_files(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        if now - self.last_check >= CHECK_INTERVAL {
            self.last_check = now;
            let outdated = |loaded: &Loaded| loaded.drawing.is_outdated();
            if self.loading.is_none() && self.loaded.as_ref().is_some_and(outdated) {
                self.load(ctx);
            }
        }
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(CHECK_INTERVAL));
    }

    /// `name` is the path inside the project. Returns whether the user wants
    /// the file in its own app.
    pub fn show(&mut self, ui: &mut egui::Ui, name: &str, stock: &mut Stock) -> bool {
        self.receive();
        self.check_files(ui.ctx());
        let mut open_externally = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(name).strong());
            if self.loaded.is_some() {
                self.show_view_buttons(ui);
            }
            open_externally = ui.button("Open in KiCad").clicked();
            if self.loaded.is_some() && self.loading.is_some() {
                ui.spinner();
            }
            if let Some(loaded) = &self.loaded
                && !loaded.drawing.warnings.is_empty()
            {
                ui.colored_label(ui.visuals().warn_fg_color, "Something is missing")
                    .on_hover_text(loaded.drawing.warnings.join("\n"));
            }
        });
        if let Some(problem) = &self.problem {
            ui.colored_label(ui.visuals().error_fg_color, problem);
            if self.loaded.is_some() {
                ui.weak("This is how it looked before.");
            } else if ui.button("Try again").clicked() {
                self.problem = None;
                self.load(ui.ctx());
            }
        }
        if let Some(loaded) = &mut self.loaded {
            if self.is_simulating {
                let simulator = self.simulator.get_or_insert_with(|| {
                    let circuit = Circuit::from_scene(&loaded.drawing.scene);
                    Simulator::new(self.simulations.clone(), loaded.drawing.root(), circuit)
                });
                simulator.update(ui.ctx());
                egui::Panel::bottom("simulation-results")
                    .resizable(true)
                    .default_size(270.0)
                    .show(ui, |ui| simulator.show_results(ui));
                egui::Panel::right("simulation")
                    .default_size(300.0)
                    .show(ui, |ui| self.show_simulation_side(ui));
            } else if self.is_comparing {
                let clicked = egui::Panel::right("kicad-needs")
                    .default_size(300.0)
                    .show(ui, |ui| needs_ui::show(ui, loaded.needs(), stock))
                    .inner;
                if let Some(target) = clicked.and_then(|reference| find_part(loaded, &reference)) {
                    self.go_to(target);
                }
            } else {
                egui::Panel::right("kicad-details")
                    .default_size(230.0)
                    .show(ui, |ui| self.show_side(ui));
            }
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| self.show_canvas(ui));
            // After the canvas was drawn, because it must know its size.
            if let Some(place) = self.look_at.take() {
                self.go_to_place(&place);
                ui.ctx().request_repaint();
            }
        } else if self.loading.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Reading the drawing…");
            });
        }
        open_externally
    }

    fn show_simulation_side(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.show_details, false, "Simulation");
            ui.selectable_value(&mut self.show_details, true, "Details");
        });
        if self.show_details {
            self.show_side(ui);
        } else if let Some(simulator) = &mut self.simulator {
            egui::ScrollArea::vertical()
                .id_salt("simulation")
                .auto_shrink(false)
                .show(ui, |ui| simulator.show_settings(ui));
        }
    }

    fn show_view_buttons(&mut self, ui: &mut egui::Ui) {
        if ui.button("−").on_hover_text("Smaller").clicked() {
            self.canvas.zoom(1.0 / ZOOM_STEP);
        }
        if ui.button("+").on_hover_text("Larger").clicked() {
            self.canvas.zoom(ZOOM_STEP);
        }
        if ui.button("Fit").clicked() {
            self.canvas.fit(Fit::Content);
        }
        match self.loaded.as_ref().map(|loaded| loaded.drawing.kind) {
            Some(Kind::Schematic) => {
                if ui.button("Whole sheet").clicked() {
                    self.canvas.fit(Fit::WholeSheet);
                }
                if ui
                    .toggle_value(&mut self.is_simulating, "Simulate")
                    .clicked()
                {
                    self.is_comparing = false;
                }
                if ui
                    .toggle_value(&mut self.is_comparing, "Missing parts")
                    .on_hover_text("Compares this schematic with your parts")
                    .clicked()
                {
                    self.is_simulating = false;
                }
            }
            Some(Kind::Board) => {
                ui.toggle_value(&mut self.canvas.flipped, "From the back");
            }
            None => {}
        }
    }

    fn show_canvas(&mut self, ui: &mut egui::Ui) {
        let Some(loaded) = &self.loaded else {
            return;
        };
        let scene = &loaded.drawing.scene;
        let contents = Contents {
            scene,
            index: &loaded.index,
            meshes: &loaded.meshes,
            pictures: &loaded.pictures,
            page: &self.page,
            hidden: &self.hidden,
        };
        let target = self.selection.as_ref().map(|s| s.target);
        let (response, pointer) = self.canvas.show(ui, &contents, target);

        if let Some(simulator) = self.simulator.as_ref().filter(|_| self.is_simulating) {
            let labels: Vec<(Point, String)> = loaded
                .net_places
                .iter()
                .filter(|(page, ..)| *page == self.page)
                .filter_map(|(_, net, place)| Some((*place, simulator.label(*net)?)))
                .collect();
            self.canvas.show_labels(ui, response.rect, &labels);
            if simulator.is_picking() && response.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            }
        }

        let under = pointer.and_then(|(point, reach)| {
            loaded.index.pick(scene, &self.page, point, reach, |item| {
                self.canvas.order(scene.layer(item.layer)?, &self.hidden)
            })
        });
        if response.double_clicked() {
            let sheet = under.as_ref().and_then(|s| match s.target {
                Target::Sheet(group) => schematic::child_page(scene, group),
                _ => None,
            });
            match sheet {
                Some(page) => {
                    let page = page.to_owned();
                    self.selection = None;
                    self.open_page(page);
                }
                None if under.is_none() => self.canvas.fit(Fit::Content),
                None => {}
            }
            return;
        }
        if response.clicked() {
            self.selection.clone_from(&under);
            if let Some(simulator) = self.simulator.as_mut().filter(|_| self.is_simulating)
                && let Some(Target::Net(net)) = under.as_ref().map(|s| s.target)
            {
                simulator.pick(net);
            }
        }
        if let Some(under) = under
            && !response.dragged()
        {
            response.on_hover_text_at_pointer(summary(scene, &under));
        }
    }

    fn open_page(&mut self, page: String) {
        if self.page != page {
            self.page = page;
            self.canvas.fit(Fit::Content);
        }
    }

    /// Selects something and brings it into view.
    fn go_to(&mut self, target: Target) {
        self.selection = Some(target.into());
        let Some(loaded) = &self.loaded else {
            return;
        };
        let scene = &loaded.drawing.scene;
        let (page, bounds) = match target {
            Target::Part(group) | Target::Sheet(group) => match loaded.index.place(group) {
                Some((page, bounds)) => (page.to_owned(), bounds),
                None => return,
            },
            Target::Net(net) => {
                let items = || scene.items.iter().filter(|item| item.net == Some(net));
                let on_page = |page: &str| items().any(|item| page_of(item) == page);
                let page = if on_page(&self.page) {
                    self.page.clone()
                } else {
                    match items().next() {
                        Some(item) => page_of(item).to_owned(),
                        None => return,
                    }
                };
                let mut bounds = BBox::EMPTY;
                for item in items().filter(|item| page_of(item) == page) {
                    bounds.union(&item.prim.bbox());
                }
                (page, bounds)
            }
        };
        self.open_page(page);
        self.canvas.go_to(&bounds);
    }

    fn show_side(&mut self, ui: &mut egui::Ui) {
        let Some(loaded) = &self.loaded else {
            return;
        };
        let scene = &loaded.drawing.scene;
        let mut go_to = None;
        let mut select = None;
        let mut open_page = None;
        ui.add_space(4.0);
        let search = ui.add(
            egui::TextEdit::singleline(&mut self.search)
                .hint_text("Find a part or net")
                .desired_width(f32::INFINITY),
        );
        egui::ScrollArea::vertical()
            .id_salt("kicad-details")
            .auto_shrink(false)
            .show(ui, |ui| {
                if !self.search.trim().is_empty() {
                    let found = details::find(scene, &self.search);
                    if found.is_empty() {
                        ui.weak("Nothing found");
                    }
                    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if search.lost_focus() && enter {
                        go_to = found.first().map(|found| found.target);
                    }
                    for found in &found {
                        ui.horizontal(|ui| {
                            let selected =
                                self.selection.as_ref().map(|s| s.target) == Some(found.target);
                            if ui.selectable_label(selected, &found.label).clicked() {
                                go_to = Some(found.target);
                            }
                            ui.weak(&found.detail);
                        });
                    }
                    ui.separator();
                }
                match &self.selection {
                    None => {
                        ui.weak("Click a part or a connection to see what it is.");
                    }
                    Some(selection) => {
                        if let Some((part, number)) = &selection.pin {
                            select = show_pin(ui, loaded, *part, number).or(select.take());
                        }
                        match selection.target {
                            Target::Net(net) => {
                                go_to = show_net(ui, loaded, net).or(go_to.take());
                            }
                            Target::Part(part) => {
                                select = show_part(ui, loaded, part).or(select.take());
                            }
                            Target::Sheet(sheet) => {
                                if let Some(group) = scene.group(sheet) {
                                    ui.heading(&group.label);
                                    ui.weak(prop(&group.props, "filename").unwrap_or_default());
                                }
                                let page = schematic::child_page(scene, sheet);
                                if let Some(page) = page
                                    && ui.button("Go to this sheet").clicked()
                                {
                                    open_page = Some(page.to_owned());
                                }
                            }
                        }
                    }
                }
                ui.separator();
                match loaded.drawing.kind {
                    Kind::Schematic => {
                        let pages = schematic::pages(scene);
                        if pages.len() > 1 {
                            ui.strong("Sheets");
                            for page in &pages {
                                let depth = page.path.matches('/').count() as f32;
                                let label = sheet_name(scene, &page.path);
                                ui.horizontal(|ui| {
                                    if page.parent.is_some() {
                                        ui.add_space(12.0 * depth);
                                    }
                                    let here = page.path == self.page;
                                    if ui.selectable_label(here, label).clicked() {
                                        open_page = Some(page.path.clone());
                                    }
                                });
                            }
                        }
                    }
                    Kind::Board => show_layers(ui, loaded, &mut self.hidden),
                }
            });
        if let Some(target) = go_to {
            self.go_to(target);
        } else if let Some(target) = select {
            self.selection = Some(target.into());
        } else if let Some(page) = open_page {
            self.selection = None;
            self.open_page(page);
        }
    }
}

/// The middle of the longest wire of every net, on each page.
fn net_places(scene: &Scene) -> Vec<(String, NetId, Point)> {
    let mut longest: HashMap<(&str, NetId), (f64, Point)> = HashMap::new();
    for item in scene.items.iter().filter(|item| item.role == Role::Wire) {
        let (Some(net), Prim::Polyline { points, .. }) = (item.net, &item.prim) else {
            continue;
        };
        for ends in points.windows(2) {
            let [[x1, y1], [x2, y2]] = [ends[0], ends[1]];
            let length = (x2 - x1).hypot(y2 - y1);
            let best = longest.entry((page_of(item), net)).or_default();
            if length > best.0 {
                *best = (length, [(x1 + x2) / 2.0, (y1 + y2) / 2.0]);
            }
        }
    }
    let mut places: Vec<(String, NetId, Point)> = longest
        .into_iter()
        .map(|((page, net), (_, place))| (page.to_owned(), net, place))
        .collect();
    places.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
    places
}

/// The part with this reference. For one drawn in several pieces, the first.
fn find_part(loaded: &Loaded, reference: &str) -> Option<Target> {
    let mut groups = loaded.drawing.scene.groups.iter();
    groups
        .find(|group| {
            group.kind == GroupKind::Symbol && prop(&group.props, "reference") == Some(reference)
        })
        .map(|group| Target::Part(group.id))
}

/// Finds a part, sheet or net again after the file was read again.
fn same(old: &Scene, new: &Scene, target: &Target) -> Option<Target> {
    let group = |id: GroupId| {
        let old = old.group(id)?;
        let new = new.groups.iter();
        new.filter(|g| g.kind == old.kind)
            .find(|g| g.label == old.label)
            .map(|g| g.id)
    };
    Some(match target {
        Target::Part(id) => Target::Part(group(*id)?),
        Target::Sheet(id) => Target::Sheet(group(*id)?),
        Target::Net(id) => {
            let name = &old.net(*id)?.name;
            Target::Net(new.nets.iter().find(|net| net.name == *name)?.id)
        }
    })
}

fn sheet_name(scene: &Scene, page: &str) -> String {
    let title = prop(&scene.meta, &format!("page:{page}:title")).unwrap_or(page);
    let name = title.trim_end_matches('/').rsplit('/').next();
    let name = name.unwrap_or_default();
    if name.is_empty() {
        "Main sheet".to_owned()
    } else {
        name.to_owned()
    }
}

fn net_name(scene: &Scene, net: Option<NetId>) -> Option<String> {
    let name = &net.and_then(|net| scene.net(net))?.name;
    details::is_connected(name).then(|| details::plain(name))
}

/// One or two lines for next to the pointer.
fn summary(scene: &Scene, selection: &Selection) -> String {
    let mut lines = vec![];
    if let Some((part, number)) = &selection.pin
        && let Some(part) = scene.group(*part)
    {
        lines.push(format!("{} pin {number}", part.label));
    }
    match selection.target {
        Target::Net(net) => {
            lines.push(net_name(scene, Some(net)).unwrap_or_else(|| "Not connected".to_owned()));
        }
        Target::Part(id) => {
            if let Some(part) = scene.group(id) {
                let value = prop(&part.props, "value").unwrap_or_default();
                lines.push(format!("{} {value}", part.label));
            }
        }
        Target::Sheet(id) => {
            if let Some(sheet) = scene.group(id) {
                lines.push(sheet.label.clone());
                lines.push("Double-click to open".to_owned());
            }
        }
    }
    lines.join("\n")
}

/// Returns the part if the user asks for it.
fn show_pin(ui: &mut egui::Ui, loaded: &Loaded, part: GroupId, number: &str) -> Option<Target> {
    let group = loaded.drawing.scene.group(part)?;
    let pin = loaded.index.pins_of(part).find(|p| p.number == number);
    let clicked = ui
        .horizontal(|ui| {
            let clicked = ui.link(&group.label).clicked();
            ui.label(format!("pin {number}"));
            ui.weak(details::plain(pin.map_or("", |pin| &pin.name)));
            clicked
        })
        .inner;
    clicked.then_some(Target::Part(part))
}

/// Returns the part to go to, if one was clicked.
fn show_net(ui: &mut egui::Ui, loaded: &Loaded, net: NetId) -> Option<Target> {
    let scene = &loaded.drawing.scene;
    let Some(name) = net_name(scene, Some(net)) else {
        ui.label("Not connected");
        return None;
    };
    ui.heading(name);
    let pins = loaded.index.pins_on(scene, net);
    ui.weak(match pins.len() {
        1 => "1 pin".to_owned(),
        count => format!("{count} pins"),
    });
    let mut clicked = None;
    egui::Grid::new("kicad-net-pins")
        .num_columns(3)
        .show(ui, |ui| {
            for pin in pins {
                let Some(part) = scene.group(pin.part) else {
                    continue;
                };
                if ui.link(&part.label).clicked() {
                    clicked = Some(Target::Part(pin.part));
                }
                ui.label(&pin.number);
                ui.weak(details::plain(&pin.name));
                ui.end_row();
            }
        });
    clicked
}

/// Returns the net to show, if one was clicked.
fn show_part(ui: &mut egui::Ui, loaded: &Loaded, part: GroupId) -> Option<Target> {
    let scene = &loaded.drawing.scene;
    let group = scene.group(part)?;
    let text = |key: &str| prop(&group.props, key).filter(|value| !value.is_empty());
    ui.heading(&group.label);
    if let Some(value) = text("value") {
        ui.label(RichText::new(value).size(15.0));
    }
    if text("dnp") == Some("true") {
        ui.colored_label(ui.visuals().warn_fg_color, "Not fitted");
    }
    if let Some(side) = text("side") {
        ui.weak(format!("{side} of the board"));
    }
    if let Some(footprint) = text("footprint") {
        ui.weak(footprint);
    }
    for field in &group.props {
        let Some(name) = field.key.strip_prefix("field:") else {
            continue;
        };
        let shown_above = ["Reference", "Value", "Footprint"].contains(&name);
        let value = field.value.trim();
        if shown_above || value.is_empty() || value == "~" || name.starts_with("ki_") {
            continue;
        }
        if value.starts_with("https://") || value.starts_with("http://") {
            ui.hyperlink_to(name, value).on_hover_text(value);
        } else {
            ui.label(format!("{name}: {value}"));
        }
    }
    ui.add_space(6.0);
    let mut clicked = None;
    egui::Grid::new("kicad-part-pins")
        .num_columns(3)
        .show(ui, |ui| {
            for pin in loaded.index.pins_of(part) {
                ui.label(&pin.number);
                ui.weak(details::plain(&pin.name));
                match net_name(scene, pin.net) {
                    Some(name) => {
                        if ui.link(name).clicked() {
                            clicked = pin.net.map(Target::Net);
                        }
                    }
                    None => {
                        ui.weak("Not connected");
                    }
                }
                ui.end_row();
            }
        });
    clicked
}

fn show_layers(ui: &mut egui::Ui, loaded: &Loaded, hidden: &mut HashSet<String>) {
    let scene = &loaded.drawing.scene;
    ui.strong("Layers");
    ui.horizontal(|ui| {
        let copper = |layer: &&Layer| layer.kind == LayerKind::Copper;
        for (label, side) in [("Front", Side::Back), ("Back", Side::Front)] {
            if ui
                .small_button(label)
                .on_hover_text("Show only this side")
                .clicked()
            {
                let others = scene.layers.iter().filter(|layer| {
                    layer.side == side || layer.side == Side::Inner && copper(layer)
                });
                let starts_hidden = scene.layers.iter().filter(|layer| !layer.visible);
                *hidden = others
                    .chain(starts_hidden)
                    .map(|layer| layer.name.clone())
                    .collect();
            }
        }
        if ui.small_button("All").clicked() {
            hidden.clear();
        }
    });
    let used = |layer: &&Layer| loaded.meshes.has(layer.id);
    let mut layers: Vec<&Layer> = scene.layers.iter().filter(used).collect();
    layers.sort_by_key(|layer| std::cmp::Reverse(layer.z));
    for layer in layers {
        let mut shown = !hidden.contains(&layer.name);
        ui.horizontal(|ui| {
            let [r, g, b, _] = layer.color;
            let (swatch, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
            ui.painter()
                .rect_filled(swatch, 2.0, Color32::from_rgb(r, g, b));
            if ui.checkbox(&mut shown, &layer.name).changed() {
                if shown {
                    hidden.remove(&layer.name);
                } else {
                    hidden.insert(layer.name.clone());
                }
            }
        });
    }
}
