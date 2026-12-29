//! The words on a schematic or board, for searching.

use std::collections::HashSet;

use eda_view::kicad::sexp::{self, SExp};
use eda_view::vector::Point;

use super::{Kind, details};

/// Something that can be read on a drawing, and what finds it there again.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawingText {
    pub text: String,
    pub place: Place,
}

/// Empty for what has no place of its own, such as the title.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Place {
    pub uuid: Option<String>,
    pub at: Option<Point>,
}

/// Reads the parts, labels and texts in a KiCad file.
///
/// A part is one text, with its reference, value and other fields separated by tabs.
pub fn read(kind: Kind, file: &str) -> Option<Vec<DrawingText>> {
    let root = sexp::parse(file).ok()?;
    let mut texts = vec![];
    if let Some(title) = root.get("title_block") {
        for field in &title.children {
            // `(comment 1 "text")` has its number first.
            let index = usize::from(field.has_tag("comment"));
            add(&mut texts, field.text_at(index), None);
        }
    }
    let mut power = HashSet::new();
    for node in &root.children {
        match (kind, node.tag().unwrap_or_default()) {
            (Kind::Schematic, "symbol") => {
                let is_power = node
                    .property("Reference")
                    .is_some_and(|reference| reference.starts_with('#'));
                if is_power {
                    // One for each net is enough, because GND can be everywhere.
                    let net = node.property("Value").unwrap_or_default().to_owned();
                    if power.insert(net.clone()) {
                        add(&mut texts, Some(net), Some(node));
                    }
                } else {
                    add(&mut texts, Some(fields(node)), Some(node));
                }
            }
            (Kind::Schematic, "sheet") | (Kind::Board, "footprint" | "module") => {
                add(&mut texts, Some(fields(node)), Some(node));
                for text in node.children_named("fp_text") {
                    if text.text_at(0).as_deref() == Some("user") {
                        add(&mut texts, text.text_at(1), Some(node));
                    }
                }
            }
            (
                Kind::Schematic,
                "text" | "text_box" | "label" | "global_label" | "hierarchical_label",
            )
            | (Kind::Board, "gr_text" | "gr_text_box") => {
                add(&mut texts, node.text_at(0), Some(node));
            }
            _ => {}
        }
    }
    Some(texts)
}

fn fields(node: &SExp) -> String {
    let mut values = vec![];
    for field in node.children_named("property") {
        let (Some(name), Some(value)) = (field.text_at(0), field.text_at(1)) else {
            continue;
        };
        let value = value.trim();
        if !name.starts_with("ki_") && !value.is_empty() && value != "~" {
            values.push(value.to_owned());
        }
    }
    // KiCad 7 and older kept these outside the properties of a board.
    for text in node.children_named("fp_text") {
        if matches!(text.text_at(0).as_deref(), Some("reference" | "value")) {
            values.extend(text.text_at(1));
        }
    }
    values.join("\t")
}

fn add(texts: &mut Vec<DrawingText>, text: Option<String>, node: Option<&SExp>) {
    let text = details::plain(&text.unwrap_or_default()).replace("{slash}", "/");
    // A text that is only a variable repeats something else.
    let is_variable = text.starts_with("${") && text.find('}') == Some(text.len() - 1);
    if text.trim().is_empty() || is_variable {
        return;
    }
    let place = node.map(|node| Place {
        uuid: node.get("uuid").and_then(|uuid| uuid.text_at(0)),
        at: node.at().map(|(x, y, _)| [x, y]),
    });
    texts.push(DrawingText {
        text,
        place: place.unwrap_or_default(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pedal(kind: Kind, name: &str) -> Vec<DrawingText> {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/kicad/pedal/");
        read(
            kind,
            &std::fs::read_to_string(format!("{folder}{name}")).unwrap(),
        )
        .unwrap()
    }

    fn having<'a>(texts: &'a [DrawingText], wanted: &str) -> Vec<&'a DrawingText> {
        texts.iter().filter(|t| t.text.contains(wanted)).collect()
    }

    #[test]
    fn reads_what_is_on_a_schematic() {
        let texts = pedal(Kind::Schematic, "pedal.kicad_sch");
        assert_eq!(texts[0].text, "Clean boost");
        assert_eq!(texts[0].place, Place::default());
        let op_amp = having(&texts, "TL072");
        assert_eq!(op_amp.len(), 3, "one for each unit, none from the library");
        assert!(op_amp[0].text.starts_with("U1\tTL072"));
        assert!(op_amp[0].place.uuid.is_some() && op_amp[0].place.at.is_some());
        assert_eq!(texts.iter().filter(|t| t.text == "GND").count(), 1);
        assert_eq!(having(&texts, "#PWR").len(), 0);
    }

    #[test]
    fn reads_what_is_on_a_board() {
        let texts = pedal(Kind::Board, "pedal.kicad_pcb");
        assert_eq!(having(&texts, "PEDAL-01").len(), 1);
        assert_eq!(having(&texts, "UP H2O").len(), 1, "without KiCad's marks");
        assert!(having(&texts, "R1\t").len() == 1);
    }

    #[test]
    fn a_damaged_file_has_no_texts() {
        assert_eq!(read(Kind::Schematic, "(kicad_sch (text \"a\""), None);
    }
}
