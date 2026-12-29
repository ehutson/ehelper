//! The "My parts" page, and the have / low / out buttons that other pages show.

use eframe::egui::{self, Color32, Key, RichText};

use std::collections::HashMap;

use super::entry::{CAPACITORS, OTHER, POTS, RESISTORS};
use super::kind;
use super::moving::Moving;
use super::range::Range;
use super::specs::{GROUPS, Rating, Specs, is_same};
use super::stock::Meaning;
use super::{Entry, Item, Level, Stock, read};
use crate::calculators::Series;
use crate::parts::Part;

const COLUMN_WIDTH: f32 = 470.0;
const NAME_WIDTH: f32 = 95.0;
const SPECS_WIDTH: f32 = 165.0;
const EDIT_WIDTH: f32 = 85.0;

#[derive(Default)]
pub struct InventoryPage {
    text: String,
    only_needed: bool,
    range: Option<Range>,
    /// The specs of new parts, for each group that has them.
    usual: HashMap<&'static str, Specs>,
    editing: Option<Editing>,
    moving: Option<Moving>,
    was_shown: bool,
    text_box: Option<egui::Id>,
}

/// Parts whose specs are being changed.
struct Editing {
    entries: Vec<Entry>,
    specs: Specs,
    /// Ratings that aren't offered, and anything else.
    details: String,
}

impl Editing {
    fn new(entries: Vec<Entry>) -> Self {
        let (specs, details) = match entries.as_slice() {
            [entry] => (entry.specs.clone(), entry.details.join(" ")),
            _ => Default::default(),
        };
        Self {
            entries,
            specs,
            details,
        }
    }

