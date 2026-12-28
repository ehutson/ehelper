//! Passive tone controls found in guitar amps and pedals.

use super::circuit::{Circuit, Side, Symbol, field, named};
use super::engine::{Calculator, Curve, Field, InputError, Inputs, Outcome, Preset, to_db};
use super::network::{GROUND, Network};
use crate::units::{self, DECIBEL, FARAD, OHM, PERCENT};

const CATEGORY: &str = "Filters and tone";
const TAPER_HINT: &str =
    "Resistance, not knob rotation. An audio-taper pot is near 10% at half rotation.";

pub const FENDER_MARSHALL: Calculator = Calculator {
    id: "tone-stack-fmv",
    name: "Fender / Marshall / Vox tone stack",
    category: CATEGORY,
    summary: "Response of the three-knob treble, middle and bass circuit used in most guitar amps.",
    fields: &[
        Field::quantity("treble", "Treble", PERCENT, "50").hint(TAPER_HINT),
        Field::quantity("mid", "Middle", PERCENT, "50").hint(TAPER_HINT),
        Field::quantity("bass", "Bass", PERCENT, "50").hint(TAPER_HINT),
        Field::quantity("c1", "Treble capacitor", FARAD, "470p"),
        Field::quantity("c2", "Bass capacitor", FARAD, "22n"),
        Field::quantity("c3", "Middle capacitor", FARAD, "22n"),
        Field::quantity("slope", "Slope resistor", OHM, "33k"),
        Field::quantity("rt", "Treble pot", OHM, "220k"),
        Field::quantity("rb", "Bass pot", OHM, "1M"),
        Field::quantity("rm", "Middle pot", OHM, "25k")
            .hint("For a fixed resistor, enter its value and set Middle to 100%."),
        Field::quantity("source", "Source impedance", OHM, "1k")
            .hint("About 1k after a cathode or emitter follower, 38k after a 12AX7 plate."),
        Field::quantity("load", "Load", OHM, "1M"),
    ],
    presets: &[
        Preset {
            name: "Marshall style",
            values: &[
                ("c1", "470p"),
                ("c2", "22n"),
                ("c3", "22n"),
                ("slope", "33k"),
                ("rt", "220k"),
                ("rb", "1M"),
                ("rm", "25k"),
                ("source", "1k"),
            ],
        },
        Preset {
            name: "Fender Bassman style",
            values: &[
                ("c1", "250p"),
                ("c2", "20n"),
                ("c3", "20n"),
                ("slope", "56k"),
                ("rt", "250k"),
                ("rb", "1M"),
                ("rm", "25k"),
                ("source", "1k"),
            ],
        },
        Preset {
            name: "Fender Twin Reverb style",
            values: &[
                ("c1", "120p"),
                ("c2", "100n"),
                ("c3", "47n"),
                ("slope", "100k"),
                ("rt", "250k"),
                ("rb", "250k"),
                ("rm", "10k"),
                ("source", "38k"),
            ],
        },
    ],
    circuit: Some(fender_marshall_circuit),
    compute: fender_marshall,
};

fn fender_marshall(inputs: &Inputs) -> Result<Outcome, InputError> {
    let (treble, mid, bass) = (
        inputs.position("treble")?,
        inputs.position("mid")?,
        inputs.position("bass")?,
    );
    const INPUT: usize = 1;
    const TREBLE_TOP: usize = 2;
    const OUTPUT: usize = 3;
    const BASS_TOP: usize = 4;
    const SLOPE: usize = 5;
    const MID_TOP: usize = 6;
    const MID_WIPER: usize = 7;
    let network = Network::driven_at(INPUT, inputs.zero_or_more("source", OHM)?)
        .capacitor(INPUT, TREBLE_TOP, inputs.positive("c1", FARAD)?)
        .pot(
            TREBLE_TOP,
            OUTPUT,
            BASS_TOP,
            inputs.positive("rt", OHM)?,
            treble,
        )
        .resistor(INPUT, SLOPE, inputs.positive("slope", OHM)?)
        .capacitor(SLOPE, BASS_TOP, inputs.positive("c2", FARAD)?)
        .capacitor(SLOPE, MID_WIPER, inputs.positive("c3", FARAD)?)
        .resistor(BASS_TOP, MID_TOP, inputs.positive("rb", OHM)? * bass)
        .pot(MID_TOP, MID_WIPER, GROUND, inputs.positive("rm", OHM)?, mid)
        .resistor(OUTPUT, GROUND, inputs.positive("load", OHM)?);

    Ok(describe(Curve::audio_sweep("Response", |f| {
        network.gain(OUTPUT, f)
    })))
}

