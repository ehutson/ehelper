//! Turns a KiCad board into a scene that can be drawn and clicked.

use std::collections::HashMap;
use std::f64::consts::{FRAC_PI_2, PI};
use std::path::Path;

use eda_view::schematic::text_variables::{self, Variables};
use eda_view::strokes::{HJustify, TextSpec, TextStrokes, VJustify, text_width, to_strokes};
use eda_view::vector::{
    BBox, Group, GroupKind, Item, Layer, LayerId, LayerKind, Net, NetId, Point, Prim, Prop, Role,
    Scene, SceneKind, Side,
};
use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::single::SingleFloatOverlay;
use kicad_pcb::dump::{self, Nm, PadKind};
use kicad_pcb::geom;
use kicad_pcb::model::{Board, Footprint, Geom, Graphic, canonical_layer};
use kicad_pcb::sexpr::List;

use super::{Drawing, Kind, LoadError, Source, project_settings, project_variables};

/// Draw order of what goes through the whole board, above every other layer.
pub const THROUGH: i32 = 1000;

pub fn load(path: &Path) -> Result<Drawing, LoadError> {
    let (source, bytes) = Source::read(path)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let project = path.with_extension("kicad_pro");
    let settings = std::fs::read_to_string(&project).ok();
    let text = String::from_utf8_lossy(&bytes);
    let board = kicad_pcb::read_board_str(&text, &name, settings.as_deref())?;
    let mut builder = Builder::new(&board, project_variables(&project_settings(&project)));
    builder.copper(&kicad_pcb::dump(&board));
    builder.drawings();
    builder.scene.recompute_bbox();
    Ok(Drawing {
        kind: Kind::Board,
        scene: builder.scene,
        page: "/".to_owned(),
        warnings: builder.warnings,
        sources: vec![source],
    })
}

struct Builder<'a> {
    board: &'a Board,
    scene: Scene,
    layers: HashMap<String, LayerId>,
    vias: LayerId,
    holes: LayerId,
    nets: HashMap<String, NetId>,
    variables: Variables,
    warnings: Vec<String>,
}

/// Where a drawing belongs, and how to get from its own frame to the board's.
#[derive(Clone, Copy)]
struct Place<'a> {
    footprint: Option<&'a Footprint>,
    group: Option<u32>,
}

impl Place<'_> {
    const BOARD: Self = Self {
        footprint: None,
        group: None,
    };

    fn point(&self, p: dump::Point) -> Point {
        mm(self.footprint.map_or(p, |f| geom::fp_to_board(f, p)))
    }

    fn point_mm(&self, [x, y]: Point) -> Point {
        self.point([(x * 1e6).round() as Nm, (y * 1e6).round() as Nm])
    }
}

impl<'a> Builder<'a> {
    fn new(board: &'a Board, variables: Variables) -> Self {
        let mut scene = Scene::new(SceneKind::Pcb, true);
        let mut layers = HashMap::new();
        for layer in &board.layers {
            let name = canonical_layer(&layer.name);
            // Solder mask, paste and adhesive follow from the pads, and aren't drawn.
            let Some(look) = Look::of(&name) else {
                continue;
            };
            let id = scene.layers.len() as LayerId;
            let shown = match &layer.user_name {
                Some(user_name) if *user_name != name => format!("{name} ({user_name})"),
                _ => name.clone(),
            };
            layers.insert(name, id);
            scene.layers.push(Layer {
                id,
                name: shown,
                kind: look.kind,
                side: look.side,
                z: look.z,
                color: look.color,
                visible: !matches!(look.kind, LayerKind::Fabrication | LayerKind::Courtyard),
            });
        }
        let mut through = |name: &str, z: i32, color: [u8; 4]| {
            let id = scene.layers.len() as LayerId;
            scene.layers.push(Layer {
                id,
                name: name.to_owned(),
                kind: LayerKind::Drill,
                side: Side::None,
                z: THROUGH + z,
                color,
                visible: true,
            });
            id
        };
        let vias = through("Vias", 0, [227, 183, 46, 255]);
        let holes = through("Holes", 1, [0, 16, 35, 255]);
        Self {
            board,
            scene,
            layers,
            vias,
            holes,
            nets: HashMap::new(),
            variables,
            warnings: vec![],
        }
    }

