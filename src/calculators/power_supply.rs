//! Transformer, rectifier and reservoir capacitor, with an optional regulator.

use super::circuit::{Circuit, Side, Symbol, field, result};
use super::engine::{Calculator, Field, InputError, Inputs, Outcome};
use super::series::Series;
use crate::units::{AMP, FARAD, HERTZ, VOLT, WATT};

pub const CALCULATOR: Calculator = Calculator {
    id: "power-supply",
    name: "Linear power supply",
    category: "Bias and power",
    summary: "DC voltage and ripple after a rectifier, and the headroom and heat of a regulator.",
    fields: &[
        Field::choice(
            "solve",
            "Find",
            &[
                ("ripple", "Ripple from a capacitor"),
                ("capacitor", "Capacitor for a ripple"),
            ],
        ),
        Field::quantity("vac", "Transformer secondary, RMS", VOLT, "12")
            .hint("For a centre-tapped winding, enter one half."),
        Field::choice(
            "rectifier",
            "Rectifier",
            &[
                ("bridge", "Bridge"),
                ("centre-tap", "Centre tap, two diodes"),
                ("half", "Half wave, one diode"),
            ],
        ),
        Field::quantity("vd", "Drop per diode", VOLT, "0.8"),
        Field::quantity("mains", "Mains frequency", HERTZ, "60"),
        Field::quantity("current", "Load current", AMP, "500m"),
        Field::quantity("c", "Reservoir capacitor", FARAD, "2200u").when("solve", &["ripple"]),
        Field::quantity("ripple", "Wanted ripple, peak to peak", VOLT, "2")
            .when("solve", &["capacitor"]),
        Field::quantity("vreg", "Regulator output", VOLT, "")
            .hint("For example 9 for an LM7809. Leave empty if there isn't one."),
        Field::quantity("dropout", "Regulator dropout", VOLT, "2")
            .hint("About 2 V for the LM78xx and LM317."),
    ],
    presets: &[],
    circuit: Some(circuit),
    compute,
};

fn compute(inputs: &Inputs) -> Result<Outcome, InputError> {
    let vac = inputs.positive("vac", VOLT)?;
    let diode_drop = inputs.zero_or_more("vd", VOLT)?;
    let mains = inputs.positive("mains", HERTZ)?;
    let current = inputs.positive("current", AMP)?;
    let regulator = inputs.optional("vreg", VOLT)?;

    let (diodes, pulses) = match inputs.choice("rectifier") {
        "half" => (1.0, 1.0),
        "centre-tap" => (1.0, 2.0),
        _ => (2.0, 2.0),
    };
    let winding_peak = vac * 2f64.sqrt();
    let peak = winding_peak - diodes * diode_drop;
    if peak <= 0.0 {
        return Err(InputError::on("vac", "Too low to get past the diodes"));
    }
    // Charge drawn between two charging pulses.
    let charge = current / (mains * pulses);

    let mut outcome = Outcome::default();
    let ripple = if inputs.choice("solve") == "capacitor" {
        let wanted = inputs.positive("ripple", VOLT)?;
        let needed = charge / wanted;
        let standard = Series::E6.at_least(needed);
        outcome.show("Capacitor", needed, FARAD);
        outcome.show("Next E6 value up", standard, FARAD);
        charge / standard
    } else {
        charge / inputs.positive("c", FARAD)?
    };
    let lowest = peak - ripple;
    if lowest <= 0.0 {
        let field = if inputs.choice("solve") == "capacitor" {
            "ripple"
        } else {
            "c"
        };
        return Err(InputError::on(
            field,
            "The capacitor would run empty between pulses at this load",
        ));
    }
    let average = peak - ripple / 2.0;

    outcome.show("Peak DC voltage", peak, VOLT);
    outcome.show("Average DC voltage", average, VOLT);
    outcome.show("Lowest DC voltage", lowest, VOLT);
    outcome.show("Ripple, peak to peak", ripple, VOLT);
    outcome.show("Ripple frequency", mains * pulses, HERTZ);
    // Mains can run 10% high, and a lightly loaded transformer about 10% above its rating.
    outcome.show("Capacitor rating, at least", winding_peak * 1.1 * 1.1, VOLT);

    if let Some(output) = regulator {
        let dropout = inputs.zero_or_more("dropout", VOLT)?;
        let margin = lowest - output - dropout;
        outcome.show("Regulator headroom", margin, VOLT);
        if margin < 0.0 {
            outcome.note("The regulator drops out between pulses, so hum gets through.");
        }
        if average > output {
            outcome.show("Heat in the regulator", (average - output) * current, WATT);
        }
    }
    outcome.note("Ripple is the usual worst-case estimate. The real figure is a little lower.");
    Ok(outcome)
}

