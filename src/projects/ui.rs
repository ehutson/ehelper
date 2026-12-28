//! The projects page: the project list, its files, notes and saved calculations.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::Duration;

use eframe::egui::{self, RichText};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};

use super::files::{self, FileKind, Listing, ProjectFile};
use super::notes::{Note, SaveOutcome};
use super::store::{Calculation, Project, Store};
use crate::kicad;
use crate::kicad::ui::Viewer;
use crate::notice::Notice;

/// How long typing must pause before a note is saved.
const AUTOSAVE_DELAY: f64 = 1.0;

/// Requests that involve the rest of the app.
pub enum Event {
    Notice(Notice),
    /// Another project is now in front.
    ProjectOpened(i64),
    OpenCalculation(Calculation),
    CalculationDeleted,
}

#[derive(Default)]
pub struct ProjectsPage {
    projects: Vec<Project>,
    current: Option<Workspace>,
    dialog: Option<Dialog>,
    markdown: CommonMarkCache,
    had_focus: bool,
}

/// The project in front.
struct Workspace {
    project: Project,
    calculations: Vec<Calculation>,
    listing: Option<Result<Listing, String>>,
    scan: Option<Receiver<Result<Listing, String>>>,
    filter: String,
    open: OpenItem,
}

enum OpenItem {
    Calculations,
    Note(NoteEditor),
    Image(ImageView),
    Kicad(Box<Viewer>),
    File(ProjectFile),
}

struct NoteEditor {
    note: Note,
    mode: NoteMode,
    last_edit: f64,
    trouble: Option<NoteTrouble>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NoteMode {
    Edit,
    Split,
    Preview,
}

enum NoteTrouble {
    ChangedOnDisk,
    Failed(String),
}

struct ImageView {
    file: ProjectFile,
    uri: String,
    bytes: egui::load::Bytes,
    /// `None` fits the image to the window.
    zoom: Option<f32>,
}

enum Dialog {
    /// Adds a project, or changes the one with this id.
    Project {
        id: Option<i64>,
        name: String,
        folder: String,
        create_folder: bool,
        picker: Option<Receiver<Option<PathBuf>>>,
        error: Option<String>,
    },
    NewNote {
        title: String,
        error: Option<String>,
    },
    RemoveProject,
    DeleteCalculation(Calculation),
}

enum DialogResult {
    KeepOpen,
    Close,
}

impl ProjectsPage {
    pub fn new(store: &Store) -> Result<Self, super::StoreError> {
        Ok(Self {
            projects: store.projects()?,
            had_focus: true,
            ..Self::default()
        })
    }

    pub fn projects(&self) -> &[Project] {
        &self.projects
    }

    /// Reads the saved calculations again after one was stored.
    pub fn refresh_calculations(&mut self, store: &Store) -> Result<(), super::StoreError> {
        if let Some(workspace) = &mut self.current {
            workspace.calculations = store.calculations(workspace.project.id)?;
        }
        Ok(())
    }

    /// Saves the open note. Returns `false` if it needs the user's decision first.
    pub fn flush(&mut self) -> bool {
        self.current.as_mut().is_none_or(Workspace::flush)
    }

