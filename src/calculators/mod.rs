//! Calculators for solid-state audio and pedal work.
//!
//! To add one, describe it as a [`Calculator`] in its own file and list it in [`ALL`].
//! Give it a circuit diagram if it is about a circuit.

mod bjt_bias;
mod circuit;
mod circuit_ui;
mod divider;
mod engine;
mod filter;
mod jfet_bias;
mod led;
mod levels;
mod network;
mod opamp;
mod power_amp;
mod power_supply;
mod series;
mod standard_values;
mod tone_stack;
pub mod ui;

pub use engine::{Calculator, Curve, Field, Inputs, ResultLine};
pub use series::Series;

/// Every calculator, in menu order. Those that share a category are next to each other.
pub const ALL: &[Calculator] = &[
    opamp::CALCULATOR,
    bjt_bias::CALCULATOR,
    jfet_bias::CALCULATOR,
    filter::CALCULATOR,
    tone_stack::BIG_MUFF,
    tone_stack::FENDER_MARSHALL,
    tone_stack::BAXANDALL,
    divider::CALCULATOR,
    led::CALCULATOR,
    power_supply::CALCULATOR,
    power_amp::CALCULATOR,
    levels::LEVELS,
    levels::GAIN,
    standard_values::CALCULATOR,
];

pub fn find(id: &str) -> Option<&'static Calculator> {
    ALL.iter().find(|calculator| calculator.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::FieldKind;
    use std::collections::HashSet;

    #[test]
    fn every_calculator_works_from_its_defaults_and_presets() {
        for calculator in ALL {
            let mut starts = vec![calculator.defaults()];
            for preset in calculator.presets {
                let mut inputs = calculator.defaults();
                for (key, value) in preset.values {
                    assert!(inputs.0.contains_key(*key), "{}: {key}", calculator.id);
                    inputs.set(key, *value);
                }
                starts.push(inputs);
            }
            for inputs in starts {
                let outcome = (calculator.compute)(&inputs)
                    .unwrap_or_else(|e| panic!("{}: {e} in {}", calculator.id, e.field));
                assert!(!outcome.results.is_empty(), "{}", calculator.id);
            }
        }
    }

    #[test]
    fn every_choice_works_with_the_defaults() {
        for calculator in ALL {
            for field in calculator.fields {
                let FieldKind::Choice(options) = &field.kind else {
                    continue;
                };
                for (key, _) in *options {
                    let mut inputs = calculator.defaults();
                    inputs.set(field.key, *key);
                    (calculator.compute)(&inputs)
                        .unwrap_or_else(|e| panic!("{} {key}: {e}", calculator.id));
                }
            }
        }
    }

    #[test]
    fn ids_are_unique() {
        let ids: HashSet<_> = ALL.iter().map(|c| c.id).collect();
        assert_eq!(ids.len(), ALL.len());
        for calculator in ALL {
            let keys: HashSet<_> = calculator.fields.iter().map(|f| f.key).collect();
            assert_eq!(keys.len(), calculator.fields.len(), "{}", calculator.id);
        }
    }

    #[test]
    fn restoring_keeps_saved_values_and_fills_gaps() {
        let calculator = find("rc-filter").unwrap();
        let mut saved = Inputs::default();
        saved.set("r", "47k");
        saved.set("removed-field", "1");
        let restored = calculator.restore(&saved);
        assert_eq!(restored.0["r"], "47k");
        assert_eq!(restored.0["c"], "22n");
        assert!(!restored.0.contains_key("removed-field"));
    }
}
