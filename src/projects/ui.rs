//! The projects page: the project list, its files, notes and saved calculations.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use eframe::egui::{self, RichText};

use super::autosave::Autosave;
use super::files::{self, FileKind, Listing, ProjectFile};
use super::image_view::{ImageAction, ImageView};
use super::note_editor::{NoteEditor, NoteMode, Preview};
use super::notes;
use super::pdf::{self, PdfView};
use super::search::excerpt::Excerpt;
use super::search::ui::{self as search_ui, Chosen};
use super::search::{Searcher, SectionKind, column_at};
use super::store::{Calculation, Project, Store};
use super::table_editor::TableEditor;
use super::text_file::TextFile;
use super::zoom::Zoom;
use crate::inventory::Stock;
use crate::kicad::ui::Viewer;
use crate::kicad::{self, launch};
use crate::notice::Notice;
use crate::simulation::saved::Saved;
use crate::updates::system::ThisComputer;

/// Which file to go to from the open one.
#[derive(Clone, Copy)]
enum Step {
    Previous,
    Next,
}

/// Requests that involve the rest of the app.
pub enum Event {
    Notice(Notice),
    /// Another project is now in front.
    ProjectOpened(i64),
    OpenCalculation(Calculation),
    CalculationDeleted,
}

pub struct ProjectsPage {
    projects: Vec<Project>,
    current: Option<Workspace>,
    dialog: Option<Dialog>,
    preview: Preview,
    had_focus: bool,
    zooms: Zooms,
}

/// How large files are shown, kept from one to the next.
struct Zooms {
    image: Zoom,
    pdf: Zoom,
}

/// The project in front.
struct Workspace {
    project: Project,
    calculations: Vec<Calculation>,
    listing: Option<Result<Listing, String>>,
    scan: Option<Receiver<Result<Listing, String>>>,
    /// Finds files by name, and text in them.
    find: String,
    searcher: Searcher,
    /// The search result that is open.
    chosen: Option<Chosen>,
    open: OpenItem,
    /// Whether the open file had edits that weren't saved yet.
    was_edited: bool,
    simulations: Saved,
    /// Brings the open file into view in the list, after moving with the keyboard.
    reveal_open: bool,
}

enum OpenItem {
    Calculations,
    Note(NoteEditor),
    Table(TableEditor),
    Image(ImageView),
    Pdf(Box<PdfView>),
    Kicad(Box<Viewer>),
    /// The text around a search result in a file the app can't show.
    Excerpt(Excerpt),
    File(ProjectFile),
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
            current: None,
            dialog: None,
            preview: Preview::default(),
            had_focus: true,
            zooms: Zooms {
                image: Zoom::Fit,
                pdf: Zoom::Width,
            },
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

    /// Saves the open file. Returns `false` if it needs the user's decision first.
    pub fn flush(&mut self) -> bool {
        self.current.as_mut().is_none_or(Workspace::flush)
    }

