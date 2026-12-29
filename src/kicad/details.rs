//! What a drawing says about its parts and nets, and what is where.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use eda_view::vector::hit::{HitIndex, prim_contains, role_priority};
use eda_view::vector::{BBox, Group, GroupId, GroupKind, Item, NetId, Point, Role, Scene};

use super::{page_of, prop};

/// Search results beyond this are of no use on screen.
const MAX_RESULTS: usize = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Part(GroupId),
    Sheet(GroupId),
    Net(NetId),
}

/// Something in the drawing that was clicked or searched for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub target: Target,
    /// The part and pin that led to a net.
    pub pin: Option<(GroupId, String)>,
}

impl From<Target> for Selection {
    fn from(target: Target) -> Self {
        Self { target, pin: None }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pin {
    pub part: GroupId,
    pub number: String,
    pub name: String,
    pub net: Option<NetId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub target: Target,
    pub label: String,
    pub detail: String,
}

/// Quick answers about a scene that doesn't change any more.
pub struct Index {
    hits: HitIndex,
    /// The page and the size of every part and sheet, without its texts.
    bounds: HashMap<GroupId, (String, BBox)>,
    pins: Vec<Pin>,
}

impl Index {
    pub fn new(scene: &Scene) -> Self {
        let mut bounds: HashMap<GroupId, (String, BBox)> = HashMap::new();
        let mut pins = vec![];
        let mut seen = HashSet::new();
        for item in &scene.items {
            let Some(group) = item.group else {
                continue;
            };
            if !matches!(item.role, Role::Text | Role::Field | Role::Label) {
                bounds
                    .entry(group)
                    .or_insert_with(|| (page_of(item).to_owned(), BBox::EMPTY))
                    .1
                    .union(&item.prim.bbox());
            }
            // A pin has several lines, and a pad is on several layers.
            if matches!(item.role, Role::Pin | Role::Pad)
                && let Some(number) = prop(&item.props, "number")
                && seen.insert((group, number.to_owned(), item.net))
            {
                pins.push(Pin {
                    part: group,
                    number: number.to_owned(),
                    name: prop(&item.props, "name").unwrap_or_default().to_owned(),
                    net: item.net,
                });
            }
        }
        for group in &scene.groups {
            for hidden in &group.props {
                if let Some(number) = hidden.key.strip_prefix("hidden_pin:")
                    && seen.insert((group.id, number.to_owned(), hidden.value.parse().ok()))
                {
                    pins.push(Pin {
                        part: group.id,
                        number: number.to_owned(),
                        name: String::new(),
                        net: hidden.value.parse().ok(),
                    });
                }
            }
        }
        // "2" comes before "10", and numbers before names.
        pins.sort_by_cached_key(|pin| {
            let number = pin.number.parse::<u32>().unwrap_or(u32::MAX);
            (pin.part, number, pin.number.clone())
        });
        Self {
            hits: HitIndex::new(scene),
            bounds,
            pins,
        }
    }

    pub fn place(&self, group: GroupId) -> Option<(&str, BBox)> {
        let (page, bounds) = self.bounds.get(&group)?;
        Some((page, *bounds))
    }

    pub fn pins_of(&self, part: GroupId) -> impl Iterator<Item = &Pin> {
        self.pins.iter().filter(move |pin| pin.part == part)
    }

    /// The pins on a net. Power symbols and flags aren't listed.
    pub fn pins_on(&self, scene: &Scene, net: NetId) -> Vec<&Pin> {
        let mut pins: Vec<(&Pin, String)> = self
            .pins
            .iter()
            .filter(|pin| pin.net == Some(net))
            .filter_map(|pin| Some((pin, scene.group(pin.part)?.label.clone())))
            .filter(|(_, label)| !label.starts_with('#'))
            .collect();
        pins.sort_by_cached_key(|(pin, label)| (natural(label), natural(&pin.number)));
        pins.into_iter().map(|(pin, _)| pin).collect()
    }

    /// What is under a point. `order` gives the drawing order of an item's
    /// layer, or `None` if it isn't shown.
    pub fn pick(
        &self,
        scene: &Scene,
        page: &str,
        point: Point,
        reach: f64,
        order: impl Fn(&Item) -> Option<i32>,
    ) -> Option<Selection> {
        let mut hits: Vec<(&Item, i32)> = self
            .hits
            .candidates(point, reach)
            .into_iter()
            .map(|i| &scene.items[i])
            .filter(|item| page_of(item) == page && prim_contains(&item.prim, point, reach))
            .filter_map(|item| Some((item, order(item)?)))
            .collect();
        // Later items are drawn over earlier ones.
        hits.sort_by_key(|(item, z)| Reverse((role_priority(item.role), *z, item.id)));
        for (item, _) in &hits {
            let part = item.group.filter(|id| {
                let kind = scene.group(*id).map(|group| group.kind);
                kind.is_some_and(|kind| kind != GroupKind::Sheet)
            });
            match (item.role, item.net, part) {
                (Role::Zone, _, _) => {}
                (Role::Pin | Role::Pad, Some(net), Some(part)) => {
                    let number = prop(&item.props, "number").unwrap_or_default();
                    return Some(Selection {
                        target: Target::Net(net),
                        pin: Some((part, number.to_owned())),
                    });
                }
                (_, Some(net), _) => return Some(Target::Net(net).into()),
                (Role::Text | Role::Field | Role::Pad, None, Some(part)) => {
                    return Some(Target::Part(part).into());
                }
                _ => {}
            }
        }
        let area = |bounds: &BBox| bounds.width() * bounds.height();
        let around = self
            .bounds
            .iter()
            .filter(|(_, (on, bounds))| on == page && bounds.contains(point))
            .min_by(|(_, (_, a)), (_, (_, b))| area(a).total_cmp(&area(b)));
        if let Some(group) = around.and_then(|(id, _)| scene.group(*id)) {
            return Some(target(group).into());
        }
        // A copper area is only meant when nothing is on it.
        let zone = hits.iter().find(|(item, _)| item.role == Role::Zone)?;
        Some(Target::Net(zone.0.net?).into())
    }
}

pub fn target(group: &Group) -> Target {
    match group.kind {
        GroupKind::Sheet => Target::Sheet(group.id),
        _ => Target::Part(group.id),
    }
}

/// Parts by reference or value, and nets by name. The best match comes first.
pub fn find(scene: &Scene, query: &str) -> Vec<Found> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return vec![];
    }
    let parts = scene.groups.iter().map(|group| Found {
        target: target(group),
        label: group.label.clone(),
        detail: prop(&group.props, "value").unwrap_or("Sheet").to_owned(),
    });
    let nets = scene
        .nets
        .iter()
        .filter(|net| is_connected(&net.name))
        .map(|net| Found {
            target: Target::Net(net.id),
            label: plain(&net.name),
            detail: "Net".to_owned(),
        });
    let mut found: Vec<_> = parts
        .filter(|part| !part.label.starts_with('#'))
        .chain(nets)
        .filter_map(|found| {
            let (label, detail) = (found.label.to_lowercase(), found.detail.to_lowercase());
            let is_net = matches!(found.target, Target::Net(_));
            let rank = if label == query {
                0
            } else if label.trim_start_matches('/').starts_with(&query) {
                1
            } else if label.contains(&query) {
                2
            } else if !is_net && detail.contains(&query) {
                3
            } else {
                return None;
            };
            Some(((rank, is_net, natural(&found.label)), found))
        })
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found.truncate(MAX_RESULTS);
    found.into_iter().map(|(_, found)| found).collect()
}