    fn layer(&self, name: &str) -> Option<LayerId> {
        self.layers.get(&canonical_layer(name)).copied()
    }

    fn net(&mut self, name: Option<&String>) -> Option<NetId> {
        let name = name?;
        if let Some(id) = self.nets.get(name) {
            return Some(*id);
        }
        let id = self.nets.len() as NetId + 1;
        self.nets.insert(name.clone(), id);
        self.scene.nets.push(Net {
            id,
            name: name.clone(),
        });
        Some(id)
    }

    fn add(&mut self, layer: LayerId, role: Role, prim: Prim) -> &mut Item {
        let id = self.scene.items.len() as u32 + 1;
        self.scene.items.push(Item {
            id,
            layer,
            role,
            prim,
            net: None,
            group: None,
            props: vec![],
        });
        self.scene.items.last_mut().expect("one was just added")
    }

    fn copper(&mut self, board: &dump::BoardDump) {
        for zone in &board.zones {
            let net = self.net(zone.net.as_ref());
            for (layer, polygons) in &zone.filled {
                let Some(layer) = self.layer(layer) else {
                    continue;
                };
                for polygon in polygons {
                    let item = self.add(layer, Role::Zone, fill(polygon));
                    item.net = net;
                    item.props = vec![Prop::new("name", zone.name.clone().unwrap_or_default())];
                }
            }
        }
        for track in &board.tracks {
            let points = vec![mm(track.start), mm(track.end)];
            self.track(points, track.width, &track.layer, track.net.as_ref());
        }
        for arc in &board.arcs {
            let points = arc_points(arc.start, arc.mid, arc.end);
            let points = points.into_iter().map(mm).collect();
            self.track(points, arc.width, &arc.layer, arc.net.as_ref());
        }
        for via in &board.vias {
            let net = self.net(via.net.as_ref());
            let circle = |diameter: Nm| Prim::Circle {
                center: mm(via.position),
                radius: length(diameter) / 2.0,
                fill: true,
                stroke: 0.0,
            };
            let props = vec![
                Prop::new("diameter", format!("{} mm", length(via.diameter))),
                Prop::new("drill", format!("{} mm", length(via.drill))),
            ];
            let item = self.add(self.vias, Role::Via, circle(via.diameter));
            (item.net, item.props) = (net, props);
            self.add(self.holes, Role::Hole, circle(via.drill)).net = net;
        }

        // Matched by identifier, because the two lists are in a different order.
        let groups: HashMap<_, _> = self
            .board
            .footprints
            .iter()
            .enumerate()
            .filter_map(|(i, footprint)| Some((footprint.uuid.as_ref()?, i as u32)))
            .collect();
        for footprint in &board.footprints {
            let group = footprint
                .uuid
                .as_ref()
                .and_then(|id| groups.get(id))
                .copied();
            for pad in &footprint.pads {
                self.pad(pad, group);
            }
        }
    }

    fn track(&mut self, points: Vec<Point>, width: Nm, layer: &str, net: Option<&String>) {
        let net = self.net(net);
        if let Some(layer) = self.layer(layer) {
            let width = length(width);
            let item = self.add(layer, Role::Track, Prim::Polyline { points, width });
            item.net = net;
            item.props = vec![Prop::new("width", format!("{width} mm"))];
        }
    }

