//! Checks our drawings against KiCad's own, on a small project made for this.
//!
//! `tests/kicad/export.sh` makes the exports.

#[path = "support/compare.rs"]
mod compare;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use eda_view::vector::{Item, LayerKind, Role, schematic};
use ehelper::kicad::{self, Drawing};
use ehelper::simulation::circuit::Circuit;

/// Square millimetres. Line ends and round corners never match exactly.
const ALLOWED: f64 = 1.5;

fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/kicad/pedal")
}

fn load(name: &str) -> Drawing {
    let drawing = kicad::load(&folder().join(name), &folder()).unwrap();
    assert_eq!(drawing.warnings, Vec::<String>::new());
    drawing
}

fn check(name: &str, items: &[&Item], sheet: Option<[f64; 2]>) {
    let svg = fs::read_to_string(folder().join("exports").join(name)).unwrap();
    let difference = compare::compare(&svg, items, 8.0, sheet);
    assert!(difference.total > 1.0, "{name} is empty");
    assert!(
        difference.missing < ALLOWED && difference.extra < ALLOWED,
        "{name}: {:.2} mm² missing and {:.2} mm² extra: {}",
        difference.missing,
        difference.extra,
        difference.places.join("; ")
    );
}

#[test]
fn schematic_looks_like_kicads() {
    let scene = load("pedal.kicad_sch").scene;
    // KiCad's black and white export has no body colors.
    let fill = scene.layers.iter().find(|l| l.name == "Symbol body fill");
    let fill = fill.unwrap().id;
    let pages = schematic::pages(&scene);
    assert_eq!(pages.len(), 2);
    for (page, export) in pages.iter().zip(["pedal.svg", "pedal-Output stage.svg"]) {
        let items: Vec<&Item> = scene
            .items
            .iter()
            .filter(|i| compare::prop(&i.props, "page") == Some(&page.path) && i.layer != fill)
            .collect();
        check(export, &items, page.size);
    }
}

#[test]
fn schematic_has_kicads_nets() {
    let scene = load("pedal.kicad_sch").scene;
    let netlist = fs::read_to_string(folder().join("exports/net.txt")).unwrap();
    let mut ours = compare::our_nets(&scene);
    // KiCad lists only nets with a part on them.
    ours.retain(|_, pins| !pins.is_empty());
    assert_eq!(ours, compare::kicad_nets(&netlist));
}

#[test]
fn a_simulation_gets_kicads_connections() {
    let circuit = Circuit::from_scene(&load("pedal.kicad_sch").scene);
    let netlist = fs::read_to_string(folder().join("exports/net.txt")).unwrap();
    let ours: BTreeMap<String, BTreeSet<String>> = circuit
        .nets
        .iter()
        .map(|(net, name)| {
            let pins = circuit.pins_on(*net);
            let pins = pins.map(|(part, pin)| format!("{}.{}", part.reference, pin.number));
            (name.clone(), pins.collect())
        })
        .filter(|(_, pins): &(_, BTreeSet<String>)| !pins.is_empty())
        .collect();
    assert_eq!(ours, compare::kicad_nets(&netlist));
}

#[test]
fn board_looks_like_kicads() {
    let scene = load("pedal.kicad_pcb").scene;
    for layer in [
        "F.Cu",
        "B.Cu",
        "F.Silkscreen",
        "B.Silkscreen",
        "F.Fab",
        "B.Fab",
        "F.Courtyard",
        "Edge.Cuts",
        "User.Drawings",
    ] {
        let id = scene.layers.iter().find(|l| l.name == layer).unwrap();
        // We draw vias once, and KiCad on every copper layer.
        let vias = id.kind == LayerKind::Copper;
        let items: Vec<&Item> = scene
            .items
            .iter()
            .filter(|i| i.layer == id.id || vias && i.role == Role::Via)
            .collect();
        check(
            &format!("pedal-{}.svg", layer.replace('.', "_")),
            &items,
            None,
        );
    }
}
