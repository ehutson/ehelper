//! Compares our drawings and nets with what KiCad itself exports.

use std::collections::{BTreeMap, BTreeSet};

use eda_view::vector::{Item, Prop, Role, Scene};
use ehelper::kicad::{LayerMesh, tessellate};
use resvg::{tiny_skia, usvg};

/// How far apart, in millimetres, two drawings of the same thing may be.
const TOLERANCE: f64 = 0.2;

/// Where one drawing has ink that the other lacks.
pub struct Difference {
    /// Square millimetres KiCad draws and we don't.
    pub missing: f64,
    /// Square millimetres we draw and KiCad doesn't.
    pub extra: f64,
    /// Square millimetres KiCad draws.
    pub total: f64,
    /// A few places to look at.
    pub places: Vec<String>,
    masks: [Mask; 2],
}

#[derive(Clone)]
struct Mask {
    width: usize,
    height: usize,
    ink: Vec<bool>,
}

/// `per_mm` is the resolution to compare at. For a sheet with a title block,
/// `sheet` is its size.
pub fn compare(svg: &str, items: &[&Item], per_mm: f64, sheet: Option<[f64; 2]>) -> Difference {
    let mut kicad = kicad_mask(svg, per_mm);
    if let Some([width, height]) = sheet {
        // KiCad signs the title block with its version, and we don't.
        let pixel = |mm: f64| (mm * per_mm) as usize;
        for y in pixel(height - 15.2)..pixel(height - 12.3) {
            let row = y * kicad.width;
            kicad.ink[row + pixel(width - 119.7)..row + pixel(width - 37.0)].fill(false);
        }
    }
    let ours = our_mask(&tessellate(items.iter().copied()), &kicad, per_mm);
    let reach = (TOLERANCE * per_mm).round() as usize;
    let area = |ink: &[bool]| ink.iter().filter(|i| **i).count() as f64 / per_mm / per_mm;
    let without = |a: &Mask, b: &Mask| -> Vec<bool> {
        let near = b.grown(reach);
        a.ink.iter().zip(near.ink).map(|(a, b)| *a && !b).collect()
    };
    let missing = without(&kicad, &ours);
    let extra = without(&ours, &kicad);
    let mut places = vec![];
    for (what, ink) in [("missing", &missing), ("extra", &extra)] {
        let mut cells: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        for (i, _) in ink.iter().enumerate().filter(|(_, ink)| **ink) {
            let cell = |v: usize| (v as f64 / per_mm / 5.0) as usize;
            *cells
                .entry((cell(i % kicad.width), cell(i / kicad.width)))
                .or_default() += 1;
        }
        let mut cells: Vec<_> = cells.into_iter().collect();
        cells.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        places.extend(cells.iter().take(4).map(|((x, y), count)| {
            let area = *count as f64 / per_mm / per_mm;
            format!("{what} {area:.2} mm² near {},{}", x * 5 + 2, y * 5 + 2)
        }));
    }
    Difference {
        missing: area(&missing),
        extra: area(&extra),
        total: area(&kicad.ink),
        places,
        masks: [kicad, ours],
    }
}

impl Difference {
    /// Red is only in KiCad's drawing, blue only in ours.
    #[allow(dead_code)]
    pub fn save(&self, path: &std::path::Path) {
        let [kicad, ours] = &self.masks;
        let mut image = image::RgbImage::new(kicad.width as u32, kicad.height as u32);
        for (pixel, (a, b)) in image.pixels_mut().zip(kicad.ink.iter().zip(&ours.ink)) {
            pixel.0 = match (a, b) {
                (true, true) => [150, 150, 150],
                (true, false) => [230, 0, 0],
                (false, true) => [0, 60, 255],
                (false, false) => [255, 255, 255],
            };
        }
        image.save(path).unwrap();
    }
}

impl Mask {
    /// Also covers everything within `reach` pixels, sideways and up and down.
    fn grown(&self, reach: usize) -> Self {
        let pass = |ink: &[bool], step: usize, count: usize, starts: Vec<usize>| {
            let mut out = vec![false; ink.len()];
            for start in starts {
                let mut last = None;
                for i in 0..count {
                    if ink[start + i * step] {
                        last = Some(i);
                    }
                    if last.is_some_and(|l| i - l <= reach) {
                        out[start + i * step] = true;
                    }
                }
                let mut next = None;
                for i in (0..count).rev() {
                    if ink[start + i * step] {
                        next = Some(i);
                    }
                    if next.is_some_and(|n| n - i <= reach) {
                        out[start + i * step] = true;
                    }
                }
            }
            out
        };
        let rows = (0..self.height).map(|y| y * self.width).collect();
        let across = pass(&self.ink, 1, self.width, rows);
        let ink = pass(&across, self.width, self.height, (0..self.width).collect());
        Self { ink, ..*self }
    }
}