    fn pad(&mut self, pad: &dump::Pad, group: Option<u32>) {
        let net = self.net(pad.net.as_ref());
        let props = vec![Prop::new("number", &pad.number)];
        for (layer, polygons) in &pad.polygons {
            let Some(layer) = self.layer(layer) else {
                continue;
            };
            for polygon in polygons {
                let item = self.add(layer, Role::Pad, fill(polygon));
                (item.net, item.group, item.props) = (net, group, props.clone());
            }
        }
        if let Some(drill) = &pad.drill {
            let hole = Prim::Hole {
                center: mm(pad.position),
                size: mm(drill.size),
                rotation: -f64::from(pad.rotation).to_radians() / 10.0,
            };
            let item = self.add(self.holes, Role::Hole, hole);
            (item.net, item.group, item.props) = (net, group, props);
            if pad.kind == PadKind::NpThruHole {
                // Nothing else shows a hole without copper.
                let edge = Prim::Circle {
                    center: mm(pad.position),
                    radius: length(drill.size[0].max(drill.size[1])) / 2.0,
                    fill: false,
                    stroke: 0.05,
                };
                self.add(self.vias, Role::Hole, edge).group = group;
            }
        }
    }

    /// Lines and texts, on the board itself and in footprints.
    fn drawings(&mut self) {
        let board = self.board;
        for graphic in &board.graphics {
            self.graphic(graphic, Place::BOARD);
        }
        let Some(root) = board.doc.root() else {
            return;
        };
        let title = root.child("title_block");
        for (variable, field) in [
            ("TITLE", "title"),
            ("ISSUE_DATE", "date"),
            ("REVISION", "rev"),
            ("COMPANY", "company"),
        ] {
            if let Some(value) = title.and_then(|t| text_of(t, field)) {
                self.variables.insert(variable.into(), value);
            }
        }
        let variables = self.variables.clone();
        // The typed model has no text sizes, so texts come from the file itself.
        for text in root.children("gr_text") {
            self.text(text, 0, &variables, Place::BOARD);
        }
        for text_box in root.children("gr_text_box") {
            self.text_box(text_box, &variables, Place::BOARD);
        }
        for dimension in root.children("dimension") {
            self.dimension(dimension, &variables, Place::BOARD);
        }
        for (what, tag) in [
            ("Pictures", "image"),
            ("Tables", "table"),
            ("Barcodes", "barcode"),
        ] {
            if root.child(tag).is_some() {
                self.warnings
                    .push(format!("{what} on this board aren't drawn"));
            }
        }
        for (i, footprint) in board.footprints.iter().enumerate() {
            let node = footprint.node.and_then(|n| root.items.get(n)?.as_list());
            self.footprint(i as u32, footprint, node);
        }
    }

    fn footprint(&mut self, id: u32, footprint: &'a Footprint, node: Option<&List>) {
        let place = Place {
            footprint: Some(footprint),
            group: Some(id),
        };
        let value = footprint.value.clone().unwrap_or_default();
        let fields: Vec<(String, String)> = node
            .into_iter()
            .flat_map(|n| n.children("property"))
            .filter_map(|p| Some((p.arg(0)?.text(), p.arg(1)?.text())))
            .collect();
        let mut props = vec![
            Prop::new("reference", &footprint.reference),
            Prop::new("value", &value),
            Prop::new("footprint", &footprint.lib_id),
            Prop::new("side", if footprint.back { "Back" } else { "Front" }),
        ];
        if let Some(uuid) = &footprint.uuid {
            props.push(Prop::new("uuid", uuid));
        }
        props.extend(
            fields
                .iter()
                .map(|(name, value)| Prop::new(format!("field:{name}"), value)),
        );
        self.scene.groups.push(Group {
            id,
            kind: GroupKind::Footprint,
            label: footprint.reference.clone(),
            props,
        });
        for graphic in &footprint.graphics {
            self.graphic(graphic, place);
        }

        let mut variables = self.variables.clone();
        variables.extend(fields);
        variables.insert("REFERENCE".into(), footprint.reference.clone());
        variables.insert("VALUE".into(), value);
        for (tag, skip) in [("property", 1), ("fp_text", 1)] {
            for text in node.into_iter().flat_map(|n| n.children(tag)) {
                self.text(text, skip, &variables, place);
            }
        }
        for text_box in node.into_iter().flat_map(|n| n.children("fp_text_box")) {
            self.text_box(text_box, &variables, place);
        }
        // KiCad stores these in the board's frame, even inside a footprint.
        let place = Place {
            footprint: None,
            ..place
        };
        for dimension in node.into_iter().flat_map(|n| n.children("dimension")) {
            self.dimension(dimension, &variables, place);
        }
    }

