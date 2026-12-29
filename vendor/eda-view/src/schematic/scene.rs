//! Normalized schematic geometry using pastebom's canonical scene.

use crate::kicad::schema::{library::SymbolGraphic, schematic::Schematic};
use crate::kicad::sexp::SExp;
use crate::schematic::labels::{self, LabelKind, LabelStyle};
use crate::schematic::nets::{Nets, Node, PinName};
use crate::schematic::schematic_drawing::{self, Annotation, TitleInfo};
use crate::schematic::symbol_graphics::{body_prims, Fill};
use crate::schematic::text_variables::{self, Variables};
use crate::vector::{
    BBox, Group, GroupKind, Image, Item, Layer, LayerKind, Prim, Prop, Role, Scene, SceneKind, Side,
};
use anyhow::{anyhow, Context, Result};
use std::collections::{HashMap, HashSet};

pub(crate) fn parse_project(
    root: &str,
    files: &HashMap<String, Vec<u8>>,
    options: &crate::schematic::ExtractOptions,
) -> Result<Scene> {
    let root = resolve_path("", root)?;
    let mut normalized = HashMap::new();
    for (name, data) in files {
        let Ok(path) = resolve_path("", name) else {
            continue;
        };
        // Ambiguous entries are errors only when a visited sheet needs them.
        // Never choose a winner based on HashMap iteration order.
        normalized
            .entry(path)
            .and_modify(|value| *value = None)
            .or_insert(Some(data.as_slice()));
    }
    let mut builder = Builder::new();
    builder.frame_label = options.frame_label.clone();
    builder.variables = options.variables.clone();
    builder.labels = options.labels;
    for layer in &mut builder.scene.layers {
        layer.color = options.palette.layer_color(layer.id);
    }
    collect_page(
        &normalized,
        &root,
        PagePath {
            id: "/",
            title: "/",
            parent: None,
            instance: None,
        },
        &mut HashSet::new(),
        &mut builder,
    )?;
    builder.scene.meta.push(Prop::new("root", root));
    builder.finish();
    Ok(builder.scene)
}

fn resolve_path(parent: &str, name: &str) -> Result<String> {
    if name.starts_with('/') || name.contains('\\') || name.contains(':') {
        return Err(anyhow!("schematic paths must be relative: {name}"));
    }
    let path = format!("{parent}/{name}");
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err(anyhow!("schematic path escapes project: {name}"));
                }
            }
            _ => parts.push(part),
        }
    }
    if parts.is_empty() {
        return Err(anyhow!("empty schematic path"));
    }
    Ok(parts.join("/"))
}

fn validate_numbers(node: &SExp) -> Result<()> {
    use crate::kicad::sexp::Value;
    let number = match node.value.as_ref() {
        Some(Value::Int(value)) => Some(*value as f64),
        Some(Value::Float(value)) => Some(*value),
        _ => None,
    };
    if number.is_some_and(|value| value.abs() > 1e9) {
        return Err(anyhow!(
            "schematic numeric magnitude exceeds supported range"
        ));
    }
    for child in &node.children {
        validate_numbers(child)?;
    }
    Ok(())
}

// Layer ids. Each schematic element class gets its own layer so the viewer
// (and any theme override) can colour it independently.
const CONNECTIVITY: u16 = 0;
const SYMBOLS: u16 = 1;
const FIELDS: u16 = 2;
const SHEETS: u16 = 3;
const BODY_FILL: u16 = 4;
const PINS: u16 = 5;
const PIN_TEXT: u16 = 6;
const NO_CONNECTS: u16 = 7;
const LABELS: u16 = 8;
const GLOBAL_LABELS: u16 = 9;
const POWER: u16 = 10;
const FRAME: u16 = 11;
const FRAME_TEXT: u16 = 12;
const GRAPHICS: u16 = 13;
const NOTES: u16 = 14;
const BUSES: u16 = 15;
const NOT_FITTED: u16 = 16;

/// Default schematic palette: the Agent Portal's Tokyo Night colours, drawn
/// over the #1a1b26 canvas the schematic tab sets.
pub mod palette {
    pub type Rgba = [u8; 4];
    /// Wires and junctions (green).
    pub const WIRE: Rgba = [0x9e, 0xce, 0x6a, 255];
    /// Symbol body outlines and `(fill (type outline))` shapes (blue).
    pub const BODY: Rgba = [0x7a, 0xa2, 0xf7, 255];
    /// `(fill (type background))` bodies: the body blue at ~9% (about
    /// #23283a on the canvas), a wash under everything that never hides
    /// pins or text.
    pub const BODY_FILL: Rgba = [0x7a, 0xa2, 0xf7, 24];
    /// Pin lines (orange).
    pub const PIN: Rgba = [0xe0, 0xaf, 0x68, 255];
    /// Pin names and numbers (muted foreground).
    pub const PIN_TEXT: Rgba = [0x9a, 0xa5, 0xce, 255];
    /// Reference, value and other visible fields (teal).
    pub const FIELD: Rgba = [0x7d, 0xcf, 0xff, 255];
    /// Local net labels (foreground).
    pub const LABEL: Rgba = [0xc0, 0xca, 0xf5, 255];
    /// Global and hierarchical labels (purple, like sheets).
    pub const GLOBAL_LABEL: Rgba = [0xbb, 0x9a, 0xf7, 255];
    /// Power symbols: body, pins and value (red).
    pub const POWER: Rgba = [0xf7, 0x76, 0x8e, 255];
    /// No-connect flags (blue).
    pub const NO_CONNECT: Rgba = [0x7a, 0xa2, 0xf7, 255];
    /// Hierarchical sheet frames (purple).
    pub const SHEET: Rgba = [0xbb, 0x9a, 0xf7, 255];
    /// Page border, reference grid and title block lines (muted).
    pub const FRAME: Rgba = [0x56, 0x5f, 0x89, 255];
    /// Reference-grid labels and title block text.
    pub const FRAME_TEXT: Rgba = [0x73, 0x7a, 0xa2, 255];
    /// Free graphic lines, boxes, circles and arcs drawn on the sheet.
    pub const GRAPHICS: Rgba = [0x9a, 0xa5, 0xce, 255];
    /// Free text notes and text boxes.
    pub const NOTES: Rgba = [0xa9, 0xb1, 0xd6, 255];
    /// Buses and bus entries (teal).
    pub const BUS: Rgba = [0x7d, 0xcf, 0xff, 255];
    /// Crosses over parts that aren't fitted.
    pub const NOT_FITTED: Rgba = [0xf7, 0x76, 0x8e, 255];