fn kicad_mask(svg: &str, per_mm: f64) -> Mask {
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).unwrap();
    // usvg turns millimetres into pixels at 96 per inch.
    let to_mm = 25.4 / 96.0;
    let size = tree.size();
    let pixels = |v: f32| (f64::from(v) * to_mm * per_mm).ceil() as u32;
    let mut picture = tiny_skia::Pixmap::new(pixels(size.width()), pixels(size.height())).unwrap();
    let scale = (to_mm * per_mm) as f32;
    let transform = tiny_skia::Transform::from_scale(scale, scale);
    resvg::render(&tree, transform, &mut picture.as_mut());
    Mask {
        width: picture.width() as usize,
        height: picture.height() as usize,
        // Holes and backgrounds are white.
        ink: picture
            .pixels()
            .iter()
            .map(|p| p.alpha() > 40 && p.demultiply().red() < 128)
            .collect(),
    }
}

/// Fills the very triangles that the app draws.
fn our_mask(mesh: &LayerMesh, like: &Mask, per_mm: f64) -> Mask {
    let mut mask = Mask {
        ink: vec![false; like.ink.len()],
        ..*like
    };
    let points: Vec<[f64; 2]> = mesh
        .positions((1.1 / per_mm) as f32)
        .map(|p| p.map(|v| f64::from(v) * per_mm - 0.5))
        .collect();
    for triangle in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = [0, 1, 2].map(|i| points[triangle[i] as usize]);
        let bounds = |axis: usize, limit: usize| {
            let low = a[axis].min(b[axis]).min(c[axis]).ceil().max(0.0) as usize;
            let high = a[axis].max(b[axis]).max(c[axis]).floor();
            low..(if high < 0.0 { 0 } else { high as usize + 1 }).min(limit)
        };
        let side = |p: [f64; 2], q: [f64; 2], x: f64, y: f64| {
            (q[0] - p[0]) * (y - p[1]) - (q[1] - p[1]) * (x - p[0])
        };
        for y in bounds(1, mask.height) {
            for x in bounds(0, mask.width) {
                let (px, py) = (x as f64, y as f64);
                let sides = [side(a, b, px, py), side(b, c, px, py), side(c, a, px, py)];
                if sides.iter().all(|s| *s >= 0.0) || sides.iter().all(|s| *s <= 0.0) {
                    mask.ink[y * mask.width + x] = true;
                }
            }
        }
    }
    mask
}

pub type NetPins = BTreeMap<String, BTreeSet<String>>;

/// Net name to `R1.2` pins, from `kicad-cli sch export netlist`.
pub fn kicad_nets(netlist: &str) -> NetPins {
    let tree = eda_view::kicad::sexp::parse(netlist).unwrap();
    let nets = tree.get("nets").unwrap();
    nets.children_named("net")
        .map(|net| {
            let pins = net.children_named("node").map(|node| {
                let part = |name| node.child_str(name).unwrap_or_default().to_owned();
                format!("{}.{}", part("ref"), part("pin"))
            });
            let name = net.child_str("name").unwrap_or_default();
            let name = name.replace("{slash}", "/");
            (name, pins.collect())
        })
        .collect()
}

pub fn our_nets(scene: &Scene) -> NetPins {
    let mut pins: BTreeMap<u32, BTreeSet<String>> = BTreeMap::new();
    let reference = |props: &[Prop]| {
        let reference = prop(props, "reference")?;
        // Power symbols and other parts that KiCad leaves out of a netlist.
        let listed = !reference.starts_with('#') && prop(props, "on_board") != Some("false");
        listed.then(|| reference.to_owned())
    };
    for item in scene.items.iter().filter(|item| item.role == Role::Pin) {
        if let (Some(net), Some(number), Some(group)) = (
            item.net,
            prop(&item.props, "number"),
            item.group.and_then(|id| scene.group(id)),
        ) && let Some(reference) = reference(&group.props)
        {
            pins.entry(net)
                .or_default()
                .insert(format!("{reference}.{number}"));
        }
    }
    for group in &scene.groups {
        for hidden in &group.props {
            if let Some(number) = hidden.key.strip_prefix("hidden_pin:")
                && let Some(reference) = reference(&group.props)
            {
                pins.entry(hidden.value.parse().unwrap())
                    .or_default()
                    .insert(format!("{reference}.{number}"));
            }
        }
    }
    let mut named = NetPins::new();
    for (id, pins) in pins {
        let name = scene.net(id).map_or("", |net| &net.name);
        // Two nets with one name would hide a mistake.
        let mut key = name.to_owned();
        while named.contains_key(&key) {
            key.push('\'');
        }
        named.insert(key, pins);
    }
    named
}

pub fn prop<'a>(props: &'a [Prop], key: &str) -> Option<&'a str> {
    let prop = props.iter().find(|prop| prop.key == key)?;
    Some(prop.value.as_str())
}
