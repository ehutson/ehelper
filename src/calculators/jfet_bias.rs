//! Self-biased common-source JFET stage, as in J201 and 2N5457 preamps.

use super::circuit::{Circuit, Side, Symbol, field, named, text};
use super::engine::{Calculator, Field, InputError, Inputs, Outcome, to_db};
use super::series::Series;
use crate::units::{self, AMP, DECIBEL, OHM, RATIO, SIEMENS, VOLT};

pub const CALCULATOR: Calculator = Calculator {
    id: "jfet-bias",
    name: "JFET stage (common source)",
    category: "Gain stages",
    summary: "Bias point and gain of a self-biased N-channel JFET, and the drain resistor for half supply.",
    fields: &[
        Field::quantity("vdd", "Supply voltage", VOLT, "9"),
        Field::quantity("rd", "Drain resistor", OHM, "22k"),
        Field::quantity("rs", "Source resistor", OHM, "1k5"),
        Field::quantity("idss", "IDSS", AMP, "0.6m")
            .hint("Measure your part: a J201 can be anywhere from 0.2 to 1 mA."),
        Field::quantity("vp", "Pinch-off voltage", VOLT, "0.8")
            .hint("The size of VGS(off), without the minus sign. A J201 is 0.3 to 1.5 V."),
        Field::choice(
            "bypass",
            "Source capacitor",
            &[("no", "None"), ("yes", "Bypasses the whole resistor")],
        ),
        Field::quantity("load", "Load", OHM, "").hint("Leave empty for no load."),
    ],
    presets: &[],
    circuit: Some(circuit),
    compute,
};

/// Drain current where the square law `I = IDSS (1 − I·RS / VP)²` meets the source resistor.
fn drain_current(idss: f64, vp: f64, rs: f64) -> f64 {
    // The smaller root of the quadratic, in a form that also holds when RS is 0.
    let slope = rs / vp;
    let linear = 2.0 * idss * slope + 1.0;
    let discriminant = 4.0 * idss * slope + 1.0;
    2.0 * idss / (linear + discriminant.sqrt())
}

fn compute(inputs: &Inputs) -> Result<Outcome, InputError> {
    let vdd = inputs.positive("vdd", VOLT)?;
    let rd = inputs.positive("rd", OHM)?;
    let rs = inputs.zero_or_more("rs", OHM)?;
    let idss = inputs.positive("idss", AMP)?;
    let vp = inputs.any("vp", VOLT)?.abs();
    if vp == 0.0 {
        return Err(InputError::on("vp", "Can't be zero"));
    }
    let load = inputs.optional("load", OHM)?;

    let current = drain_current(idss, vp, rs);
    let source = current * rs;
    let drain = vdd - current * rd;
    // Below this drain voltage the JFET acts as a resistor instead of an amplifier.
    // VDS must exceed VP − VS, which puts the drain at VP whatever the source voltage.
    let lowest_drain = vp;
    let centre = (vdd + lowest_drain) / 2.0;

    let mut outcome = Outcome::default();
    if lowest_drain >= vdd {
        return Err(InputError::on(
            "vdd",
            "Too low for a JFET with this pinch-off voltage",
        ));
    }
    if drain > lowest_drain {
        let gm = 2.0 * idss / vp * (1.0 - source / vp);
        let drain_load = load.map_or(rd, |load| rd * load / (rd + load));
        let feedback = if inputs.choice("bypass") == "yes" {
            0.0
        } else {
            gm * rs
        };
        let gain = gm * drain_load / (1.0 + feedback);
        outcome.show("Drain voltage", drain, VOLT);
        outcome.show("Source voltage", source, VOLT);
        outcome.show("Drain current", current, AMP);
        outcome.show("Gain (inverting)", gain, RATIO);
        outcome.show("Gain in dB", to_db(gain), DECIBEL);
        outcome.show("Transconductance", gm, SIEMENS);
    } else {
        outcome.show_text("Bias", "Drain too low to amplify cleanly");
        outcome.show("Drain current it tries to pass", current, AMP);
        outcome.note("Lower the drain resistor, or raise the source resistor.");
    }
    outcome.show_with_standard(
        &format!("Drain resistor for {centre:.1} V (most headroom)"),
        (vdd - centre) / current,
        OHM,
        Series::E24,
    );
    outcome.note(
        "JFETs vary so much that a trimmer for the drain resistor is usually the practical choice.",
    );
    Ok(outcome)
}