    /// Each part with what it becomes.
    fn result(&self) -> Vec<(Entry, Entry)> {
        let group = self.entries.first().map_or("", |entry| entry.group);
        let mut details = self.details.split_whitespace().map(str::to_owned).collect();
        let mut specs = Specs::take(group, &mut details);
        specs.fill(&self.specs);
        let is_single = self.entries.len() == 1;
        let change = |entry: &Entry| {
            if is_single {
                return entry.with(specs.clone(), details.clone());
            }
            let filled = entry.filled(&specs);
            let mut all = filled.details.clone();
            all.extend(details.iter().cloned());
            filled.with(filled.specs.clone(), all)
        };
        let entries = self.entries.iter();
        entries
            .map(|entry| (entry.clone(), change(entry)))
            .collect()
    }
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
        self.show_editing(ui.ctx(), stock);
        if let Some(moving) = &mut self.moving
            && moving.show(ui.ctx(), stock)
        {
            self.moving = None;
            self.was_shown = false;
        }
        if self.range.is_none()
            && self.editing.is_none()
            && self.moving.is_none()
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
        let meanings: Vec<(Meaning, Level)> = typed
            .iter()
            .map(|(entry, level)| {
                let usual = self.usual.get(entry.group).cloned().unwrap_or_default();
                (stock.settle(entry, *level, &usual), *level)
            })
            .collect();
        let unsettled = meanings.iter().find_map(|(meaning, _)| match meaning {
            Meaning::Several(entries) => Some(entries),
            Meaning::One(_) => None,
        });
        let settled: Vec<(Entry, Level)> = meanings
            .iter()
            .filter_map(|(meaning, level)| match meaning {
                Meaning::One(entry) => Some((entry.clone(), *level)),
                Meaning::Several(_) => None,
            })
            .collect();
        if edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            // Ready for the next part without touching the mouse.
            edit.request_focus();
            if !settled.is_empty() && unsettled.is_none() {
                stock.set(settled.into_iter().map(|(e, l)| (e, Some(l))).collect());
                self.text.clear();
            }
            return;
        }
        if let Some(entries) = unsettled {
            let names: Vec<_> = entries.iter().map(Entry::full_name).collect();
            let question = format!(
                "Which one? You have {}. Type more of it, or pick below.",
                names.join(" and ")
            );
            ui.colored_label(ui.visuals().warn_fg_color, question);
            self.show_usual(ui, &typed);
            return;
        }
        ui.weak(match settled.as_slice() {
            [] => "Type a part and press Enter. End with “low” or “out” to say so, and use commas to add several.".to_owned(),
            [(entry, level)] => match stock.level(entry) {
                None if *level == Level::Have => {
                    format!("Enter adds {} to {}", entry.full_name(), entry.group)
                }
                None => format!(
                    "Enter adds {} to {} as {}",
                    entry.full_name(),
                    entry.group,
                    level.name().to_lowercase()
                ),
                Some(current) if current == *level => {
                    format!("{} is in your parts: {}", entry.full_name(), level.name().to_lowercase())
                }
                Some(current) => format!(
                    "Enter changes {} from {} to {}",
                    entry.full_name(),
                    current.name().to_lowercase(),
                    level.name().to_lowercase()
                ),
            },
            several => {
                let names: Vec<_> = several.iter().map(|(e, _)| e.full_name()).collect();
                format!("Enter adds {}", names.join(", "))
            }
        });
        self.show_usual(ui, &typed);
    }

    /// Offers the specs of what is being typed. The choice stays for the next parts.
    fn show_usual(&mut self, ui: &mut egui::Ui, typed: &[(Entry, Level)]) {
        let has_specs = |entry: &Entry| GROUPS.contains(&entry.group);
        let Some((entry, _)) = typed.iter().find(|(entry, _)| has_specs(entry)) else {
            return;
        };
        ui.add_space(4.0);
        ui.label("New parts get these, unless you type something else:");
        let usual = self.usual.entry(entry.group).or_default();
        show_specs(ui, entry.group, usual, entry.group == RESISTORS);
    }

    fn show_editing(&mut self, ctx: &egui::Context, stock: &mut Stock) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        let modal = egui::Modal::new(egui::Id::unique("part-specs")).show(ctx, |ui| {
            ui.set_width(560.0);
            let group = editing.entries.first().map_or("", |entry| entry.group);
            match editing.entries.as_slice() {
                [entry] => ui.heading(entry.short_name()),
                entries => {
                    ui.heading(format!("{} parts", entries.len()));
                    ui.label("Fills in what each part doesn't say yet.")
                }
            };
            ui.add_space(8.0);
            show_specs(ui, group, &mut editing.specs, false);
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let label = ui.label("Anything else");
                ui.add(
                    egui::TextEdit::singleline(&mut editing.details)
                        .hint_text("3W, 450V, radial, …")
                        .desired_width(200.0),
                )
                .labelled_by(label.id);
            });
            let result = editing.result();
            if let [(_, new)] = result.as_slice() {
                ui.add_space(4.0);
                ui.strong(new.full_name());
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let enter = ui.input(|i| i.key_pressed(Key::Enter));
                if ui.button("Save").clicked() || enter {
                    stock.replace(&result);
                    return true;
                }
                ui.button("Cancel").clicked()
            })
            .inner
        });
        if modal.inner || modal.should_close() {
            self.editing = None;
            self.was_shown = false;
        }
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
        let group = if range.capacitors {
            CAPACITORS
        } else {
            RESISTORS
        };
        show_specs(ui, group, &mut range.specs, false);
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

    fn show_list(&mut self, ui: &mut egui::Ui, stock: &mut Stock) -> Option<&'static Part> {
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
        let mut edit = None;
        let mut opened = None;
        let columns = ((ui.available_width() / COLUMN_WIDTH) as usize).max(1);
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                for group in shown.chunk_by(|a, b| a.entry.group == b.entry.group) {
                    let name = group[0].entry.group;
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(name).strong());
                        let (valued, named): (Vec<_>, Vec<_>) = group
                            .iter()
                            .map(|item| item.entry.clone())
                            .partition(|entry| entry.value.is_some());
                        if GROUPS.contains(&name) && valued.len() > 1 {
                            let label = format!("Set type and ratings of {}…", valued.len());
                            if ui.small_button(label).clicked() {
                                edit = Some(valued);
                            }
                        }
                        if named.len() > 1 {
                            let label = format!("Move {} parts…", named.len());
                            let button = ui.small_button(label);
                            if button.on_hover_text("To another category").clicked() {
                                edit = Some(named);
                            }
                        }
                    });
                    egui::Grid::new(name)
                        .num_columns(columns)
                        .min_col_width(COLUMN_WIDTH - 24.0)
                        .spacing([24.0, 4.0])
                        .show(ui, |ui| {
                            for row in group.chunks(columns) {
                                for item in row {
                                    show_item(ui, item, &mut change, &mut edit, &mut opened);
                                }
                                ui.end_row();
                            }
                        });
                }
            });
        if let Some(change) = change {
            stock.set(vec![change]);
        }
        if let Some(entries) = edit {
            if entries.iter().any(|entry| entry.value.is_some()) {
                self.editing = Some(Editing::new(entries));
            } else {
                self.moving = Some(Moving::new(entries));
            }
        }
        opened
    }
}

