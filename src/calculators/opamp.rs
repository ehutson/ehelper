//! Op-amp gain stages, including the drive stages of overdrive pedals.

use num_complex::Complex64;
use std::f64::consts::TAU;

use super::engine::{Calculator, Curve, Field, InputError, Inputs, Outcome, Preset, to_db};
use super::filter::cutoff;
use crate::units::{DECIBEL, FARAD, HERTZ, OHM, RATIO, VOLT};

pub const CALCULATOR: Calculator = Calculator {
    id: "opamp-gain",
    name: "Op-amp gain stage",
    category: "Gain stages",
    summary: "Gain, bandwidth and clipping point of an inverting or non-inverting stage.",
    fields: &[
        Field::choice(
            "topology",
            "Stage",
            &[
                ("non-inverting", "Non-inverting"),
                ("inverting", "Inverting"),
            ],
        ),
        Field::quantity("rf", "Feedback resistor", OHM, "100k")
            .hint("From output to the inverting input. Add any drive pot in series."),
        Field::quantity("rg", "Gain resistor", OHM, "10k")
            .hint("To ground for non-inverting, or in series with the input for inverting."),
        Field::quantity("cg", "Capacitor in series with it", FARAD, "")
            .hint("Rolls off bass. Leave empty if there isn't one."),
        Field::quantity("cf", "Capacitor across feedback", FARAD, "")
            .hint("Rolls off treble. Leave empty if there isn't one."),
        Field::quantity("gbw", "Gain-bandwidth", HERTZ, "3M")
            .hint("TL072 and RC4558: about 3 MHz. NE5532: about 10 MHz."),
        Field::quantity("supply", "Total supply", VOLT, "9").hint("For ±15 V, enter 30."),
        Field::quantity("headroom", "Swing lost at each rail", VOLT, "1.5")
            .hint("About 1.5 V for a TL072. Close to 0 for rail-to-rail parts."),
    ],
    presets: &[
        Preset {
            name: "Tube Screamer, drive at maximum",
            values: &[
                ("topology", "non-inverting"),
                ("rf", "551k"),
                ("rg", "4k7"),
                ("cg", "47n"),
                ("cf", "51p"),
                ("gbw", "3M"),
                ("supply", "9"),
            ],
        },
        Preset {
            name: "Tube Screamer, drive at minimum",
            values: &[
                ("topology", "non-inverting"),
                ("rf", "51k"),
                ("rg", "4k7"),
                ("cg", "47n"),
                ("cf", "51p"),
                ("gbw", "3M"),
                ("supply", "9"),
            ],
        },
    ],
    compute,
};

struct Stage {
    inverting: bool,
    rf: f64,
    rg: f64,
    cg: Option<f64>,
    cf: Option<f64>,
    gbw: f64,
}

impl Stage {
    /// Gain in the middle of the band, ignoring both capacitors.
    fn midband(&self) -> f64 {
        let ratio = self.rf / self.rg;
        if self.inverting { ratio } else { 1.0 + ratio }
    }

    fn gain_at(&self, frequency: f64) -> f64 {
        let s = Complex64::new(0.0, TAU * frequency);
        let zg = self.rg + self.cg.map_or(Complex64::ZERO, |c| (s * c).inv());
        let zf = (1.0 / self.rf + self.cf.map_or(Complex64::ZERO, |c| s * c)).inv();
        let noise_gain = 1.0 + zf / zg;
        let ideal = if self.inverting { zf / zg } else { noise_gain };
        let open_loop = self.gbw / Complex64::new(0.0, frequency);
        (ideal / (1.0 + noise_gain / open_loop)).norm()
    }
}

fn compute(inputs: &Inputs) -> Result<Outcome, InputError> {
    let stage = Stage {
        inverting: inputs.choice("topology") == "inverting",
        rf: inputs.positive("rf", OHM)?,
        rg: inputs.positive("rg", OHM)?,
        cg: inputs.optional("cg", FARAD)?,
        cf: inputs.optional("cf", FARAD)?,
        gbw: inputs.positive("gbw", HERTZ)?,
    };
    let supply = inputs.positive("supply", VOLT)?;
    let headroom = inputs.zero_or_more("headroom", VOLT)?;
    let swing = supply / 2.0 - headroom;
    if swing <= 0.0 {
        return Err(InputError::on(
            "headroom",
            "Leaves no output swing at this supply",
        ));
    }

    let mut outcome = Outcome::default();
    let midband = stage.midband();
    outcome.show("Gain", midband, RATIO);
    outcome.show("Gain in dB", to_db(midband), DECIBEL);
    if let Some(cg) = stage.cg {
        outcome.show("Bass corner", cutoff(stage.rg, cg), HERTZ);
    }
    if let Some(cf) = stage.cf {
        outcome.show("Treble corner", cutoff(stage.rf, cf), HERTZ);
    }
    let bandwidth = stage.gbw / (1.0 + stage.rf / stage.rg);
    outcome.show("Op-amp bandwidth at this gain", bandwidth, HERTZ);
    outcome.show("Largest output, peak", swing, VOLT);
    outcome.show("Input that clips, peak", swing / midband, VOLT);
    if stage.inverting {
        outcome.show("Input impedance", stage.rg, OHM);
    }
    if bandwidth < 20_000.0 {
        outcome.note("The op-amp itself limits the treble at this gain.");
    }
    if stage.inverting && stage.rg < 500_000.0 {
        outcome.note(
            "Guitar pickups lose treble into a low input impedance. Put a buffer in front if this is the first stage.",
        );
    }
    outcome
        .response
        .push(Curve::audio_sweep("Response", |f| stage.gain_at(f)));
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::super::engine::run;
    use super::*;

    #[test]
    fn matches_the_tube_screamer_drive_stage() {
        let outcome = run(&CALCULATOR, CALCULATOR.presets[0].values).unwrap();
        assert_eq!(outcome.value("Gain"), "118.2×");
        assert_eq!(outcome.value("Gain in dB"), "41.45 dB");
        assert_eq!(outcome.value("Bass corner"), "720.5 Hz");
        assert_eq!(outcome.value("Treble corner"), "5.664 kHz");
    }

    #[test]
    fn inverting_gain_has_no_extra_one() {
        let outcome = run(&CALCULATOR, &[("topology", "inverting")]).unwrap();
        assert_eq!(outcome.value("Gain"), "10×");
        assert_eq!(outcome.value("Input that clips, peak"), "300 mV");
    }

    #[test]
    fn response_is_flat_at_midband_gain_without_capacitors() {
        let outcome = run(&CALCULATOR, &[]).unwrap();
        for [frequency, db] in &outcome.response[0].points {
            assert!((db - to_db(11.0)).abs() < 0.1, "{db} dB at {frequency} Hz");
        }
    }

    #[test]
    fn bandwidth_limit_is_three_db_down() {
        let stage = Stage {
            inverting: false,
            rf: 99e3,
            rg: 1e3,
            cg: None,
            cf: None,
            gbw: 1e6,
        };
        let ratio = stage.gain_at(10_000.0) / stage.midband();
        assert!((ratio - 0.5f64.sqrt()).abs() < 1e-6);
    }

    #[test]
    fn rejects_a_supply_with_no_swing() {
        let error = run(&CALCULATOR, &[("supply", "3")]).unwrap_err();
        assert_eq!(error.field, "headroom");
    }
}
