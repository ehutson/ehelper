//! Voltage dividers, including the half-supply bias used in most 9 V pedals.

use super::circuit::{Circuit, Side, Symbol, field, named, result};
use super::engine::{Calculator, Field, InputError, Inputs, Outcome};
use super::filter::cutoff;
use super::series::Series;
use crate::units::{AMP, FARAD, HERTZ, OHM, VOLT, WATT};

pub const CALCULATOR: Calculator = Calculator {
    id: "voltage-divider",
    name: "Voltage divider and bias supply",
    category: "Bias and power",
    summary: "Output of two resistors, with or without a load, or the resistor for a wanted voltage.",
    fields: &[
        Field::choice(
            "solve",
            "Find",
            &[("output", "Output voltage"), ("bottom", "Bottom resistor")],
        ),
        Field::quantity("vin", "Input voltage", VOLT, "9"),
        Field::quantity("top", "Top resistor", OHM, "10k"),
        Field::quantity("bottom", "Bottom resistor", OHM, "10k").when("solve", &["output"]),
        Field::quantity("vout", "Wanted voltage", VOLT, "4.5").when("solve", &["bottom"]),
        Field::quantity("load", "Load resistance", OHM, "").hint("Leave empty for no load."),
        Field::quantity("c", "Capacitor to ground", FARAD, "47u")
            .hint("Smooths the bias voltage. Leave empty if there isn't one."),
    ],
    presets: &[],
    circuit: Some(circuit),
    compute,
};

fn parallel(a: f64, b: Option<f64>) -> f64 {
    b.map_or(a, |b| a * b / (a + b))
}

fn compute(inputs: &Inputs) -> Result<Outcome, InputError> {
    let vin = inputs.positive("vin", VOLT)?;
    let top = inputs.positive("top", OHM)?;
    let load = inputs.optional("load", OHM)?;
    let capacitor = inputs.optional("c", FARAD)?;
    let mut outcome = Outcome::default();

    let bottom = if inputs.choice("solve") == "bottom" {
        let wanted = inputs.positive("vout", VOLT)?;
        if wanted >= vin {
            return Err(InputError::on("vout", "Must be below the input voltage"));
        }
        // What the bottom resistor and the load must come to together.
        let needed = top * wanted / (vin - wanted);
        let bottom = match load {
            None => needed,
            Some(load) if load > needed => needed * load / (load - needed),
            Some(_) => {
                return Err(InputError::on(
                    "load",
                    "Pulls the output below that voltage. Use a smaller top resistor",
                ));
            }
        };
        outcome.show_with_standard("Bottom resistor", bottom, OHM, Series::E24);
        Series::E24.nearest(bottom)
    } else {
        inputs.positive("bottom", OHM)?
    };

    let effective = parallel(bottom, load);
    let vout = vin * effective / (top + effective);
    outcome.show("Output voltage", vout, VOLT);
    if load.is_some() {
        outcome.show(
            "Output without the load",
            vin * bottom / (top + bottom),
            VOLT,
        );
    }
    let current = vin / (top + effective);
    outcome.show("Current from the supply", current, AMP);
    outcome.show("Output impedance", parallel(top, Some(bottom)), OHM);
    outcome.show("Heat in the top resistor", (vin - vout) * current, WATT);
    if let Some(c) = capacitor {
        let corner = cutoff(parallel(top, Some(effective)), c);
        outcome.show("Noise filtered above", corner, HERTZ);
    }
    Ok(outcome)
}

fn circuit(inputs: &Inputs) -> Circuit {
    let bottom = if inputs.choice("solve") == "bottom" {
        result("Nearest E24 value")
    } else {
        field("bottom")
    };
    let mut circuit = Circuit::default();
    circuit
        .part(
            Symbol::Supply { at: [3.0, 0.0] },
            Side::Above,
            [field("vin")],
        )
        .part(
            Symbol::Resistor {
                a: [3.0, 0.0],
                b: [3.0, 4.0],
            },
            Side::Left,
            [field("top")],
        )
        .part(
            Symbol::Resistor {
                a: [3.0, 4.0],
                b: [3.0, 8.0],
            },
            Side::Left,
            [bottom],
        )
        .ground([3.0, 8.0])
        .wire(&[[3.0, 4.0], [16.0, 4.0]])
        .join([3.0, 4.0])
        .part(
            Symbol::Output { at: [16.0, 4.0] },
            Side::Above,
            [result("Output voltage")],
        );
    for (key, x, line) in [
        ("c", 7.0, field("c")),
        ("load", 12.0, named("load", "load")),
    ] {
        if inputs.is_blank(key) {
            continue;
        }
        let (a, b) = ([x, 4.0], [x, 8.0]);
        let symbol = if key == "c" {
            Symbol::Capacitor { a, b }
        } else {
            Symbol::Resistor { a, b }
        };
        circuit.join(a).part(symbol, Side::Right, [line]).ground(b);
    }
    circuit
}

#[cfg(test)]
mod tests {
    use super::super::engine::run;
    use super::*;

    #[test]
    fn halves_the_supply() {
        let outcome = run(&CALCULATOR, &[]).unwrap();
        assert_eq!(outcome.value("Output voltage"), "4.5 V");
        assert_eq!(outcome.value("Output impedance"), "5 kΩ");
        assert_eq!(outcome.value("Current from the supply"), "450 µA");
    }

    #[test]
    fn a_load_pulls_the_output_down() {
        let outcome = run(&CALCULATOR, &[("load", "10k")]).unwrap();
        assert_eq!(outcome.value("Output voltage"), "3 V");
        assert_eq!(outcome.value("Output without the load"), "4.5 V");
    }

    #[test]
    fn solves_for_the_bottom_resistor_with_a_load() {
        let changes = [("solve", "bottom"), ("vout", "3"), ("load", "10k")];
        let outcome = run(&CALCULATOR, &changes).unwrap();
        assert_eq!(outcome.value("Bottom resistor"), "10 kΩ");
    }

    #[test]
    fn explains_impossible_targets() {
        let too_high = run(&CALCULATOR, &[("solve", "bottom"), ("vout", "9")]).unwrap_err();
        assert_eq!(too_high.field, "vout");
        let changes = [("solve", "bottom"), ("vout", "4.5"), ("load", "1k")];
        assert_eq!(run(&CALCULATOR, &changes).unwrap_err().field, "load");
    }
}
