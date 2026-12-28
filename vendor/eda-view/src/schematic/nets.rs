//! Electrical nets across a whole schematic hierarchy.
//!
//! Follows KiCad's rules: items meet at wire ends, pins and junctions; labels
//! also connect in the middle of a wire; names join a page (local and
//! hierarchical labels), a page and its parent (sheet pins), or everything
//! (global labels and power symbols). Buses are followed member by member.

use crate::vector::{Net, NetId};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// A place that can be joined to others. Resolved to a net by [`Nets::finish`].
pub(crate) type Node = usize;

type Position = (i64, i64);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Name {
    /// Label text on a page: local and hierarchical labels share it.
    Page(String, String),
    Global(String),
}

/// Where a net name comes from. Later variants win.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Source {
    Pin,
    SheetPin,
    HierarchicalLabel,
    Label,
    LocalPower,
    Power,
    Global,
}

#[derive(Debug, Clone)]
struct Candidate {
    source: Source,
    /// How deep the page is. The net takes the name nearest the root.
    depth: usize,
    name: String,
}

#[derive(Debug, Clone, Copy)]
struct Segment {
    start: Position,
    end: Position,
    node: Node,
}

#[derive(Debug, Default)]
struct Page {
    /// Sheet names from the root, as KiCad shows them: `/` or `/Power/`.
    title: String,
    points: HashMap<Position, Node>,
    wires: Vec<Segment>,
    /// Labels and junctions, which also connect in the middle of a wire.
    touching: Vec<(Position, Node)>,
    bus_points: HashMap<Position, Node>,
    buses: Vec<Segment>,
    /// Named buses: a place on the page and the name seen from there.
    bus_names: Vec<(Position, Name)>,
    /// Texts of global labels and power symbols on this page.
    global_texts: BTreeSet<String>,
}

#[derive(Debug, Default)]
pub(crate) struct Nets {
    parent: Vec<Node>,
    /// Every pin of a part, with the name it gives a net of its own.
    pins: Vec<(Node, String)>,
    names: HashMap<Name, Node>,
    candidates: Vec<(Node, Candidate)>,
    pages: BTreeMap<String, Page>,
    /// Names for groups of nets, used in `USB{NAME}`.
    aliases: HashMap<String, Vec<String>>,
}

impl Nets {
    pub fn add_page(&mut self, page: &str, title: &str) {
        self.pages.entry(page.to_owned()).or_default().title = title.to_owned();
    }

    fn node(&mut self) -> Node {
        self.parent.push(self.parent.len());
        self.parent.len() - 1
    }

    fn root(&mut self, mut node: Node) -> Node {
        while self.parent[node] != node {
            self.parent[node] = self.parent[self.parent[node]];
            node = self.parent[node];
        }
        node
    }

    fn join(&mut self, a: Node, b: Node) {
        let (a, b) = (self.root(a), self.root(b));
        self.parent[a.max(b)] = a.min(b);
    }

    fn named(&mut self, name: Name) -> Node {
        if let Some(node) = self.names.get(&name) {
            return *node;
        }
        let node = self.node();
        self.names.insert(name, node);
        node
    }

    fn page(&mut self, page: &str) -> &mut Page {
        self.pages.entry(page.to_owned()).or_default()
    }

    fn at(&mut self, page: &str, position: Position) -> Node {
        if let Some(node) = self.page(page).points.get(&position) {
            return *node;
        }
        let node = self.node();
        self.page(page).points.insert(position, node);
        node
    }

    fn suggest(&mut self, node: Node, source: Source, page: &str, name: String) {
        let depth = self.page(page).title.matches('/').count();
        self.candidates.push((
            node,
            Candidate {
                source,
                depth,
                name,
            },
        ));
    }

    pub fn wire(&mut self, page: &str, start: (f64, f64), end: (f64, f64)) -> Node {
        let (start, end) = (snap(start), snap(end));
        let node = self.at(page, start);
        let other = self.at(page, end);
        self.join(node, other);
        self.page(page).wires.push(Segment { start, end, node });
        node
    }

    pub fn junction(&mut self, page: &str, at: (f64, f64)) -> Node {
        let node = self.at(page, snap(at));
        self.page(page).touching.push((snap(at), node));
        node
    }

    /// A local or hierarchical label. Returns `None` for the name of a bus.
    pub fn label(
        &mut self,
        page: &str,
        at: (f64, f64),
        text: &str,
        hierarchical: bool,
    ) -> Option<Node> {
        let source = if hierarchical {
            Source::HierarchicalLabel
        } else {
            Source::Label
        };
        let name = Name::Page(page.to_owned(), text.to_owned());
        let shown = format!("{}{text}", self.page(page).title);
        self.any_label(page, at, text, name, source, shown)
    }

