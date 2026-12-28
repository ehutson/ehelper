//! Series resistor for indicator LEDs.

use super::circuit::{Circuit, Side, Symbol, field, named, result};
use super::engine::{Calculator, Field, InputError, Inputs, Outcome};
use super::series::Series;
use crate::units::{AMP, OHM, RATIO, VOLT, WATT};

pub const CALCULATOR: Calculator = Calculator {
    id: "led-resistor",
    name: "LED resistor",
    category: "Bias and power",
    summary: "Series resistor for one or more LEDs, rounded up so the current stays at or below target.",
    fields: &[
        Field::quantity("supply", "Supply voltage", VOLT, "9"),
        Field::quantity("vf", "LED forward voltage", VOLT, "2").hint(
            "About 1.8 to 2.2 V for red, yellow and older green, 2.8 to 3.4 V for blue and white.",
        ),
        Field::quantity("current", "LED current", AMP, "2m")
            .hint("1 to 2 mA is plenty for a modern pedal LED, and saves the battery."),
        Field::quantity("count", "LEDs in series", RATIO, "1"),
    ],
    presets: &[],
    circuit: Some(circuit),
    compute,
};

fn compute(inputs: &Inputs) -> Result<Outcome, InputError> {
    let supply = inputs.positive("supply", VOLT)?;
    let current = inputs.positive("current", AMP)?;
    let vf = inputs.positive("vf", VOLT)?;
    let count = inputs.positive("count", RATIO)?;
    if count.fract() != 0.0 {
        return Err(InputError::on("count", "Must be a whole number"));
    }
    let across_resistor = supply - vf * count;
    if across_resistor <= 0.0 {
        return Err(InputError::on(
            "supply",
            "Too low to light the LEDs in series",
        ));
    }

    let exact = across_resistor / current;
    let standard = Series::E12.at_least(exact);
    let actual = across_resistor / standard;
    let power = across_resistor * actual;
    let mut outcome = Outcome::default();
    outcome.show("Exact resistor", exact, OHM);
    outcome.show("Next E12 value up", standard, OHM);
    outcome.show("Current with that value", actual, AMP);
    outcome.show("Heat in the resistor", power, WATT);
    // Twice the heat is the usual margin for a resistor's rating.
    let rating = [0.25, 0.5, 1.0, 2.0, 5.0]
        .into_iter()
        .find(|rating| *rating >= power * 2.0);
    match rating {
        Some(rating) => outcome.show("Resistor rating", rating, WATT),
        None => outcome.note("The resistor gets very hot. Use a constant-current driver instead."),
    }
    Ok(outcome)
}

fn circuit(inputs: &Inputs) -> Circuit {
    let mut circuit = Circuit::default();
    circuit
        .part(
            Symbol::Supply { at: [0.0, 0.0] },
            Side::Above,
            [field("supply")],
        )
        .wire(&[[0.0, 0.0], [0.0, 1.0], [1.0, 1.0]])
        .part(
            Symbol::Resistor {
                a: [1.0, 1.0],
                b: [6.0, 1.0],
            },
            Side::Above,
            [result("Next E12 value up")],
        )
        .wire(&[[10.0, 1.0], [11.0, 1.0], [11.0, 2.0]])
        .ground([11.0, 2.0]);
    let led = Symbol::Led {
        a: [6.0, 1.0],
        b: [10.0, 1.0],
    };
    if inputs.choice("count").trim() == "1" {
        circuit.part(led, Side::Below, [field("vf")]);
    } else {
        circuit.part(led, Side::Below, [named("each", "vf"), named("×", "count")]);
    }
    circuit
}

#[cfg(test)]
mod tests {
    use super::super::engine::run;
    use super::*;

    #[test]
    fn rounds_up_to_keep_the_current_in_check() {
        let outcome = run(&CALCULATOR, &[]).unwrap();
        assert_eq!(outcome.value("Exact resistor"), "3.5 kΩ");
        assert_eq!(outcome.value("Next E12 value up"), "3.9 kΩ");
        assert_eq!(outcome.value("Resistor rating"), "250 mW");
    }

    #[test]
    fn needs_enough_supply_voltage() {
        let error = run(&CALCULATOR, &[("vf", "3"), ("count", "3")]).unwrap_err();
        assert_eq!(error.field, "supply");
    }
}