fn circuit(inputs: &Inputs) -> Circuit {
    let mut circuit = Circuit::default();
    circuit
        .plain(Symbol::Jfet { gate: [6.0, 6.0] })
        .input([0.0, 6.0])
        .wire(&[[0.0, 6.0], [6.0, 6.0]])
        .join([4.0, 6.0])
        .part(
            Symbol::Resistor {
                a: [4.0, 6.0],
                b: [4.0, 12.0],
            },
            Side::Left,
            [text("about 1 MΩ")],
        )
        .ground([4.0, 12.0])
        .part(
            Symbol::Supply { at: [8.0, 0.0] },
            Side::Above,
            [field("vdd")],
        )
        .part(
            Symbol::Resistor {
                a: [8.0, 0.0],
                b: [8.0, 4.0],
            },
            Side::Right,
            [field("rd")],
        )
        .wire(&[[8.0, 4.0], [17.0, 4.0]])
        .join([8.0, 4.0])
        .output([17.0, 4.0]);
    if !inputs.is_blank("load") {
        circuit
            .join([15.0, 4.0])
            .part(
                Symbol::Resistor {
                    a: [15.0, 4.0],
                    b: [15.0, 8.0],
                },
                Side::Right,
                [named("load", "load")],
            )
            .ground([15.0, 8.0]);
    }
    if units::parse(inputs.choice("rs"), OHM) == Ok(0.0) {
        circuit.wire(&[[8.0, 8.0], [8.0, 12.0]]).ground([8.0, 12.0]);
        return circuit;
    }
    circuit
        .part(
            Symbol::Resistor {
                a: [8.0, 8.0],
                b: [8.0, 12.0],
            },
            Side::Left,
            [field("rs")],
        )
        .ground([8.0, 12.0]);
    if inputs.choice("bypass") == "yes" {
        circuit
            .wire(&[[8.0, 8.0], [10.5, 8.0]])
            .join([8.0, 8.0])
            .plain(Symbol::Capacitor {
                a: [10.5, 8.0],
                b: [10.5, 12.0],
            })
            .ground([10.5, 12.0]);
    }
    circuit
}

#[cfg(test)]
mod tests {
    use super::super::engine::run;
    use super::*;

    #[test]
    fn bias_current_satisfies_the_square_law() {
        for (idss, vp, rs) in [(0.6e-3, 0.8, 1.5e3), (5e-3, 2.0, 330.0), (1e-3, 0.5, 1e5)] {
            let current = drain_current(idss, vp, rs);
            let law = idss * (1.0 - current * rs / vp).powi(2);
            assert!((current / law - 1.0).abs() < 1e-9);
            assert!(current * rs < vp, "must not be past pinch-off");
        }
        assert_eq!(drain_current(1e-3, 1.0, 0.0), 1e-3);
    }

    #[test]
    fn suggests_a_drain_resistor_that_centres_the_drain() {
        let changes = [("idss", "1m"), ("vp", "1"), ("rs", "0"), ("rd", "4k")];
        let outcome = run(&CALCULATOR, &changes).unwrap();
        assert_eq!(outcome.value("Drain voltage"), "5 V");
        assert_eq!(outcome.value("Gain (inverting)"), "8×");
        assert_eq!(
            outcome.value("Drain resistor for 5.0 V (most headroom)"),
            "4 kΩ"
        );
    }

    #[test]
    fn accepts_the_datasheet_sign_of_vgs_off() {
        let positive = run(&CALCULATOR, &[("vp", "0.8")]).unwrap();
        assert_eq!(positive, run(&CALCULATOR, &[("vp", "-0.8")]).unwrap());
    }

    #[test]
    fn reports_a_drain_that_is_too_low() {
        let outcome = run(&CALCULATOR, &[("rd", "100k")]).unwrap();
        assert!(outcome.value("Bias").starts_with("Drain too low"));
    }
}