    /// Returns `None` for the name of a bus.
    pub fn global_label(&mut self, page: &str, at: (f64, f64), text: &str) -> Option<Node> {
        let name = Name::Global(text.to_owned());
        self.any_label(page, at, text, name, Source::Global, text.to_owned())
    }

    fn any_label(
        &mut self,
        page: &str,
        at: (f64, f64),
        text: &str,
        name: Name,
        source: Source,
        shown: String,
    ) -> Option<Node> {
        let position = snap(at);
        if bus_members(text).is_some() {
            let members = self.members(&name);
            for member in members {
                let title = &self.page(page).title;
                let shown = match &member {
                    Name::Page(_, text) => format!("{title}{text}"),
                    Name::Global(text) => text.clone(),
                };
                let node = self.named(member);
                self.suggest(node, source, page, shown);
            }
            self.page(page).bus_names.push((position, name));
            return None;
        }
        if source == Source::Global {
            self.page(page).global_texts.insert(text.to_owned());
        }
        let node = self.at(page, position);
        self.page(page).touching.push((position, node));
        let named = self.named(name);
        self.join(node, named);
        self.suggest(node, source, page, shown);
        Some(node)
    }

    /// A pin on a sheet symbol, which leads to the page behind it.
    pub fn sheet_pin(
        &mut self,
        page: &str,
        at: (f64, f64),
        text: &str,
        child: &str,
        child_title: &str,
    ) -> Option<Node> {
        let position = snap(at);
        if bus_members(text).is_some() {
            let name = Name::Page(child.to_owned(), text.to_owned());
            self.page(page).bus_names.push((position, name));
            return None;
        }
        let node = self.at(page, position);
        let inside = self.named(Name::Page(child.to_owned(), text.to_owned()));
        self.join(node, inside);
        self.suggest(node, Source::SheetPin, page, format!("{child_title}{text}"));
        Some(node)
    }

    pub fn alias(&mut self, name: &str, members: Vec<String>) {
        self.aliases.insert(name.to_owned(), members);
    }

    pub fn pin(&mut self, page: &str, at: (f64, f64), reference: &str, pin: &PinName) -> Node {
        let node = self.at(page, snap(at));
        self.pins
            .push((node, format!("{reference}-{}", pin.full())));
        let name = format!("Net-({reference}-{})", pin.short());
        self.suggest(node, Source::Pin, page, name);
        node
    }

    pub fn unnamed_pin(&mut self, page: &str, at: (f64, f64)) -> Node {
        self.at(page, snap(at))
    }

    /// The pin of a power symbol, or a hidden power pin of an ordinary part.
    pub fn power_pin(&mut self, page: &str, at: (f64, f64), name: &str, local: bool) -> Node {
        let node = self.at(page, snap(at));
        let (key, source, shown) = if local {
            let title = &self.page(page).title;
            let shown = format!("{title}{name}");
            let key = Name::Page(page.to_owned(), name.to_owned());
            (key, Source::LocalPower, shown)
        } else {
            self.page(page).global_texts.insert(name.to_owned());
            let key = Name::Global(name.to_owned());
            (key, Source::Power, name.to_owned())
        };
        let named = self.named(key);
        self.join(node, named);
        self.suggest(node, source, page, shown);
        node
    }

    pub fn bus(&mut self, page: &str, points: &[[f64; 2]]) {
        for pair in points.windows(2) {
            let (start, end) = (snap(pair[0].into()), snap(pair[1].into()));
            let node = self.node();
            self.page(page).buses.push(Segment { start, end, node });
            for position in [start, end] {
                match self.page(page).bus_points.get(&position).copied() {
                    Some(other) => self.join(node, other),
                    None => {
                        self.page(page).bus_points.insert(position, node);
                    }
                }
            }
        }
    }

    /// Joins everything that touches, and returns each node's net.
    pub fn finish(mut self) -> (Vec<NetId>, Vec<Net>) {
        for (id, page) in std::mem::take(&mut self.pages) {
            for text in &page.global_texts {
                let local = Name::Page(id.clone(), text.clone());
                if let Some(local) = self.names.get(&local).copied() {
                    let global = self.named(Name::Global(text.clone()));
                    self.join(local, global);
                }
            }
            for (position, node) in &page.touching {
                for wire in page.wires.iter().filter(|w| w.contains(*position)) {
                    self.join(*node, wire.node);
                }
            }
            self.join_buses(&id, &page);
        }

        let mut best: HashMap<Node, Candidate> = HashMap::new();
        for (node, candidate) in std::mem::take(&mut self.candidates) {
            let root = self.root(node);
            match best.get(&root) {
                Some(current) if !candidate.beats(current) => {}
                _ => {
                    best.insert(root, candidate);
                }
            }
        }
        // KiCad names a net with a single pin and nothing else differently.
        let mut pins: HashMap<Node, Vec<String>> = HashMap::new();
        for (node, name) in std::mem::take(&mut self.pins) {
            let root = self.root(node);
            pins.entry(root).or_default().push(name);
        }
        for (root, pins) in pins {
            if let ([pin], Some(name)) = (pins.as_slice(), best.get_mut(&root)) {
                if name.source == Source::Pin {
                    name.name = format!("unconnected-({pin})");
                }
            }
        }
        let mut nets: Vec<Net> = vec![];
        let mut ids: HashMap<Node, NetId> = HashMap::new();
        let of_node = (0..self.parent.len())
            .map(|node| {
                let root = self.root(node);
                *ids.entry(root).or_insert_with(|| {
                    let id = nets.len() as NetId + 1;
                    let name = best.remove(&root).map(|c| c.name).unwrap_or_default();
                    nets.push(Net { id, name });
                    id
                })
            })
            .collect();
        (of_node, nets)
    }