/// Sorts R2 before R10.
fn natural(text: &str) -> (String, u64, String) {
    let is_digit = |c: char| c.is_ascii_digit();
    let start = text.find(is_digit).unwrap_or(text.len());
    let (letters, rest) = text.split_at(start);
    let end = rest.find(|c| !is_digit(c)).unwrap_or(rest.len());
    let (number, rest) = rest.split_at(end);
    (
        letters.to_owned(),
        number.parse().unwrap_or(0),
        rest.to_owned(),
    )
}

/// KiCad gives a pin that goes nowhere a net of its own.
pub fn is_connected(net: &str) -> bool {
    !net.is_empty() && !net.starts_with("unconnected-(")
}

/// A name without KiCad's marks for overbars and small letters.
pub fn plain(text: &str) -> String {
    let mut plain = String::new();
    let mut open = 0;
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        match c {
            '~' | '_' | '^' if rest.peek() == Some(&'{') => {
                rest.next();
                open += 1;
            }
            '}' if open > 0 => open -= 1,
            _ => plain.push(c),
        }
    }
    plain
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn pedal(file: &str) -> Scene {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/kicad/pedal");
        crate::kicad::load(&folder.join(file), &folder)
            .unwrap()
            .scene
    }

    fn part(scene: &Scene, label: &str) -> GroupId {
        scene.groups.iter().find(|g| g.label == label).unwrap().id
    }

    fn net(scene: &Scene, selection: Option<Selection>) -> &str {
        match selection.map(|s| s.target) {
            Some(Target::Net(net)) => &scene.net(net).unwrap().name,
            other => panic!("{other:?} isn't a net"),
        }
    }

    #[test]
    fn names_lose_their_marks() {
        assert_eq!(plain("~{RESET}"), "RESET");
        assert_eq!(plain("H_{2}O^{+} a_b"), "H2O+ a_b");
        assert_eq!(plain("{x}"), "{x}");
    }

    #[test]
    fn finds_the_closest_name_first() {
        let scene = pedal("pedal.kicad_sch");
        let labels = |query: &str| -> Vec<String> {
            find(&scene, query).into_iter().map(|f| f.label).collect()
        };
        assert_eq!(labels("r2"), ["R2"]);
        assert_eq!(labels("tl072"), ["U1A", "U1B", "U1C"]);
        assert_eq!(labels("boost"), ["/BOOST"]);
        assert_eq!(labels(" "), Vec::<String>::new());
        assert!(natural("R2") < natural("R10"));
    }

    #[test]
    fn a_click_finds_what_it_points_at() {
        let scene = pedal("pedal.kicad_sch");
        let index = Index::new(&scene);
        let pick = |page: &str, point| index.pick(&scene, page, point, 0.3, |_| Some(0));

        assert_eq!(net(&scene, pick("/", [100.0, 66.04])), "/BOOST");
        // The middle of the op-amp, away from every line.
        let op_amp = part(&scene, "U1A");
        assert_eq!(
            pick("/", [82.0, 66.5]),
            Some(Target::Part(op_amp).into()),
            "inside a part"
        );
        let pin = pick("/", [77.0, 63.5]).unwrap();
        assert_eq!(pin.pin, Some((op_amp, "3".to_owned())));
        let sheet = part(&scene, "Output stage");
        assert_eq!(pick("/", [145.0, 74.0]), Some(Target::Sheet(sheet).into()));
        assert_eq!(pick("/", [40.0, 160.0]), None);
        // The same place on the other sheet.
        assert_eq!(net(&scene, pick("/Output_stage", [72.39, 50.0])), "+9V");
    }

    #[test]
    fn lists_the_pins_on_a_net() {
        let scene = pedal("pedal.kicad_sch");
        let index = Index::new(&scene);
        let boost = scene.nets.iter().find(|n| n.name == "/BOOST").unwrap().id;
        let pins: Vec<String> = index
            .pins_on(&scene, boost)
            .into_iter()
            .map(|pin| format!("{}.{}", scene.group(pin.part).unwrap().label, pin.number))
            .collect();
        // C6 is on the other sheet.
        assert_eq!(pins, ["C5.1", "C6.2", "R2.2", "U1A.1"]);
    }

    #[test]
    fn a_hidden_layer_can_not_be_clicked() {
        let scene = pedal("pedal.kicad_pcb");
        let index = Index::new(&scene);
        let front = scene.layers.iter().find(|l| l.name == "F.Cu").unwrap().id;
        let track = [146.9, 134.0];
        let pick = |front_shown: bool| {
            index.pick(&scene, "/", track, 0.05, |item| {
                (item.layer != front || front_shown).then_some(0)
            })
        };
        assert_eq!(net(&scene, pick(true)), "VREF");
        assert_ne!(pick(false), pick(true));
    }
}