    pub fn show(&mut self, ui: &mut egui::Ui, store: &Store, stock: &mut Stock) -> Vec<Event> {
        let mut events = Vec::new();
        self.refresh_on_focus(ui.ctx());

        egui::Panel::left("project-list")
            .default_size(200.0)
            .show(ui, |ui| self.show_projects(ui, store, &mut events));

        if let Some(workspace) = &mut self.current {
            workspace.receive_scan();
            if self.dialog.is_none() {
                workspace.handle_arrow_keys(ui.ctx(), &mut events);
                workspace.handle_find_key(ui.ctx());
            }
            workspace.update_search(ui.ctx());
            workspace.show(
                ui,
                &mut self.dialog,
                &mut self.preview,
                &mut self.zooms,
                stock,
                &mut events,
            );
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
            match &mut workspace.open {
                OpenItem::Note(editor) => {
                    editor.document.refresh();
                    self.preview.refresh_images(ctx);
                }
                OpenItem::Table(editor) => editor.refresh(),
                OpenItem::Pdf(view) => view.refresh(ctx),
                _ => {}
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
        // A file with a conflict stays in front until the user settles it.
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
                    simulations: store.simulations(),
                    calculations,
                    listing: None,
                    scan: None,
                    find: String::new(),
                    searcher: Searcher::default(),
                    chosen: None,
                    open: OpenItem::Calculations,
                    was_edited: false,
                    reveal_open: false,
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
            Some(true) => match notes::create(&workspace.project.folder, title) {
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
            self.searcher.refresh();
        }
    }

    fn flush(&mut self) -> bool {
        self.open.document().is_none_or(Autosave::save)
    }

    /// Replaces what is open, unless the open file can't be saved.
    fn set_open(&mut self, ctx: &egui::Context, item: OpenItem) {
        if !self.flush() {
            return;
        }
        if let OpenItem::Image(view) = &self.open {
            view.close(ctx);
        }
        self.open = item;
        self.chosen = None;
        self.was_edited = false;
    }

    fn update_search(&mut self, ctx: &egui::Context) {
        // The text of the open file can be found as soon as it is saved.
        let document = self.open.document();
        let is_edited = document.is_some_and(|document| document.file.is_changed());
        if self.was_edited && !is_edited {
            self.searcher.refresh();
        }
        self.was_edited = is_edited;

        let was_active = self.searcher.is_active();
        let listing = self.listing.as_ref().and_then(|l| l.as_ref().ok());
        let files = listing.map(|listing| listing.files.as_slice());
        self.searcher.update(ctx, &self.find, files);
        if was_active && !self.searcher.is_active() {
            self.chosen = None;
            match &mut self.open {
                OpenItem::Note(editor) => editor.clear_highlight(),
                OpenItem::Table(editor) => editor.clear_highlight(),
                OpenItem::Pdf(view) => view.clear_highlight(),
                _ => {}
            }
        }
    }

    /// Opens a file at a search result.
    fn open_found(&mut self, ctx: &egui::Context, chosen: Chosen, events: &mut Vec<Event>) {
        // First, because the result can be in the file that is being edited.
        if !self.flush() {
            return;
        }
        let Some(search) = self.searcher.results() else {
            return;
        };
        let Some((file, found)) = chosen.find(search) else {
            return;
        };
        let (query, section) = (search.query.clone(), file.section(found));
        let is_open = self.open.path() == Some(file.file.path.as_path());
        // What is open already keeps its zoom and settings.
        let mut item = if is_open && !matches!(self.open, OpenItem::Excerpt(_) | OpenItem::File(_))
        {
            None
        } else {
            let (item, problem) = OpenItem::for_file(
                file.file.clone(),
                ctx,
                &self.project.folder,
                &self.simulations,
            );
            if let Some(problem) = problem {
                events.push(Event::Notice(Notice::Problem(problem)));
            }
            Some(item)
        };
        match (item.as_mut().unwrap_or(&mut self.open), &section.kind) {
            (OpenItem::Note(editor), _) => editor.look_at(query, found.range.start),
            (OpenItem::Table(editor), SectionKind::Row { row, cells }) => {
                editor.look_at(*row, column_at(cells, &found.range));
            }
            (OpenItem::Kicad(viewer), SectionKind::Drawing(place)) => {
                viewer.look_at(place.clone());
            }
            (OpenItem::Pdf(view), SectionKind::Page(page)) => {
                view.look_at(query, *page, found.range.start);
            }
            (item, _) => *item = OpenItem::Excerpt(Excerpt::new(query, file, found)),
        }
        if let Some(item) = item {
            self.set_open(ctx, item);
        }
        self.chosen = Some(chosen);
    }

    /// Ctrl+F goes to the box for finding files and text.
    fn handle_find_key(&self, ctx: &egui::Context) {
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
            let id = find_box();
            ctx.memory_mut(|memory| memory.request_focus(id));
            // What is typed next replaces the last search.
            let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
            let all = egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(self.find.chars().count()),
            );
            state.cursor.set_char_range(Some(all));
            state.store(ctx, id);
        }
    }

    fn open_file(&mut self, ctx: &egui::Context, file: ProjectFile, events: &mut Vec<Event>) {
        let (item, problem) =
            OpenItem::for_file(file, ctx, &self.project.folder, &self.simulations);
        if let Some(problem) = problem {
            events.push(Event::Notice(Notice::Problem(problem)));
        }
        self.set_open(ctx, item);
    }

