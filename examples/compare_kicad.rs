//! Compares our drawing of a schematic or board with KiCad's own export.
//!
//! `compare_kicad FILE EXPORTS [PICTURES]`, where EXPORTS is a folder of SVG
//! files, and for a schematic also `net.txt`, all made with `kicad-cli`.
//! PICTURES gets an image of every difference.

#[path = "../tests/support/compare.rs"]
mod compare;

use std::path::Path;
use std::{env, fs};

use eda_view::vector::{Item, LayerKind, Role, schematic};
use ehelper::kicad::{self, Kind};

fn main() {
    let args: Vec<String> = env::args().collect();
    let (file, exports) = (Path::new(&args[1]), Path::new(&args[2]));
    let drawing = kicad::load(file, file.parent().unwrap()).unwrap();
    for warning in &drawing.warnings {
        println!("  warning: {warning}");
    }
    let stem = file.file_stem().unwrap().to_str().unwrap();
    let report = |name: &str, svg: &Path, items: &[&Item], sheet| {
        let Ok(svg) = fs::read_to_string(svg) else {
            println!("  {name}: no export {}", svg.display());
            return;
        };
        let difference = compare::compare(&svg, items, 8.0, sheet);
        if difference.missing + difference.extra > 0.3 {
            println!(
                "  {name}: of {:.0} mm², missing {:.2}, extra {:.2}: {}",
                difference.total,
                difference.missing,
                difference.extra,
                difference.places.join("; ")
            );
            if let Some(pictures) = args.get(3) {
                let name = name.replace(['/', ' '], "_");
                difference.save(&Path::new(pictures).join(format!("{stem}{name}.png")));
            }
        }
    };
    let scene = &drawing.scene;
    if drawing.kind == Kind::Board {
        for layer in &scene.layers {
            let name = layer.name.split(" (").next().unwrap();
            let file = exports.join(format!("{stem}-{}.svg", name.replace('.', "_")));
            if file.exists() {
                // We draw vias once, and KiCad on every copper layer.
                let copper = layer.kind == LayerKind::Copper;
                let items: Vec<&Item> = scene
                    .items
                    .iter()
                    .filter(|i| i.layer == layer.id || copper && i.role == Role::Via)
                    .collect();
                report(name, &file, &items, None);
            }
        }
        return;
    }
    let fill = scene.layers.iter().find(|l| l.name == "Symbol body fill");
    for page in schematic::pages(scene) {
        let items: Vec<&Item> = scene
            .items
            .iter()
            .filter(|i| compare::prop(&i.props, "page") == Some(&page.path))
            .filter(|i| Some(i.layer) != fill.map(|l| l.id))
            .collect();
        let title = compare::prop(&scene.meta, &format!("page:{}:title", page.path)).unwrap();
        let sheet = title.trim_end_matches('/').replace('/', "-");
        report(
            &page.path,
            &exports.join(format!("{stem}{sheet}.svg")),
            &items,
            page.size,
        );
    }
    let Ok(netlist) = fs::read_to_string(exports.join("net.txt")) else {
        return;
    };
    let (theirs, ours) = (compare::kicad_nets(&netlist), compare::our_nets(scene));
    let mut wrong = 0;
    let mut names = 0;
    for (name, pins) in &theirs {
        match ours.iter().find(|(_, p)| *p == pins) {
            None => {
                wrong += 1;
                if wrong <= 5 {
                    let first = pins.first().unwrap();
                    let other = ours.iter().find(|(_, p)| p.contains(first));
                    println!("  net {name} {pins:?}\n   is {other:?}");
                }
            }
            Some((other, _)) if other != name => {
                names += 1;
                if names <= 5 {
                    println!("  net {name} is called {other}");
                }
            }
            Some(_) => {}
        }
    }
    println!(
        "  {} nets, {wrong} wrong, {names} named differently",
        theirs.len()
    );
}
