//! Editing a CSV file in a grid.

use eframe::egui::{self, Id, Key, RichText};
use egui_extras::{Column, TableBuilder};

use super::autosave::Autosave;
use super::table::{Table, column_letter};
use super::text_file::TextFile;

const ROW_HEIGHT: f32 = 24.0;
const MAX_UNDO: usize = 100;

pub struct TableEditor {
    pub document: Autosave,
    table: Table,
    /// Saving will also tidy the file, because its layout can't be kept exactly.
    will_tidy: bool,
    undo: Vec<Table>,
    /// The cell being typed in, so that one undo covers all of its typing.
    typing_in: Option<(usize, usize)>,
    /// The cell to move to once it is drawn.
    go_to: Option<(usize, usize)>,
    /// A search result, marked until the table changes.
    found: Option<Found>,
}

struct Found {
    cell: (usize, usize),
    scroll: bool,
}

enum Change {
    InsertRow(usize),
    DeleteRow(usize),
    InsertColumn(usize),
    DeleteColumn(usize),
}

impl TableEditor {
    pub fn new(file: TextFile) -> Self {
        let table = Table::parse(&file.text);
        Self {
            will_tidy: table.to_text() != file.text,
            table,
            document: Autosave::new(file),
            undo: Vec::new(),
            typing_in: None,
            go_to: None,
            found: None,
        }
    }

    /// Marks a cell and brings it into view.
    pub fn look_at(&mut self, row: usize, column: usize) {
        self.found = Some(Found {
            cell: (row, column),
            scroll: true,
        });
    }

    pub fn clear_highlight(&mut self) {
        self.found = None;
    }

    /// Reads the file again if there are no edits to lose.
    pub fn refresh(&mut self) {
        let before = self.document.file.text.clone();
        if self.document.refresh() && self.document.file.text != before {
            self.read_text();
        }
    }

    fn read_text(&mut self) {
        self.table = Table::parse(&self.document.file.text);
        self.will_tidy = self.table.to_text() != self.document.file.text;
        self.undo.clear();
        self.typing_in = None;
    }