fn show_item(
    ui: &mut egui::Ui,
    item: &Item,
    change: &mut Option<(Entry, Option<Level>)>,
    edit: &mut Option<Vec<Entry>>,
    opened: &mut Option<&'static Part>,
) {
    let entry = &item.entry;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        let is_named = entry.value.is_none();
        let has_specs = !is_named && GROUPS.contains(&entry.group);
        let name = entry.short_name();
        let width = NAME_WIDTH
            + match (is_named, has_specs) {
                (true, _) => SPECS_WIDTH - EDIT_WIDTH,
                (_, true) => 0.0,
                _ => SPECS_WIDTH,
            };
        fixed_width(ui, width, |ui| {
            if let Some(part) = entry.part {
                let link = egui::Link::new(name);
                if ui.add(link).on_hover_text("Show its pins").clicked() {
                    *opened = Some(part);
                }
            } else {
                ui.add(egui::Label::new(name).truncate());
            }
        });
        if is_named || has_specs {
            let width = if is_named { EDIT_WIDTH } else { SPECS_WIDTH };
            fixed_width(ui, width, |ui| {
                let text = match entry.specs.text() {
                    _ if entry.group == OTHER => RichText::new("category…").weak(),
                    _ if is_named => RichText::new("edit…").weak(),
                    text if text.is_empty() => RichText::new("type…").weak(),
                    text => RichText::new(text),
                };
                let button = ui.add(egui::Button::new(text).frame(false).truncate());
                button.widget_info(|| {
                    let label = format!("Change {}", entry.name);
                    egui::WidgetInfo::labeled(egui::Role::Button, true, label)
                });
                let hint = if is_named {
                    "Change the name or the category"
                } else {
                    "Change the type and ratings"
                };
                if button.on_hover_text(hint).clicked() {
                    *edit = Some(vec![entry.clone()]);
                }
            });
        }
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

fn fixed_width(ui: &mut egui::Ui, width: f32, contents: impl FnOnce(&mut egui::Ui)) {
    let size = egui::vec2(width, ui.spacing().interact_size.y);
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    ui.allocate_ui_with_layout(size, layout, |ui| {
        ui.set_min_width(width);
        ui.set_max_width(width);
        contents(ui);
    });
}

/// The types and ratings of a group to pick from. A second click takes a choice back.
fn show_specs(ui: &mut egui::Ui, group: &str, specs: &mut Specs, or_pot: bool) {
    let row = |ui: &mut egui::Ui, name: &str, contents: &mut dyn FnMut(&mut egui::Ui)| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            fixed_width(ui, 75.0, |ui| {
                ui.weak(name);
            });
            contents(ui);
        });
    };
    let mut show_kinds = |ui: &mut egui::Ui, group: &str| {
        for kind in kind::of_group(group) {
            let is_chosen = specs.kind == Some(kind);
            if ui.selectable_label(is_chosen, kind.name).clicked() {
                specs.kind = (!is_chosen).then_some(kind);
            }
        }
    };
    if kind::of_group(group).next().is_some() {
        row(ui, "Type", &mut |ui| show_kinds(ui, group));
    }
    // "100k" can be a pot as well.
    if or_pot {
        row(ui, "Or a pot", &mut |ui| show_kinds(ui, POTS));
    }
    for (rating, values) in Rating::choices(group) {
        row(ui, rating.name(), &mut |ui| {
            for value in *values {
                let current = specs.ratings.get(rating);
                let is_chosen = current.is_some_and(|current| is_same(*current, *value));
                if ui
                    .selectable_label(is_chosen, rating.write(*value))
                    .clicked()
                {
                    if is_chosen {
                        specs.ratings.remove(rating);
                    } else {
                        specs.ratings.insert(*rating, *value);
                    }
                }
            }
        });
    }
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

/// The same for a value, with every type of it that is listed.
pub fn show_value_levels(ui: &mut egui::Ui, stock: &mut Stock, entry: &Entry) {
    let mut entries = stock.with_value(entry);
    if entries.is_empty() {
        entries.push(entry.clone());
    }
    for entry in &entries {
        show_level(ui, stock, entry);
    }
}

/// Shows whether a part is at hand. A click changes that, and adds the part if needed.
pub fn show_level(ui: &mut egui::Ui, stock: &mut Stock, entry: &Entry) {
    ui.horizontal(|ui| {
        let current = stock.level(entry);
        ui.label(format!("{} in my parts:", entry.full_name()));
        if let Some(level) = level_buttons(ui, entry, current) {
            stock.set(vec![(entry.clone(), Some(level))]);
        }
        if current.is_none() {
            ui.weak("not listed");
        }
    });
}

fn shopping_list(items: &[Item]) -> String {
    let lines = items.iter().map(|item| {
        format!(
            "{} ({})",
            item.entry.full_name(),
            item.level.name().to_lowercase()
        )
    });
    lines.collect::<Vec<_>>().join("\n")
}