    fn graphic(&mut self, graphic: &Graphic, place: Place) {
        let Some(layer) = self.layer(&graphic.layer) else {
            return;
        };
        let (points, closed) = match &graphic.geom {
            Geom::Line { start, end } => (vec![*start, *end], false),
            Geom::Arc { start, mid, end } => (arc_points(*start, *mid, *end), false),
            Geom::Circle { center, end } => {
                let (center, end) = (geom::fp(*center), geom::fp(*end));
                let radius = (center[0] - end[0]).hypot(center[1] - end[1]);
                (to_points(geom::circle(center, radius)), true)
            }
            Geom::Rect { start, end } => {
                let radius = graphic.radius.unwrap_or(0);
                (rounded_rectangle(*start, *end, radius), true)
            }
            Geom::Poly(points) => (to_points(geom::pts_points(points)), true),
            Geom::Bezier(control) => (bezier(control), false),
            Geom::Text { .. } | Geom::Other(_) => return,
        };
        let mut points: Vec<Point> = points.into_iter().map(|p| place.point(p)).collect();
        let width = length(graphic.width.unwrap_or(0));
        let prim = if closed && graphic.filled == Some(true) {
            Prim::Polygon {
                outer: points,
                holes: vec![],
                fill: true,
                stroke: width,
            }
        } else {
            if closed && let Some(first) = points.first() {
                points.push(*first);
            }
            Prim::Polyline { points, width }
        };
        self.add(layer, Role::Graphic, prim).group = place.group;
    }

    /// `skip` is how many words come before the text itself.
    fn text(&mut self, node: &List, skip: usize, variables: &Variables, place: Place) {
        let (Some(text), Some(at)) = (node.arg(skip), node.child("at")) else {
            return;
        };
        let text = text_variables::expand(&text.text(), variables);
        let position = place.point_mm([number(at, 0), number(at, 1)]);
        self.write(node, text, position, number(at, 2), place);
    }

    fn write(&mut self, node: &List, text: String, pos: Point, angle_deg: f64, place: Place) {
        let layer = node.child("layer").and_then(|l| l.arg(0));
        let (Some(layer), Some(effects)) = (
            layer.and_then(|name| self.layer(&name.text())),
            node.child("effects"),
        ) else {
            return;
        };
        if is_set(node, "hide") || is_set(effects, "hide") {
            return;
        }
        let font = effects.child("font");
        let size = text_size(font);
        // After the layer's name: `(layer "F.SilkS" knockout)`.
        let knockout = node.child("layer").is_some_and(|l| l.has_flag("knockout"));
        // KiCad stores the outlines of text in other fonts.
        if let Some(cache) = node.child("render_cache") {
            let glyphs = cache.children("polygon").map(|polygon| {
                polygon
                    .children("pts")
                    .map(|points| {
                        points
                            .children("xy")
                            .map(|p| [number(p, 0), number(p, 1)])
                            .collect()
                    })
                    .collect()
            });
            let glyphs: Vec<Vec<Vec<Point>>> = glyphs.collect();
            let shapes = if knockout {
                let rings: Vec<_> = glyphs.into_iter().flatten().collect();
                knocked_out(rings, size[1] / 9.0, angle_deg)
            } else {
                glyphs
            };
            for prim in shapes.into_iter().filter_map(shape) {
                self.add(layer, Role::Text, prim).group = place.group;
            }
            return;
        }
        let justify = effects.child("justify");
        let has = |word: &str| justify.is_some_and(|j| j.has_flag(word));
        let strokes = to_strokes(&TextSpec {
            // KiCad doesn't leave room for an empty last line.
            text: text.strip_suffix('\n').unwrap_or(&text).to_owned(),
            pos,
            size,
            thickness: font
                .and_then(|f| f.child("thickness"))
                .map_or(0.0, |t| number(t, 0)),
            angle_deg,
            justify_h: match (has("left"), has("right")) {
                (true, _) => HJustify::Left,
                (_, true) => HJustify::Right,
                _ => HJustify::Center,
            },
            justify_v: match (has("top"), has("bottom")) {
                (true, _) => VJustify::Top,
                (_, true) => VJustify::Bottom,
                _ => VJustify::Center,
            },
            mirror: has("mirror"),
            bold: font.is_some_and(|f| is_set(f, "bold")),
            italic: font.is_some_and(|f| is_set(f, "italic")),
            keep_upright: place.footprint.is_some() && !is_set(node, "unlocked"),
            ..TextSpec::default()
        });
        if strokes.strokes.is_empty() {
            return;
        }
        if knockout {
            let margin = (strokes.width / 2.0).max(size[1] / 9.0);
            let shapes = knocked_out(pen_shapes(&strokes), margin, angle_deg);
            for prim in shapes.into_iter().filter_map(shape) {
                self.add(layer, Role::Text, prim).group = place.group;
            }
        } else {
            self.add(layer, Role::Text, strokes.into_prim()).group = place.group;
        }
    }