    /// `name` is the file's path inside the project.
    pub fn show(&mut self, ui: &mut egui::Ui, name: &str) {
        let mut change = None;
        let mut edited = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(name).strong());
            if ui.button("Add row").clicked() {
                change = Some(Change::InsertRow(self.table.row_count()));
            }
            if ui.button("Add column").clicked() {
                change = Some(Change::InsertColumn(self.table.column_count()));
            }
            let undo = egui::Button::new("Undo");
            if ui.add_enabled(!self.undo.is_empty(), undo).clicked()
                && let Some(previous) = self.undo.pop()
            {
                self.table = previous;
                self.typing_in = None;
                edited = true;
            }
            self.document.show_status(ui);
        });
        if self.will_tidy {
            ui.weak("This file has an unusual layout. Your first edit will also tidy it.");
        }
        if self.document.show_trouble(ui) {
            self.read_text();
        }
        ui.separator();

        if self.table.row_count() == 0 {
            ui.weak("This file is empty. Add a row or a column to start.");
        } else {
            edited |= self.show_grid(ui, &mut change);
        }
        if let Some(change) = change {
            self.apply(&change);
            edited = true;
        }
        if edited {
            self.found = None;
            self.document.file.text = self.table.to_text();
        }
        self.document.tick(ui, edited);
    }

    fn apply(&mut self, change: &Change) {
        self.remember();
        self.typing_in = None;
        match *change {
            Change::InsertRow(at) => {
                self.table.insert_row(at);
                self.go_to = Some((at, 0));
            }
            Change::DeleteRow(row) => self.table.delete_row(row),
            Change::InsertColumn(at) => {
                self.table.insert_column(at);
                self.go_to = Some((0, at));
            }
            Change::DeleteColumn(column) => self.table.delete_column(column),
        }
    }

    fn remember(&mut self) {
        if self.undo.len() == MAX_UNDO {
            self.undo.remove(0);
        }
        self.undo.push(self.table.clone());
    }

    /// Returns whether a cell was changed.
    fn show_grid(&mut self, ui: &mut egui::Ui, change: &mut Option<Change>) -> bool {
        let (rows, columns) = (self.table.row_count(), self.table.column_count());
        let grid = ui.scope_id().with(self.document.file.path());
        let mut typed = None;

        egui::ScrollArea::horizontal().show(ui, |ui| {
            // The number of columns is part of the id, because their widths are remembered.
            let mut builder = TableBuilder::new(ui)
                .id_salt((grid, columns))
                .striped(true)
                .resizable(true)
                .column(Column::exact(48.0))
                .columns(Column::initial(140.0).at_least(50.0).clip(true), columns);
            let found = self.found.as_ref().filter(|found| found.scroll);
            let found = found.map(|found| found.cell);
            if let Some((row, _)) = self.go_to.or(found) {
                builder = builder.scroll_to_row(row, None);
            }
            builder
                .header(ROW_HEIGHT, |mut header| {
                    header.col(|_| {});
                    for column in 0..columns {
                        header.col(|ui| column_menu(ui, column, change));
                    }
                })
                .body(|body| {
                    body.rows(ROW_HEIGHT, rows, |mut row_ui| {
                        let row = row_ui.index();
                        row_ui.col(|ui| row_menu(ui, row, change));
                        for column in 0..columns {
                            row_ui.col(|ui| {
                                let cell = (row, column);
                                self.show_found(ui, cell);
                                let mut text = self.table.cell(row, column).to_owned();
                                let response = show_cell(ui, cell_id(grid, cell), cell, &mut text);
                                if response.changed() {
                                    typed = Some((row, column, text));
                                }
                                self.move_focus(ui, &response, cell);
                            });
                        }
                    });
                });
        });

        let Some((row, column, text)) = typed else {
            return false;
        };
        if self.typing_in != Some((row, column)) {
            self.remember();
            self.typing_in = Some((row, column));
        }
        self.table.set_cell(row, column, text);
        true
    }

    /// Call before the cell itself is drawn, so that its text stays readable.
    fn show_found(&mut self, ui: &egui::Ui, cell: (usize, usize)) {
        let Some(found) = self.found.as_mut().filter(|found| found.cell == cell) else {
            return;
        };
        let color = ui.visuals().selection.bg_fill;
        ui.painter().rect_filled(ui.max_rect(), 0.0, color);
        if std::mem::take(&mut found.scroll) {
            ui.scroll_to_rect(ui.max_rect(), None);
        }
    }

    /// Enter moves to the cell below, as in a spreadsheet.
    fn move_focus(&mut self, ui: &egui::Ui, response: &egui::Response, cell: (usize, usize)) {
        if self.go_to == Some(cell) {
            response.request_focus();
            response.scroll_to_me(None);
            self.go_to = None;
        } else if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            let below = cell.0 + 1;
            if below < self.table.row_count() {
                self.go_to = Some((below, cell.1));
                ui.ctx().request_repaint();
            }
        }
    }
}

fn cell_id(grid: Id, cell: (usize, usize)) -> Id {
    grid.with(cell)
}

fn show_cell(
    ui: &mut egui::Ui,
    id: Id,
    (row, column): (usize, usize),
    text: &mut String,
) -> egui::Response {
    let mut edit = if text.contains('\n') {
        egui::TextEdit::multiline(text).desired_rows(1)
    } else {
        egui::TextEdit::singleline(text)
    }
    .id(id)
    .desired_width(f32::INFINITY)
    .frame(egui::Frame::NONE);
    if row == 0 {
        edit = edit.text_color(ui.visuals().strong_text_color());
    }
    let response = ui.add(edit);
    if response.has_focus() {
        let stroke = ui.visuals().selection.stroke;
        ui.painter()
            .rect_stroke(ui.max_rect(), 0.0, stroke, egui::StrokeKind::Inside);
    }
    let name = format!("{}{}", column_letter(column), row + 1);
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_label(name));
    response
}

fn column_menu(ui: &mut egui::Ui, column: usize, change: &mut Option<Change>) {
    ui.menu_button(column_letter(column), |ui| {
        if ui.button("Insert column to the left").clicked() {
            *change = Some(Change::InsertColumn(column));
        }
        if ui.button("Insert column to the right").clicked() {
            *change = Some(Change::InsertColumn(column + 1));
        }
        if ui.button("Delete column").clicked() {
            *change = Some(Change::DeleteColumn(column));
        }
    });
}

fn row_menu(ui: &mut egui::Ui, row: usize, change: &mut Option<Change>) {
    ui.menu_button((row + 1).to_string(), |ui| {
        if ui.button("Insert row above").clicked() {
            *change = Some(Change::InsertRow(row));
        }
        if ui.button("Insert row below").clicked() {
            *change = Some(Change::InsertRow(row + 1));
        }
        if ui.button("Delete row").clicked() {
            *change = Some(Change::DeleteRow(row));
        }
    });
}