    /// Overridable RGBA colours; defaults match the Tokyo Night palette.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Palette {
        pub wire: Rgba,
        pub body: Rgba,
        pub body_fill: Rgba,
        pub pin: Rgba,
        pub pin_text: Rgba,
        pub field: Rgba,
        pub label: Rgba,
        pub global_label: Rgba,
        pub power: Rgba,
        pub no_connect: Rgba,
        pub sheet: Rgba,
        pub frame: Rgba,
        pub frame_text: Rgba,
        pub graphics: Rgba,
        pub notes: Rgba,
        pub bus: Rgba,
        pub not_fitted: Rgba,
    }

    impl Default for Palette {
        fn default() -> Self {
            Self {
                wire: WIRE,
                body: BODY,
                body_fill: BODY_FILL,
                pin: PIN,
                pin_text: PIN_TEXT,
                field: FIELD,
                label: LABEL,
                global_label: GLOBAL_LABEL,
                power: POWER,
                no_connect: NO_CONNECT,
                sheet: SHEET,
                frame: FRAME,
                frame_text: FRAME_TEXT,
                graphics: GRAPHICS,
                notes: NOTES,
                bus: BUS,
                not_fitted: NOT_FITTED,
            }
        }
    }

    impl Palette {
        pub(super) fn layer_color(&self, id: u16) -> Rgba {
            [
                self.wire,
                self.body,
                self.field,
                self.sheet,
                self.body_fill,
                self.pin,
                self.pin_text,
                self.no_connect,
                self.label,
                self.global_label,
                self.power,
                self.frame,
                self.frame_text,
                self.graphics,
                self.notes,
                self.bus,
                self.not_fitted,
            ][id as usize]
        }
    }
}

struct Builder {
    scene: Scene,
    item: u32,
    group: u32,
    nets: Nets,
    /// Items on a net, by their index in the scene.
    connected: Vec<(usize, Node)>,
    /// Pins that aren't drawn: symbol, number, name and net.
    hidden_pins: Vec<(u32, String, String, Node)>,
    variables: Variables,
    labels: LabelStyle,
    /// Pages in traversal order, framed once the sheet count is known.
    pages: Vec<PageFrame>,
    frame_label: Option<String>,
}
/// What a page's drawing sheet needs: path, paper and title block values.
struct PageFrame {
    page: String,
    size: (f64, f64),
    info: TitleInfo,
}
impl Builder {
    fn new() -> Self {
        let mut scene = Scene::new(SceneKind::Schematic, true);
        // Paint order (z): page frame, sheets, body wash, graphics, wires,
        // bodies, pins, text.
        scene.layers = vec![
            layer(
                FRAME,
                "Drawing sheet",
                LayerKind::Drawing,
                1,
                palette::FRAME,
            ),
            layer(
                FRAME_TEXT,
                "Title block",
                LayerKind::Drawing,
                2,
                palette::FRAME_TEXT,
            ),
            layer(SHEETS, "Sheets", LayerKind::Sheet, 5, palette::SHEET),
            layer(
                BODY_FILL,
                "Symbol body fill",
                LayerKind::Symbol,
                6,
                palette::BODY_FILL,
            ),
            layer(
                GRAPHICS,
                "Graphics",
                LayerKind::Drawing,
                7,
                palette::GRAPHICS,
            ),
            layer(BUSES, "Buses", LayerKind::Connectivity, 9, palette::BUS),
            layer(
                CONNECTIVITY,
                "Wires",
                LayerKind::Connectivity,
                10,
                palette::WIRE,
            ),
            layer(
                NO_CONNECTS,
                "No-connects",
                LayerKind::Connectivity,
                11,
                palette::NO_CONNECT,
            ),
            layer(SYMBOLS, "Symbols", LayerKind::Symbol, 20, palette::BODY),
            layer(PINS, "Pins", LayerKind::Symbol, 21, palette::PIN),
            layer(
                POWER,
                "Power symbols",
                LayerKind::Symbol,
                22,
                palette::POWER,
            ),
            layer(PIN_TEXT, "Pin text", LayerKind::Text, 30, palette::PIN_TEXT),
            layer(FIELDS, "Fields", LayerKind::Text, 31, palette::FIELD),
            layer(LABELS, "Labels", LayerKind::Text, 32, palette::LABEL),
            layer(
                GLOBAL_LABELS,
                "Global labels",
                LayerKind::Text,
                33,
                palette::GLOBAL_LABEL,
            ),
            layer(NOTES, "Notes", LayerKind::Text, 34, palette::NOTES),
            layer(
                NOT_FITTED,
                "Not fitted",
                LayerKind::Overlay,
                40,
                palette::NOT_FITTED,
            ),
        ];
        Self {
            scene,
            item: 0,
            group: 0,
            nets: Nets::default(),
            connected: vec![],
            hidden_pins: vec![],
            variables: Variables::new(),
            labels: LabelStyle::default(),
            pages: vec![],
            frame_label: None,
        }
    }
    fn group(&mut self, kind: GroupKind, label: String, props: Vec<Prop>) -> u32 {
        self.group += 1;
        self.scene.groups.push(Group {
            id: self.group,
            kind,
            label,
            props,
        });
        self.group
    }
    fn add(
        &mut self,
        layer: u16,
        role: Role,
        prim: Prim,
        net: Option<Node>,
        group: Option<u32>,
        props: Vec<Prop>,
    ) {
        self.item += 1;
        if let Some(node) = net {
            self.connected.push((self.scene.items.len(), node));
        }
        self.scene.items.push(Item {
            id: self.item,
            layer,
            role,
            prim,
            net: None,
            group,
            props,
        })
    }
    /// Draw every page's border, reference grid and title block.
    fn frames(&mut self) {
        let pages = std::mem::take(&mut self.pages);
        let count = pages.len();
        for (i, p) in pages.into_iter().enumerate() {
            let info = TitleInfo {
                sheet: i + 1,
                sheets: count,
                frame_label: self.frame_label.clone(),
                ..p.info
            };
            let f = schematic_drawing::frame(p.size.0, p.size.1, &info);
            let props = vec![Prop::new("page", &p.page)];
            self.add(
                FRAME,
                Role::Graphic,
                Prim::Strokes {
                    strokes: f.lines,
                    width: schematic_drawing::FRAME_LINE,
                },
                None,
                None,
                props.clone(),
            );
            for spec in f.texts {
                let text = spec.text.clone();
                add_text_spec(
                    self,
                    FRAME_TEXT,
                    &p.page,
                    "",
                    &text,
                    spec,
                    None,
                    Role::Text,
                    None,
                );
            }
        }
    }
    fn finish(&mut self) {
        self.frames();
        let (of_node, nets) = std::mem::take(&mut self.nets).finish();
        for (item, node) in std::mem::take(&mut self.connected) {
            self.scene.items[item].net = Some(of_node[node]);
        }
        for (group, number, name, node) in std::mem::take(&mut self.hidden_pins) {
            let net = of_node[node].to_string();
            if let Some(group) = self.scene.groups.iter_mut().find(|g| g.id == group) {
                group
                    .props
                    .push(Prop::new(format!("hidden_pin:{number}"), net));
                group
                    .props
                    .push(Prop::new(format!("hidden_pin_name:{number}"), name));
            }
        }
        self.scene.nets = nets;
        self.scene.recompute_bbox();
        if self.scene.bbox.is_empty() {
            self.scene.bbox = BBox::default()
        }
    }
}