    /// Up and down go through the file list, left and right through the images
    /// or the pages of a PDF.
    fn handle_arrow_keys(&mut self, ctx: &egui::Context, events: &mut Vec<Event>) {
        if ctx.text_edit_focused() || egui::Popup::is_any_open(ctx) {
            return;
        }
        if let OpenItem::Pdf(view) = &mut self.open {
            view.handle_keys(ctx);
        }
        let pressed = |key| ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key));
        let step = if pressed(egui::Key::ArrowDown) {
            Some((Step::Next, None))
        } else if pressed(egui::Key::ArrowUp) {
            Some((Step::Previous, None))
        } else if !matches!(self.open, OpenItem::Image(_)) {
            None
        } else if pressed(egui::Key::ArrowRight) {
            Some((Step::Next, Some(FileKind::Image)))
        } else if pressed(egui::Key::ArrowLeft) {
            Some((Step::Previous, Some(FileKind::Image)))
        } else {
            None
        };
        if let Some((step, kind)) = step {
            // Otherwise the arrows would also move between the buttons.
            ctx.memory_mut(|memory| {
                if let Some(id) = memory.focused() {
                    memory.surrender_focus(id);
                }
            });
            self.step(ctx, step, kind, events);
        }
    }

    /// Opens the next or previous listed file, only of one `kind` if given.
    /// After the files come the places where the text was found.
    fn step(
        &mut self,
        ctx: &egui::Context,
        step: Step,
        kind: Option<FileKind>,
        events: &mut Vec<Event>,
    ) {
        let files: Vec<&ProjectFile> = self
            .listed_files()
            .into_iter()
            .filter(|file| kind.is_none_or(|kind| file.kind == kind))
            .collect();
        let found: Vec<Chosen> = match self.searcher.results() {
            Some(search) if kind.is_none() => search_ui::all(search).collect(),
            _ => vec![],
        };
        let open = self.open.path();
        let current = match &self.chosen {
            Some(chosen) => found
                .iter()
                .position(|other| other == chosen)
                .map(|index| files.len() + index),
            None => files.iter().position(|file| Some(&*file.path) == open),
        };
        let target = match (step, current) {
            (Step::Next, Some(index)) => Some(index + 1),
            (Step::Previous, Some(index)) => index.checked_sub(1),
            // Nothing in the list is open yet, so start at the top.
            (_, None) => Some(0),
        };
        let Some(target) = target else {
            return;
        };
        if let Some(file) = files.get(target).map(|file| (*file).clone()) {
            self.open_file(ctx, file, events);
        } else if let Some(chosen) = found.get(target - files.len()) {
            self.open_found(ctx, chosen.clone(), events);
        } else {
            return;
        }
        self.reveal_open = true;
    }

    /// The files with a name that matches the search, in the order they are shown.
    fn listed_files(&self) -> Vec<&ProjectFile> {
        let Some(Ok(listing)) = &self.listing else {
            return Vec::new();
        };
        let filter = self.find.trim().to_lowercase();
        listing
            .files
            .iter()
            .filter(|file| file.name.to_lowercase().contains(&filter))
            .collect()
    }

    fn show(
        &mut self,
        ui: &mut egui::Ui,
        dialog: &mut Option<Dialog>,
        preview: &mut Preview,
        zooms: &mut Zooms,
        stock: &mut Stock,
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
        let name = self
            .open
            .path()
            .map(|path| path.strip_prefix(&self.project.folder).unwrap_or(path))
            .map_or_else(String::new, |path| path.display().to_string());
        let mut image_action = None;
        egui::CentralPanel::default().show(ui, |ui| match &mut self.open {
            OpenItem::Calculations => {
                show_calculations(ui, &self.calculations, dialog, events);
            }
            OpenItem::Note(editor) => {
                editor.show(ui, &name, &self.project.folder, preview);
            }
            OpenItem::Table(editor) => editor.show(ui, &name),
            OpenItem::Image(view) => image_action = view.show(ui, &name, &mut zooms.image),
            OpenItem::Kicad(viewer) => {
                if viewer.show(ui, &name, stock) {
                    open_externally(viewer.root(), events);
                }
            }
            OpenItem::Excerpt(excerpt) => {
                if excerpt.show(ui) {
                    open_externally(&excerpt.file.path, events);
                }
            }
            OpenItem::Pdf(view) => {
                if let Some(page) = view.show(ui, &name, &mut zooms.pdf) {
                    open_page_externally(view.path(), page, events);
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
        let images = Some(FileKind::Image);
        match image_action {
            None => {}
            Some(ImageAction::Previous) => self.step(ui.ctx(), Step::Previous, images, events),
            Some(ImageAction::Next) => self.step(ui.ctx(), Step::Next, images, events),
            Some(ImageAction::OpenExternally) => {
                if let Some(path) = self.open.path() {
                    open_externally(path, events);
                }
            }
        }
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
        ui.horizontal(|ui| {
            let can_clear = !self.find.is_empty();
            let room = if can_clear { 70.0 } else { 0.0 };
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.find)
                    .id(find_box())
                    .hint_text("Find files and text")
                    .desired_width(ui.available_width() - room),
            );
            let clear = can_clear && ui.button("Clear").clicked();
            let escape = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape));
            if clear || escape {
                self.find.clear();
            }
        });
        if listing.truncated {
            ui.weak("This folder is very large or deep, so some files aren't shown.");
        }
        if listing.unreadable > 0 {
            ui.weak("Some subfolders couldn't be read.");
        }

        let no_files = listing.files.is_empty();
        let shown = self.listed_files();
        let open_path = self.open.path();
        let is_open =
            |file: &ProjectFile| self.chosen.is_none() && open_path == Some(file.path.as_path());
        let results = self.searcher.results();
        let mut clicked = None;
        let mut clicked_text = None;
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                if shown.is_empty() {
                    ui.weak(if no_files {
                        "No files yet"
                    } else {
                        "No file has this name"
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
                    .open((self.reveal_open && group.iter().any(|f| is_open(f))).then_some(true))
                    .show(ui, |ui| {
                        for file in group {
                            let selected = is_open(file);
                            let row = ui.selectable_label(selected, &file.name);
                            if selected && self.reveal_open {
                                row.scroll_to_me(None);
                            }
                            if row.double_clicked()
                                && !file.kind.opens_in_app()
                                && kicad::Kind::of(&file.path).is_none()
                                && !pdf::is_pdf(&file.path)
                            {
                                open_externally(&file.path, events);
                            } else if row.clicked() && !selected {
                                clicked = Some((*file).clone());
                            }
                        }
                    });
                }
                if let Some(search) = results {
                    ui.separator();
                    let chosen = self.chosen.as_ref();
                    clicked_text = search_ui::show(ui, search, chosen, self.reveal_open);
                }
            });
        self.reveal_open = false;
        if let Some(file) = clicked {
            self.open_file(ui.ctx(), file, events);
        } else if let Some(chosen) = clicked_text {
            self.open_found(ui.ctx(), chosen, events);
        }
    }
}

