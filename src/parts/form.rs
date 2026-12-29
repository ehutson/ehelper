//! The form for adding and editing a part.

use eframe::egui::{self, RichText};

use super::{Datasheet, Origin, Package, Part, PinSource, Pinout, drawing, simplify};
use crate::inventory::{Entry, Stock, category};

const FIELD_WIDTH: f32 = 340.0;

pub struct Form {
    /// The part to replace, or `None` for a new one.
    pub original: Option<&'static Part>,
    fields: Fields,
    /// What the form started with, to tell whether anything would be lost.
    start: Fields,
    pub problem: Option<String>,
}

#[derive(Clone, PartialEq)]
struct Fields {
    part: Part,
    aliases: String,
    notes: String,
    is_new_group: bool,
}

pub enum Action {
    Save,
    Cancel,
}

impl Form {
    /// For a new part. `number` is what is known so far, and may be empty.
    pub fn add(number: &str, stock: &Stock) -> Self {
        let number = number.trim();
        let group = Entry::read(number)
            .filter(|entry| entry.value.is_none())
            .map(|read| {
                // The category that the user gave it counts more than a guess.
                let listed = stock.items().iter().find(|item| item.entry == read);
                listed.map_or(read.group, |item| item.entry.group)
            })
            .filter(|group| *group != category::OTHER);
        Self::new(
            None,
            Part {
                group: group.unwrap_or_default().to_owned(),
                origin: Origin::Own,
                // Words are a description that was searched for, not a number.
                name: if number.contains(' ') {
                    String::new()
                } else {
                    number.to_uppercase()
                },
                aliases: Vec::new(),
                kind: String::new(),
                notes: Vec::new(),
                datasheets: vec![empty_datasheet()],
            },
        )
    }

    pub fn edit(part: &'static Part) -> Self {
        let mut draft = part.clone();
        if draft.datasheets.is_empty() {
            draft.datasheets.push(empty_datasheet());
        }
        Self::new(Some(part), draft)
    }

    fn new(original: Option<&'static Part>, part: Part) -> Self {
        let fields = Fields {
            aliases: part.aliases.join(", "),
            notes: part.notes.join("\n"),
            part,
            is_new_group: false,
        };
        Self {
            original,
            start: fields.clone(),
            fields,
            problem: None,
        }
    }

    pub fn is_changed(&self) -> bool {
        self.fields != self.start
    }

    /// The part as filled in, or what is wrong with it.
    pub fn read(&self) -> Result<Part, String> {
        let Fields {
            part,
            aliases,
            notes,
            ..
        } = &self.fields;
        let mut part = part.clone();
        trim(&mut part.name);
        trim(&mut part.kind);
        trim(&mut part.group);
        part.aliases = split(aliases, [',', ';', '\n']);
        part.notes = split(notes, ['\n']);
        if part.name.is_empty() {
            return Err("Fill in the part number".to_owned());
        }
        if part.group.is_empty() {
            return Err("Choose a category".to_owned());
        }
        // One spelling for each category.
        part.group = category::intern(&part.group).to_owned();
        for number in std::iter::once(&part.name).chain(&part.aliases) {
            if simplify(number).is_empty() {
                return Err(format!("“{number}” needs letters or digits"));
            }
            // Otherwise 10k would no longer be a resistor in your parts.
            if Entry::read(number).is_some_and(|entry| entry.value.is_some()) {
                return Err(format!("“{number}” is a value, not a part number"));
            }
        }
        for sheet in &mut part.datasheets {
            read_datasheet(sheet)?;
        }
        part.datasheets.retain(|sheet| *sheet != empty_datasheet());
        Ok(part)
    }