/// Where a page sits in the hierarchy.
#[derive(Clone, Copy)]
struct PagePath<'a> {
    /// Unique, and safe to use as a key.
    id: &'a str,
    /// The sheet names as KiCad shows them, ending in a slash.
    title: &'a str,
    parent: Option<&'a str>,
    /// The sheet identifiers KiCad stores references under.
    instance: Option<&'a str>,
}

fn collect_page(
    files: &HashMap<String, Option<&[u8]>>,
    file: &str,
    path: PagePath,
    seen: &mut HashSet<String>,
    b: &mut Builder,
) -> Result<()> {
    let page = path.id;
    if seen.contains(file) {
        b.scene.meta.push(Prop::new(
            "warning",
            format!("Skipping recursive schematic sheet {file} at {page}"),
        ));
        return Ok(());
    }
    if seen.len() >= 64 || b.pages.len() >= 512 {
        return Err(anyhow!(
            "schematic hierarchy exceeds 64 levels or 512 pages"
        ));
    }
    seen.insert(file.to_owned());
    let data = files
        .get(file)
        .ok_or_else(|| anyhow!("missing schematic: {file}"))?
        .ok_or_else(|| anyhow!("duplicate normalized project path: {file}"))?;
    let text = std::str::from_utf8(data).with_context(|| format!("reading {file}"))?;
    let tree = crate::kicad::sexp::parse(text).with_context(|| format!("parsing {file}"))?;
    validate_numbers(&tree).with_context(|| format!("parsing {file}"))?;
    let s = Schematic::new(tree, None).with_context(|| format!("parsing {file}"))?;
    let instance_path = path
        .instance
        .map(str::to_owned)
        .unwrap_or_else(|| format!("/{}", s.uuid().unwrap_or_default()));
    b.nets.add_page(page, path.title);
    for alias in s.sexp().children_named("bus_alias") {
        let members = alias.get("members").map(|m| {
            m.atoms()
                .filter_map(|name| name.as_str().map(str::to_owned))
                .collect()
        });
        if let (Some(name), Some(members)) = (alias.string_at(0), members) {
            b.nets.alias(name, members);
        }
    }
    b.scene
        .meta
        .push(Prop::new(format!("page:{page}:file"), file));
    if let Some(p) = path.parent {
        b.scene
            .meta
            .push(Prop::new(format!("page:{page}:parent"), p))
    }
    let (paper, w, h) = schematic_drawing::paper(s.sexp());
    b.scene.meta.extend([
        Prop::new(format!("page:{page}:paper"), &paper),
        Prop::new(format!("page:{page}:size"), format!("{w},{h}")),
        Prop::new(format!("page:{page}:title"), path.title),
    ]);
    let mut tb = s.title_block();
    let mut variables = b.variables.clone();
    for (name, value) in [
        ("TITLE", &tb.title),
        ("ISSUE_DATE", &tb.date),
        ("REVISION", &tb.rev),
        ("COMPANY", &tb.company),
    ] {
        variables.insert(name.into(), text_variables::expand(value, &b.variables));
    }
    for number in 1..=9 {
        let comment = tb.comments.get(&number).cloned().unwrap_or_default();
        variables.insert(
            format!("COMMENT{number}"),
            text_variables::expand(&comment, &b.variables),
        );
    }
    let name = path.title.trim_end_matches('/').rsplit('/').next();
    let short_file = file.rsplit('/').next().unwrap_or(file);
    variables.extend([
        ("SHEETPATH".into(), path.title.to_owned()),
        (
            "SHEETNAME".into(),
            name.filter(|n| !n.is_empty()).unwrap_or("Root").to_owned(),
        ),
        ("FILENAME".into(), short_file.to_owned()),
        ("PAPER".into(), paper.clone()),
    ]);
    for text in [&mut tb.title, &mut tb.date, &mut tb.rev, &mut tb.company]
        .into_iter()
        .chain(tb.comments.values_mut())
    {
        *text = text_variables::expand(text, &b.variables);
    }
    b.pages.push(PageFrame {
        page: page.to_owned(),
        size: (w, h),
        info: TitleInfo {
            title: tb.title,
            date: tb.date,
            rev: tb.rev,
            company: tb.company,
            comments: [1, 2, 3, 4].map(|k| tb.comments.get(&k).cloned().unwrap_or_default()),
            paper,
            file: short_file.to_owned(),
            sheet_path: path.title.to_owned(),
            ..Default::default()
        },
    });
    add_annotations(&s, page, &variables, b);
    for image in s.sexp().children_named("image") {
        if let (Some((x, y, _)), Some(data)) = (image.at(), image.get("data")) {
            b.scene.images.push(Image {
                page: page.to_owned(),
                center: [x, y],
                scale: image.child_f64("scale").unwrap_or(1.0),
                data: data.atoms().filter_map(|part| part.as_str()).collect(),
            });
        }
    }
    for w in s.wires() {
        let n = Some(b.nets.wire(page, w.start, w.end));
        b.add(
            CONNECTIVITY,
            Role::Wire,
            Prim::Polyline {
                points: vec![pt(w.start), pt(w.end)],
                width: width(w.stroke_width),
            },
            n,
            None,
            identity(page, &w.uuid),
        )
    }
    for j in s.junctions() {
        let n = Some(b.nets.junction(page, j.position));
        b.add(
            CONNECTIVITY,
            Role::Junction,
            Prim::Circle {
                center: pt(j.position),
                radius: if j.diameter > 0.0 {
                    j.diameter / 2.0
                } else {
                    0.45
                },
                fill: true,
                stroke: 0.0,
            },
            n,
            None,
            identity(page, &j.uuid),
        )
    }
    for n in s.no_connects() {
        let p = pt(n.position);
        b.add(
            NO_CONNECTS,
            Role::NoConnect,
            Prim::Polyline {
                points: vec![
                    [p[0] - 0.65, p[1] - 0.65],
                    [p[0] + 0.65, p[1] + 0.65],
                    [p[0], p[1]],
                    [p[0] - 0.65, p[1] + 0.65],
                    [p[0] + 0.65, p[1] - 0.65],
                ],
                width: 0.25,
            },
            None,
            None,
            identity(page, &n.uuid),
        )
    }
    for (tag, layer, kind) in [
        ("label", LABELS, LabelKind::Local),
        ("hierarchical_label", GLOBAL_LABELS, LabelKind::Hierarchical),
        ("global_label", GLOBAL_LABELS, LabelKind::Global),
    ] {
        for node in s.sexp().children_named(tag) {
            let text = text_variables::expand(node.string_at(0).unwrap_or_default(), &variables);
            let text = schematic_drawing::unescape(&text);
            let id = node
                .get("uuid")
                .and_then(|n| n.string_at(0))
                .unwrap_or_default();
            let Some((x, y, _)) = node.at() else {
                continue;
            };
            let at = (x, y);
            let net = match kind {
                LabelKind::Global => b.nets.global_label(page, at, &text),
                _ => b
                    .nets
                    .label(page, at, &text, kind == LabelKind::Hierarchical),
            };
            // A hidden label still connects.
            let Some(mut spec) = schematic_drawing::text_spec(node, &text) else {
                continue;
            };
            let shape = node.child_str("shape").unwrap_or_default();
            if let Some(outline) = labels::place(kind, shape, &mut spec, &b.labels) {
                b.add(layer, Role::Graphic, outline, net, None, identity(page, id));
            }
            add_text_spec(b, layer, page, id, &text, spec, net, Role::Label, None);
        }
    }
    for node in s.sexp().children_named("netclass_flag") {
        let id = node.child_str("uuid").unwrap_or_default();
        for prim in labels::flag(node).unwrap_or_default() {
            b.add(LABELS, Role::Graphic, prim, None, None, identity(page, id));
        }
        for field in node.children_named("property") {
            let text = text_variables::expand(field.string_at(1).unwrap_or_default(), &variables);
            if let Some(spec) = schematic_drawing::text_spec(field, &text) {
                add_text_spec(b, LABELS, page, id, &text, spec, None, Role::Field, None);
            }
        }
    }
    add_symbols(&s, page, &instance_path, &variables, b)?;
    let mut used_pages = HashSet::new();
    let sheets: Vec<_> = s
        .sheets()
        .iter()
        .map(|x| {
            let base = format!(
                "{}/{}",
                page.trim_end_matches('/'),
                segment(if x.name.is_empty() { &x.uuid } else { &x.name })
            );
            let mut child = base.clone();
            let mut suffix = 2;
            while !used_pages.insert(child.clone()) {
                child = format!("{base}~{suffix}");
                suffix += 1;
            }
            let title = format!("{}{}/", path.title, x.name);
            (x.clone(), child, title)
        })
        .collect();
    for (x, child, title) in &sheets {
        let gid = b.group(
            GroupKind::Sheet,
            if x.name.is_empty() {
                x.filename.clone()
            } else {
                x.name.clone()
            },
            vec![
                Prop::new("page", page),
                Prop::new("uuid", &x.uuid),
                Prop::new("filename", &x.filename),
                Prop::new("child_page", child),
            ],
        );
        let a = pt(x.position);
        let c = [a[0] + x.size.0, a[1] + x.size.1];
        b.add(
            SHEETS,
            Role::SheetFrame,
            Prim::Polygon {
                outer: vec![a, [c[0], a[1]], c, [a[0], c[1]]],
                holes: vec![],
                fill: false,
                stroke: 0.3,
            },
            None,
            Some(gid),
            vec![Prop::new("page", page)],
        );
        if let Some(raw) = s
            .sexp()
            .children_named("sheet")
            .find(|node| node.get("uuid").and_then(|u| u.string_at(0)) == Some(x.uuid.as_str()))
        {
            for property in raw.children_named("property") {
                let name = property.string_at(0).unwrap_or_default();
                let text = property.string_at(1).unwrap_or_default();
                let text = &match name {
                    "Sheetfile" | "Sheet file" => format!("File: {text}"),
                    _ => text_variables::expand(text, &variables),
                };
                if let Some(spec) = schematic_drawing::text_spec(property, text) {
                    add_text_spec(
                        b,
                        SHEETS,
                        page,
                        &format!("{}:{name}", x.uuid),
                        text,
                        spec,
                        None,
                        Role::Field,
                        Some(gid),
                    );
                }
            }
            for pin in raw.children_named("pin") {
                let text = &schematic_drawing::unescape(pin.string_at(0).unwrap_or_default());
                let id = pin
                    .get("uuid")
                    .and_then(|node| node.string_at(0))
                    .unwrap_or_default();
                if let Some(mut spec) = schematic_drawing::text_spec(pin, text) {
                    let at = (spec.pos[0], spec.pos[1]);
                    let net = b.nets.sheet_pin(page, at, text, child, title);
                    // The file's angle points out of the sheet.
                    spec.angle_deg += 180.0;
                    let shape = labels::seen_from_inside(pin.string_at(1).unwrap_or_default());
                    if let Some(outline) =
                        labels::place(LabelKind::Hierarchical, shape, &mut spec, &b.labels)
                    {
                        b.add(
                            SHEETS,
                            Role::Graphic,
                            outline,
                            net,
                            Some(gid),
                            identity(page, id),
                        );
                    }
                    add_text_spec(b, SHEETS, page, id, text, spec, net, Role::Label, Some(gid));
                }
            }
        }
    }
    for (x, child, title) in sheets {
        let target = match resolve_path(file.rsplit_once('/').map_or("", |(p, _)| p), &x.filename) {
            Ok(target) => target,
            Err(error) => {
                b.scene.meta.push(Prop::new(
                    "warning",
                    format!(
                        "Skipping sheet {} referenced by {file}: {error}",
                        x.filename
                    ),
                ));
                continue;
            }
        };
        if files.contains_key(&target) {
            let child_instance = format!("{instance_path}/{}", x.uuid);
            collect_page(
                files,
                &target,
                PagePath {
                    id: &child,
                    title: &title,
                    parent: Some(page),
                    instance: Some(&child_instance),
                },
                seen,
                b,
            )?
        } else {
            b.scene.meta.push(Prop::new(
                "warning",
                format!("Missing sheet {target} referenced by {file}"),
            ));
        }
    }
    seen.remove(file);
    Ok(())
}