pub const BIG_MUFF: Calculator = Calculator {
    id: "tone-big-muff",
    name: "Big Muff tone control",
    category: CATEGORY,
    summary: "One knob that blends a low-pass and a high-pass filter, with a mid scoop between them.",
    fields: &[
        Field::quantity("tone", "Tone", PERCENT, "50").hint("0% is the bass side."),
        Field::quantity("r1", "Low-pass resistor", OHM, "39k"),
        Field::quantity("c1", "Low-pass capacitor", FARAD, "10n"),
        Field::quantity("c2", "High-pass capacitor", FARAD, "3n9"),
        Field::quantity("r2", "High-pass resistor", OHM, "22k"),
        Field::quantity("pot", "Tone pot", OHM, "100k"),
        Field::quantity("source", "Source impedance", OHM, "10k")
            .hint("Roughly the collector resistor of the stage before it."),
        Field::quantity("load", "Load", OHM, "100k"),
    ],
    presets: &[
        Preset {
            name: "Big Muff style",
            values: &[
                ("r1", "39k"),
                ("c1", "10n"),
                ("c2", "3n9"),
                ("r2", "22k"),
                ("pot", "100k"),
            ],
        },
        Preset {
            name: "Flatter mids",
            values: &[
                ("r1", "39k"),
                ("c1", "10n"),
                ("c2", "10n"),
                ("r2", "22k"),
                ("pot", "100k"),
            ],
        },
    ],
    circuit: Some(big_muff_circuit),
    compute: big_muff,
};

fn big_muff(inputs: &Inputs) -> Result<Outcome, InputError> {
    let tone = inputs.position("tone")?;
    let source = inputs.zero_or_more("source", OHM)?;
    let r1 = inputs.positive("r1", OHM)?;
    let c1 = inputs.positive("c1", FARAD)?;
    let c2 = inputs.positive("c2", FARAD)?;
    let r2 = inputs.positive("r2", OHM)?;
    let pot = inputs.positive("pot", OHM)?;
    let load = inputs.positive("load", OHM)?;

    const INPUT: usize = 1;
    const BASS: usize = 2;
    const TREBLE: usize = 3;
    const OUTPUT: usize = 4;
    let sweep = |name: String, position: f64| {
        let network = Network::driven_at(INPUT, source)
            .resistor(INPUT, BASS, r1)
            .capacitor(BASS, GROUND, c1)
            .capacitor(INPUT, TREBLE, c2)
            .resistor(TREBLE, GROUND, r2)
            .pot(TREBLE, OUTPUT, BASS, pot, position)
            .resistor(OUTPUT, GROUND, load);
        Curve::audio_sweep(name, |f| network.gain(OUTPUT, f))
    };

    let mut outcome = describe(sweep(format!("Tone at {:.0}%", tone * 100.0), tone));
    for (name, position) in [("Full bass", 0.0), ("Full treble", 1.0)] {
        outcome.response.push(sweep(name.to_owned(), position));
    }
    Ok(outcome)
}

pub const BAXANDALL: Calculator = Calculator {
    id: "tone-baxandall",
    name: "Passive Baxandall (James) tone control",
    category: CATEGORY,
    summary: "Separate bass and treble knobs that can be set close to flat, unlike a guitar amp stack.",
    fields: &[
        Field::quantity("treble", "Treble", PERCENT, "10").hint(TAPER_HINT),
        Field::quantity("bass", "Bass", PERCENT, "10").hint(TAPER_HINT),
        Field::quantity("r1", "Bass resistor to input", OHM, "10k"),
        Field::quantity("r2", "Bass resistor to ground", OHM, "1k"),
        Field::quantity("c1", "Bass capacitor, upper", FARAD, "22n"),
        Field::quantity("c2", "Bass capacitor, lower", FARAD, "220n"),
        Field::quantity("rb", "Bass pot", OHM, "100k"),
        Field::quantity("r3", "Mixing resistor", OHM, "10k"),
        Field::quantity("c3", "Treble capacitor to input", FARAD, "2n2"),
        Field::quantity("c4", "Treble capacitor to ground", FARAD, "22n"),
        Field::quantity("rt", "Treble pot", OHM, "100k"),
        Field::quantity("source", "Source impedance", OHM, "100"),
        Field::quantity("load", "Load", OHM, "1M"),
    ],
    presets: &[],
    circuit: Some(baxandall_circuit),
    compute: baxandall,
};