    pub fn show(&mut self, ui: &mut egui::Ui, store: &Store) -> Vec<Event> {
        let mut events = Vec::new();
        self.refresh_on_focus(ui.ctx());

        egui::Panel::left("project-list")
            .default_size(200.0)
            .show(ui, |ui| self.show_projects(ui, store, &mut events));

        if let Some(workspace) = &mut self.current {
            workspace.receive_scan();
            workspace.show(ui, &mut self.dialog, &mut self.markdown, &mut events);
        } else {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.heading("Projects");
                ui.label(
                    "A project is a folder you already have. Its files stay where they are, \
                     and notes are saved in it as Markdown.",
                );
            });
        }
        self.show_dialog(ui.ctx(), store, &mut events);
        events
    }

    /// Picks up changes made in KiCad or another editor when the user comes back.
    fn refresh_on_focus(&mut self, ctx: &egui::Context) {
        let has_focus = ctx.input(|i| i.focused);
        if has_focus
            && !self.had_focus
            && let Some(workspace) = &mut self.current
        {
            workspace.start_scan(ctx);
            if let OpenItem::Note(editor) = &mut workspace.open
                && !editor.note.is_changed()
                && editor.trouble.is_none()
            {
                // A deleted note stays on screen, and saving it reports the problem.
                let _ = editor.note.reload();
            }
        }
        self.had_focus = has_focus;
    }

    fn show_projects(&mut self, ui: &mut egui::Ui, store: &Store, events: &mut Vec<Event>) {
        ui.add_space(8.0);
        if ui.button("Add project…").clicked() {
            self.dialog = Some(Dialog::project(None));
        }
        ui.add_space(8.0);
        let mut clicked = None;
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                for project in &self.projects {
                    let selected =
                        matches!(&self.current, Some(open) if open.project.id == project.id);
                    if ui.selectable_label(selected, &project.name).clicked() && !selected {
                        clicked = Some(project.id);
                    }
                }
            });
        if let Some(id) = clicked {
            self.open(id, ui.ctx(), store, events);
        }
    }

    fn open(&mut self, id: i64, ctx: &egui::Context, store: &Store, events: &mut Vec<Event>) {
        // A note with a conflict stays in front until the user settles it.
        if !self.flush() {
            return;
        }
        let Some(project) = self.projects.iter().find(|p| p.id == id) else {
            return;
        };
        match store.calculations(id) {
            Ok(calculations) => {
                if let Some(previous) = &mut self.current {
                    previous.set_open(ctx, OpenItem::Calculations);
                }
                let mut workspace = Workspace {
                    project: project.clone(),
                    calculations,
                    listing: None,
                    scan: None,
                    filter: String::new(),
                    open: OpenItem::Calculations,
                };
                workspace.start_scan(ctx);
                self.current = Some(workspace);
                events.push(Event::ProjectOpened(id));
            }
            Err(error) => events.push(Event::Notice(Notice::problem(error))),
        }
    }

    fn show_dialog(&mut self, ctx: &egui::Context, store: &Store, events: &mut Vec<Event>) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let modal = egui::Modal::new(egui::Id::unique("project-dialog")).show(ctx, |ui| {
            ui.set_width(460.0);
            match &mut dialog {
                Dialog::Project { .. } => self.show_project_dialog(ui, &mut dialog, store, events),
                Dialog::NewNote { title, error } => self.show_note_dialog(ui, title, error),
                Dialog::RemoveProject => self.show_remove_dialog(ui, store, events),
                Dialog::DeleteCalculation(calculation) => {
                    self.show_delete_dialog(ui, calculation, store, events)
                }
            }
        });
        if matches!(modal.inner, DialogResult::KeepOpen) && !modal.should_close() {
            self.dialog = Some(dialog);
        }
    }

    fn show_project_dialog(
        &mut self,
        ui: &mut egui::Ui,
        dialog: &mut Dialog,
        store: &Store,
        events: &mut Vec<Event>,
    ) -> DialogResult {
        let Dialog::Project {
            id,
            name,
            folder,
            create_folder,
            picker,
            error,
        } = dialog
        else {
            return DialogResult::Close;
        };
        ui.heading(if id.is_some() {
            "Edit project"
        } else {
            "Add project"
        });
        ui.add_space(8.0);

        match picker.as_ref().map(Receiver::try_recv) {
            Some(Ok(chosen)) => {
                if let Some(chosen) = chosen {
                    if name.trim().is_empty()
                        && let Some(folder_name) = chosen.file_name()
                    {
                        *name = folder_name.to_string_lossy().into_owned();
                    }
                    *folder = chosen.to_string_lossy().into_owned();
                }
                *picker = None;
            }
            Some(Err(TryRecvError::Disconnected)) => *picker = None,
            Some(Err(TryRecvError::Empty)) | None => {}
        }

        egui::Grid::new("project-fields")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                let label = ui.label("Folder");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(folder)
                            .hint_text("/home/you/projects/fuzz")
                            .desired_width(260.0),
                    )
                    .labelled_by(label.id);
                    let browse = egui::Button::new("Browse…");
                    if ui.add_enabled(picker.is_none(), browse).clicked() {
                        *picker = Some(pick_folder(ui.ctx(), folder));
                    }
                });
                ui.end_row();
                let label = ui.label("Name");
                ui.add(egui::TextEdit::singleline(name).desired_width(260.0))
                    .labelled_by(label.id);
                ui.end_row();
            });
        if id.is_none() {
            ui.checkbox(create_folder, "Create the folder if it doesn't exist");
        }
        if let Some(error) = error {
            ui.colored_label(ui.visuals().error_fg_color, error.as_str());
        }
        ui.add_space(8.0);

        let confirm = if id.is_some() { "Save" } else { "Add" };
        match confirm_or_cancel(ui, confirm) {
            Some(true) => {}
            Some(false) => return DialogResult::Close,
            None => return DialogResult::KeepOpen,
        }

        let path = expand_home(folder.trim());
        let stored = (|| {
            if !path.is_absolute() {
                return Err("Enter the full path of the folder".to_owned());
            }
            if name.trim().is_empty() {
                return Err(super::StoreError::NoName.to_string());
            }
            if id.is_none() && *create_folder {
                std::fs::create_dir_all(&path)
                    .map_err(|e| format!("Can't create the folder: {e}"))?;
            }
            let id = match *id {
                Some(id) => store.update_project(id, name, &path).map(|()| id),
                None => store.add_project(name, &path),
            };
            let id = id.map_err(|e| e.to_string())?;
            let projects = store.projects().map_err(|e| e.to_string())?;
            Ok((id, projects))
        })();
        match stored {
            Ok((id, projects)) => {
                self.projects = projects;
                self.open(id, ui.ctx(), store, events);
                DialogResult::Close
            }
            Err(message) => {
                *error = Some(message);
                DialogResult::KeepOpen
            }
        }
    }

    fn show_note_dialog(
        &mut self,
        ui: &mut egui::Ui,
        title: &mut String,
        error: &mut Option<String>,
    ) -> DialogResult {
        let Some(workspace) = &mut self.current else {
            return DialogResult::Close;
        };
        ui.heading("New note");
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let label = ui.label("Title");
            let edit = ui
                .add(egui::TextEdit::singleline(title).desired_width(320.0))
                .labelled_by(label.id);
            if title.is_empty() && error.is_none() {
                edit.request_focus();
            }
        });
        if let Some(error) = error {
            ui.colored_label(ui.visuals().error_fg_color, error.as_str());
        }
        ui.add_space(8.0);
        match confirm_or_cancel(ui, "Create") {
            None => DialogResult::KeepOpen,
            Some(false) => DialogResult::Close,
            Some(true) if title.trim().is_empty() => {
                *error = Some("Give the note a title".to_owned());
                DialogResult::KeepOpen
            }
            Some(true) => match Note::create(&workspace.project.folder, title) {
                Ok(note) => {
                    workspace.set_open(
                        ui.ctx(),
                        OpenItem::Note(NoteEditor::new(note, NoteMode::Split)),
                    );
                    workspace.start_scan(ui.ctx());
                    DialogResult::Close
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    *error = Some("A note with that name already exists".to_owned());
                    DialogResult::KeepOpen
                }
                Err(e) => {
                    *error = Some(format!("Can't create the note: {e}"));
                    DialogResult::KeepOpen
                }
            },
        }
    }

    fn show_remove_dialog(
        &mut self,
        ui: &mut egui::Ui,
        store: &Store,
        events: &mut Vec<Event>,
    ) -> DialogResult {
        let Some(workspace) = &self.current else {
            return DialogResult::Close;
        };
        ui.heading(format!("Remove “{}”?", workspace.project.name));
        ui.label("The folder and everything in it stay on disk.");
        match workspace.calculations.len() {
            0 => {}
            1 => {
                ui.label("Its saved calculation will be deleted.");
            }
            count => {
                ui.label(format!("Its {count} saved calculations will be deleted."));
            }
        }
        ui.add_space(8.0);
        match confirm_or_cancel(ui, "Remove") {
            None => DialogResult::KeepOpen,
            Some(false) => DialogResult::Close,
            Some(true) => {
                let id = workspace.project.id;
                let removed = store.remove_project(id).and_then(|()| store.projects());
                match removed {
                    Ok(projects) => {
                        self.projects = projects;
                        self.current = None;
                        events.push(Event::CalculationDeleted);
                    }
                    Err(error) => events.push(Event::Notice(Notice::problem(error))),
                }
                DialogResult::Close
            }
        }
    }

    fn show_delete_dialog(
        &mut self,
        ui: &mut egui::Ui,
        calculation: &Calculation,
        store: &Store,
        events: &mut Vec<Event>,
    ) -> DialogResult {
        ui.heading(format!("Delete “{}”?", calculation.title));
        ui.label("This can't be undone.");
        ui.add_space(8.0);
        match confirm_or_cancel(ui, "Delete") {
            None => DialogResult::KeepOpen,
            Some(false) => DialogResult::Close,
            Some(true) => {
                let deleted = store
                    .delete_calculation(calculation.id)
                    .and_then(|()| self.refresh_calculations(store));
                events.push(match deleted {
                    Ok(()) => Event::CalculationDeleted,
                    Err(error) => Event::Notice(Notice::problem(error)),
                });
                DialogResult::Close
            }
        }
    }
}