fn circuit(inputs: &Inputs) -> Circuit {
    let rectifier = inputs.choice("rectifier");
    let mut circuit = Circuit::default();
    circuit.part(
        Symbol::Transformer {
            top: [3.0, 2.0],
            tapped: rectifier == "centre-tap",
        },
        Side::Above,
        [field("vac")],
    );
    let diode = |a, b| Symbol::Diode { a, b };
    match rectifier {
        "half" => {
            circuit
                .part(diode([3.0, 2.0], [9.0, 2.0]), Side::Above, [field("vd")])
                .wire(&[[9.0, 2.0], [11.0, 2.0], [11.0, 5.0]])
                .wire(&[[3.0, 8.0], [5.0, 8.0]])
                .ground([5.0, 8.0]);
        }
        "centre-tap" => {
            circuit
                .part(diode([3.0, 2.0], [9.0, 2.0]), Side::Above, [field("vd")])
                .plain(diode([3.0, 8.0], [9.0, 8.0]))
                .wire(&[[9.0, 2.0], [11.0, 2.0], [11.0, 5.0]])
                .wire(&[[9.0, 8.0], [11.0, 8.0], [11.0, 5.0]])
                .wire(&[[3.0, 5.0], [5.0, 5.0]])
                .ground([5.0, 5.0]);
        }
        _ => {
            let (top, bottom) = ([8.0, 2.0], [8.0, 8.0]);
            let (minus, plus) = ([5.0, 5.0], [11.0, 5.0]);
            circuit
                .wire(&[[3.0, 2.0], top])
                .wire(&[[3.0, 8.0], bottom])
                .plain(diode(minus, top))
                .plain(diode(minus, bottom))
                .part(diode(top, plus), Side::Right, [field("vd")])
                .plain(diode(bottom, plus))
                .wire(&[minus, [4.0, 5.0]])
                .ground([4.0, 5.0]);
        }
    }

    let capacitor = if inputs.choice("solve") == "capacitor" {
        result("Next E6 value up")
    } else {
        field("c")
    };
    circuit
        .wire(&[[11.0, 5.0], [16.5, 5.0]])
        .join([11.0, 5.0])
        .join([13.0, 5.0])
        .part(
            Symbol::Capacitor {
                a: [13.0, 5.0],
                b: [13.0, 9.0],
            },
            Side::Right,
            [capacitor],
        )
        .ground([13.0, 9.0]);
    if inputs.is_blank("vreg") {
        circuit.wire(&[[16.5, 5.0], [20.5, 5.0]]);
    } else {
        circuit
            .part(
                Symbol::Regulator { input: [16.5, 5.0] },
                Side::Above,
                [field("vreg")],
            )
            .ground([18.5, 6.5]);
    }
    circuit.wire(&[[20.5, 5.0], [22.5, 5.0]]).part(
        Symbol::Output { at: [22.5, 5.0] },
        Side::Below,
        [field("current")],
    );
    circuit
}

#[cfg(test)]
mod tests {
    use super::super::engine::run;
    use super::*;

    #[test]
    fn estimates_ripple_from_the_load() {
        let outcome = run(&CALCULATOR, &[]).unwrap();
        assert_eq!(outcome.value("Peak DC voltage"), "15.37 V");
        assert_eq!(outcome.value("Ripple, peak to peak"), "1.894 V");
        let half = run(&CALCULATOR, &[("rectifier", "half")]).unwrap();
        assert_eq!(half.value("Ripple, peak to peak"), "3.788 V");
    }

    #[test]
    fn picks_a_capacitor_that_meets_the_target() {
        let outcome = run(&CALCULATOR, &[("solve", "capacitor"), ("ripple", "1")]).unwrap();
        assert_eq!(outcome.value("Capacitor"), "4167 µF");
        assert_eq!(outcome.value("Next E6 value up"), "4700 µF");
        assert_eq!(outcome.value("Ripple, peak to peak"), "886.5 mV");
    }

    #[test]
    fn warns_when_the_regulator_drops_out() {
        let enough = run(&CALCULATOR, &[("vreg", "9")]).unwrap();
        assert!(!enough.notes.iter().any(|n| n.contains("hum")));
        let short = run(&CALCULATOR, &[("vreg", "12")]).unwrap();
        assert!(short.notes.iter().any(|n| n.contains("hum")));
    }

    #[test]
    fn rejects_a_capacitor_that_runs_empty() {
        assert_eq!(run(&CALCULATOR, &[("c", "10u")]).unwrap_err().field, "c");
    }
}