fn baxandall(inputs: &Inputs) -> Result<Outcome, InputError> {
    const INPUT: usize = 1;
    const BASS_TOP: usize = 2;
    const BASS_WIPER: usize = 3;
    const BASS_BOTTOM: usize = 4;
    const TREBLE_TOP: usize = 5;
    const OUTPUT: usize = 6;
    const TREBLE_BOTTOM: usize = 7;
    let network = Network::driven_at(INPUT, inputs.zero_or_more("source", OHM)?)
        .resistor(INPUT, BASS_TOP, inputs.positive("r1", OHM)?)
        .pot(
            BASS_TOP,
            BASS_WIPER,
            BASS_BOTTOM,
            inputs.positive("rb", OHM)?,
            inputs.position("bass")?,
        )
        .capacitor(BASS_TOP, BASS_WIPER, inputs.positive("c1", FARAD)?)
        .capacitor(BASS_WIPER, BASS_BOTTOM, inputs.positive("c2", FARAD)?)
        .resistor(BASS_BOTTOM, GROUND, inputs.positive("r2", OHM)?)
        .resistor(BASS_WIPER, OUTPUT, inputs.positive("r3", OHM)?)
        .capacitor(INPUT, TREBLE_TOP, inputs.positive("c3", FARAD)?)
        .pot(
            TREBLE_TOP,
            OUTPUT,
            TREBLE_BOTTOM,
            inputs.positive("rt", OHM)?,
            inputs.position("treble")?,
        )
        .capacitor(TREBLE_BOTTOM, GROUND, inputs.positive("c4", FARAD)?)
        .resistor(OUTPUT, GROUND, inputs.positive("load", OHM)?);
    Ok(describe(Curve::audio_sweep("Response", |f| {
        network.gain(OUTPUT, f)
    })))
}

/// Sums up a response: how much it loses, and where the mid scoop sits.
fn describe(curve: Curve) -> Outcome {
    let mut outcome = Outcome::default();
    let level_at = |frequency: f64| {
        curve
            .points
            .iter()
            .min_by(|a, b| {
                let distance = |p: &[f64; 2]| (p[0] / frequency).ln().abs();
                distance(a).total_cmp(&distance(b))
            })
            .map_or(to_db(0.0), |p| p[1])
    };
    outcome.show("Level at 100 Hz", level_at(100.0), DECIBEL);
    outcome.show("Level at 1 kHz", level_at(1_000.0), DECIBEL);
    outcome.show("Level at 5 kHz", level_at(5_000.0), DECIBEL);

    let deepest = curve
        .points
        .windows(3)
        .filter(|w| w[1][1] < w[0][1] && w[1][1] < w[2][1])
        .map(|w| w[1])
        .min_by(|a, b| a[1].total_cmp(&b[1]));
    match deepest {
        Some([frequency, db]) => outcome.show_text(
            "Deepest mid scoop",
            format!(
                "{} at {}",
                units::format(db, DECIBEL),
                units::format(frequency, units::HERTZ)
            ),
        ),
        None => outcome.show_text("Deepest mid scoop", "None"),
    }
    outcome.response.push(curve);
    outcome
}