impl Dialog {
    fn project(existing: Option<&Project>) -> Self {
        Self::Project {
            id: existing.map(|p| p.id),
            name: existing.map(|p| p.name.clone()).unwrap_or_default(),
            folder: existing
                .map(|p| p.folder.to_string_lossy().into_owned())
                .unwrap_or_default(),
            create_folder: false,
            picker: None,
            error: None,
        }
    }
}

impl Workspace {
    fn start_scan(&mut self, ctx: &egui::Context) {
        let (sender, receiver) = mpsc::channel();
        let (folder, ctx) = (self.project.folder.clone(), ctx.clone());
        thread::spawn(move || {
            let result = files::scan(&folder).map_err(|e| e.to_string());
            // Nobody is listening if another scan or project took over.
            if sender.send(result).is_ok() {
                ctx.request_repaint();
            }
        });
        self.scan = Some(receiver);
    }

    fn receive_scan(&mut self) {
        if let Some(scan) = &self.scan
            && let Ok(result) = scan.try_recv()
        {
            self.listing = Some(result);
            self.scan = None;
        }
    }

    fn flush(&mut self) -> bool {
        match &mut self.open {
            OpenItem::Note(editor) => editor.save(),
            _ => true,
        }
    }

    /// Replaces what is open, unless the open note can't be saved.
    fn set_open(&mut self, ctx: &egui::Context, item: OpenItem) {
        if !self.flush() {
            return;
        }
        if let OpenItem::Image(view) = &self.open {
            ctx.forget_image(&view.uri);
        }
        self.open = item;
    }

