//! The part lookup page.

use eframe::egui::{self, RichText};

use super::{ALL, Datasheet, Part, PinSource, drawing, find, search};
use crate::inventory::ui::show_level;
use crate::inventory::{Entry, Stock};

pub struct PartsPage {
    query: String,
    selected: &'static Part,
}

impl Default for PartsPage {
    fn default() -> Self {
        Self {
            query: String::new(),
            selected: &ALL[0],
        }
    }
}

impl PartsPage {
    pub fn open(&mut self, part: &'static Part) {
        self.query.clear();
        self.selected = part;
    }

    pub fn show(&mut self, ui: &mut egui::Ui, stock: &mut Stock) {
        egui::Panel::left("part-list")
            .default_size(300.0)
            .show(ui, |ui| self.show_search(ui));
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt(&self.selected.name)
                .auto_shrink(false)
                .show(ui, |ui| {
                    ui.heading(&self.selected.name);
                    ui.label(&self.selected.kind);
                    ui.add_space(8.0);
                    self.show_stock(ui, stock);
                    show_part(ui, self.selected);
                });
        });
    }

    /// The versions in your parts, and the one searched for or else all that are on this page.
    fn show_stock(&self, ui: &mut egui::Ui, stock: &mut Stock) {
        let mut entries = stock.versions(self.selected);
        let is_searched = find(&self.query).is_some_and(|part| std::ptr::eq(part, self.selected));
        let numbers = if is_searched {
            vec![self.query.trim()]
        } else {
            self.selected.main_numbers()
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

    fn show_search(&mut self, ui: &mut egui::Ui) {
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
            self.selected = best;
        }
        ui.add_space(4.0);
        if found.is_empty() {
            self.show_nothing_found(ui);
            return;
        }
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| self.show_list(ui, &found));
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
            let selected = std::ptr::eq(*part, self.selected);
            let row = ui
                .selectable_label(selected, &part.name)
                .on_hover_text(&part.kind);
            if row.clicked() {
                self.selected = part;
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
        ui.label(RichText::new(sheet.title()).strong().size(17.0));
        ui.hyperlink_to(format!("Datasheet: {}", sheet.document), &sheet.url)
            .on_hover_text(&sheet.url);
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