    pub fn show(&mut self, ui: &mut egui::Ui, categories: &[&str]) -> Option<Action> {
        ui.heading(match self.original {
            Some(part) => format!("Edit {}", part.name),
            None => "Add a part".to_owned(),
        });
        // Above the fields, because a chip with many pins makes the form long.
        let action = ui
            .horizontal(|ui| {
                let save = ui.button("Save part").clicked().then_some(Action::Save);
                let cancel = ui.button("Cancel").clicked().then_some(Action::Cancel);
                save.or(cancel)
            })
            .inner;
        if let Some(problem) = &self.problem {
            ui.colored_label(ui.visuals().error_fg_color, problem);
        }
        ui.add_space(8.0);
        egui::Grid::new("part-fields")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| self.show_fields(ui, categories));
        let datasheets = &mut self.fields.part.datasheets;
        let mut removed = None;
        let several = datasheets.len() > 1;
        for (index, sheet) in datasheets.iter_mut().enumerate() {
            ui.add_space(12.0);
            ui.separator();
            ui.push_id(index, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Pins and values").strong().size(17.0));
                    if several && ui.small_button("Remove this version").clicked() {
                        removed = Some(index);
                    }
                });
                show_datasheet(ui, sheet);
            });
        }
        if let Some(index) = removed {
            datasheets.remove(index);
        }
        ui.add_space(12.0);
        ui.separator();
        if ui
            .button("Add another version")
            .on_hover_text("For a maker whose pins or values are different")
            .clicked()
        {
            datasheets.push(empty_datasheet());
        }
        action
    }

    fn show_fields(&mut self, ui: &mut egui::Ui, categories: &[&str]) {
        let fields = &mut self.fields;
        text_row(ui, "Part number", &mut fields.part.name, "SS9018");
        text_row(
            ui,
            "Also covers",
            &mut fields.aliases,
            "Other numbers with the same pins, separated by commas",
        );
        let label = ui.label("Category");
        ui.vertical(|ui| {
            let group = &mut fields.part.group;
            let selected = match (fields.is_new_group, group.as_str()) {
                (true, _) => "New category…",
                (false, "") => "Choose…",
                (false, group) => group,
            };
            egui::ComboBox::from_id_salt("category")
                .selected_text(selected)
                .width(FIELD_WIDTH)
                .height(500.0)
                .show_ui(ui, |ui| {
                    for name in categories {
                        let is_selected = !fields.is_new_group && group == name;
                        if ui.selectable_label(is_selected, *name).clicked() {
                            (*name).clone_into(group);
                            fields.is_new_group = false;
                        }
                    }
                    if ui
                        .selectable_label(fields.is_new_group, "New category…")
                        .clicked()
                        && !fields.is_new_group
                    {
                        group.clear();
                        fields.is_new_group = true;
                    }
                })
                .response
                .labelled_by(label.id);
            if fields.is_new_group {
                let label = ui.label("Name of the new category");
                text_field(ui, group, "").labelled_by(label.id);
            }
        });
        ui.end_row();
        text_row(
            ui,
            "What it is",
            &mut fields.part.kind,
            "NPN, high frequency",
        );
        let label = ui.label("Warnings");
        ui.add(
            egui::TextEdit::multiline(&mut fields.notes)
                .hint_text("Shown above the pins, one on each line")
                .desired_rows(2)
                .desired_width(FIELD_WIDTH),
        )
        .labelled_by(label.id);
        ui.end_row();
    }
}