    fn show(
        &mut self,
        ui: &mut egui::Ui,
        dialog: &mut Option<Dialog>,
        markdown: &mut CommonMarkCache,
        events: &mut Vec<Event>,
    ) {
        egui::Panel::top("project-header").show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.heading(&self.project.name);
                if ui.button("Open folder").clicked() {
                    open_externally(&self.project.folder, events);
                }
                if ui.button("Edit…").clicked() {
                    *dialog = Some(Dialog::project(Some(&self.project)));
                }
                if ui.button("Remove…").clicked() {
                    *dialog = Some(Dialog::RemoveProject);
                }
            });
            ui.weak(self.project.folder.to_string_lossy());
            ui.add_space(6.0);
        });
        egui::Panel::left("project-files")
            .default_size(270.0)
            .show(ui, |ui| self.show_files(ui, dialog, events));
        egui::CentralPanel::default().show(ui, |ui| match &mut self.open {
            OpenItem::Calculations => {
                show_calculations(ui, &self.calculations, dialog, events);
            }
            OpenItem::Note(editor) => editor.show(ui, &self.project.folder, markdown),
            OpenItem::Image(view) => view.show(ui, events),
            OpenItem::Kicad(viewer) => {
                let path = viewer.path().to_owned();
                let name = path.strip_prefix(&self.project.folder).unwrap_or(&path);
                if viewer.show(ui, &name.display().to_string()) {
                    open_externally(&path, events);
                }
            }
            OpenItem::File(file) => {
                ui.heading(&file.name);
                ui.weak(format!(
                    "{}, {}",
                    file.kind.title(),
                    files::format_size(file.size)
                ));
                ui.add_space(8.0);
                if ui.button("Open in its own app").clicked() {
                    open_externally(&file.path, events);
                }
            }
        });
    }

    fn show_files(
        &mut self,
        ui: &mut egui::Ui,
        dialog: &mut Option<Dialog>,
        events: &mut Vec<Event>,
    ) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("New note…").clicked() {
                *dialog = Some(Dialog::NewNote {
                    title: String::new(),
                    error: None,
                });
            }
            if ui.button("Refresh").clicked() {
                self.start_scan(ui.ctx());
            }
        });
        let showing_calculations = matches!(self.open, OpenItem::Calculations);
        let label = format!("Saved calculations ({})", self.calculations.len());
        if ui.selectable_label(showing_calculations, label).clicked() {
            self.set_open(ui.ctx(), OpenItem::Calculations);
        }
        ui.separator();

        let listing = match &self.listing {
            None => {
                ui.weak("Looking for files…");
                return;
            }
            Some(Err(error)) => {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    format!("Can't read the folder: {error}"),
                );
                ui.label("If it moved, use Edit… to choose its new place.");
                return;
            }
            Some(Ok(listing)) => listing,
        };
        ui.add(
            egui::TextEdit::singleline(&mut self.filter)
                .hint_text("Find a file")
                .desired_width(f32::INFINITY),
        );
        if listing.truncated {
            ui.weak("This folder is very large or deep, so some files aren't shown.");
        }
        if listing.unreadable > 0 {
            ui.weak("Some subfolders couldn't be read.");
        }

        let filter = self.filter.to_lowercase();
        let shown: Vec<&ProjectFile> = listing
            .files
            .iter()
            .filter(|file| file.name.to_lowercase().contains(&filter))
            .collect();
        let open_path = self.open.path();
        let mut clicked = None;
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                if shown.is_empty() {
                    ui.weak(if listing.files.is_empty() {
                        "No files yet"
                    } else {
                        "No file matches"
                    });
                }
                for group in shown.chunk_by(|a, b| a.kind == b.kind) {
                    egui::CollapsingHeader::new(format!(
                        "{} ({})",
                        group[0].kind.title(),
                        group.len()
                    ))
                    .id_salt(group[0].kind.title())
                    .default_open(group.len() <= 40)
                    .show(ui, |ui| {
                        for file in group {
                            let selected = open_path == Some(file.path.as_path());
                            let row = ui.selectable_label(selected, &file.name);
                            if row.double_clicked()
                                && !matches!(file.kind, FileKind::Note | FileKind::Image)
                                && kicad::Kind::of(&file.path).is_none()
                            {
                                open_externally(&file.path, events);
                            } else if row.clicked() && !selected {
                                clicked = Some((*file).clone());
                            }
                        }
                    });
                }
            });
        if let Some(file) = clicked {
            match OpenItem::for_file(file, ui.ctx(), &self.project.folder) {
                Ok(item) => self.set_open(ui.ctx(), item),
                Err(error) => events.push(Event::Notice(Notice::Problem(error))),
            }
        }
    }
}