    fn text_box(&mut self, node: &List, variables: &Variables, place: Place) {
        let corner = |name: &str| node.child(name).map(|p| [number(p, 0), number(p, 1)]);
        let (Some(text), Some(start), Some(end)) = (node.arg(0), corner("start"), corner("end"))
        else {
            self.warnings
                .push("A rotated text box on this board isn't drawn".to_owned());
            return;
        };
        let width = node
            .child("stroke")
            .and_then(|s| s.child("width"))
            .map_or(0.0, |w| number(w, 0));
        let layer = node.child("layer").and_then(|l| l.arg(0));
        if is_set(node, "border")
            && let Some(layer) = layer.and_then(|name| self.layer(&name.text()))
        {
            let corners = [start, [end[0], start[1]], end, [start[0], end[1]], start];
            let points = corners.map(|p| place.point_mm(p)).to_vec();
            self.add(layer, Role::Graphic, Prim::Polyline { points, width })
                .group = place.group;
        }
        let margin = node.child("margins").map_or(0.0, |m| number(m, 0));
        let justify = node.child("effects").and_then(|e| e.child("justify"));
        let has = |word: &str| justify.is_some_and(|j| j.has_flag(word));
        let anchor = |low: f64, high: f64, first: bool, last: bool| match (first, last) {
            (true, _) => low.min(high) + margin,
            (_, true) => low.max(high) - margin,
            _ => (low + high) / 2.0,
        };
        let position = [
            anchor(start[0], end[0], has("left"), has("right")),
            anchor(start[1], end[1], has("top"), has("bottom")),
        ];
        let angle = node.child("angle").map_or(0.0, |a| number(a, 0));
        let text = text_variables::expand(&text.text(), variables);
        self.write(node, text, place.point_mm(position), angle, place);
    }

    fn dimension(&mut self, node: &List, variables: &Variables, place: Place) {
        let kind = text_of(node, "type").unwrap_or_default();
        let points: Vec<Point> = node
            .child("pts")
            .into_iter()
            .flat_map(|p| p.children("xy"))
            .map(|p| [number(p, 0), number(p, 1)])
            .collect();
        let layer = text_of(node, "layer").and_then(|name| self.layer(&name));
        let (Some(layer), &[start, end, ..]) = (layer, points.as_slice()) else {
            return;
        };
        for text in node.children("gr_text") {
            self.text(text, 0, variables, place);
        }
        let style = |name: &str| {
            node.child("style")
                .and_then(|s| s.child(name))
                .map_or(0.0, |v| number(v, 0))
        };
        let value = |name: &str| node.child(name).map_or(0.0, |v| number(v, 0));
        let lines = match kind.as_str() {
            "aligned" => aligned_dimension(start, end, value("height"), &style),
            "orthogonal" => {
                let vertical = value("orientation") != 0.0;
                orthogonal_dimension(start, end, value("height"), vertical, &style)
            }
            "radial" => {
                let mut lines = cross(start, [style("arrow_length"), 0.0]);
                let out = direction(start, end);
                let knee = add(end, out, value("leader_length"));
                lines.extend(leader(end, knee, node, &style));
                lines
            }
            "center" => cross(start, [end[0] - start[0], end[1] - start[1]]),
            _ => {
                let tip = add(start, direction(start, end), style("extension_offset"));
                leader(tip, end, node, &style)
            }
        };
        let width = style("thickness");
        for points in lines {
            self.add(layer, Role::Graphic, Prim::Polyline { points, width })
                .group = place.group;
        }
    }
}