/// Free text, graphics and buses drawn directly on a page.
fn add_annotations(s: &Schematic, page: &str, variables: &Variables, b: &mut Builder) {
    for a in schematic_drawing::annotations(s.sexp()) {
        match a {
            Annotation::Shape {
                uuid,
                outline,
                fill,
            } => {
                if let Some((kind, prim)) = fill {
                    let layer = if kind == Fill::Outline {
                        GRAPHICS
                    } else {
                        BODY_FILL
                    };
                    b.add(
                        layer,
                        Role::Graphic,
                        prim,
                        None,
                        None,
                        identity(page, &uuid),
                    );
                }
                b.add(
                    GRAPHICS,
                    Role::Graphic,
                    outline,
                    None,
                    None,
                    identity(page, &uuid),
                )
            }
            Annotation::Text { uuid, spec } => {
                let text = text_variables::expand(&spec.text, variables);
                add_text_spec(b, NOTES, page, &uuid, &text, spec, None, Role::Text, None)
            }
            Annotation::Bus { uuid, prim } => {
                if let Prim::Polyline { points, .. } = &prim {
                    b.nets.bus(page, points);
                }
                b.add(BUSES, Role::Bus, prim, None, None, identity(page, &uuid))
            }
            Annotation::BusEntry { uuid, prim } => {
                b.add(BUSES, Role::Bus, prim, None, None, identity(page, &uuid))
            }
        }
    }
}

