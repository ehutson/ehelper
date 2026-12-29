//! The "My parts" page, and the have / low / out buttons that other pages show.

use eframe::egui::{self, Color32, Key, RichText};

use super::range::Range;
use super::{Entry, Item, Level, Stock, read};
use crate::calculators::Series;
use crate::parts::Part;

const COLUMN_WIDTH: f32 = 330.0;
const NAME_WIDTH: f32 = 130.0;

#[derive(Default)]
pub struct InventoryPage {
    text: String,
    only_needed: bool,
    range: Option<Range>,
    was_shown: bool,
    text_box: Option<egui::Id>,
}

impl InventoryPage {
    /// The page was left, so the next visit starts in the text box again.
    pub fn left(&mut self) {
        self.was_shown = false;
    }

    /// Returns a part whose page should be opened.
    pub fn show(&mut self, ui: &mut egui::Ui, stock: &mut Stock) -> Option<&'static Part> {
        egui::Panel::top("add-parts").show(ui, |ui| {
            ui.add_space(8.0);
            self.show_box(ui, stock);
            self.show_range(ui, stock);
            ui.add_space(4.0);
            self.show_toolbar(ui, stock);
            ui.add_space(6.0);
        });
        let opened = egui::CentralPanel::default()
            .show(ui, |ui| self.show_list(ui, stock))
            .inner;
        // After a click on a button, the next thing typed should still go into the box.
        if self.range.is_none()
            && ui.input(|i| i.pointer.any_click())
            && ui.memory(|m| m.focused()) != self.text_box
        {
            self.was_shown = false;
        }
        opened
    }

    fn show_box(&mut self, ui: &mut egui::Ui, stock: &mut Stock) {
        let label = ui.label("Add or find parts");
        let edit = ui
            .add(
                egui::TextEdit::singleline(&mut self.text)
                    .hint_text(RichText::new("4k7, 100n, TL072, B100K, red LED, …").heading())
                    .font(egui::TextStyle::Heading)
                    .desired_width(f32::INFINITY),
            )
            .labelled_by(label.id);
        self.text_box = Some(edit.id);
        if !self.was_shown {
            self.was_shown = true;
            edit.request_focus();
        }
        let typed = read(&self.text);
        if edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            // Ready for the next part without touching the mouse.
            edit.request_focus();
            if !typed.is_empty() {
                stock.set(typed.into_iter().map(|(e, l)| (e, Some(l))).collect());
                self.text.clear();
            }
            return;
        }
        ui.weak(match typed.as_slice() {
            [] => "Type a part and press Enter. End with “low” or “out” to say so, and use commas to add several.".to_owned(),
            [(entry, level)] => match stock.level(entry) {
                None if *level == Level::Have => {
                    format!("Enter adds {} to {}", entry.name, entry.group)
                }
                None => format!(
                    "Enter adds {} to {} as {}",
                    entry.name,
                    entry.group,
                    level.name().to_lowercase()
                ),
                Some(current) if current == *level => {
                    format!("{} is in your parts: {}", entry.name, level.name().to_lowercase())
                }
                Some(current) => format!(
                    "Enter changes {} from {} to {}",
                    entry.name,
                    current.name().to_lowercase(),
                    level.name().to_lowercase()
                ),
            },
            several => {
                let names: Vec<_> = several.iter().map(|(e, _)| e.name.as_str()).collect();
                format!("Enter adds {}", names.join(", "))
            }
        });
    }

    fn show_range(&mut self, ui: &mut egui::Ui, stock: &mut Stock) {
        let Some(range) = &mut self.range else {
            return;
        };
        ui.add_space(6.0);
        let mut close = false;
        ui.horizontal_wrapped(|ui| {
            for (capacitors, name) in [(false, "Resistors"), (true, "Capacitors")] {
                if ui
                    .selectable_label(range.capacitors == capacitors, name)
                    .clicked()
                    && range.capacitors != capacitors
                {
                    *range = if capacitors {
                        Range::capacitors()
                    } else {
                        Range::resistors()
                    };
                }
            }
            ui.separator();
            for series in [Series::E6, Series::E12, Series::E24, Series::E96] {
                ui.selectable_value(&mut range.series, series, series.name());
            }
            ui.separator();
            for (name, text) in [("From", &mut range.from), ("to", &mut range.to)] {
                let label = ui.label(name);
                ui.add(egui::TextEdit::singleline(text).desired_width(70.0))
                    .labelled_by(label.id);
            }
            match range.entries() {
                Ok(mut entries) => {
                    // A value that is already listed keeps its level.
                    entries.retain(|entry| stock.level(entry).is_none());
                    let button = egui::Button::new(format!("Add {} values", entries.len()));
                    if ui.add_enabled(!entries.is_empty(), button).clicked() {
                        let changes = entries.into_iter().map(|e| (e, Some(Level::Have)));
                        stock.set(changes.collect());
                        close = true;
                    }
                }
                Err(error) => {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
            }
            close |= ui.button("Cancel").clicked();
        });
        if close {
            self.range = None;
        }
    }

    fn show_toolbar(&mut self, ui: &mut egui::Ui, stock: &mut Stock) {
        let needed: Vec<Item> = stock
            .items()
            .iter()
            .filter(|item| item.level != Level::Have)
            .cloned()
            .collect();
        ui.horizontal_wrapped(|ui| {
            let all = format!("All ({})", stock.items().len());
            ui.selectable_value(&mut self.only_needed, false, all);
            let low = format!("Shopping list ({})", needed.len());
            ui.selectable_value(&mut self.only_needed, true, low)
                .on_hover_text("Everything that is low or out");
            ui.separator();
            if self.only_needed {
                let some = !needed.is_empty();
                if ui
                    .add_enabled(some, egui::Button::new("Copy list"))
                    .clicked()
                {
                    ui.ctx().copy_text(shopping_list(&needed));
                }
                if ui
                    .add_enabled(some, egui::Button::new("Got everything"))
                    .on_hover_text("Marks everything on this list as have")
                    .clicked()
                {
                    let changes = needed.into_iter().map(|i| (i.entry, Some(Level::Have)));
                    stock.set(changes.collect());
                }
            } else if ui
                .button("Add a range…")
                .on_hover_text("Adds an assortment of resistors or capacitors in one go")
                .clicked()
            {
                self.range = match self.range {
                    None => Some(Range::resistors()),
                    Some(_) => None,
                };
            }
            if let Some(change) = stock.last_change() {
                ui.separator();
                ui.label(change);
                if ui.button("Undo").clicked() {
                    stock.undo();
                }
            }
        });
    }

    fn show_list(&self, ui: &mut egui::Ui, stock: &mut Stock) -> Option<&'static Part> {
        // Each part of a typed list is looked for on its own.
        let queries: Vec<String> = if self.text.contains([',', ';']) {
            read(&self.text).into_iter().map(|(e, _)| e.name).collect()
        } else {
            let mut words: Vec<_> = self.text.split_whitespace().collect();
            if words.len() > 1 && words.last().is_some_and(|w| Level::from_name(w).is_some()) {
                words.pop();
            }
            vec![words.join(" ")]
        };
        let shown: Vec<&Item> = stock
            .items()
            .iter()
            .filter(|item| !self.only_needed || item.level != Level::Have)
            .filter(|item| {
                queries.is_empty() || queries.iter().any(|query| item.entry.matches(query))
            })
            .collect();
        if shown.is_empty() {
            ui.add_space(8.0);
            ui.label(if stock.items().is_empty() {
                "Nothing here yet. “Add a range…” fills in an assortment of resistors or capacitors."
            } else if !self.text.trim().is_empty() {
                "None of your parts match."
            } else {
                "Nothing is low or out."
            });
            return None;
        }

        let mut change = None;
        let mut opened = None;
        let columns = ((ui.available_width() / COLUMN_WIDTH) as usize).max(1);
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                for group in shown.chunk_by(|a, b| a.entry.group == b.entry.group) {
                    let name = group[0].entry.group;
                    ui.add_space(8.0);
                    ui.label(RichText::new(name).strong());
                    egui::Grid::new(name)
                        .num_columns(columns)
                        .min_col_width(COLUMN_WIDTH - 24.0)
                        .spacing([24.0, 4.0])
                        .show(ui, |ui| {
                            for row in group.chunks(columns) {
                                for item in row {
                                    show_item(ui, item, &mut change, &mut opened);
                                }
                                ui.end_row();
                            }
                        });
                }
            });
        if let Some(change) = change {
            stock.set(vec![change]);
        }
        opened
    }
}