fn fender_marshall_circuit(_: &Inputs) -> Circuit {
    let mut circuit = Circuit::default();
    circuit
        .input([0.0, 3.0])
        .part(
            Symbol::Resistor {
                a: [0.0, 3.0],
                b: [5.0, 3.0],
            },
            Side::Above,
            [named("source", "source")],
        )
        .part(
            Symbol::Capacitor {
                a: [5.0, 3.0],
                b: [11.0, 3.0],
            },
            Side::Above,
            [field("c1")],
        )
        .part(
            Symbol::Resistor {
                a: [5.0, 3.0],
                b: [5.0, 8.0],
            },
            Side::Left,
            [field("slope")],
        )
        .part(
            Symbol::Capacitor {
                a: [5.0, 8.0],
                b: [11.0, 8.0],
            },
            Side::Below,
            [field("c2")],
        )
        .wire(&[[5.0, 8.0], [5.0, 14.0]])
        .part(
            Symbol::Capacitor {
                a: [5.0, 14.0],
                b: [9.8, 14.0],
            },
            Side::Below,
            [field("c3")],
        )
        .part(
            Symbol::Pot {
                a: [11.0, 3.0],
                b: [11.0, 8.0],
                wiper: [12.2, 5.5],
            },
            Side::Left,
            [named("Treble", "treble"), field("rt")],
        )
        // The bass control only uses its wiper and one end.
        .part(
            Symbol::Pot {
                a: [11.0, 12.0],
                b: [11.0, 8.0],
                wiper: [12.2, 10.0],
            },
            Side::Right,
            [named("Bass", "bass"), field("rb")],
        )
        .wire(&[[12.2, 10.0], [12.2, 12.0], [11.0, 12.0]])
        .part(
            Symbol::Pot {
                a: [11.0, 12.0],
                b: [11.0, 16.0],
                wiper: [9.8, 14.0],
            },
            Side::Right,
            [named("Middle", "mid"), field("rm")],
        )
        .ground([11.0, 16.0])
        .wire(&[[12.2, 5.5], [20.0, 5.5]])
        .join([18.0, 5.5])
        .output([20.0, 5.5])
        .part(
            Symbol::Resistor {
                a: [18.0, 5.5],
                b: [18.0, 10.0],
            },
            Side::Right,
            [named("load", "load")],
        )
        .ground([18.0, 10.0]);
    circuit
}

fn big_muff_circuit(_: &Inputs) -> Circuit {
    let mut circuit = Circuit::default();
    circuit
        .input([0.0, 5.0])
        .part(
            Symbol::Resistor {
                a: [0.0, 5.0],
                b: [5.0, 5.0],
            },
            Side::Above,
            [named("source", "source")],
        )
        .wire(&[[5.0, 5.0], [5.0, 2.0]])
        .wire(&[[5.0, 5.0], [5.0, 8.0]])
        .join([5.0, 5.0])
        .part(
            Symbol::Capacitor {
                a: [5.0, 2.0],
                b: [11.0, 2.0],
            },
            Side::Above,
            [field("c2")],
        )
        .part(
            Symbol::Resistor {
                a: [5.0, 8.0],
                b: [11.0, 8.0],
            },
            Side::Below,
            [field("r1")],
        )
        .part(
            Symbol::Pot {
                a: [11.0, 2.0],
                b: [11.0, 8.0],
                wiper: [12.2, 5.0],
            },
            Side::Left,
            [named("Tone", "tone"), field("pot")],
        )
        .part(
            Symbol::Capacitor {
                a: [11.0, 8.0],
                b: [11.0, 12.0],
            },
            Side::Right,
            [field("c1")],
        )
        .ground([11.0, 12.0])
        .part(
            Symbol::Resistor {
                a: [11.0, 2.0],
                b: [16.0, 2.0],
            },
            Side::Above,
            [field("r2")],
        )
        .wire(&[[16.0, 2.0], [16.0, 2.6]])
        .ground([16.0, 2.6])
        .wire(&[[12.2, 5.0], [20.0, 5.0]])
        .join([18.0, 5.0])
        .output([20.0, 5.0])
        .part(
            Symbol::Resistor {
                a: [18.0, 5.0],
                b: [18.0, 9.5],
            },
            Side::Right,
            [named("load", "load")],
        )
        .ground([18.0, 9.5]);
    circuit
}

