//! The parts of a schematic and what each of their pins connects to.

use std::collections::BTreeMap;

use eda_view::vector::{GroupKind, NetId, Prop, Role, Scene, SceneKind};

/// A schematic without its drawing. Units of one part, such as the two halves
/// of a dual op-amp, are together again.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Circuit {
    pub parts: Vec<Part>,
    /// Every net's name. Names are unique.
    pub nets: BTreeMap<NetId, String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Part {
    pub reference: String,
    pub value: String,
    /// The symbol it was drawn with, such as `Device:R`.
    pub symbol: String,
    pub fields: BTreeMap<String, String>,
    pub pins: Vec<Pin>,
    /// Marked "do not populate" or "exclude from simulation".
    pub excluded: bool,
    /// Marked "do not populate" or "exclude from bill of materials".
    pub not_bought: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pin {
    pub number: String,
    pub name: String,
    /// KiCad's electrical type. Empty for pins that aren't drawn.
    pub kind: String,
    pub unit: u32,
    pub net: Option<NetId>,
}

impl Circuit {
    pub fn from_scene(scene: &Scene) -> Self {
        if scene.kind != SceneKind::Schematic {
            return Self::default();
        }
        let mut parts: Vec<Part> = vec![];
        let mut of_group = BTreeMap::new();
        for group in &scene.groups {
            if group.kind != GroupKind::Symbol {
                continue;
            }
            let text = |key: &str| prop(&group.props, key).unwrap_or_default().to_owned();
            let mut reference = text("reference");
            // Power symbols and flags.
            if reference.starts_with('#') {
                continue;
            }
            let mut index = parts.iter().position(|part| part.reference == reference);
            if reference.ends_with('?') && index.is_some() {
                // Not numbered yet, so these are different parts.
                let count = parts
                    .iter()
                    .filter(|part| part.reference.starts_with(&reference))
                    .count();
                reference = format!("{reference} ({})", count + 1);
                index = None;
            }
            let index = index.unwrap_or_else(|| {
                parts.push(Part {
                    reference,
                    value: text("value"),
                    symbol: text("lib_id"),
                    fields: group
                        .props
                        .iter()
                        .filter_map(|p| Some((p.key.strip_prefix("field:")?, &p.value)))
                        .map(|(key, value)| (key.to_owned(), value.clone()))
                        .collect(),
                    pins: vec![],
                    excluded: text("dnp") == "true" || text("exclude_from_sim") == "true",
                    not_bought: text("dnp") == "true" || text("in_bom") == "false",
                });
                parts.len() - 1
            });
            let unit = text("unit").parse().unwrap_or(1);
            of_group.insert(group.id, (index, unit));
            for hidden in &group.props {
                if let Some(number) = hidden.key.strip_prefix("hidden_pin:") {
                    parts[index].add(Pin {
                        number: number.to_owned(),
                        name: text(&format!("hidden_pin_name:{number}")),
                        kind: String::new(),
                        unit,
                        net: hidden.value.parse().ok(),
                    });
                }
            }
        }
        for item in scene.items.iter().filter(|item| item.role == Role::Pin) {
            let text = |key| prop(&item.props, key).unwrap_or_default().to_owned();
            if let Some((part, unit)) = item.group.and_then(|group| of_group.get(&group))
                && prop(&item.props, "number").is_some()
            {
                parts[*part].add(Pin {
                    number: text("number"),
                    name: text("name"),
                    kind: text("electrical_type"),
                    unit: *unit,
                    net: item.net,
                });
            }
        }
        for part in &mut parts {
            part.pins.sort_by_cached_key(|pin| order(&pin.number));
        }
        parts.sort_by_cached_key(|part| order(&part.reference));
        Self {
            parts,
            nets: scene
                .nets
                .iter()
                .map(|net| (net.id, net.name.clone()))
                .collect(),
        }
    }

    pub fn net(&self, name: &str) -> Option<NetId> {
        let found = self.nets.iter().find(|(_, own)| *own == name);
        found.map(|(id, _)| *id)
    }

    /// The pins on a net, with their parts.
    pub fn pins_on(&self, net: NetId) -> impl Iterator<Item = (&Part, &Pin)> {
        self.parts
            .iter()
            .flat_map(|part| part.pins.iter().map(move |pin| (part, pin)))
            .filter(move |(_, pin)| pin.net == Some(net))
    }
}

impl Part {
    /// A pin has several lines in the drawing, but is only one pin.
    fn add(&mut self, pin: Pin) {
        if !self.pins.iter().any(|known| known.number == pin.number) {
            self.pins.push(pin);
        }
    }

    pub fn field(&self, name: &str) -> Option<&str> {
        let value = self.fields.get(name)?.trim();
        (!value.is_empty()).then_some(value)
    }
}

fn prop<'a>(props: &'a [Prop], key: &str) -> Option<&'a str> {
    let prop = props.iter().find(|prop| prop.key == key)?;
    Some(prop.value.as_str())
}

/// "R2" comes before "R10".
fn order(text: &str) -> (String, u32, String) {
    let digits = text.find(|c: char| c.is_ascii_digit());
    let (letters, rest) = text.split_at(digits.unwrap_or(text.len()));
    let end = rest.find(|c: char| !c.is_ascii_digit());
    let number = rest[..end.unwrap_or(rest.len())].parse();
    (letters.to_owned(), number.unwrap_or(0), rest.to_owned())
}