    /// Joins the members of buses that go by more than one name, such as a
    /// bus that enters a sheet.
    fn join_buses(&mut self, id: &str, page: &Page) {
        let mut groups: HashMap<Node, Vec<&Name>> = HashMap::new();
        for (position, name) in &page.bus_names {
            let touching: Vec<Node> = page
                .buses
                .iter()
                .filter(|bus| bus.contains(*position))
                .map(|bus| bus.node)
                .collect();
            for pair in touching.windows(2) {
                self.join(pair[0], pair[1]);
            }
            if let Some(node) = touching.first() {
                let root = self.root(*node);
                groups.entry(root).or_default().push(name);
            }
        }
        // Joining at a name can merge two groups, so look the roots up again.
        let mut merged: HashMap<Node, Vec<&Name>> = HashMap::new();
        for (node, names) in groups {
            let root = self.root(node);
            merged.entry(root).or_default().extend(names);
        }
        for buses in merged.into_values() {
            let mut names: Vec<_> = buses.iter().map(|bus| self.members(bus)).collect();
            let is_here = |bus: &&Name| match bus {
                Name::Page(page, _) => page == id,
                Name::Global(_) => true,
            };
            // A bus without a label of its own goes by the name of a sheet pin.
            if !buses.iter().any(is_here) {
                let own = self.members(&Name::Page(id.to_owned(), buses[0].text().to_owned()));
                for member in &own {
                    let node = self.named(member.clone());
                    let candidate = Candidate {
                        source: Source::HierarchicalLabel,
                        depth: page.title.matches('/').count(),
                        name: format!("{}{}", page.title, member.text()),
                    };
                    self.candidates.push((node, candidate));
                }
                names.insert(0, own);
            }
            let Some((first, others)) = names.split_first() else {
                continue;
            };
            for other in others {
                for (i, member) in other.iter().enumerate() {
                    let same = first.iter().find(|name| name.text() == member.text());
                    let by_place = first.get(i).filter(|_| first.len() == other.len());
                    if let Some(name) = same.or(by_place) {
                        let (a, b) = (self.named(name.clone()), self.named(member.clone()));
                        self.join(a, b);
                    }
                }
            }
        }
    }
}

impl Nets {
    fn members(&self, bus: &Name) -> Vec<Name> {
        expand_bus(bus.text(), &self.aliases)
            .unwrap_or_default()
            .into_iter()
            .map(|member| match bus {
                Name::Page(page, _) => Name::Page(page.clone(), member),
                Name::Global(_) => Name::Global(member),
            })
            .collect()
    }
}

/// How a pin is called in the name of a net.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PinName<'a> {
    pub number: &'a str,
    pub name: &'a str,
    /// Whether other pins of the part have the same name.
    pub shared: bool,
}

impl PinName<'_> {
    fn has_name(&self) -> bool {
        !self.name.is_empty() && self.name != "~" && self.name != self.number
    }

    fn short(&self) -> String {
        if self.has_name() && !self.shared {
            self.name.to_owned()
        } else {
            self.full()
        }
    }

    fn full(&self) -> String {
        if self.has_name() {
            format!("{}-Pad{}", self.name, self.number)
        } else {
            format!("Pad{}", self.number)
        }
    }
}

impl Name {
    fn text(&self) -> &str {
        match self {
            Self::Page(_, text) | Self::Global(text) => text,
        }
    }
}

impl Candidate {
    fn has_pad_number(&self) -> bool {
        self.source == Source::Pin && self.name.contains("-Pad")
    }

    fn beats(&self, other: &Self) -> bool {
        self.source
            .cmp(&other.source)
            .then(other.depth.cmp(&self.depth))
            // A pin's own name says more than its number.
            .then_with(|| other.has_pad_number().cmp(&self.has_pad_number()))
            .then_with(|| other.name.cmp(&self.name))
            .is_gt()
    }
}