impl OpenItem {
    fn for_file(file: ProjectFile, ctx: &egui::Context, folder: &Path) -> Result<Self, String> {
        if kicad::Kind::of(&file.path).is_some() {
            return Ok(Self::Kicad(Box::new(Viewer::open(ctx, &file.path, folder))));
        }
        let cannot_read = |e: std::io::Error| format!("Can't read {}: {e}", file.name);
        Ok(match file.kind {
            FileKind::Note => {
                let note = Note::open(&file.path).map_err(cannot_read)?;
                Self::Note(NoteEditor::new(note, NoteMode::Preview))
            }
            FileKind::Image => {
                let bytes = std::fs::read(&file.path).map_err(cannot_read)?;
                Self::Image(ImageView {
                    uri: format!("bytes://{}", file.path.display()),
                    bytes: bytes.into(),
                    file,
                    zoom: None,
                })
            }
            _ => Self::File(file),
        })
    }

    fn path(&self) -> Option<&Path> {
        match self {
            Self::Calculations => None,
            Self::Note(editor) => Some(editor.note.path()),
            Self::Image(view) => Some(&view.file.path),
            Self::Kicad(viewer) => Some(viewer.path()),
            Self::File(file) => Some(&file.path),
        }
    }
}

impl NoteEditor {
    fn new(note: Note, mode: NoteMode) -> Self {
        Self {
            note,
            mode,
            last_edit: 0.0,
            trouble: None,
        }
    }