/// The lines of a dimension between two points, `height` away from them.
fn aligned_dimension(
    start: Point,
    end: Point,
    height: f64,
    style: &dyn Fn(&str) -> f64,
) -> Vec<Vec<Point>> {
    let [x, y] = direction(start, end);
    let side = height.signum();
    let out = [-y * side, x * side];
    let bar = [start, end].map(|p| add(p, out, height.abs()));
    dimension_lines([start, end], bar, [out, out], style)
}

/// Like [`aligned_dimension`], but measures only across or only down.
fn orthogonal_dimension(
    start: Point,
    end: Point,
    height: f64,
    vertical: bool,
    style: &dyn Fn(&str) -> f64,
) -> Vec<Vec<Point>> {
    let bar = if vertical {
        [[start[0] + height, start[1]], [start[0] + height, end[1]]]
    } else {
        [[start[0], start[1] + height], [end[0], start[1] + height]]
    };
    let out = [direction(start, bar[0]), direction(end, bar[1])];
    dimension_lines([start, end], bar, out, style)
}

fn dimension_lines(
    ends: [Point; 2],
    bar: [Point; 2],
    out: [Point; 2],
    style: &dyn Fn(&str) -> f64,
) -> Vec<Vec<Point>> {
    let mut lines = vec![bar.to_vec()];
    for i in 0..2 {
        lines.push(vec![
            add(ends[i], out[i], style("extension_offset")),
            add(bar[i], out[i], style("extension_height")),
        ]);
        lines.push(arrow(bar[i], bar[1 - i], style("arrow_length")));
    }
    lines
}

/// A line that points at `tip`, turns at `knee` and ends beside the text.
fn leader(tip: Point, knee: Point, node: &List, style: &dyn Fn(&str) -> f64) -> Vec<Vec<Point>> {
    let mut lines = vec![vec![tip, knee], arrow(tip, knee, style("arrow_length"))];
    if let Some(text) = node.child("gr_text")
        && let (Some(content), Some(at)) = (text.arg(0), text.child("at"))
    {
        let center = [number(at, 0), number(at, 1)];
        let size = text_size(text.child("effects").and_then(|e| e.child("font")));
        let width = text_width(&TextSpec {
            text: content.text(),
            size,
            ..TextSpec::default()
        });
        let half = [(width + size[0]) / 2.0, size[1] / 2.0];
        let way = [center[0] - knee[0], center[1] - knee[1]];
        // How much of the way to the center of the text is outside its box.
        let part = (0..2)
            .map(|i| 1.0 - half[i] / way[i].abs().max(1e-9))
            .fold(0.0, f64::max);
        lines.push(vec![
            knee,
            [knee[0] + way[0] * part, knee[1] + way[1] * part],
        ]);
    }
    lines
}

/// The head of an arrow at `tip`, on a line that comes from `from`.
fn arrow(tip: Point, from: Point, length: f64) -> Vec<Point> {
    /// Half the angle of KiCad's arrow heads.
    const SPREAD: f64 = 27.5;
    let [x, y] = direction(tip, from);
    let side = |turn: f64| {
        let (sin, cos) = turn.to_radians().sin_cos();
        add(tip, [x * cos - y * sin, x * sin + y * cos], length)
    };
    vec![side(SPREAD), tip, side(-SPREAD)]
}

fn cross(center: Point, [x, y]: Point) -> Vec<Vec<Point>> {
    [[x, y], [-y, x]]
        .map(|arm| vec![add(center, arm, -1.0), add(center, arm, 1.0)])
        .to_vec()
}

