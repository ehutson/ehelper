//! Common-emitter stage with a voltage-divider bias, as in boosters and fuzzes.

use super::circuit::{Circuit, Side, Symbol, field, named};
use super::engine::{Calculator, Field, InputError, Inputs, Outcome, Preset, to_db};
use crate::units::{self, AMP, DECIBEL, OHM, RATIO, VOLT};

/// kT/q at about 27 °C.
const THERMAL_VOLTAGE: f64 = 0.02585;
const SATURATION_VOLTAGE: f64 = 0.2;

pub const CALCULATOR: Calculator = Calculator {
    id: "bjt-bias",
    name: "Transistor stage (common emitter)",
    category: "Gain stages",
    summary: "Bias point, gain and input impedance of a bipolar transistor booster.",
    fields: &[
        Field::quantity("vcc", "Supply voltage", VOLT, "9"),
        Field::quantity("r1", "Base resistor to supply", OHM, "430k"),
        Field::quantity("r2", "Base resistor to ground", OHM, "43k"),
        Field::quantity("rc", "Collector resistor", OHM, "10k"),
        Field::quantity("re", "Emitter resistor", OHM, "390")
            .hint("Enter 0 if the emitter goes straight to ground."),
        Field::quantity("hfe", "hFE", RATIO, "300")
            .hint("Measure it if you can. Parts with the same number vary a lot."),
        Field::quantity("vbe", "Base-emitter voltage", VOLT, "0.6")
            .hint("About 0.6 V for silicon and 0.2 V for germanium."),
        Field::choice(
            "bypass",
            "Emitter capacitor",
            &[("no", "None"), ("yes", "Bypasses the whole resistor")],
        ),
        Field::quantity("load", "Load", OHM, "").hint("Leave empty for no load."),
    ],
    presets: &[Preset {
        name: "LPB-1 style booster",
        values: &[
            ("vcc", "9"),
            ("r1", "430k"),
            ("r2", "43k"),
            ("rc", "10k"),
            ("re", "390"),
            ("bypass", "no"),
        ],
    }],
    circuit: Some(circuit),
    compute,
};

fn compute(inputs: &Inputs) -> Result<Outcome, InputError> {
    let vcc = inputs.positive("vcc", VOLT)?;
    let r1 = inputs.positive("r1", OHM)?;
    let r2 = inputs.positive("r2", OHM)?;
    let rc = inputs.positive("rc", OHM)?;
    let re = inputs.zero_or_more("re", OHM)?;
    let hfe = inputs.positive("hfe", RATIO)?;
    let vbe = inputs.positive("vbe", VOLT)?;
    let load = inputs.optional("load", OHM)?;

    let open_base = vcc * r2 / (r1 + r2);
    let base_resistance = r1 * r2 / (r1 + r2);
    if open_base <= vbe {
        return Err(InputError::on(
            "r2",
            "Too small: the transistor never turns on",
        ));
    }
    let base_current = (open_base - vbe) / (base_resistance + (hfe + 1.0) * re);
    let collector_current = hfe * base_current;
    let emitter = (hfe + 1.0) * base_current * re;
    let collector = vcc - collector_current * rc;

    let mut outcome = Outcome::default();
    if collector - emitter < SATURATION_VOLTAGE {
        outcome.show_text("Bias", "Saturated: the collector is stuck low");
        outcome.note(
            "Raise the base resistor to supply, lower the collector resistor, or add emitter resistance.",
        );
        return Ok(outcome);
    }

    outcome.show("Collector voltage", collector, VOLT);
    outcome.show("Emitter voltage", emitter, VOLT);
    outcome.show("Base voltage", emitter + vbe, VOLT);
    outcome.show("Collector current", collector_current, AMP);

    let intrinsic = THERMAL_VOLTAGE / ((hfe + 1.0) * base_current);
    let unbypassed = if inputs.choice("bypass") == "yes" {
        0.0
    } else {
        re
    };
    let collector_load = load.map_or(rc, |load| rc * load / (rc + load));
    let gain = hfe / (hfe + 1.0) * collector_load / (intrinsic + unbypassed);
    let into_base = (hfe + 1.0) * (intrinsic + unbypassed);
    outcome.show("Gain (inverting)", gain, RATIO);
    outcome.show("Gain in dB", to_db(gain), DECIBEL);
    outcome.show(
        "Input impedance",
        base_resistance * into_base / (base_resistance + into_base),
        OHM,
    );
    outcome.show("Output impedance", rc, OHM);

    // The swing is symmetrical when the collector sits midway between its limits.
    let middle = (vcc + emitter + SATURATION_VOLTAGE) / 2.0;
    if (collector - middle).abs() > 0.15 * vcc {
        let side = if collector > middle { "high" } else { "low" };
        outcome.note(format!(
            "The collector sits {side}, so one half of the wave clips first. Around {middle:.1} V is symmetrical."
        ));
    }
    Ok(outcome)
}

fn circuit(inputs: &Inputs) -> Circuit {
    let mut circuit = Circuit::default();
    circuit
        .part(
            Symbol::Npn { base: [6.0, 6.0] },
            Side::Right,
            [named("hFE", "hfe")],
        )
        .input([0.0, 6.0])
        .wire(&[[0.0, 6.0], [6.0, 6.0]])
        .join([4.0, 6.0])
        .part(
            Symbol::Resistor {
                a: [4.0, 6.0],
                b: [4.0, 12.0],
            },
            Side::Left,
            [field("r2")],
        )
        .ground([4.0, 12.0])
        .part(
            Symbol::Supply { at: [8.0, 0.0] },
            Side::Above,
            [field("vcc")],
        )
        .wire(&[[8.0, 0.0], [4.0, 0.0]])
        .join([8.0, 0.0])
        .part(
            Symbol::Resistor {
                a: [4.0, 0.0],
                b: [4.0, 6.0],
            },
            Side::Left,
            [field("r1")],
        )
        .part(
            Symbol::Resistor {
                a: [8.0, 0.0],
                b: [8.0, 4.0],
            },
            Side::Right,
            [field("rc")],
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
    if units::parse(inputs.choice("re"), OHM) == Ok(0.0) {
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
            [field("re")],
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
    fn solves_the_bias_point_including_base_current() {
        // Worked by hand: Vth = 5 V and Rth = 5k, so Ib = 4.4 / (5k + 101 × 1k).
        let changes = [
            ("vcc", "10"),
            ("r1", "10k"),
            ("r2", "10k"),
            ("rc", "1k"),
            ("re", "1k"),
            ("hfe", "100"),
        ];
        let outcome = run(&CALCULATOR, &changes).unwrap();
        assert_eq!(outcome.value("Collector current"), "4.151 mA");
        assert_eq!(outcome.value("Collector voltage"), "5.849 V");
        assert_eq!(outcome.value("Emitter voltage"), "4.192 V");
    }

    #[test]
    fn bypassing_the_emitter_raises_the_gain() {
        let gain = |bypass| {
            let outcome = run(&CALCULATOR, &[("bypass", bypass)]).unwrap();
            crate::units::parse(outcome.value("Gain (inverting)"), RATIO).unwrap()
        };
        assert!(gain("no") > 15.0 && gain("no") < 25.6);
        assert!(gain("yes") > 5.0 * gain("no"));
    }

    #[test]
    fn reports_saturation_and_cutoff() {
        let saturated = run(&CALCULATOR, &[("rc", "100k")]).unwrap();
        assert!(saturated.value("Bias").starts_with("Saturated"));
        assert_eq!(run(&CALCULATOR, &[("r2", "10k")]).unwrap_err().field, "r2");
    }
}