fn show_datasheet(ui: &mut egui::Ui, sheet: &mut Datasheet) {
    egui::Grid::new("datasheet-fields")
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            text_row(ui, "Maker", &mut sheet.maker, "onsemi");
            let version = sheet.version.get_or_insert_default();
            text_row(ui, "Version", version, "If it matters, such as TL072CP");
            if version.is_empty() {
                sheet.version = None;
            }
            text_row(ui, "Datasheet name", &mut sheet.document, "Rev. A4, 2002");
            text_row(ui, "Datasheet link", &mut sheet.url, "https://…");
        });
    ui.add_space(8.0);

    let mut removed = None;
    for (index, pinout) in sheet.pinouts.iter_mut().enumerate() {
        ui.push_id(("pinout", index), |ui| {
            if show_pinout(ui, pinout) {
                removed = Some(index);
            }
        });
        ui.add_space(8.0);
    }
    if let Some(index) = removed {
        sheet.pinouts.remove(index);
    }
    if ui.button("Add pins").clicked() {
        let mut pinout = Pinout {
            package: Package::To92,
            pins: Vec::new(),
            source: PinSource::Datasheet,
        };
        fit_pins(&mut pinout);
        sheet.pinouts.push(pinout);
    }
    ui.add_space(8.0);

    let mut removed = None;
    for (index, (name, value)) in sheet.values.iter_mut().enumerate() {
        ui.push_id(("value", index), |ui| {
            ui.horizontal(|ui| {
                let label = ui.label("Value");
                ui.add(
                    egui::TextEdit::singleline(name)
                        .hint_text("Collector current, max")
                        .desired_width(240.0),
                )
                .labelled_by(label.id);
                let label = ui.label("is");
                ui.add(
                    egui::TextEdit::singleline(value)
                        .hint_text("50 mA")
                        .desired_width(160.0),
                )
                .labelled_by(label.id);
                if ui.small_button("Remove value").clicked() {
                    removed = Some(index);
                }
            });
        });
    }
    if let Some(index) = removed {
        sheet.values.remove(index);
    }
    if ui.button("Add a value").clicked() {
        sheet.values.push(Default::default());
    }
}

/// Returns whether to remove it.
fn show_pinout(ui: &mut egui::Ui, pinout: &mut Pinout) -> bool {
    let before = pinout.clone();
    let removed = ui
        .horizontal(|ui| {
            let label = ui.label("Package");
            egui::ComboBox::from_id_salt("package")
                .selected_text(pinout.package.name())
                .width(180.0)
                // All of them at once, without scrolling.
                .height(500.0)
                .show_ui(ui, |ui| {
                    for package in Package::ALL {
                        ui.selectable_value(&mut pinout.package, package, package.name());
                    }
                })
                .response
                .labelled_by(label.id);
            ui.small_button("Remove pins").clicked()
        })
        .inner;
    fit_pins(pinout);
    ui.horizontal_top(|ui| {
        egui::Grid::new("pins").num_columns(2).show(ui, |ui| {
            for (number, name) in (1..).zip(&mut pinout.pins) {
                let label = ui.label(format!("Pin {number}"));
                ui.add(egui::TextEdit::singleline(name).desired_width(120.0))
                    .labelled_by(label.id);
                ui.end_row();
            }
            if pinout.package == Package::Other {
                ui.label("");
                ui.horizontal(|ui| {
                    if ui.small_button("Add pin").clicked() {
                        pinout.pins.push(String::new());
                    }
                    if pinout.pins.len() > 1 && ui.small_button("Remove last").clicked() {
                        pinout.pins.pop();
                    }
                });
            }
        });
        ui.vertical(|ui| {
            ui.weak(pinout.package.view());
            // The drawing shows at once if the order is the wrong way around.
            drawing::draw(ui, pinout);
        });
    });
    if pinout.package != before.package || pinout.pins != before.pins {
        // It is no longer the order that was taken from KiCad.
        pinout.source = PinSource::Datasheet;
    }
    removed
}

/// Gives the pinout as many pins as its package has.
fn fit_pins(pinout: &mut Pinout) {
    if let Some(count) = pinout.package.pin_count() {
        pinout.pins.resize(count, String::new());
    }
}

fn text_row(ui: &mut egui::Ui, label: &str, text: &mut String, hint: &str) {
    let label = ui.label(label);
    text_field(ui, text, hint).labelled_by(label.id);
    ui.end_row();
}

fn text_field(ui: &mut egui::Ui, text: &mut String, hint: &str) -> egui::Response {
    ui.add(
        egui::TextEdit::singleline(text)
            .hint_text(hint)
            .desired_width(FIELD_WIDTH),
    )
}

fn empty_datasheet() -> Datasheet {
    Datasheet {
        maker: String::new(),
        version: None,
        document: String::new(),
        url: String::new(),
        values: Vec::new(),
        pinouts: Vec::new(),
    }
}

