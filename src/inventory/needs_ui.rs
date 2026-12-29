//! The parts a schematic needs, next to its drawing.

use eframe::egui::{self, RichText};

use super::needs::{Match, Need, Needs};
use super::ui::level_buttons;
use super::{Item, Level, Stock};

/// Returns the reference of a part to show in the drawing.
pub fn show(ui: &mut egui::Ui, needs: &Needs, stock: &mut Stock) -> Option<String> {
    let items = stock.items().to_vec();
    let (mut missing, mut similar, mut low, mut have) = (vec![], vec![], vec![], vec![]);
    for need in &needs.parts {
        match need.compare(&items) {
            Match::Missing => missing.push((need, None)),
            Match::Similar(item) => similar.push((need, Some(item))),
            Match::Low(item) => low.push((need, Some(item))),
            Match::Have(item) => have.push((need, Some(item))),
        }
    }

    ui.add_space(4.0);
    let to_get = missing.len();
    ui.heading(match (needs.parts.len(), to_get) {
        (0, _) => "No parts to compare".to_owned(),
        (_, 0) => "Nothing is missing".to_owned(),
        (all, _) => format!("{to_get} of {all} missing"),
    });
    ui.weak("Quantities aren't checked, because your parts have no counts.");
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        let new: Vec<_> = missing
            .iter()
            .filter(|(need, _)| stock.level(&need.entry).is_none())
            .map(|(need, _)| (need.entry.clone(), Some(Level::Out)))
            .collect();
        if ui
            .add_enabled(!new.is_empty(), egui::Button::new("Add to shopping list"))
            .on_hover_text("Adds the missing parts to your parts, marked out")
            .clicked()
        {
            stock.set(new);
        }
        if ui
            .add_enabled(to_get > 0, egui::Button::new("Copy missing"))
            .clicked()
        {
            let lines: Vec<_> = missing.iter().map(|(need, _)| need.line()).collect();
            ui.ctx().copy_text(lines.join("\n"));
        }
    });
    if let Some(change) = stock.last_change().map(str::to_owned) {
        ui.horizontal_wrapped(|ui| {
            ui.weak(change);
            if ui.small_button("Undo").clicked() {
                stock.undo();
            }
        });
    }

    let mut clicked = None;
    egui::ScrollArea::vertical()
        .id_salt("needs")
        .auto_shrink(false)
        .show(ui, |ui| {
            for (title, needs) in [
                ("Missing", missing),
                ("Check these", similar),
                ("Running low", low),
                ("You have", have),
            ] {
                if needs.is_empty() {
                    continue;
                }
                show_title(ui, title);
                for (need, item) in needs {
                    show_need(ui, need, item, stock, &mut clicked);
                }
            }
            if !needs.unclear.is_empty() {
                show_title(ui, "Not compared");
                ui.weak("The value doesn't say which part it is.");
                for part in &needs.unclear {
                    ui.horizontal(|ui| {
                        if ui.link(&part.reference).clicked() {
                            clicked = Some(part.reference.clone());
                        }
                        ui.label(&part.value);
                    });
                }
            }
        });
    clicked
}

fn show_title(ui: &mut egui::Ui, title: &str) {
    ui.add_space(8.0);
    ui.separator();
    ui.label(RichText::new(title).strong().size(16.0));
}

fn show_need(
    ui: &mut egui::Ui,
    need: &Need,
    item: Option<&Item>,
    stock: &mut Stock,
    clicked: &mut Option<String>,
) {
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.strong(need.entry.full_name());
        if need.references.len() > 1 {
            ui.label(format!("×{}", need.references.len()));
        }
        for reference in &need.references {
            if ui.link(reference).clicked() {
                *clicked = Some(reference.clone());
            }
        }
    });
    if let Some(kind) = need.entry.specs.kind.filter(|_| need.is_type_guessed) {
        ui.weak(format!(
            "{} is a guess from the symbol or footprint",
            kind.name
        ));
    }
    // The buttons change the part that was found, which can have another name.
    let entry = item.map_or(&need.entry, |item| &item.entry);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        if let Some(level) = level_buttons(ui, entry, stock.level(entry)) {
            stock.set(vec![(entry.clone(), Some(level))]);
        }
        if *entry != need.entry {
            ui.weak(format!("your {}", entry.full_name()));
        }
    });
}