impl OpenItem {
    /// Opens a file in the app if it can be, and says why if it should have been.
    fn for_file(
        file: ProjectFile,
        ctx: &egui::Context,
        folder: &Path,
        simulations: &Saved,
    ) -> (Self, Option<String>) {
        if kicad::Kind::of(&file.path).is_some() {
            let viewer = Viewer::open(ctx, &file.path, folder, simulations.clone());
            return (Self::Kicad(Box::new(viewer)), None);
        }
        if pdf::is_pdf(&file.path) {
            return (Self::Pdf(Box::new(PdfView::new(ctx, file))), None);
        }
        let opened = match file.kind {
            FileKind::Note => TextFile::open(&file.path)
                .map(|text| Self::Note(NoteEditor::new(text, NoteMode::Preview))),
            FileKind::Table => {
                TextFile::open(&file.path).map(|text| Self::Table(TableEditor::new(text)))
            }
            FileKind::Image => ImageView::open(&file.path).map(Self::Image),
            _ => return (Self::File(file), None),
        };
        opened.map_or_else(
            |error| {
                let problem = format!("Can't read {}: {error}", file.name);
                (Self::File(file), Some(problem))
            },
            |item| (item, None),
        )
    }

    /// The file being edited, if this is one.
    fn document(&mut self) -> Option<&mut Autosave> {
        match self {
            Self::Note(editor) => Some(&mut editor.document),
            Self::Table(editor) => Some(&mut editor.document),
            Self::Calculations
            | Self::Image(_)
            | Self::Pdf(_)
            | Self::Kicad(_)
            | Self::Excerpt(_)
            | Self::File(_) => None,
        }
    }

    fn path(&self) -> Option<&Path> {
        match self {
            Self::Calculations => None,
            Self::Note(editor) => Some(editor.document.file.path()),
            Self::Table(editor) => Some(editor.document.file.path()),
            Self::Image(view) => Some(view.path()),
            Self::Pdf(view) => Some(view.path()),
            Self::Kicad(viewer) => Some(viewer.path()),
            Self::Excerpt(excerpt) => Some(&excerpt.file.path),
            Self::File(file) => Some(&file.path),
        }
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

/// The box for finding files and text, so that a key can go to it.
fn find_box() -> egui::Id {
    egui::Id::unique("project-find")
}

fn open_page_externally(path: &Path, page: usize, events: &mut Vec<Event>) {
    match pdf::external::open_at(path, page, &ThisComputer) {
        Ok(true) => {}
        Ok(false) => {
            open_externally(path, events);
            if page > 1 {
                events.push(Event::Notice(Notice::Done(format!(
                    "Your PDF app can't be sent to a page. You were on page {page}."
                ))));
            }
        }
        Err(error) => {
            let problem = format!("Can't open {}: {error}", path.display());
            events.push(Event::Notice(Notice::Problem(problem)));
        }
    }
}

fn open_externally(path: &Path, events: &mut Vec<Event>) {
    let opened = match launch::program_for(path) {
        Some(program) => launch::open(program, path, &ThisComputer),
        None => open::that_detached(path)
            .map_err(|error| format!("Can't open {}: {error}", path.display())),
    };
    if let Err(problem) = opened {
        events.push(Event::Notice(Notice::Problem(problem)));
    }
}