/// One millimetre from `a` towards `b`.
fn direction(a: Point, b: Point) -> Point {
    let (x, y) = (b[0] - a[0], b[1] - a[1]);
    let length = x.hypot(y).max(1e-9);
    [x / length, y / length]
}

/// Width and height of the letters.
fn text_size(font: Option<&List>) -> [f64; 2] {
    font.and_then(|f| f.child("size"))
        .map_or([1.0, 1.0], |s| [number(s, 1), number(s, 0)])
}

fn add(p: Point, direction: Point, distance: f64) -> Point {
    [
        p[0] + direction[0] * distance,
        p[1] + direction[1] * distance,
    ]
}

/// A filled area, from its outline and the holes in it.
fn shape(rings: Vec<Vec<Point>>) -> Option<Prim> {
    let mut rings = rings.into_iter();
    Some(Prim::Polygon {
        outer: rings.next()?,
        holes: rings.collect(),
        fill: true,
        stroke: 0.0,
    })
}

/// A box with letters cut out of it. The box is turned by `angle_deg`.
fn knocked_out(letters: Vec<Vec<Point>>, margin: f64, angle_deg: f64) -> Vec<Vec<Vec<Point>>> {
    let turn = |[x, y]: Point, degrees: f64| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        [x * cos + y * sin, y * cos - x * sin]
    };
    let mut bounds = BBox::EMPTY;
    for point in letters.iter().flatten() {
        bounds.include_padded(turn(*point, -angle_deg), margin);
    }
    let (min, max) = (bounds.min, bounds.max);
    let corners = [min, [max[0], min[1]], max, [min[0], max[1]]];
    let outline = corners.map(|corner| turn(corner, angle_deg)).to_vec();
    outline.overlay(&letters, OverlayRule::Difference, FillRule::NonZero)
}

/// The area under every stroke of a pen with a round tip.
fn pen_shapes(text: &TextStrokes) -> Vec<Vec<Point>> {
    /// Corners of each round end.
    const ROUND: usize = 8;
    text.strokes
        .iter()
        .flat_map(|stroke| stroke.windows(2))
        .map(|line| {
            let direction = (line[1][1] - line[0][1]).atan2(line[1][0] - line[0][0]);
            let end = |center: Point, facing: f64| {
                (0..=ROUND).map(move |step| {
                    let angle = facing - FRAC_PI_2 + PI * step as f64 / ROUND as f64;
                    add(center, [angle.cos(), angle.sin()], text.width / 2.0)
                })
            };
            end(line[1], direction)
                .chain(end(line[0], direction + PI))
                .collect()
        })
        .collect()
}

struct Look {
    kind: LayerKind,
    side: Side,
    z: i32,
    color: [u8; 4],
}

impl Look {
    /// KiCad's own default colors. `None` for layers that aren't drawn.
    fn of(name: &str) -> Option<Self> {
        const INNER: [[u8; 3]; 6] = [
            [127, 200, 127],
            [206, 125, 44],
            [79, 203, 203],
            [219, 98, 139],
            [167, 165, 198],
            [40, 204, 217],
        ];
        use LayerKind::*;
        let inner = name
            .strip_prefix("In")
            .and_then(|n| n.strip_suffix(".Cu")?.parse::<usize>().ok());
        let (kind, side, z, [r, g, b]) = match name {
            "F.Cu" => (Copper, Side::Front, 100, [200, 52, 52]),
            "B.Cu" => (Copper, Side::Back, -100, [77, 127, 196]),
            "F.Silkscreen" => (Silkscreen, Side::Front, 110, [242, 237, 161]),
            "B.Silkscreen" => (Silkscreen, Side::Back, -110, [232, 178, 167]),
            "F.Fab" => (Fabrication, Side::Front, 120, [175, 175, 175]),
            "B.Fab" => (Fabrication, Side::Back, -120, [88, 93, 132]),
            "F.Courtyard" => (Courtyard, Side::Front, 130, [255, 38, 226]),
            "B.Courtyard" => (Courtyard, Side::Back, -130, [38, 233, 255]),
            "Edge.Cuts" => (EdgeCuts, Side::None, THROUGH + 10, [208, 210, 205]),
            "Margin" => (EdgeCuts, Side::None, THROUGH + 9, [255, 38, 226]),
            "User.Comments" => (Drawing, Side::None, THROUGH + 11, [89, 148, 220]),
            "User.Eco1" => (Drawing, Side::None, THROUGH + 12, [180, 219, 210]),
            "User.Eco2" => (Drawing, Side::None, THROUGH + 13, [216, 200, 82]),
            _ if name.starts_with("User.") => (Drawing, Side::None, THROUGH + 14, [194, 194, 194]),
            _ => {
                let i = inner?;
                let color = INNER[i.saturating_sub(1) % INNER.len()];
                (Copper, Side::Inner, 50 - i as i32, color)
            }
        };
        Some(Self {
            kind,
            side,
            z,
            color: [r, g, b, 255],
        })
    }
}

