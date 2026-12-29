//! The part lookup page.

use eframe::egui::{self, RichText};

use super::changes::{ChangeError, Changes};
use super::form::{Action, Form};
use super::{Datasheet, Origin, Part, PinSource, all, drawing, find, search};
use crate::inventory::ui::show_level;
use crate::inventory::{Entry, Stock};

pub struct PartsPage {
    changes: Changes,
    query: String,
    /// `None` only if the list is empty.
    selected: Option<&'static Part>,
    form: Option<Form>,
    problem: Option<String>,
}

/// A click that changes the list of parts.
enum Command {
    Save,
    Delete(&'static Part),
    Restore(&'static Part),
    Undo,
}

impl PartsPage {
    pub fn new(changes: Changes) -> Self {
        Self {
            changes,
            query: String::new(),
            selected: all().first().copied(),
            form: None,
            problem: None,
        }
    }

    /// Shows a part, unless a form is open with something in it that would be lost.
    pub fn open(&mut self, part: &'static Part) {
        self.query.clear();
        self.selected = Some(part);
        if let Some(form) = &mut self.form {
            if form.is_changed() {
                form.problem = Some(format!("Save or cancel this to see {}", part.name));
            } else {
                self.form = None;
            }
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, stock: &mut Stock) {
        let mut command = None;
        egui::Panel::left("part-list")
            .default_size(300.0)
            .show(ui, |ui| {
                // Choosing another part would throw away what is in the form.
                ui.add_enabled_ui(self.form.is_none(), |ui| {
                    self.show_search(ui, stock, &mut command);
                });
            });
        egui::CentralPanel::default().show(ui, |ui| {
            let id = match (&self.form, self.selected) {
                (Some(_), _) => "part-form",
                (None, Some(part)) => &part.name,
                (None, None) => return,
            };
            egui::ScrollArea::vertical()
                .id_salt(id)
                .auto_shrink(false)
                .show(ui, |ui| {
                    if let Some(form) = &mut self.form {
                        match form.show(ui, &stock.categories()) {
                            Some(Action::Save) => command = Some(Command::Save),
                            Some(Action::Cancel) => self.form = None,
                            None => {}
                        }
                    } else if let Some(part) = self.selected {
                        self.show_heading(ui, part, &mut command);
                        ui.add_space(8.0);
                        self.show_stock(ui, stock, part);
                        show_part(ui, part);
                    }
                });
        });
        if let Some(command) = command {
            self.run(command);
            stock.refresh();
        }
    }

    fn run(&mut self, command: Command) {
        self.problem = None;
        let result = match command {
            Command::Save => return self.save(),
            Command::Delete(part) => self.changes.delete(part).map(|()| None),
            Command::Restore(original) => self.changes.restore(original).map(|()| Some(original)),
            Command::Undo => self.changes.undo(),
        };
        match result {
            Ok(shown) => self.select(shown),
            Err(error) => self.problem = Some(error.to_string()),
        }
    }

    fn save(&mut self) {
        let Some(form) = &mut self.form else {
            return;
        };
        let saved = form.read().and_then(|part| {
            let saved = self.changes.save(form.original, &part);
            saved.map_err(|error: ChangeError| error.to_string())
        });
        match saved {
            Ok(part) => {
                self.form = None;
                self.select(Some(part));
            }
            Err(problem) => form.problem = Some(problem),
        }
    }

    /// Shows `part` after a change, or else something that is still in the list.
    fn select(&mut self, part: Option<&'static Part>) {
        let found = search(&self.query);
        let is_found = |part: &&'static Part| found.iter().any(|f| std::ptr::eq(*f, *part));
        if part.is_some_and(|part| !is_found(&part)) {
            // The search would hide it.
            self.query.clear();
        }
        self.selected = part
            .or_else(|| self.selected.filter(|part| is_found(part)))
            .or_else(|| found.first().copied())
            .or_else(|| all().first().copied());
    }

    fn show_heading(
        &mut self,
        ui: &mut egui::Ui,
        part: &'static Part,
        command: &mut Option<Command>,
    ) {
        ui.horizontal_wrapped(|ui| {
            ui.heading(&part.name);
            ui.add_space(12.0);
            if ui.button("Edit").clicked() {
                self.form = Some(Form::edit(part));
            }
            if ui.button("Delete").clicked() {
                *command = Some(Command::Delete(part));
            }
            if let Some(original) = self.changes.original(part)
                && ui
                    .button("Restore original")
                    .on_hover_text("Goes back to the entry that came with the app")
                    .clicked()
            {
                *command = Some(Command::Restore(original));
            }
        });
        ui.label(&part.kind);
        match part.origin {
            Origin::BuiltIn => {}
            Origin::Changed => drop(ui.weak("You changed this entry.")),
            Origin::Own => drop(ui.weak("You added this entry.")),
        }
    }

    /// The versions in your parts, and the one searched for or else all that are on this page.
    fn show_stock(&self, ui: &mut egui::Ui, stock: &mut Stock, selected: &'static Part) {
        let mut entries = stock.versions(selected);
        let is_searched = find(&self.query).is_some_and(|part| std::ptr::eq(part, selected));
        let numbers = if is_searched {
            vec![self.query.trim()]
        } else {
            selected.main_numbers()
        };
        for entry in numbers.into_iter().filter_map(Entry::read) {
            if !entries.contains(&entry) {
                entries.push(entry);
            }
        }
        for entry in &entries {
            show_level(ui, stock, entry);
        }
        ui.add_space(8.0);
    }

    fn show_search(&mut self, ui: &mut egui::Ui, stock: &Stock, command: &mut Option<Command>) {
        ui.add_space(8.0);
        let label = ui.label("Part number or type");
        let edit = ui
            .add(
                egui::TextEdit::singleline(&mut self.query)
                    .hint_text("2N3904, dual op-amp, …")
                    .desired_width(f32::INFINITY),
            )
            .labelled_by(label.id);
        let found = search(&self.query);
        // Typing a number should be enough to see the part.
        if edit.changed()
            && !self.query.trim().is_empty()
            && let Some(best) = found.first()
        {
            self.selected = Some(best);
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Add a part…").clicked() {
                // A number that was found belongs to a part that is already there.
                let number = if found.is_empty() { &self.query } else { "" };
                self.form = Some(Form::add(number, stock));
            }
            if let Some(change) = self.changes.last_change() {
                ui.label(change);
                if ui.button("Undo").clicked() {
                    *command = Some(Command::Undo);
                }
            }
        });
        if let Some(problem) = &self.problem {
            ui.colored_label(ui.visuals().error_fg_color, problem);
        }
        ui.add_space(4.0);
        if found.is_empty() {
            self.show_nothing_found(ui);
        }
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                self.show_list(ui, &found);
                self.show_deleted(ui, command);
            });
    }

    /// Built-in parts are only hidden, so there is always a way back.
    fn show_deleted(&self, ui: &mut egui::Ui, command: &mut Option<Command>) {
        let mut deleted = self.changes.deleted();
        deleted.retain(|part| part.fits(&self.query));
        if deleted.is_empty() {
            return;
        }
        ui.add_space(8.0);
        ui.weak("Deleted");
        for part in deleted {
            ui.horizontal(|ui| {
                ui.weak(&part.name);
                let restore = ui.small_button("Restore");
                restore.widget_info(|| {
                    let label = format!("Restore {}", part.name);
                    egui::WidgetInfo::labeled(egui::Role::Button, true, label)
                });
                if restore.clicked() {
                    *command = Some(Command::Restore(part));
                }
            });
        }
    }

    fn show_list(&mut self, ui: &mut egui::Ui, found: &[&'static Part]) {
        let is_search = !self.query.trim().is_empty();
        let mut group = "";
        for part in found {
            // Search results are ordered by how well they match, which would repeat the groups.
            if !is_search && part.group != group {
                group = &part.group;
                ui.add_space(8.0);
                ui.weak(group);
            }
            let selected = self
                .selected
                .is_some_and(|other| std::ptr::eq(*part, other));
            let row = ui
                .selectable_label(selected, &part.name)
                .on_hover_text(&part.kind);
            if row.clicked() {
                self.selected = Some(part);
            }
        }
    }

    fn show_nothing_found(&self, ui: &mut egui::Ui) {
        let wanted = self.query.trim();
        ui.label(format!("“{wanted}” isn't in the list."));
        let plain: String = wanted
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '+' })
            .collect();
        ui.hyperlink_to(
            "Search the web for its datasheet",
            format!("https://duckduckgo.com/?q={plain}+datasheet"),
        );
    }
}

