//! First-order RC filters: coupling capacitors, treble cuts and simple tone controls.

use std::f64::consts::TAU;

use super::engine::{Calculator, Curve, Field, InputError, Inputs, Outcome};
use super::series::Series;
use crate::units::{self, FARAD, HERTZ, OHM};

pub const CALCULATOR: Calculator = Calculator {
    id: "rc-filter",
    name: "RC filter",
    category: "Filters and tone",
    summary: "Cutoff of a coupling capacitor or treble cut, or the part you need for a cutoff.",
    fields: &[
        Field::choice(
            "type",
            "Type",
            &[
                ("high-pass", "High-pass (cuts bass)"),
                ("low-pass", "Low-pass (cuts treble)"),
            ],
        ),
        Field::choice(
            "solve",
            "Find",
            &[
                ("cutoff", "Cutoff frequency"),
                ("capacitor", "Capacitor"),
                ("resistor", "Resistor"),
            ],
        ),
        Field::quantity("r", "Resistor", OHM, "1M")
            .when("solve", &["cutoff", "capacitor"])
            .hint("For a coupling capacitor, use the input impedance of the next stage."),
        Field::quantity("c", "Capacitor", FARAD, "22n").when("solve", &["cutoff", "resistor"]),
        Field::quantity("f", "Cutoff frequency", HERTZ, "20")
            .when("solve", &["capacitor", "resistor"]),
    ],
    presets: &[],
    compute,
};

pub fn cutoff(resistance: f64, capacitance: f64) -> f64 {
    1.0 / (TAU * resistance * capacitance)
}

fn compute(inputs: &Inputs) -> Result<Outcome, InputError> {
    let mut outcome = Outcome::default();
    let corner = match inputs.choice("solve") {
        "capacitor" => {
            let (r, f) = (inputs.positive("r", OHM)?, inputs.positive("f", HERTZ)?);
            // The same relation solves for either part.
            let c = cutoff(r, f);
            outcome.show_with_standard("Capacitor", c, FARAD, Series::E12);
            let actual = cutoff(r, Series::E12.nearest(c));
            outcome.show("Cutoff with that value", actual, HERTZ);
            actual
        }
        "resistor" => {
            let (c, f) = (inputs.positive("c", FARAD)?, inputs.positive("f", HERTZ)?);
            let r = cutoff(c, f);
            outcome.show_with_standard("Resistor", r, OHM, Series::E24);
            let actual = cutoff(Series::E24.nearest(r), c);
            outcome.show("Cutoff with that value", actual, HERTZ);
            actual
        }
        _ => {
            let corner = cutoff(inputs.positive("r", OHM)?, inputs.positive("c", FARAD)?);
            outcome.show("Cutoff (−3 dB)", corner, HERTZ);
            corner
        }
    };

    let high_pass = inputs.choice("type") == "high-pass";
    let gain = |f: f64| {
        let ratio = if high_pass { corner / f } else { f / corner };
        1.0 / ratio.hypot(1.0)
    };
    if high_pass {
        // Low E on a guitar in standard tuning.
        let loss = super::engine::to_db(gain(82.41));
        outcome.show("Level at low E (82 Hz)", loss, units::DECIBEL);
    }
    outcome.response.push(Curve::audio_sweep("Response", gain));
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::super::engine::run;
    use super::*;

    #[test]
    fn finds_the_cutoff() {
        let outcome = run(&CALCULATOR, &[("r", "10k"), ("c", "10n")]).unwrap();
        assert_eq!(outcome.value("Cutoff (−3 dB)"), "1.592 kHz");
    }

    #[test]
    fn solves_for_each_part() {
        let c = run(
            &CALCULATOR,
            &[("solve", "capacitor"), ("r", "10k"), ("f", "1592")],
        )
        .unwrap();
        assert_eq!(c.value("Nearest E12 value"), "10 nF");
        let r = run(
            &CALCULATOR,
            &[("solve", "resistor"), ("c", "10n"), ("f", "1592")],
        )
        .unwrap();
        assert_eq!(r.value("Nearest E24 value"), "10 kΩ");
    }

    #[test]
    fn filters_cut_the_right_end() {
        for (kind, bass_is_cut) in [("high-pass", true), ("low-pass", false)] {
            let outcome = run(&CALCULATOR, &[("type", kind), ("r", "10k"), ("c", "10n")]).unwrap();
            let points = &outcome.response[0].points;
            assert_eq!(points[0][1] < points[240][1], bass_is_cut);
        }
    }

    #[test]
    fn points_at_the_bad_field() {
        assert_eq!(run(&CALCULATOR, &[("r", "0")]).unwrap_err().field, "r");
        assert_eq!(run(&CALCULATOR, &[("c", "")]).unwrap_err().field, "c");
    }
}