impl Segment {
    fn contains(&self, (x, y): Position) -> bool {
        let ((x1, y1), (x2, y2)) = (self.start, self.end);
        let within = |v: i64, a: i64, b: i64| a.min(b) <= v && v <= a.max(b);
        if !within(x, x1, x2) || !within(y, y1, y2) {
            return false;
        }
        let (dx, dy) = ((x2 - x1) as f64, (y2 - y1) as f64);
        let cross = dx * (y - y1) as f64 - dy * (x - x1) as f64;
        // Within a micrometre of the line.
        cross.abs() <= 10.0 * dx.hypot(dy)
    }
}

/// Positions in steps of 0.1 µm, KiCad's own schematic resolution.
fn snap((x, y): (f64, f64)) -> Position {
    ((x * 1e4).round() as i64, (y * 1e4).round() as i64)
}

/// The members of `D[0..7]`, `USB{DP DM}` or a mix. `None` if it isn't a bus.
fn bus_members(text: &str) -> Option<Vec<String>> {
    expand_bus(text, &HashMap::new())
}

fn expand_bus(text: &str, aliases: &HashMap<String, Vec<String>>) -> Option<Vec<String>> {
    const MAX_MEMBERS: u32 = 4096;
    // `~{RESET}`, `V_{CC}` and `x^{2}` are formatting, not a group.
    if let Some((prefix, rest)) = text.split_once('{') {
        if !prefix.ends_with(['~', '_', '^', '$']) {
            let inside = rest.strip_suffix('}')?;
            let prefix = if prefix.is_empty() {
                String::new()
            } else {
                format!("{prefix}.")
            };
            return Some(
                inside
                    .split([' ', ','])
                    .filter(|name| !name.is_empty())
                    .flat_map(|name| match aliases.get(name) {
                        Some(members) => members.clone(),
                        None => vec![name.to_owned()],
                    })
                    .flat_map(|name| bus_members(&name).unwrap_or_else(|| vec![name]))
                    .map(|name| format!("{prefix}{name}"))
                    .collect(),
            );
        }
    }
    let open = text.rfind('[')?;
    let (inside, suffix) = text[open + 1..].split_once(']')?;
    let (first, last) = inside.split_once("..")?;
    let (first, last): (u32, u32) = (first.trim().parse().ok()?, last.trim().parse().ok()?);
    let (low, high) = (first.min(last), first.max(last));
    if high - low >= MAX_MEMBERS {
        return None;
    }
    Some(
        (low..=high)
            .map(|i| format!("{}{i}{suffix}", &text[..open]))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_buses_but_not_formatted_names() {
        assert_eq!(bus_members("D[2..0]").unwrap(), ["D0", "D1", "D2"]);
        assert_eq!(
            bus_members("USB{DP DM}").unwrap(),
            ["USB.DP", "USB.DM"].map(String::from)
        );
        for name in ["OUT", "~{RESET}", "V_{CC}", "A[1]", "D[0..4000000000]"] {
            assert_eq!(bus_members(name), None, "{name}");
        }
    }

    #[test]
    fn crossing_wires_only_connect_at_a_junction() {
        let connected = |junction: bool| {
            let mut nets = Nets::default();
            let a = nets.wire("/", (0., 0.), (10., 0.));
            let b = nets.wire("/", (5., -5.), (5., 5.));
            if junction {
                nets.junction("/", (5., 0.));
            }
            let (of_node, _) = nets.finish();
            of_node[a] == of_node[b]
        };
        assert!(!connected(false));
        assert!(connected(true));
    }

    #[test]
    fn local_names_stay_on_their_page_and_power_does_not() {
        let mut nets = Nets::default();
        nets.add_page("/", "/");
        nets.add_page("/a", "/a/");
        let one = nets.label("/", (0., 0.), "X", false).unwrap();
        let two = nets.label("/a", (0., 0.), "X", false).unwrap();
        let three = nets.power_pin("/", (5., 5.), "GND", false);
        let four = nets.power_pin("/a", (5., 5.), "GND", false);
        let (of_node, names) = nets.finish();
        assert_ne!(of_node[one], of_node[two]);
        assert_eq!(of_node[three], of_node[four]);
        assert_eq!(names[of_node[two] as usize - 1].name, "/a/X");
    }

    #[test]
    fn a_bus_keeps_its_members_through_a_sheet() {
        let mut nets = Nets::default();
        nets.bus("/", &[[0., 0.], [10., 0.]]);
        nets.label("/", (5., 0.), "A[0..1]", false);
        nets.sheet_pin("/", (10., 0.), "ADDR[0..1]", "/s", "/s/");
        let outside = nets.label("/", (20., 0.), "A1", false).unwrap();
        let inside = nets.label("/s", (0., 0.), "ADDR1", false).unwrap();
        let (of_node, _) = nets.finish();
        assert_eq!(of_node[outside], of_node[inside]);
    }
}
