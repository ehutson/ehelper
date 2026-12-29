//! Adding an assortment box in one go, such as every E12 resistor from 10 Ω to 1 MΩ.

use crate::calculators::Series;
use crate::units::{self, FARAD, OHM};

use super::{Entry, Specs};

#[derive(Debug, Clone, PartialEq)]
pub struct Range {
    pub capacitors: bool,
    pub series: Series,
    pub from: String,
    pub to: String,
    pub specs: Specs,
}

impl Range {
    pub fn resistors() -> Self {
        Self {
            capacitors: false,
            series: Series::E12,
            from: "10".into(),
            to: "1M".into(),
            specs: Specs::default(),
        }
    }

    pub fn capacitors() -> Self {
        Self {
            capacitors: true,
            series: Series::E6,
            from: "100p".into(),
            to: "1u".into(),
            specs: Specs::default(),
        }
    }

    pub fn entries(&self) -> Result<Vec<Entry>, String> {
        let (unit, limits) = if self.capacitors {
            (FARAD, 1e-12..=0.1)
        } else {
            (OHM, 0.1..=1e9)
        };
        let read = |text: &str| {
            let value = units::parse(text, unit).map_err(|e| e.to_string())?;
            if limits.contains(&value) {
                Ok(value)
            } else {
                Err(format!(
                    "Use values from {} to {}",
                    units::format(*limits.start(), unit),
                    units::format(*limits.end(), unit)
                ))
            }
        };
        let (from, to) = (read(&self.from)?, read(&self.to)?);
        let decade = |value: f64| value.log10().floor() as i32;
        let base = self.series.decade();
        let entries: Vec<_> = (decade(from) - 1..=decade(to) + 1)
            .flat_map(|exponent| base.iter().map(move |value| value * 10f64.powi(exponent)))
            .filter(|value| *value >= from * (1.0 - 1e-9) && *value <= to * (1.0 + 1e-9))
            .map(|value| Entry::with_details(value, unit, vec![]).filled(&self.specs))
            .collect();
        if entries.is_empty() {
            Err("There are no values in that range".to_owned())
        } else {
            Ok(entries)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_every_value_once_with_both_ends() {
        let names = |range: &Range| -> Vec<String> {
            let entries = range.entries().unwrap();
            entries.into_iter().map(|entry| entry.name).collect()
        };
        let resistors = names(&Range::resistors());
        assert_eq!(resistors.len(), 61);
        assert_eq!((&*resistors[0], &*resistors[60]), ("10 Ω", "1 MΩ"));
        let capacitors = names(&Range::capacitors());
        assert_eq!(capacitors.len(), 25);
        assert_eq!((&*capacitors[0], &*capacitors[24]), ("100 pF", "1 µF"));
    }

    #[test]
    fn explains_a_range_it_cannot_use() {
        for (from, to) in [("1M", "10"), ("x", "1M"), ("0", "1M"), ("10", "1e30")] {
            let range = Range {
                from: from.into(),
                to: to.into(),
                ..Range::resistors()
            };
            assert!(range.entries().is_err(), "{from} to {to}");
        }
    }
}
