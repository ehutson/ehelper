//! The dialog that changes the category of parts, and the name of a single one.

use eframe::egui::{self, Key};

use super::{Entry, Stock, category};

pub struct Moving {
    entries: Vec<Entry>,
    /// Only used for a single part.
    name: String,
    /// `None` leaves each part where its name puts it.
    chosen: Option<&'static str>,
    /// The name of a new category, which counts more than `chosen`.
    new: String,
}

impl Moving {
    pub fn new(entries: Vec<Entry>) -> Self {
        let (name, chosen) = match entries.as_slice() {
            [entry] => (entry.name.clone(), entry.is_moved.then_some(entry.group)),
            _ => Default::default(),
        };
        Self {
            entries,
            name,
            chosen,
            new: String::new(),
        }
    }

    /// Each part with what it becomes.
    fn result(&self) -> Vec<(Entry, Entry)> {
        let category = match self.new.trim() {
            "" => self.chosen,
            new => Some(category::intern(new)),
        };
        let is_single = self.entries.len() == 1;
        let change = |old: &Entry| {
            let name = if is_single { &self.name } else { &old.name };
            let new = Entry::stored(name, category)?;
            Some((old.clone(), new))
        };
        self.entries.iter().filter_map(change).collect()
    }

    /// Returns whether it is done.
    pub fn show(&mut self, ctx: &egui::Context, stock: &mut Stock) -> bool {
        let modal = egui::Modal::new(egui::Id::unique("part-category")).show(ctx, |ui| {
            ui.set_width(560.0);
            let is_single = self.entries.len() == 1;
            if is_single {
                ui.heading("Change a part");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let label = ui.label("Name");
                    ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(300.0))
                        .labelled_by(label.id);
                });
            } else {
                ui.heading(format!("Move {} parts", self.entries.len()));
            }
            ui.add_space(8.0);
            let current = self
                .result()
                .first()
                .filter(|_| is_single || self.chosen.is_some() || !self.new.trim().is_empty())
                .map(|(_, new)| new.group);
            ui.label("Category");
            ui.horizontal_wrapped(|ui| {
                for category in stock.categories() {
                    if ui
                        .selectable_label(current == Some(category), category)
                        .clicked()
                    {
                        self.chosen = Some(category);
                        self.new.clear();
                    }
                }
            });
            ui.horizontal(|ui| {
                let label = ui.label("or a new one");
                ui.add(egui::TextEdit::singleline(&mut self.new).desired_width(200.0))
                    .labelled_by(label.id);
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let result = self.result();
                let can_save = !result.is_empty() && current.is_some();
                let enter = ui.input(|i| i.key_pressed(Key::Enter));
                let save = ui.add_enabled(can_save, egui::Button::new("Save"));
                if save.clicked() || (enter && can_save) {
                    stock.replace(&result);
                    return true;
                }
                ui.button("Cancel").clicked()
            })
            .inner
        });
        modal.inner || modal.should_close()
    }
}