/// Symbol bodies, pins, pin text and visible fields of one page.
fn add_symbols(
    s: &Schematic,
    page: &str,
    instance_path: &str,
    variables: &Variables,
    b: &mut Builder,
) -> Result<()> {
    let mut library_cache = HashMap::new();
    let instances: HashMap<_, _> = s
        .sexp()
        .children_named("symbol")
        .filter_map(|node| Some((node.get("uuid")?.string_at(0)?, node)))
        .collect();
    for original in s.symbols() {
        let mut inst = original.clone();
        let raw = instances.get(inst.uuid.as_str()).copied();
        if let Some(path) = raw
            .and_then(|node| node.get("instances"))
            .into_iter()
            .flat_map(|node| node.children_named("project"))
            .flat_map(|node| node.children_named("path"))
            .find(|path| path.string_at(0) == Some(instance_path))
        {
            if let Some(reference) = path.get("reference").and_then(|node| node.string_at(0)) {
                if let Some(property) = inst.properties.get_mut("Reference") {
                    property.value = reference.to_owned();
                }
            }
            if let Some(unit) = path.get("unit").and_then(|node| node.int_at(0)) {
                inst.unit = unit;
            }
        }
        let convert = raw
            .and_then(|node| node.get("convert"))
            .and_then(|node| node.int_at(0))
            .unwrap_or(1);
        // `lib_name` names this symbol's own copy when it differs from the library's.
        let lib_key = raw
            .and_then(|node| node.child_str("lib_name"))
            .unwrap_or(&inst.lib_id)
            .to_owned();
        let cache_key = (lib_key.clone(), inst.unit, convert);
        if !library_cache.contains_key(&cache_key) {
            library_cache.insert(
                cache_key.clone(),
                s.get_lib_symbol_resolved_for_unit(&lib_key, inst.unit, convert)?,
            );
        }
        let Some(lib) = library_cache.get(&cache_key).and_then(Option::as_ref) else {
            b.scene.meta.push(Prop::new(
                "warning",
                format!("Missing embedded symbol {} on {page}", inst.lib_id),
            ));
            continue;
        };
        let lib_sexp = s.get_lib_symbol(&lib_key);
        let reference = format!("{}{}", inst.reference(), unit_suffix(lib_sexp, inst.unit));
        let mut variables = variables.clone();
        for field in inst.properties.values() {
            variables.insert(field.name.clone(), field.value.clone());
            variables.insert(field.name.to_uppercase(), field.value.clone());
        }
        let field_text = |name: &str, value: &str| {
            if name == "Reference" {
                reference.clone()
            } else {
                text_variables::expand(value, &variables)
            }
        };
        let mut props = vec![
            Prop::new("page", page),
            Prop::new("uuid", &inst.uuid),
            Prop::new("lib_id", &inst.lib_id),
            Prop::new("reference", inst.reference()),
            Prop::new("value", inst.value()),
            Prop::new("footprint", inst.footprint()),
            Prop::new("dnp", inst.dnp.to_string()),
            Prop::new("in_bom", inst.in_bom.to_string()),
            Prop::new("on_board", inst.on_board.to_string()),
            Prop::new("unit", inst.unit.to_string()),
            Prop::new(
                "exclude_from_sim",
                (raw.and_then(|node| node.child_str("exclude_from_sim")) == Some("yes"))
                    .to_string(),
            ),
        ];
        props.extend(
            inst.properties
                .values()
                .map(|p| Prop::new(format!("field:{}", p.name), field_text(&p.name, &p.value))),
        );
        let gid = b.group(GroupKind::Symbol, reference.clone(), props);
        let power_scope = lib_sexp.and_then(|l| l.get("power"));
        let power = power_scope.is_some() || inst.lib_id.starts_with("power:");
        let local_power = power_scope.is_some_and(|p| p.string_at(0) == Some("local"));
        let (body_layer, pin_layer, field_layer) = if power {
            (POWER, POWER, POWER)
        } else {
            (SYMBOLS, PINS, FIELDS)
        };
        let place = |p| transform(p, inst.position, inst.rotation, &inst.mirror);
        let extra = SymbolExtras::new(lib_sexp, inst.unit, convert);
        for (i, g) in lib.graphics.iter().chain(&extra.curves).enumerate() {
            let Some(body) = body_prims(g, place, width) else {
                continue;
            };
            let props = identity(page, &format!("{}:{i}", inst.uuid));
            if let Some((fill, prim)) = body.fill {
                let fill_layer = match fill {
                    Fill::Outline => body_layer,
                    _ => BODY_FILL,
                };
                b.add(
                    fill_layer,
                    Role::SymbolBody,
                    prim,
                    None,
                    Some(gid),
                    props.clone(),
                );
            }
            b.add(
                body_layer,
                Role::SymbolBody,
                body.outline,
                None,
                Some(gid),
                props,
            );
        }
        // Lines without a width of their own don't count towards the size.
        let body = lib
            .graphics
            .iter()
            .chain(&extra.curves)
            .filter_map(|g| body_prims(g, place, |width| width.max(0.0)))
            .fold(BBox::EMPTY, |mut all, body| {
                all.union(&body.outline.bbox());
                all
            });
        for (i, node) in extra.texts.iter().enumerate() {
            let text = text_variables::expand(node.string_at(0).unwrap_or_default(), &variables);
            if let Some(mut spec) = schematic_drawing::text_spec(node, &text) {
                // Tenths of a degree here, unlike everywhere else.
                spec.angle_deg /= 10.0;
                spec.pos = place((spec.pos[0], spec.pos[1]));
                let spec = field_spec(spec, inst.rotation, &inst.mirror);
                let id = format!("{}:text{i}", inst.uuid);
                add_text_spec(
                    b,
                    body_layer,
                    page,
                    &id,
                    &text,
                    spec,
                    None,
                    Role::Text,
                    Some(gid),
                );
            }
        }
        let mut with_pins = body;
        let style = PinTextStyle::from_lib(lib_sexp);
        for pin in lib
            .pins
            .iter()
            .filter(|p| p.unit == inst.unit || p.unit == 0)
        {
            let pin_style = style.pins.get(&pin.number).cloned().unwrap_or_default();
            let at = place(pin.position);
            // KiCad joins hidden power pins to the net they are named after.
            let hidden_power = pin_style.hidden && pin.pin_type == "power_in";
            let node = if power && pin.pin_type == "power_in" {
                let value = text_variables::expand(inst.value(), &variables);
                b.nets.power_pin(page, at.into(), &value, local_power)
            } else if hidden_power && !power {
                b.nets.power_pin(page, at.into(), &pin.name, false)
            } else if power {
                // A power flag marks a net without naming it.
                b.nets.unnamed_pin(page, at.into())
            } else {
                let name = PinName {
                    number: &pin.number,
                    name: &pin.name,
                    shared: lib.pins.iter().filter(|p| p.name == pin.name).count() > 1,
                };
                b.nets.pin(page, at.into(), &reference, &name)
            };
            if pin_style.hidden {
                b.hidden_pins
                    .push((gid, pin.number.clone(), pin.name.clone(), node));
                continue;
            }
            let a = pin.rotation.to_radians();
            let end = place((
                pin.position.0 + pin.length * a.cos(),
                pin.position.1 + pin.length * a.sin(),
            ));
            let n = Some(node);
            with_pins.include(at);
            with_pins.include(end);
            let mut props = identity(page, &format!("{}:{}", inst.uuid, pin.number));
            props.extend([
                Prop::new("number", &pin.number),
                Prop::new("name", &pin.name),
                Prop::new("electrical_type", &pin.pin_type),
                Prop::new("shape", &pin.shape),
            ]);
            let mut prims = crate::schematic::pin_graphics::primitives(at, end, &pin.shape);
            if pin.pin_type == "no_connect" {
                const SIZE: f64 = 0.381;
                let corner = |x: f64, y: f64| [at[0] + x * SIZE, at[1] + y * SIZE];
                prims.push(Prim::Strokes {
                    strokes: vec![
                        vec![corner(-1.0, -1.0), corner(1.0, 1.0)],
                        vec![corner(1.0, -1.0), corner(-1.0, 1.0)],
                    ],
                    width: crate::strokes::SCH_DEFAULT_PEN,
                });
            }
            for prim in prims {
                b.add(pin_layer, Role::Pin, prim, n, Some(gid), props.clone());
            }
            if !power {
                for (role, text, spec) in
                    pin_text(&style, &pin_style, &pin.name, &pin.number, at, end)
                {
                    add_text_spec(
                        b,
                        PIN_TEXT,
                        page,
                        &format!("{}:{}:{role}", inst.uuid, pin.number),
                        text,
                        spec,
                        None,
                        Role::Text,
                        Some(gid),
                    );
                }
            }
        }
        if inst.dnp && !with_pins.is_empty() {
            let outline = if body.is_empty() { with_pins } else { body };
            b.add(
                NOT_FITTED,
                Role::Graphic,
                not_fitted_cross(outline, with_pins),
                None,
                Some(gid),
                identity(page, &inst.uuid),
            );
        }
        for p in inst.properties.values().filter(|p| p.visible) {
            let node = raw.and_then(|node| {
                node.children_named("property")
                    .find(|node| node.string_at(0) == Some(p.name.as_str()))
            });
            if let Some(spec) = node.and_then(|node| schematic_drawing::text_spec(node, &p.value)) {
                let spec = field_spec(spec, inst.rotation, &inst.mirror);
                let mut text = schematic_drawing::unescape(&field_text(&p.name, &p.value));
                if node.is_some_and(|node| node.flag("show_name")) {
                    text = format!("{}: {text}", p.name);
                }
                add_text_spec(
                    b,
                    field_layer,
                    page,
                    &format!("{}:{}", inst.uuid, p.name),
                    &text,
                    spec,
                    None,
                    Role::Field,
                    Some(gid),
                );
            }
        }
    }
    Ok(())
}