fn length(nm: Nm) -> f64 {
    nm as f64 / 1e6
}

fn mm(p: dump::Point) -> Point {
    p.map(length)
}

fn to_points(points: Vec<[f64; 2]>) -> Vec<dump::Point> {
    points.into_iter().map(geom::ip).collect()
}

fn arc_points(start: dump::Point, mid: dump::Point, end: dump::Point) -> Vec<dump::Point> {
    to_points(geom::arc_points(
        geom::fp(start),
        geom::fp(mid),
        geom::fp(end),
    ))
}

fn fill(polygon: &dump::Polygon) -> Prim {
    let ring = |points: &Vec<dump::Point>| points.iter().copied().map(mm).collect();
    Prim::Polygon {
        outer: ring(&polygon.outer),
        holes: polygon.holes.iter().map(ring).collect(),
        fill: true,
        stroke: 0.0,
    }
}

fn rounded_rectangle(a: dump::Point, b: dump::Point, radius: Nm) -> Vec<dump::Point> {
    let (low, high) = (
        [a[0].min(b[0]), a[1].min(b[1])],
        [a[0].max(b[0]), a[1].max(b[1])],
    );
    let r = radius.clamp(0, (high[0] - low[0]).min(high[1] - low[1]) / 2);
    if r == 0 {
        return vec![low, [high[0], low[1]], high, [low[0], high[1]]];
    }
    let corners = [
        ([high[0] - r, low[1] + r], 270),
        ([high[0] - r, high[1] - r], 0),
        ([low[0] + r, high[1] - r], 90),
        ([low[0] + r, low[1] + r], 180),
    ];
    corners
        .into_iter()
        .flat_map(|(center, from)| {
            (0..=8).map(move |step| {
                let angle = (f64::from(from) + f64::from(step) * 11.25).to_radians();
                [
                    center[0] + (angle.cos() * r as f64) as Nm,
                    center[1] + (angle.sin() * r as f64) as Nm,
                ]
            })
        })
        .collect()
}

fn bezier(control: &[dump::Point; 4]) -> Vec<dump::Point> {
    const STEPS: i32 = 32;
    (0..=STEPS)
        .map(|step| {
            let t = f64::from(step) / f64::from(STEPS);
            let u = 1.0 - t;
            let weights = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            [0, 1].map(|axis| {
                let sum: f64 = (0..4).map(|i| weights[i] * control[i][axis] as f64).sum();
                sum.round() as Nm
            })
        })
        .collect()
}

fn number(list: &List, index: usize) -> f64 {
    list.arg(index).and_then(|a| a.as_f64()).unwrap_or(0.0)
}

fn text_of(list: &List, name: &str) -> Option<String> {
    Some(list.child(name)?.arg(0)?.text())
}

/// `hide` or `(hide yes)`, depending on the KiCad version.
fn is_set(list: &List, name: &str) -> bool {
    list.has_flag(name)
        || list
            .child(name)
            .is_some_and(|v| v.arg(0).is_none_or(|a| a.text() != "no"))
}