/// Tidies what was typed, and leaves out what wasn't filled in.
fn read_datasheet(sheet: &mut Datasheet) -> Result<(), String> {
    trim(&mut sheet.maker);
    trim(&mut sheet.document);
    trim(&mut sheet.url);
    if let Some(version) = &mut sheet.version {
        trim(version);
    }
    sheet.version.take_if(|version| version.is_empty());
    if !sheet.url.is_empty() {
        if !sheet.url.contains("://") {
            sheet.url.insert_str(0, "https://");
        }
        let is_web = ["http://", "https://"]
            .iter()
            .any(|start| sheet.url.starts_with(start));
        if !is_web {
            return Err("The datasheet link needs to start with https://".to_owned());
        }
    }
    for (name, value) in &mut sheet.values {
        trim(name);
        trim(value);
    }
    sheet
        .values
        .retain(|(name, value)| !name.is_empty() || !value.is_empty());
    if let Some((name, value)) = sheet
        .values
        .iter()
        .find(|(name, value)| name.is_empty() || value.is_empty())
    {
        return Err(format!("“{name}{value}” needs both a name and a value"));
    }
    for pinout in &mut sheet.pinouts {
        pinout.pins.iter_mut().for_each(trim);
    }
    sheet
        .pinouts
        .retain(|pinout| pinout.pins.iter().any(|name| !name.is_empty()));
    for pinout in &sheet.pinouts {
        if let Some(index) = pinout.pins.iter().position(String::is_empty) {
            return Err(format!(
                "Name pin {} of the {}, or remove those pins",
                index + 1,
                pinout.package.name()
            ));
        }
    }
    Ok(())
}

fn trim(text: &mut String) {
    *text = text.trim().to_owned();
}

fn split<const N: usize>(text: &str, separators: [char; N]) -> Vec<String> {
    text.split(separators)
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::super::{all, find};
    use super::*;
    use crate::inventory::Level;

    #[test]
    fn opening_and_saving_changes_nothing() {
        for part in all() {
            let form = Form::edit(part);
            assert!(!form.is_changed());
            assert_eq!(form.read().as_ref(), Ok(*part));
        }
    }

    #[test]
    fn says_what_is_missing() {
        let connection = Rc::new(crate::db::open_in_memory().unwrap());
        let mut stock = Stock::new(connection).unwrap();
        assert_eq!(
            Form::add("ac128", &stock).read().unwrap().group,
            "Bipolar transistors"
        );
        let moved = Entry::read("xq12").unwrap().moved_to("Germanium");
        stock.set(vec![(moved, Some(Level::Have))]);
        assert_eq!(Form::add("XQ12", &stock).read().unwrap().group, "Germanium");

        let mut form = Form::add("xq128", &stock);
        assert_eq!(form.read().unwrap_err(), "Choose a category");
        form.fields.part.group = "op-amps".to_owned();
        let part = form.read().unwrap();
        assert_eq!((part.name.as_str(), part.datasheets.len()), ("XQ128", 0));
        assert_eq!(part.group, "Op-amps");

        form.fields.aliases = "CV7003, 10k".to_owned();
        assert!(form.read().unwrap_err().contains("10k"));
        form.fields.aliases = " CV7003 ,, ".to_owned();
        assert_eq!(form.read().unwrap().aliases, ["CV7003"]);

        let sheet = &mut form.fields.part.datasheets[0];
        sheet.pinouts = find("SS9018").unwrap().datasheets[0].pinouts.clone();
        sheet.pinouts[0].pins[1].clear();
        let problem = form.read().unwrap_err();
        assert_eq!(problem, "Name pin 2 of the TO-92, or remove those pins");
        let sheet = &mut form.fields.part.datasheets[0];
        sheet.pinouts[0].pins.fill(String::new());
        sheet.url = "example.com/ac128.pdf".to_owned();
        let part = form.read().unwrap();
        assert!(part.datasheets[0].pinouts.is_empty());
        assert_eq!(part.datasheets[0].url, "https://example.com/ac128.pdf");
        form.fields.part.datasheets[0].url = "file:///etc/passwd".to_owned();
        assert!(form.read().is_err());

        // What was searched for by words isn't a part number.
        let form = Form::add("germanium pnp", &stock);
        assert_eq!(form.read().unwrap_err(), "Fill in the part number");
    }
}