/// What the typed library symbol leaves out.
struct SymbolExtras<'a> {
    curves: Vec<SymbolGraphic>,
    texts: Vec<&'a SExp>,
}

impl<'a> SymbolExtras<'a> {
    fn new(lib: Option<&'a SExp>, unit: i64, convert: i64) -> Self {
        // Parts of a symbol are named `NAME_UNIT_STYLE`, with 0 for "all".
        let parts: Vec<&SExp> = lib
            .into_iter()
            .flat_map(|l| l.children_named("symbol"))
            .filter(|part| {
                let mut numbers = part.string_at(0).unwrap_or_default().rsplit('_');
                let mut applies = |wanted: i64| {
                    let number = numbers.next().and_then(|n| n.parse::<i64>().ok());
                    number.is_some_and(|n| n == 0 || n == wanted)
                };
                applies(convert) && applies(unit)
            })
            .collect();
        let all = |tag: &'static str| parts.iter().flat_map(move |p| p.children_named(tag));
        Self {
            curves: all("bezier")
                .filter_map(schematic_drawing::symbol_curve)
                .collect(),
            texts: all("text").collect(),
        }
    }
}

/// The cross KiCad draws over a part that isn't fitted. It covers the body and
/// a little of the pins.
fn not_fitted_cross(body: BBox, with_pins: BBox) -> Prim {
    let margin = |axis: usize| {
        (body.min[axis] - with_pins.min[axis]).max(with_pins.max[axis] - body.max[axis])
    };
    let (x, y) = (margin(0), margin(1));
    let x = (x * 0.6).max(y * 0.3);
    let y = (y * 0.6).max(x * 0.3);
    let (min, max) = (
        [body.min[0] - x, body.min[1] - y],
        [body.max[0] + x, body.max[1] + y],
    );
    Prim::Strokes {
        strokes: vec![vec![min, max], vec![[max[0], min[1]], [min[0], max[1]]]],
        width: 3.0 * 0.1524,
    }
}

/// `A`, `B` and so on for a part drawn in several units, such as a dual op-amp.
fn unit_suffix(lib: Option<&SExp>, unit: i64) -> String {
    let units = lib
        .into_iter()
        .flat_map(|l| l.children_named("symbol"))
        .filter_map(|s| s.string_at(0)?.rsplit('_').nth(1)?.parse::<i64>().ok())
        .max()
        .unwrap_or(1);
    let mut rest = unit;
    let mut suffix = String::new();
    while units > 1 && rest > 0 {
        rest -= 1;
        suffix.insert(0, char::from(b'A' + (rest % 26) as u8));
        rest /= 26;
    }
    suffix
}
#[allow(clippy::too_many_arguments)]
#[cfg(test)]
fn add_text(
    b: &mut Builder,
    layer: u16,
    page: &str,
    id: &str,
    text: &str,
    pos: (f64, f64),
    rotation: f64,
    net: Option<Node>,
    role: Role,
    group: Option<u32>,
) {
    let spec = crate::strokes::TextSpec {
        pos: [pos.0, pos.1],
        angle_deg: rotation,
        // The current schematic schema deliberately normalizes only the
        // common placement fields. Preserve KiCad's standard schematic text
        // metrics here until per-item effects are exposed by that schema.
        size: [1.27, 1.27],
        thickness: crate::strokes::SCH_DEFAULT_PEN,
        keep_upright: true,
        ..crate::strokes::TextSpec::default()
    };
    add_text_spec(b, layer, page, id, text, spec, net, role, group)
}
#[allow(clippy::too_many_arguments)]
fn add_text_spec(
    b: &mut Builder,
    layer: u16,
    page: &str,
    id: &str,
    text: &str,
    spec: crate::strokes::TextSpec,
    net: Option<Node>,
    role: Role,
    group: Option<u32>,
) {
    let pos = spec.pos;
    let rotation = spec.angle_deg;
    let strokes = crate::strokes::to_strokes(&crate::strokes::TextSpec {
        text: text.to_owned(),
        ..spec
    });
    let mut props = identity(page, id);
    props.extend([
        Prop::new("text", text),
        Prop::new("at", format!("{},{}", pos[0], pos[1])),
        Prop::new("rotation", rotation.to_string()),
    ]);
    b.add(layer, role, strokes.into_prim(), net, group, props)
}