fn show_part(ui: &mut egui::Ui, part: &Part) {
    if let Some(package) = part.conflicting_package() {
        let warning = format!(
            "The {} pin order isn't the same for every version below. Match the full part number and the maker.",
            package.name()
        );
        ui.colored_label(ui.visuals().warn_fg_color, warning);
    }
    for note in &part.notes {
        ui.colored_label(ui.visuals().warn_fg_color, note);
    }
    for (index, sheet) in part.datasheets.iter().enumerate() {
        ui.add_space(12.0);
        ui.separator();
        ui.push_id(index, |ui| show_datasheet(ui, sheet));
    }
    ui.add_space(12.0);
    ui.separator();
    ui.weak("Other makers may order the pins differently. Check the datasheet for the part in your hand before you apply power.");
}

fn show_datasheet(ui: &mut egui::Ui, sheet: &Datasheet) {
    ui.horizontal_wrapped(|ui| {
        let title = sheet.title();
        if !title.is_empty() {
            ui.label(RichText::new(title).strong().size(17.0));
        }
        let document = match sheet.document.as_str() {
            "" if sheet.url.is_empty() => return,
            "" => "Datasheet".to_owned(),
            document => format!("Datasheet: {document}"),
        };
        if sheet.url.is_empty() {
            ui.label(document);
        } else {
            ui.hyperlink_to(document, &sheet.url)
                .on_hover_text(&sheet.url);
        }
    });
    ui.add_space(4.0);
    for pinout in &sheet.pinouts {
        ui.label(RichText::new(pinout.package.name()).strong());
        ui.weak(pinout.package.view());
        ui.add_space(4.0);
        drawing::draw(ui, pinout);
        if pinout.source == PinSource::Kicad {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Pin order from KiCad's symbol library. Compare it with the drawing in the datasheet.",
            );
        }
        ui.add_space(12.0);
    }
    if !sheet.values.is_empty() {
        egui::Grid::new("values")
            .num_columns(2)
            .spacing([24.0, 4.0])
            .striped(true)
            .show(ui, |ui| {
                for (name, value) in &sheet.values {
                    ui.label(name);
                    ui.label(RichText::new(value).strong());
                    ui.end_row();
                }
            });
    }
}
