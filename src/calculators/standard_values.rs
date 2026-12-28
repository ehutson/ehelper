//! Making an odd value out of parts you can buy.

use super::engine::{Calculator, Field, InputError, Inputs, Outcome};
use super::series::Series;
use crate::units::{self, FARAD, OHM};

pub const CALCULATOR: Calculator = Calculator {
    id: "standard-values",
    name: "Standard values and pairs",
    category: "Levels and values",
    summary: "The closest standard part, and the closest pair in series or parallel.",
    fields: &[
        Field::choice(
            "part",
            "Part",
            &[("resistor", "Resistor"), ("capacitor", "Capacitor")],
        ),
        Field::quantity("ohms", "Wanted value", OHM, "7k3").when("part", &["resistor"]),
        Field::quantity("farads", "Wanted value", FARAD, "31n").when("part", &["capacitor"]),
        Field::choice(
            "series",
            "Choose from",
            &[
                ("e12", "E12 (10%)"),
                ("e24", "E24 (5%)"),
                ("e96", "E96 (1%)"),
                ("e6", "E6 (20%)"),
            ],
        ),
    ],
    presets: &[],
    circuit: None,
    compute,
};

fn compute(inputs: &Inputs) -> Result<Outcome, InputError> {
    let capacitor = inputs.choice("part") == "capacitor";
    let (target, unit) = if capacitor {
        (inputs.positive("farads", FARAD)?, FARAD)
    } else {
        (inputs.positive("ohms", OHM)?, OHM)
    };
    let series = match inputs.choice("series") {
        "e6" => Series::E6,
        "e24" => Series::E24,
        "e96" => Series::E96,
        _ => Series::E12,
    };

    let with_error = |text: String, value: f64| {
        let error = (value / target - 1.0) * 100.0;
        if error.abs() < 0.005 {
            format!("{text} (exact)")
        } else {
            format!("{text} ({error:+.2}%)")
        }
    };
    let pair =
        |(a, b): (f64, f64)| format!("{} and {}", units::format(a, unit), units::format(b, unit));

    let mut outcome = Outcome::default();
    let nearest = series.nearest(target);
    outcome.show_text(
        "One part",
        with_error(units::format(nearest, unit), nearest),
    );
    let sum = series.best_sum(target);
    let reciprocal = series.best_reciprocal_sum(target);
    // Resistors add up in series, capacitors in parallel.
    let (adds, combines) = if capacitor {
        ("Two in parallel", "Two in series")
    } else {
        ("Two in series", "Two in parallel")
    };
    outcome.show_text(adds, with_error(pair(sum), sum.0 + sum.1));
    let (a, b) = reciprocal;
    outcome.show_text(combines, with_error(pair(reciprocal), a * b / (a + b)));
    outcome.note("The percentage is how far the marked values are from the target, before the parts' own tolerance.");
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::super::engine::run;
    use super::*;

    #[test]
    fn resistors_add_in_series_and_capacitors_in_parallel() {
        let resistor = run(&CALCULATOR, &[("ohms", "5k7")]).unwrap();
        assert_eq!(resistor.value("Two in series"), "3.9 kΩ and 1.8 kΩ (exact)");
        let changes = [("part", "capacitor"), ("farads", "5n7")];
        let capacitor = run(&CALCULATOR, &changes).unwrap();
        assert_eq!(
            capacitor.value("Two in parallel"),
            "3.9 nF and 1.8 nF (exact)"
        );
    }
}