    /// Returns whether the note is safely on disk.
    fn save(&mut self) -> bool {
        self.trouble = match self.note.save() {
            Ok(SaveOutcome::Saved) => None,
            Ok(SaveOutcome::ChangedOnDisk) => Some(NoteTrouble::ChangedOnDisk),
            Err(error) => Some(NoteTrouble::Failed(error.to_string())),
        };
        self.trouble.is_none()
    }

    fn show(&mut self, ui: &mut egui::Ui, folder: &Path, markdown: &mut CommonMarkCache) {
        let name = self.note.path().strip_prefix(folder);
        let name = name.unwrap_or(self.note.path()).display().to_string();
        ui.horizontal(|ui| {
            ui.label(RichText::new(name).strong());
            ui.selectable_value(&mut self.mode, NoteMode::Edit, "Edit");
            ui.selectable_value(&mut self.mode, NoteMode::Split, "Both");
            ui.selectable_value(&mut self.mode, NoteMode::Preview, "Preview");
            ui.weak(if self.note.is_changed() {
                "Not saved yet"
            } else {
                "Saved"
            });
        });
        self.show_trouble(ui);
        ui.separator();

        let changed = match self.mode {
            NoteMode::Edit => self.show_editor(ui),
            NoteMode::Preview => self.show_preview(ui, markdown),
            NoteMode::Split => ui.columns(2, |columns| {
                let edited = self.show_editor(&mut columns[0]);
                let ticked = self.show_preview(&mut columns[1], markdown);
                edited || ticked
            }),
        };

        let now = ui.input(|i| i.time);
        if changed {
            self.last_edit = now;
        }
        if self.note.is_changed() && self.trouble.is_none() {
            let remaining = self.last_edit + AUTOSAVE_DELAY - now;
            if remaining <= 0.0 {
                self.save();
            } else {
                ui.ctx()
                    .request_repaint_after(Duration::from_secs_f64(remaining));
            }
        }
    }

    fn show_trouble(&mut self, ui: &mut egui::Ui) {
        let message = match &self.trouble {
            None => return,
            Some(NoteTrouble::ChangedOnDisk) => {
                "Another program changed or deleted this file. Which version do you want?"
                    .to_owned()
            }
            Some(NoteTrouble::Failed(error)) => format!("Can't save this note: {error}"),
        };
        ui.colored_label(ui.visuals().error_fg_color, message);
        ui.horizontal(|ui| {
            if matches!(self.trouble, Some(NoteTrouble::ChangedOnDisk)) {
                let result = if ui.button("Keep what's here").clicked() {
                    self.note.overwrite()
                } else if ui.button("Load the file from disk").clicked() {
                    self.note.reload()
                } else {
                    return;
                };
                self.trouble = result.err().map(|e| NoteTrouble::Failed(e.to_string()));
            } else if ui.button("Try again").clicked() {
                self.save();
            }
        });
    }

    fn show_editor(&mut self, ui: &mut egui::Ui) -> bool {
        egui::ScrollArea::vertical()
            .id_salt("note-editor")
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.add_sized(
                    ui.available_size(),
                    egui::TextEdit::multiline(&mut self.note.text)
                        .code_editor()
                        .desired_width(f32::INFINITY),
                )
                .changed()
            })
            .inner
    }

    /// Returns whether a checkbox in the note was ticked.
    fn show_preview(&mut self, ui: &mut egui::Ui, markdown: &mut CommonMarkCache) -> bool {
        egui::ScrollArea::vertical()
            .id_salt("note-preview")
            .auto_shrink(false)
            .show(ui, |ui| {
                CommonMarkViewer::new()
                    .show_mut(ui, markdown, &mut self.note.text)
                    .response
                    .changed()
            })
            .inner
    }
}