fn baxandall_circuit(_: &Inputs) -> Circuit {
    let mut circuit = Circuit::default();
    circuit
        .input([0.0, 1.0])
        .part(
            Symbol::Resistor {
                a: [0.0, 1.0],
                b: [5.0, 1.0],
            },
            Side::Above,
            [named("source", "source")],
        )
        .wire(&[[5.0, 1.0], [19.0, 1.0]])
        .join([6.0, 1.0])
        .part(
            Symbol::Resistor {
                a: [6.0, 1.0],
                b: [6.0, 5.0],
            },
            Side::Left,
            [field("r1")],
        )
        .part(
            Symbol::Pot {
                a: [6.0, 5.0],
                b: [6.0, 11.0],
                wiper: [7.2, 8.0],
            },
            Side::Left,
            [named("Bass", "bass"), field("rb")],
        )
        .part(
            Symbol::Resistor {
                a: [6.0, 11.0],
                b: [6.0, 15.0],
            },
            Side::Left,
            [field("r2")],
        )
        .ground([6.0, 15.0])
        .wire(&[[6.0, 5.0], [9.0, 5.0]])
        .wire(&[[6.0, 11.0], [9.0, 11.0]])
        .wire(&[[7.2, 8.0], [9.0, 8.0]])
        .part(
            Symbol::Capacitor {
                a: [9.0, 5.0],
                b: [9.0, 8.0],
            },
            Side::Right,
            [field("c1")],
        )
        .part(
            Symbol::Capacitor {
                a: [9.0, 8.0],
                b: [9.0, 11.0],
            },
            Side::Right,
            [field("c2")],
        )
        .wire(&[[9.0, 8.0], [13.0, 8.0], [13.0, 12.0]])
        .join([9.0, 8.0])
        // This line passes under the treble pot without touching it.
        .part(
            Symbol::Resistor {
                a: [13.0, 12.0],
                b: [18.0, 12.0],
            },
            Side::Below,
            [field("r3")],
        )
        .wire(&[[18.0, 12.0], [21.5, 12.0], [21.5, 8.0]])
        .part(
            Symbol::Capacitor {
                a: [19.0, 1.0],
                b: [19.0, 5.0],
            },
            Side::Right,
            [field("c3")],
        )
        .part(
            Symbol::Pot {
                a: [19.0, 5.0],
                b: [19.0, 11.0],
                wiper: [20.2, 8.0],
            },
            Side::Left,
            [named("Treble", "treble"), field("rt")],
        )
        .wire(&[[19.0, 11.0], [19.0, 13.0]])
        .part(
            Symbol::Capacitor {
                a: [19.0, 13.0],
                b: [19.0, 16.0],
            },
            Side::Right,
            [field("c4")],
        )
        .ground([19.0, 16.0])
        .wire(&[[20.2, 8.0], [25.0, 8.0]])
        .join([21.5, 8.0])
        .join([23.0, 8.0])
        .output([25.0, 8.0])
        .part(
            Symbol::Resistor {
                a: [23.0, 8.0],
                b: [23.0, 12.5],
            },
            Side::Right,
            [named("load", "load")],
        )
        .ground([23.0, 12.5]);
    circuit
}

#[cfg(test)]
mod tests {
    use super::super::engine::run;
    use super::*;
    use num_complex::Complex64;
    use std::f64::consts::TAU;