/// Symbol-level pin text settings from the embedded library symbol:
/// `(pin_names (offset o) [hide])`, `(pin_numbers [hide])` and per-pin
/// `hide` flags and font sizes.
#[derive(Debug, Clone)]
struct PinTextStyle {
    /// Pin-name offset into the body; `None` when names are hidden.
    name_offset: Option<f64>,
    numbers: bool,
    pins: HashMap<String, PinStyle>,
}
#[derive(Debug, Clone)]
struct PinStyle {
    hidden: bool,
    name_size: f64,
    number_size: f64,
    name_hidden: bool,
    number_hidden: bool,
}
impl Default for PinStyle {
    fn default() -> Self {
        Self {
            hidden: false,
            name_size: 1.27,
            number_size: 1.27,
            name_hidden: false,
            number_hidden: false,
        }
    }
}
impl PinTextStyle {
    fn from_lib(lib: Option<&SExp>) -> Self {
        let hide = |n: Option<&SExp>| n.is_some_and(|n| n.flag("hide"));
        let names = lib.and_then(|l| l.get("pin_names"));
        let name_offset =
            (!hide(names)).then(|| names.and_then(|n| n.child_f64("offset")).unwrap_or(0.508));
        let numbers = !hide(lib.and_then(|l| l.get("pin_numbers")));
        let mut pins = HashMap::new();
        for pin in lib.into_iter().flat_map(|l| l.find_all("pin")) {
            let text = |tag| pin.get(tag);
            let size = |tag| {
                text(tag)
                    .and_then(|t| t.find("size"))
                    .and_then(|s| s.float_at(0))
                    .filter(|s| *s > 0.0)
                    .unwrap_or(1.27)
            };
            let text_hidden = |tag| hide(text(tag).and_then(|t| t.get("effects")));
            let Some(number) = text("number").and_then(|t| t.string_at(0)) else {
                continue;
            };
            pins.insert(
                number.to_owned(),
                PinStyle {
                    hidden: pin.flag("hide"),
                    name_size: size("name"),
                    number_size: size("number"),
                    name_hidden: text_hidden("name"),
                    number_hidden: text_hidden("number"),
                },
            );
        }
        Self {
            name_offset,
            numbers,
            pins,
        }
    }
}