impl ImageView {
    fn show(&mut self, ui: &mut egui::Ui, events: &mut Vec<Event>) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(&self.file.name).strong());
            if ui.selectable_label(self.zoom.is_none(), "Fit").clicked() {
                self.zoom = None;
            }
            for (label, zoom) in [("100%", 1.0), ("200%", 2.0), ("400%", 4.0)] {
                if ui
                    .selectable_label(self.zoom == Some(zoom), label)
                    .clicked()
                {
                    self.zoom = Some(zoom);
                }
            }
            if ui.button("Open in its own app").clicked() {
                open_externally(&self.file.path, events);
            }
        });
        ui.separator();
        let image = egui::Image::from_bytes(self.uri.clone(), self.bytes.clone())
            .show_loading_spinner(true);
        egui::ScrollArea::both()
            .auto_shrink(false)
            .show(ui, |ui| match self.zoom {
                None => ui.add(image.max_size(ui.available_size())),
                Some(zoom) => ui.add(image.fit_to_original_size(zoom)),
            });
    }
}

fn show_calculations(
    ui: &mut egui::Ui,
    calculations: &[Calculation],
    dialog: &mut Option<Dialog>,
    events: &mut Vec<Event>,
) {
    ui.heading("Saved calculations");
    if calculations.is_empty() {
        ui.label("Results you save from a calculator appear here.");
        return;
    }
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            for calculation in calculations {
                ui.push_id(calculation.id, |ui| {
                    ui.group(|ui| {
                        ui.set_width(ui.available_width());
                        show_calculation(ui, calculation, dialog, events);
                    });
                });
            }
        });
}

fn show_calculation(
    ui: &mut egui::Ui,
    calculation: &Calculation,
    dialog: &mut Option<Dialog>,
    events: &mut Vec<Event>,
) {
    let calculator = crate::calculators::find(&calculation.calculator);
    ui.horizontal(|ui| {
        ui.label(RichText::new(&calculation.title).strong());
        let open = egui::Button::new("Open");
        if ui.add_enabled(calculator.is_some(), open).clicked() {
            events.push(Event::OpenCalculation(calculation.clone()));
        }
        if ui.button("Delete…").clicked() {
            *dialog = Some(Dialog::DeleteCalculation(calculation.clone()));
        }
    });
    ui.weak(format!(
        "{}, {}",
        calculator.map_or("Unknown calculator", |c| c.name),
        calculation.saved_at
    ));
    egui::Grid::new("results")
        .num_columns(2)
        .spacing([24.0, 4.0])
        .show(ui, |ui| {
            for line in &calculation.results {
                ui.label(&line.label);
                ui.strong(&line.value);
                ui.end_row();
            }
        });
}

/// Shows both buttons. Escape cancels too, which the dialog itself handles.
fn confirm_or_cancel(ui: &mut egui::Ui, confirm: &str) -> Option<bool> {
    let mut answer = None;
    ui.horizontal(|ui| {
        if ui.button(confirm).clicked() {
            answer = Some(true);
        }
        if ui.button("Cancel").clicked() {
            answer = Some(false);
        }
    });
    answer
}

fn pick_folder(ctx: &egui::Context, start: &str) -> Receiver<Option<PathBuf>> {
    let (sender, receiver) = mpsc::channel();
    let ctx = ctx.clone();
    let start = expand_home(start.trim());
    // The system dialog blocks until it is closed, so it can't run on the UI thread.
    thread::spawn(move || {
        let mut dialog = rfd::FileDialog::new().set_title("Choose the project folder");
        if start.is_dir() {
            dialog = dialog.set_directory(start);
        }
        // The project dialog may have been closed in the meantime.
        if sender.send(dialog.pick_folder()).is_ok() {
            ctx.request_repaint();
        }
    });
    receiver
}

fn expand_home(path: &str) -> PathBuf {
    let home = directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_owned());
    match (path, path.strip_prefix("~/"), home) {
        ("~", _, Some(home)) => home,
        (_, Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(path),
    }
}

fn open_externally(path: &Path, events: &mut Vec<Event>) {
    if let Err(error) = open::that_detached(path) {
        events.push(Event::Notice(Notice::Problem(format!(
            "Can't open {}: {error}",
            path.display()
        ))));
    }
}
