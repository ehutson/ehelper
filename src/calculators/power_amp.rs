//! Output power and heatsink for solid-state class AB amplifiers and chip amps.

use std::f64::consts::PI;

use super::circuit::{Circuit, Side, Symbol, field, text};
use super::engine::{Calculator, Field, InputError, Inputs, Outcome, to_db};
use crate::units::{AMP, CELSIUS, CELSIUS_PER_WATT, DECIBEL, OHM, VOLT, WATT};

pub const CALCULATOR: Calculator = Calculator {
    id: "power-amp",
    name: "Power amp and heatsink",
    category: "Bias and power",
    summary: "Clean power into a speaker, worst-case heat and the heatsink for a class AB amp.",
    fields: &[
        Field::quantity("supply", "Total supply", VOLT, "50")
            .hint("Rail to rail under load. For ±25 V, enter 50."),
        Field::choice(
            "output",
            "Output",
            &[("single", "Single-ended"), ("bridged", "Bridged")],
        ),
        Field::quantity("load", "Speaker", OHM, "8"),
        Field::quantity("loss", "Swing lost at each rail", VOLT, "2.5")
            .hint("From the datasheet. Chip amps lose about 2 to 3 V."),
        Field::quantity("quiescent", "Idle current", AMP, "50m"),
        Field::quantity("sensitivity", "Input for full power, RMS", VOLT, "1"),
        Field::quantity("tj", "Highest junction temperature", CELSIUS, "125")
            .hint("Stay below the datasheet limit, which is usually 150 °C."),
        Field::quantity("ta", "Air temperature in the case", CELSIUS, "40"),
        Field::quantity("rth", "Junction to heatsink", CELSIUS_PER_WATT, "1.2")
            .hint("Junction-to-case resistance from the datasheet, plus about 0.2 to 0.5 for the pad or grease."),
    ],
    presets: &[],
    circuit: Some(circuit),
    compute,
};

fn compute(inputs: &Inputs) -> Result<Outcome, InputError> {
    let supply = inputs.positive("supply", VOLT)?;
    let load = inputs.positive("load", OHM)?;
    let loss = inputs.zero_or_more("loss", VOLT)?;
    let quiescent = inputs.zero_or_more("quiescent", AMP)?;
    let sensitivity = inputs.positive("sensitivity", VOLT)?;
    let junction = inputs.any("tj", CELSIUS)?;
    let ambient = inputs.any("ta", CELSIUS)?;
    let to_heatsink = inputs.zero_or_more("rth", CELSIUS_PER_WATT)?;

    let bridged = inputs.choice("output") == "bridged";
    let (available, lost) = if bridged {
        (supply, 2.0 * loss)
    } else {
        (supply / 2.0, loss)
    };
    let peak = available - lost;
    if peak <= 0.0 {
        return Err(InputError::on(
            "loss",
            "Leaves no output swing at this supply",
        ));
    }
    if junction <= ambient {
        return Err(InputError::on("tj", "Must be above the air temperature"));
    }

    let rms = peak / 2f64.sqrt();
    let power = rms * rms / load;
    // Class AB runs hottest on a sine wave at 2/π of full swing.
    let heat = 2.0 * available * available / (PI * PI * load) + supply * quiescent;
    let heatsink = (junction - ambient) / heat - to_heatsink;

    let mut outcome = Outcome::default();
    outcome.show("Clean power", power, WATT);
    outcome.show("Peak speaker current", peak / load, AMP);
    outcome.show("Gain needed", to_db(rms / sensitivity), DECIBEL);
    outcome.show("Worst-case heat", heat, WATT);
    if heatsink > 0.0 {
        outcome.show("Heatsink, at most", heatsink, CELSIUS_PER_WATT);
    } else {
        outcome.show_text("Heatsink", "No heatsink is big enough");
        outcome.note("Lower the supply, use a higher-impedance speaker, or share the heat between more devices.");
    }
    outcome.note(
        "This assumes all the heat is in one package. Power above clean is higher, but clipped.",
    );
    Ok(outcome)
}

fn circuit(inputs: &Inputs) -> Circuit {
    let bridged = inputs.choice("output") == "bridged";
    let speaker = |a, b| Symbol::Speaker { a, b };
    let mut circuit = Circuit::default();
    let amplifier = |circuit: &mut Circuit, y: f32| {
        circuit
            .wire(&[[0.0, y], [2.0, y]])
            .plain(Symbol::Amplifier { tip: [6.0, y] })
            .wire(&[[4.0, y - 1.0], [4.0, y - 2.0]])
            .part(
                Symbol::Supply { at: [4.0, y - 2.0] },
                Side::Right,
                [field("supply")],
            )
            .wire(&[[6.0, y], [9.0, y]]);
    };
    amplifier(&mut circuit, 3.0);
    if bridged {
        amplifier(&mut circuit, 9.0);
        circuit
            .part(Symbol::Input { at: [0.0, 3.0] }, Side::Above, [text("In")])
            .part(
                Symbol::Input { at: [0.0, 9.0] },
                Side::Above,
                [text("In, inverted")],
            )
            .part(
                speaker([9.0, 3.0], [9.0, 9.0]),
                Side::Right,
                [field("load")],
            );
    } else {
        circuit
            .part(
                Symbol::Input { at: [0.0, 3.0] },
                Side::Above,
                [field("sensitivity")],
            )
            .part(
                speaker([9.0, 3.0], [9.0, 8.0]),
                Side::Right,
                [field("load")],
            )
            .ground([9.0, 8.0]);
    }
    circuit
}

#[cfg(test)]
mod tests {
    use super::super::engine::run;
    use super::*;

    #[test]
    fn works_out_power_and_heat() {
        let outcome = run(&CALCULATOR, &[("quiescent", "0")]).unwrap();
        assert_eq!(outcome.value("Clean power"), "31.64 W");
        assert_eq!(outcome.value("Worst-case heat"), "15.83 W");
        assert_eq!(outcome.value("Heatsink, at most"), "4.169 °C/W");
    }

    #[test]
    fn bridging_quadruples_ideal_power() {
        let watts = |output| {
            let outcome = run(&CALCULATOR, &[("loss", "0"), ("output", output)]).unwrap();
            crate::units::parse(outcome.value("Clean power"), WATT).unwrap()
        };
        assert!((watts("bridged") / watts("single") - 4.0).abs() < 0.01);
    }

    #[test]
    fn says_when_no_heatsink_would_do() {
        let outcome = run(&CALCULATOR, &[("supply", "100"), ("load", "2")]).unwrap();
        assert_eq!(outcome.value("Heatsink"), "No heatsink is big enough");
    }
}