fn show_item(
    ui: &mut egui::Ui,
    item: &Item,
    change: &mut Option<(Entry, Option<Level>)>,
    opened: &mut Option<&'static Part>,
) {
    let entry = &item.entry;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        let size = egui::vec2(NAME_WIDTH, ui.spacing().interact_size.y);
        let layout = egui::Layout::left_to_right(egui::Align::Center);
        ui.allocate_ui_with_layout(size, layout, |ui| {
            ui.set_min_width(NAME_WIDTH);
            if let Some(part) = entry.part {
                let link = egui::Link::new(&entry.name);
                if ui.add(link).on_hover_text("Show its pins").clicked() {
                    *opened = Some(part);
                }
            } else {
                ui.add(egui::Label::new(&entry.name).truncate());
            }
        });
        if let Some(level) = level_buttons(ui, entry, Some(item.level)) {
            *change = Some((entry.clone(), Some(level)));
        }
        let remove = ui.small_button("×").on_hover_text("Remove from your parts");
        remove.widget_info(|| {
            let label = format!("Remove {}", entry.name);
            egui::WidgetInfo::labeled(egui::Role::Button, true, label)
        });
        if remove.clicked() {
            *change = Some((entry.clone(), None));
        }
    });
}

/// Returns the level that was clicked.
pub(super) fn level_buttons(
    ui: &mut egui::Ui,
    entry: &Entry,
    current: Option<Level>,
) -> Option<Level> {
    let mut clicked = None;
    for level in Level::ALL {
        let selected = current == Some(level);
        let button = if selected {
            let text = RichText::new(level.name()).color(Color32::WHITE);
            egui::Button::new(text).fill(paint(level))
        } else {
            egui::Button::new(level.name())
        };
        let response = ui.add(button);
        response.widget_info(|| {
            let label = format!("{}: {}", entry.name, level.name());
            egui::WidgetInfo::selected(egui::Role::Button, true, selected, label)
        });
        if response.clicked() && !selected {
            clicked = Some(level);
        }
    }
    clicked
}

fn paint(level: Level) -> Color32 {
    match level {
        Level::Have => Color32::from_rgb(40, 120, 70),
        Level::Low => Color32::from_rgb(166, 98, 16),
        Level::Out => Color32::from_rgb(176, 48, 48),
    }
}

/// Shows whether a part is at hand. A click changes that, and adds the part if needed.
pub fn show_level(ui: &mut egui::Ui, stock: &mut Stock, entry: &Entry) {
    ui.horizontal(|ui| {
        let current = stock.level(entry);
        ui.label(format!("{} in my parts:", entry.name));
        if let Some(level) = level_buttons(ui, entry, current) {
            stock.set(vec![(entry.clone(), Some(level))]);
        }
        if current.is_none() {
            ui.weak("not listed");
        }
    });
}

fn shopping_list(items: &[Item]) -> String {
    let lines = items
        .iter()
        .map(|item| format!("{} ({})", item.entry.name, item.level.name().to_lowercase()));
    lines.collect::<Vec<_>>().join("\n")
}