/// KiCad pin name/number placement for a pin from connection point `at` to
/// body end `end` (scene coordinates). Names sit inside the body past
/// `end` (or above the pin when the offset is 0); numbers sit above the pin
/// (below it when names are above). Vertical pins read bottom-to-top.
fn pin_text<'a>(
    style: &PinTextStyle,
    pin: &PinStyle,
    name: &'a str,
    number: &'a str,
    at: [f64; 2],
    end: [f64; 2],
) -> Vec<(&'static str, &'a str, crate::strokes::TextSpec)> {
    use crate::strokes::{HJustify, TextSpec, VJustify};
    const GAP: f64 = 0.3;
    let (dx, dy) = (end[0] - at[0], end[1] - at[1]);
    let len = dx.hypot(dy);
    if len < 1e-9 {
        return vec![];
    }
    let (ux, uy) = (dx / len, dy / len);
    let vertical = uy.abs() > ux.abs();
    let angle = if vertical { 90.0 } else { 0.0 };
    // "Above" the pin in the text frame: screen up, or screen left when
    // the text is rotated to read upward.
    let (ax, ay) = if vertical { (-1.0, 0.0) } else { (0.0, -1.0) };
    let mid = [(at[0] + end[0]) / 2.0, (at[1] + end[1]) / 2.0];
    let spec = |pos: [f64; 2], size: f64, h, v| TextSpec {
        pos,
        size: [size, size],
        angle_deg: angle,
        justify_h: h,
        justify_v: v,
        thickness: crate::strokes::SCH_DEFAULT_PEN,
        keep_upright: true,
        ..TextSpec::default()
    };
    let mut out = vec![];
    let show_name = !name.is_empty() && name != "~" && !pin.name_hidden;
    let names_above = matches!(style.name_offset, Some(o) if o <= 0.0);
    if let (Some(offset), true) = (style.name_offset, show_name) {
        if offset > 0.0 {
            // Text runs away from the pin: rightward/upward pins start at
            // the anchor (Left), the others end at it (Right).
            let forward = if vertical { uy < 0.0 } else { ux > 0.0 };
            out.push((
                "name",
                name,
                spec(
                    [end[0] + ux * offset, end[1] + uy * offset],
                    pin.name_size,
                    if forward {
                        HJustify::Left
                    } else {
                        HJustify::Right
                    },
                    VJustify::Center,
                ),
            ));
        } else {
            out.push((
                "name",
                name,
                spec(
                    [mid[0] + ax * GAP, mid[1] + ay * GAP],
                    pin.name_size,
                    HJustify::Center,
                    VJustify::Bottom,
                ),
            ));
        }
    }
    if style.numbers && !pin.number_hidden && !number.is_empty() {
        let (pos, v) = if names_above && show_name {
            ([mid[0] - ax * GAP, mid[1] - ay * GAP], VJustify::Top)
        } else {
            ([mid[0] + ax * GAP, mid[1] + ay * GAP], VJustify::Bottom)
        };
        out.push((
            "number",
            number,
            spec(pos, pin.number_size, HJustify::Center, v),
        ));
    }
    out
}
fn identity(page: &str, id: &str) -> Vec<Prop> {
    vec![Prop::new("page", page), Prop::new("uuid", id)]
}
/// Places a library point on the page. KiCad rotates a symbol before mirroring it.
fn transform((x, y): (f64, f64), o: (f64, f64), rot: f64, mirror: &str) -> [f64; 2] {
    let (s, c) = rot.to_radians().sin_cos();
    let (mut x, mut y) = (x * c - y * s, x * s + y * c);
    match mirror {
        "x" => y = -y,
        "y" => x = -x,
        _ => {}
    }
    [r(o.0 + x), r(o.1 - y)]
}
/// Fields are stored in the symbol's own frame. This turns one to match the
/// placed symbol and keeps it readable, as KiCad does.
fn field_spec(
    mut spec: crate::strokes::TextSpec,
    rot: f64,
    mirror: &str,
) -> crate::strokes::TextSpec {
    use crate::strokes::{HJustify, VJustify};
    let (s, c) = spec.angle_deg.to_radians().sin_cos();
    let reading = transform((c, s), (0., 0.), rot, mirror);
    let down = transform((s, -c), (0., 0.), rot, mirror);
    let vertical = reading[1].abs() > reading[0].abs();
    let (flip_h, flip_v) = if vertical {
        (reading[1] > 0., down[0] < 0.)
    } else {
        (reading[0] < 0., down[1] < 0.)
    };
    spec.angle_deg = if vertical { 90. } else { 0. };
    if flip_h {
        spec.justify_h = match spec.justify_h {
            HJustify::Left => HJustify::Right,
            HJustify::Right => HJustify::Left,
            HJustify::Center => HJustify::Center,
        };
    }
    if flip_v {
        spec.justify_v = match spec.justify_v {
            VJustify::Top => VJustify::Bottom,
            VJustify::Bottom => VJustify::Top,
            VJustify::Center => VJustify::Center,
        };
    }
    spec
}
fn layer(id: u16, name: &str, kind: LayerKind, z: i32, color: [u8; 4]) -> Layer {
    Layer {
        id,
        name: name.into(),
        kind,
        side: Side::None,
        z,
        color,
        visible: true,
    }
}
fn width(w: f64) -> f64 {
    if w > 0.0 {
        w
    } else {
        crate::strokes::SCH_DEFAULT_PEN
    }
}
fn pt(p: (f64, f64)) -> [f64; 2] {
    [r(p.0), r(p.1)]
}
fn r(v: f64) -> f64 {
    (v * 1e4).round() / 1e4
}
fn segment(s: &str) -> String {
    let x: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if x.is_empty() {
        "sheet".into()
    } else {
        x
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transform_is_y_down() {
        assert_eq!(transform((2., 0.), (10., 20.), 90., ""), [10., 18.])
    }
    #[test]
    fn text_has_narrow_stroke_adapter() {
        let mut b = Builder::new();
        add_text(
            &mut b,
            LABELS,
            "/",
            "u",
            "R1",
            (2., 3.),
            0.,
            None,
            Role::Label,
            None,
        );
        assert!(matches!(b.scene.items[0].prim, Prim::Strokes { .. }));
        assert!(b.scene.items[0]
            .props
            .iter()
            .any(|p| p.key == "text" && p.value == "R1"))
    }
    const SCH: &str = r#"(kicad_sch (version 20250114) (generator "eeschema")
  (lib_symbols
    (symbol "Tesla:U1" (pin_names (offset 0.762)) (in_bom yes) (on_board yes)
      (property "Reference" "U" (at 0 0 0) (effects (font (size 1.27 1.27))))
      (symbol "U1_0_1"
        (rectangle (start -5 5) (end 5 -5) (stroke (width 0.254) (type default)) (fill (type background)))
        (polyline (pts (xy -1 0) (xy 1 1) (xy 1 -1)) (stroke (width 0) (type default)) (fill (type outline))))
      (symbol "U1_1_1"
        (pin passive line (at -10 0 0) (length 5) (name "VIN" (effects (font (size 0.95 0.95)))) (number "1" (effects (font (size 0.95 0.95)))))
        (pin power_in line (at 10 0 180) (length 5) hide (name "GND" (effects (font (size 1.27 1.27)))) (number "2" (effects (font (size 1.27 1.27))))))))
  (symbol (lib_id "Tesla:U1") (at 100 100 0) (unit 1) (in_bom yes) (on_board yes) (uuid "u-1")
    (property "Reference" "U1" (at 100 92 0) (effects (font (size 1.27 1.27))))
    (property "Value" "LM21421" (at 100 108 0) (effects (font (size 1.27 1.27))))
    (property "Footprint" "Tesla:TerminalBlock" (at 100 100 0) (effects (font (size 1.27 1.27))) (hide yes))
    (property "Datasheet" "https://example.com/ds.pdf" (at 100 100 0) (effects (font (size 1.27 1.27)) (hide yes)))))"#;

    #[test]
    fn mirroring_follows_rotation() {
        let at = |mirror| transform((2., 1.), (0., 0.), 90., mirror);
        assert_eq!(at(""), [-1., -2.]);
        assert_eq!(at("x"), [-1., 2.]);
        assert_eq!(at("y"), [1., -2.]);
    }

    fn scene() -> Scene {
        let s = Schematic::new(crate::kicad::sexp::parse(SCH).unwrap(), None).unwrap();
        let mut b = Builder::new();
        add_symbols(&s, "/", "", &Variables::new(), &mut b).unwrap();
        b.scene
    }
    fn filled(p: &Prim) -> bool {
        matches!(
            p,
            Prim::Polygon { fill: true, .. } | Prim::Circle { fill: true, .. }
        )
    }

    #[test]
    fn background_fill_is_a_wash_under_unfilled_outline() {
        let sc = scene();
        let bodies: Vec<_> = sc
            .items
            .iter()
            .filter(|i| i.role == Role::SymbolBody)
            .collect();
        // Rectangle: wash + outline; triangle: outline fill + stroke.
        assert_eq!(bodies.len(), 4);
        let wash: Vec<_> = bodies.iter().filter(|i| i.layer == BODY_FILL).collect();
        assert_eq!(wash.len(), 1);
        assert!(filled(&wash[0].prim));
        // Nothing opaque is filled on the body layer except outline fills.
        let on_body: Vec<_> = bodies.iter().filter(|i| i.layer == SYMBOLS).collect();
        assert_eq!(on_body.iter().filter(|i| filled(&i.prim)).count(), 1);
        assert!(on_body
            .iter()
            .any(|i| matches!(i.prim, Prim::Polygon { fill: false, .. })));
        // The wash layer is translucent and painted below wires and bodies.
        let layer = |id| sc.layers.iter().find(|l| l.id == id).unwrap();
        assert!(layer(BODY_FILL).color[3] < 64);
        assert!(layer(BODY_FILL).z < layer(CONNECTIVITY).z);
        assert!(layer(BODY_FILL).z < layer(SYMBOLS).z);
    }

    #[test]
    fn hidden_fields_and_pins_are_not_drawn() {
        let sc = scene();
        let texts: Vec<_> = sc
            .items
            .iter()
            .filter(|i| i.role == Role::Field)
            .filter_map(|i| i.props.iter().find(|p| p.key == "text"))
            .map(|p| p.value.as_str())
            .collect();
        assert_eq!(texts, ["U1", "LM21421"]);
        let pins: Vec<_> = sc.items.iter().filter(|i| i.role == Role::Pin).collect();
        assert_eq!(pins.len(), 1, "hidden GND pin is skipped");
    }

    #[test]
    fn pin_name_inside_body_and_number_above_pin() {
        let sc = scene();
        let pin_text = |suffix: &str| {
            sc.items
                .iter()
                .find(|i| {
                    i.layer == PIN_TEXT
                        && i.props
                            .iter()
                            .any(|p| p.key == "uuid" && p.value.ends_with(suffix))
                })
                .unwrap()
        };
        let bbox = |i: &Item| {
            let mut s = Scene::new(SceneKind::Schematic, true);
            s.items.push(i.clone());
            s.recompute_bbox();
            s.bbox
        };
        // Pin 1 runs from x=90 to x=95; the name starts inside the body.
        let name = bbox(pin_text(":1:name"));
        assert!(name.min[0] >= 95.0 && name.max[0] < 105.0);
        let number = bbox(pin_text(":1:number"));
        assert!(number.min[0] > 90.0 && number.max[0] < 95.0);
        assert!(number.max[1] < 100.0, "number sits above the pin line");
    }
}