    /// The transfer function from D. T. Yeh and J. O. Smith, "Discretization of
    /// the '59 Fender Bassman Tone Stack" (DAFx 2006), for an unloaded stack.
    fn published(frequency: f64, t: f64, m: f64, l: f64) -> f64 {
        let (c1, c2, c3) = (250e-12, 20e-9, 20e-9);
        let (r1, r2, r3, r4) = (250e3, 1e6, 25e3, 56e3);
        let b1 = t * c1 * r1 + m * c3 * r3 + l * (c1 * r2 + c2 * r2) + (c1 * r3 + c2 * r3);
        let b2 = t * (c1 * c2 * r1 * r4 + c1 * c3 * r1 * r4)
            - m * m * (c1 * c3 * r3 * r3 + c2 * c3 * r3 * r3)
            + m * (c1 * c3 * r1 * r3 + c1 * c3 * r3 * r3 + c2 * c3 * r3 * r3)
            + l * (c1 * c2 * r1 * r2 + c1 * c2 * r2 * r4 + c1 * c3 * r2 * r4)
            + l * m * (c1 * c3 * r2 * r3 + c2 * c3 * r2 * r3)
            + (c1 * c2 * r1 * r3 + c1 * c2 * r3 * r4 + c1 * c3 * r3 * r4);
        let c = c1 * c2 * c3;
        let b3 = l * m * c * (r1 * r2 * r3 + r2 * r3 * r4)
            - m * m * c * (r1 * r3 * r3 + r3 * r3 * r4)
            + m * c * (r1 * r3 * r3 + r3 * r3 * r4)
            + t * c * r1 * r3 * r4
            - t * m * c * r1 * r3 * r4
            + t * l * c * r1 * r2 * r4;
        let a1 = (c1 * r1 + c1 * r3 + c2 * r3 + c2 * r4 + c3 * r4)
            + m * c3 * r3
            + l * (c1 * r2 + c2 * r2);
        let a2 = m
            * (c1 * c3 * r1 * r3 - c2 * c3 * r3 * r4 + c1 * c3 * r3 * r3 + c2 * c3 * r3 * r3)
            + l * m * (c1 * c3 * r2 * r3 + c2 * c3 * r2 * r3)
            - m * m * (c1 * c3 * r3 * r3 + c2 * c3 * r3 * r3)
            + l * (c1 * c2 * r2 * r4 + c1 * c2 * r1 * r2 + c1 * c3 * r2 * r4 + c2 * c3 * r2 * r4)
            + (c1 * c2 * r1 * r4
                + c1 * c3 * r1 * r4
                + c1 * c2 * r3 * r4
                + c1 * c2 * r1 * r3
                + c1 * c3 * r3 * r4
                + c2 * c3 * r3 * r4);
        let a3 = l * m * c * (r1 * r2 * r3 + r2 * r3 * r4)
            - m * m * c * (r1 * r3 * r3 + r3 * r3 * r4)
            + m * c * (r3 * r3 * r4 + r1 * r3 * r3 - r1 * r3 * r4)
            + l * c * r1 * r2 * r4
            + c * r1 * r3 * r4;
        let s = Complex64::new(0.0, TAU * frequency);
        ((b1 * s + b2 * s * s + b3 * s * s * s) / (1.0 + a1 * s + a2 * s * s + a3 * s * s * s))
            .norm()
    }

    #[test]
    fn bassman_stack_matches_the_published_transfer_function() {
        for (treble, mid, bass) in [(0.5, 0.5, 0.5), (1.0, 0.2, 0.1), (0.1, 0.9, 1.0)] {
            let percent = |v: f64| (v * 100.0).to_string();
            let (t, m, b) = (percent(treble), percent(mid), percent(bass));
            let mut changes = FENDER_MARSHALL.presets[1].values.to_vec();
            changes.extend([
                ("treble", t.as_str()),
                ("mid", m.as_str()),
                ("bass", b.as_str()),
                ("load", "1G"),
            ]);
            changes.retain(|(key, _)| *key != "source");
            changes.push(("source", "0"));
            let outcome = run(&FENDER_MARSHALL, &changes).unwrap();
            for [frequency, db] in &outcome.response[0].points {
                let expected = to_db(published(*frequency, treble, mid, bass));
                assert!(
                    (db - expected).abs() < 0.05,
                    "{db} dB at {frequency} Hz, published {expected} dB"
                );
            }
        }
    }

    #[test]
    fn big_muff_scoops_the_mids_and_tilts() {
        let outcome = run(&BIG_MUFF, &[]).unwrap();
        assert_ne!(outcome.value("Deepest mid scoop"), "None");
        let [_, bass, treble] = &outcome.response[..] else {
            panic!("expected three curves")
        };
        assert!(bass.points[20][1] > treble.points[20][1]);
        assert!(bass.points[220][1] < treble.points[220][1]);
    }

    #[test]
    fn baxandall_is_nearly_flat_at_ten_percent() {
        let outcome = run(&BAXANDALL, &[]).unwrap();
        let levels = outcome.response[0].points.iter().map(|p| p[1]);
        let (low, high) = levels.fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(v), h.max(v)));
        assert!(high - low < 3.0, "varies by {} dB", high - low);
    }

    #[test]
    fn controls_must_be_a_percentage() {
        let error = run(&FENDER_MARSHALL, &[("bass", "120")]).unwrap_err();
        assert_eq!(error.field, "bass");
    }
}
