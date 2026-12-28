//! Signal levels and decibels.

use super::engine::{Calculator, Field, InputError, Inputs, Outcome, to_db};
use crate::units::{DECIBEL, OHM, RATIO, VOLT, WATT};

/// 0 dBu is the voltage that puts 1 mW into 600 Ω.
const DBU_REFERENCE: f64 = 0.774_596_669_241_483_4;

pub const LEVELS: Calculator = Calculator {
    id: "signal-level",
    name: "Signal level converter",
    category: "Levels and values",
    summary: "Convert a sine wave between RMS, peak, peak to peak, dBu and dBV.",
    fields: &[
        Field::choice(
            "from",
            "Convert from",
            &[
                ("rms", "Volts RMS"),
                ("peak", "Volts peak"),
                ("pp", "Volts peak to peak"),
                ("dbu", "dBu"),
                ("dbv", "dBV"),
            ],
        ),
        Field::quantity("volts", "Voltage", VOLT, "1").when("from", &["rms", "peak", "pp"]),
        Field::quantity("db", "Level", DECIBEL, "4").when("from", &["dbu", "dbv"]),
        Field::quantity("load", "Into a load", OHM, "")
            .hint("Shows the power as well. Leave empty to skip it."),
    ],
    presets: &[],
    circuit: None,
    compute: levels,
};

fn levels(inputs: &Inputs) -> Result<Outcome, InputError> {
    let from_db = |reference: f64| {
        let db = inputs.any("db", DECIBEL)?;
        Ok::<f64, InputError>(reference * 10f64.powf(db / 20.0))
    };
    let rms = match inputs.choice("from") {
        "peak" => inputs.positive("volts", VOLT)? / 2f64.sqrt(),
        "pp" => inputs.positive("volts", VOLT)? / 2f64.sqrt() / 2.0,
        "dbu" => from_db(DBU_REFERENCE)?,
        "dbv" => from_db(1.0)?,
        _ => inputs.positive("volts", VOLT)?,
    };
    let load = inputs.optional("load", OHM)?;

    let mut outcome = Outcome::default();
    outcome.show("RMS", rms, VOLT);
    outcome.show("Peak", rms * 2f64.sqrt(), VOLT);
    outcome.show("Peak to peak", rms * 2f64.sqrt() * 2.0, VOLT);
    outcome.show_text(
        "dBu",
        crate::units::format(to_db(rms / DBU_REFERENCE), DECIBEL).replace("dB", "dBu"),
    );
    outcome.show_text(
        "dBV",
        crate::units::format(to_db(rms), DECIBEL).replace("dB", "dBV"),
    );
    if let Some(load) = load {
        outcome.show("Power in the load", rms * rms / load, WATT);
    }
    Ok(outcome)
}

pub const GAIN: Calculator = Calculator {
    id: "gain-db",
    name: "Gain and decibels",
    category: "Levels and values",
    summary: "Convert between a voltage gain and dB.",
    fields: &[
        Field::choice(
            "from",
            "Convert from",
            &[("ratio", "Voltage gain"), ("db", "Decibels")],
        ),
        Field::quantity("ratio", "Voltage gain", RATIO, "10").when("from", &["ratio"]),
        Field::quantity("db", "Gain", DECIBEL, "20").when("from", &["db"]),
    ],
    presets: &[],
    circuit: None,
    compute: gain,
};

fn gain(inputs: &Inputs) -> Result<Outcome, InputError> {
    let db = if inputs.choice("from") == "db" {
        inputs.any("db", DECIBEL)?
    } else {
        20.0 * inputs.positive("ratio", RATIO)?.log10()
    };
    let mut outcome = Outcome::default();
    outcome.show("Decibels", db, DECIBEL);
    outcome.show("Voltage gain", 10f64.powf(db / 20.0), RATIO);
    outcome.show("Power gain", 10f64.powf(db / 10.0), RATIO);
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::super::engine::run;
    use super::*;

    #[test]
    fn professional_line_level_is_1_228_volts() {
        let outcome = run(&LEVELS, &[("from", "dbu")]).unwrap();
        assert_eq!(outcome.value("RMS"), "1.228 V");
        assert_eq!(outcome.value("dBV"), "1.782 dBV");
    }

    #[test]
    fn every_starting_point_agrees() {
        for (from, volts) in [("rms", "1"), ("peak", "1.41421356"), ("pp", "2.82842712")] {
            let outcome = run(&LEVELS, &[("from", from), ("volts", volts), ("load", "8")]).unwrap();
            assert_eq!(outcome.value("dBu"), "2.218 dBu");
            assert_eq!(outcome.value("Power in the load"), "125 mW");
        }
    }

    #[test]
    fn converts_gain_both_ways() {
        assert_eq!(run(&GAIN, &[]).unwrap().value("Decibels"), "20 dB");
        let outcome = run(&GAIN, &[("from", "db"), ("db", "-6")]).unwrap();
        assert_eq!(outcome.value("Voltage gain"), "0.5012×");
    }
}
