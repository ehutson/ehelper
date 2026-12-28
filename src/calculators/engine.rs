//! What every calculator has in common.
//!
//! A calculator is a list of input fields and a function from the typed text to
//! an [`Outcome`]. The UI, saving to a project and reloading work from that
//! description, so a new calculator needs no UI or database code.

use std::collections::BTreeMap;

use thiserror::Error;

use super::circuit::Circuit;
use super::series::Series;
use crate::units;

pub struct Calculator {
    /// Stored with saved calculations, so it must never change.
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub summary: &'static str,
    pub fields: &'static [Field],
    pub presets: &'static [Preset],
    /// Draws the circuit, for calculators that are about one.
    pub circuit: Option<fn(&Inputs) -> Circuit>,
    pub compute: fn(&Inputs) -> Result<Outcome, InputError>,
}

/// Starting values for a well-known circuit.
pub struct Preset {
    pub name: &'static str,
    pub values: &'static [(&'static str, &'static str)],
}

pub struct Field {
    /// Stored with saved calculations, so it must never change.
    pub key: &'static str,
    pub label: &'static str,
    pub kind: FieldKind,
    pub default: &'static str,
    pub hint: &'static str,
    /// Shows the field only while another choice has one of these values.
    pub shown_when: Option<(&'static str, &'static [&'static str])>,
}

pub enum FieldKind {
    Quantity {
        unit: &'static str,
    },
    /// Pairs of stored key and visible label.
    Choice(&'static [(&'static str, &'static str)]),
}

impl Field {
    pub const fn quantity(
        key: &'static str,
        label: &'static str,
        unit: &'static str,
        default: &'static str,
    ) -> Self {
        Self {
            key,
            label,
            kind: FieldKind::Quantity { unit },
            default,
            hint: "",
            shown_when: None,
        }
    }

    pub const fn choice(
        key: &'static str,
        label: &'static str,
        options: &'static [(&'static str, &'static str)],
    ) -> Self {
        Self {
            key,
            label,
            default: options[0].0,
            kind: FieldKind::Choice(options),
            hint: "",
            shown_when: None,
        }
    }

    pub const fn hint(mut self, hint: &'static str) -> Self {
        self.hint = hint;
        self
    }

    pub const fn when(mut self, choice: &'static str, values: &'static [&'static str]) -> Self {
        self.shown_when = Some((choice, values));
        self
    }

    pub fn is_shown(&self, inputs: &Inputs) -> bool {
        self.shown_when
            .is_none_or(|(key, values)| values.contains(&inputs.choice(key)))
    }
}

impl Calculator {
    pub fn defaults(&self) -> Inputs {
        Inputs(
            self.fields
                .iter()
                .map(|field| (field.key.to_owned(), field.default.to_owned()))
                .collect(),
        )
    }

    /// Completes stored inputs with defaults for fields added since they were saved.
    pub fn restore(&self, saved: &Inputs) -> Inputs {
        let mut inputs = self.defaults();
        for (key, value) in &saved.0 {
            if inputs.0.contains_key(key) {
                inputs.set(key, value);
            }
        }
        inputs
    }
}

/// The text typed into each field, by field key.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Inputs(pub BTreeMap<String, String>);

impl Inputs {
    pub fn set(&mut self, key: &str, value: impl Into<String>) {
        self.0.insert(key.to_owned(), value.into());
    }

    fn text(&self, key: &str) -> &str {
        self.0.get(key).map_or("", String::as_str)
    }

    pub fn text_mut(&mut self, key: &str) -> &mut String {
        self.0.entry(key.to_owned()).or_default()
    }

    pub fn choice(&self, key: &str) -> &str {
        self.text(key)
    }

    /// Whether a field is empty, which means that an optional part isn't fitted.
    pub fn is_blank(&self, key: &str) -> bool {
        self.text(key).trim().is_empty()
    }

    pub fn any(&self, key: &'static str, unit: &str) -> Result<f64, InputError> {
        units::parse(self.text(key), unit).map_err(|e| InputError::on(key, e.to_string()))
    }

    pub fn positive(&self, key: &'static str, unit: &str) -> Result<f64, InputError> {
        let value = self.any(key, unit)?;
        if value > 0.0 {
            Ok(value)
        } else {
            Err(InputError::on(key, "Must be more than zero"))
        }
    }

    pub fn zero_or_more(&self, key: &'static str, unit: &str) -> Result<f64, InputError> {
        let value = self.any(key, unit)?;
        if value >= 0.0 {
            Ok(value)
        } else {
            Err(InputError::on(key, "Can't be negative"))
        }
    }

    /// Like [`Self::positive`], but an empty field means the part isn't fitted.
    pub fn optional(&self, key: &'static str, unit: &str) -> Result<Option<f64>, InputError> {
        if self.is_blank(key) {
            Ok(None)
        } else {
            self.positive(key, unit).map(Some)
        }
    }

    /// A control position, returned as 0.0 to 1.0.
    pub fn position(&self, key: &'static str) -> Result<f64, InputError> {
        let percent = self.any(key, units::PERCENT)?;
        if (0.0..=100.0).contains(&percent) {
            Ok(percent / 100.0)
        } else {
            Err(InputError::on(key, "Must be from 0 to 100%"))
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{message}")]
pub struct InputError {
    /// The field to point at.
    pub field: &'static str,
    pub message: String,
}

impl InputError {
    pub fn on(field: &'static str, message: impl Into<String>) -> Self {
        Self {
            field,
            message: message.into(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Outcome {
    pub results: Vec<ResultLine>,
    pub notes: Vec<String>,
    pub response: Vec<Curve>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultLine {
    pub label: String,
    pub value: String,
}

/// Gain in dB over frequency in Hz.
#[derive(Debug, Clone, PartialEq)]
pub struct Curve {
    pub name: String,
    pub points: Vec<[f64; 2]>,
}

impl Curve {
    /// Samples a gain magnitude over the audio band, a little beyond hearing.
    pub fn audio_sweep(name: impl Into<String>, gain: impl Fn(f64) -> f64) -> Self {
        const POINTS: u32 = 241;
        let (low, high) = (10f64.log10(), 40_000f64.log10());
        let points = (0..POINTS)
            .map(|i| {
                let position = f64::from(i) / f64::from(POINTS - 1);
                let frequency = 10f64.powf(low + (high - low) * position);
                [frequency, to_db(gain(frequency))]
            })
            .collect();
        Self {
            name: name.into(),
            points,
        }
    }
}

impl Outcome {
    pub fn show(&mut self, label: &str, value: f64, unit: &str) {
        self.show_text(label, units::format(value, unit));
    }

    pub fn show_text(&mut self, label: &str, value: impl Into<String>) {
        self.results.push(ResultLine {
            label: label.to_owned(),
            value: value.into(),
        });
    }

    /// Shows an exact value, then the closest one that can be bought.
    pub fn show_with_standard(&mut self, label: &str, value: f64, unit: &str, series: Series) {
        self.show(label, value, unit);
        self.show(
            &format!("Nearest {} value", series.name()),
            series.nearest(value),
            unit,
        );
    }

    pub fn note(&mut self, note: impl Into<String>) {
        self.notes.push(note.into());
    }

    #[cfg(test)]
    pub fn value(&self, label: &str) -> &str {
        self.results
            .iter()
            .find(|line| line.label == label)
            .map(|line| line.value.as_str())
            .unwrap_or_else(|| panic!("no result called {label}: {:?}", self.results))
    }
}

/// Converts a voltage ratio to dB, with a floor so that silence stays plottable.
pub fn to_db(ratio: f64) -> f64 {
    20.0 * ratio.max(1e-10).log10()
}

/// Runs a calculator on its defaults with some fields changed.
#[cfg(test)]
pub fn run(calculator: &Calculator, changes: &[(&str, &str)]) -> Result<Outcome, InputError> {
    let mut inputs = calculator.defaults();
    for (key, value) in changes {
        assert!(inputs.0.contains_key(*key), "no field called {key}");
        inputs.set(key, *value);
    }
    (calculator.compute)(&inputs)
}
