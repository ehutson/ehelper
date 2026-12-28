//! Preferred component values (the IEC 60063 E series).

const E6: [f64; 6] = [1.0, 1.5, 2.2, 3.3, 4.7, 6.8];
const E12: [f64; 12] = [1.0, 1.2, 1.5, 1.8, 2.2, 2.7, 3.3, 3.9, 4.7, 5.6, 6.8, 8.2];
const E24: [f64; 24] = [
    1.0, 1.1, 1.2, 1.3, 1.5, 1.6, 1.8, 2.0, 2.2, 2.4, 2.7, 3.0, 3.3, 3.6, 3.9, 4.3, 4.7, 5.1, 5.6,
    6.2, 6.8, 7.5, 8.2, 9.1,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Series {
    E6,
    E12,
    E24,
    E96,
}

impl Series {
    pub fn name(self) -> &'static str {
        match self {
            Self::E6 => "E6",
            Self::E12 => "E12",
            Self::E24 => "E24",
            Self::E96 => "E96",
        }
    }

    /// The values of one decade, from 1.0 up to but not including 10.
    pub fn decade(self) -> Vec<f64> {
        match self {
            Self::E6 => E6.to_vec(),
            Self::E12 => E12.to_vec(),
            Self::E24 => E24.to_vec(),
            Self::E96 => (0..96)
                .map(|i| (10f64.powf(f64::from(i) / 96.0) * 100.0).round() / 100.0)
                .collect(),
        }
    }

    /// Standard values from the decade below `value` to the decade above it.
    fn around(self, value: f64) -> Vec<f64> {
        let decade = value.log10().floor() as i32;
        let base = self.decade();
        (decade - 1..=decade + 1)
            .flat_map(|exponent| base.iter().map(move |v| v * 10f64.powi(exponent)))
            .collect()
    }

    /// The standard value with the smallest relative error. `value` must be positive.
    pub fn nearest(self, value: f64) -> f64 {
        closest(self.around(value), value, |v| *v)
    }

    /// The smallest standard value that is not below `value`.
    pub fn at_least(self, value: f64) -> f64 {
        self.around(value)
            .into_iter()
            .find(|v| *v >= value * (1.0 - 1e-9))
            .unwrap_or(value)
    }

    /// Whether `value` is one of the standard values.
    pub fn contains(self, value: f64) -> bool {
        value > 0.0 && (self.nearest(value) / value - 1.0).abs() < 1e-6
    }

    /// The pair whose values add up closest to `target`, larger value first.
    pub fn best_sum(self, target: f64) -> (f64, f64) {
        let pairs = self
            .around(target)
            .into_iter()
            .filter(|large| *large < target && *large >= target / 2.0 * 0.9)
            .map(|large| (large, self.nearest(target - large)));
        closest(pairs, target, |(a, b)| a + b)
    }

    /// The pair whose reciprocals combine closest to `target`, smaller value first.
    pub fn best_reciprocal_sum(self, target: f64) -> (f64, f64) {
        let pairs = self
            .around(target)
            .into_iter()
            .filter(|small| *small > target && *small <= target * 2.0 * 1.1)
            .map(|small| (small, self.nearest(1.0 / (1.0 / target - 1.0 / small))));
        closest(pairs, target, |(a, b)| a * b / (a + b))
    }
}

fn closest<T>(items: impl IntoIterator<Item = T>, target: f64, value: impl Fn(&T) -> f64) -> T {
    items
        .into_iter()
        .min_by(|a, b| {
            let error = |item: &T| (value(item) / target).ln().abs();
            error(a).total_cmp(&error(b))
        })
        .expect("every decade holds standard values around the target")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a / b - 1.0).abs() < 1e-9
    }

    #[test]
    fn e96_matches_the_published_table() {
        let e96 = Series::E96.decade();
        assert_eq!(e96.len(), 96);
        assert_eq!(&e96[..5], &[1.0, 1.02, 1.05, 1.07, 1.1]);
        assert_eq!(e96[30], 2.05);
        assert_eq!(e96[95], 9.76);
    }

    #[test]
    fn finds_the_nearest_value_across_decades() {
        assert!(close(Series::E24.nearest(15_915.0), 16_000.0));
        assert!(close(Series::E12.nearest(9_800.0), 10_000.0));
        assert!(close(Series::E12.nearest(47e-9), 47e-9));
    }

    #[test]
    fn rounds_up_when_a_minimum_matters() {
        assert!(close(Series::E12.at_least(350.0), 390.0));
        assert!(close(Series::E12.at_least(470.0), 470.0));
        assert!(close(Series::E12.at_least(8_300.0), 10_000.0));
    }

    #[test]
    fn pairs_beat_a_single_value() {
        for series in [Series::E6, Series::E12, Series::E24, Series::E96] {
            for target in [1.0, 5_000.0, 7_300.0, 9_990.0, 12_345.0] {
                let single = (series.nearest(target) / target).ln().abs();
                let (a, b) = series.best_sum(target);
                let (c, d) = series.best_reciprocal_sum(target);
                assert!(
                    ((a + b) / target).ln().abs() <= single.max(0.06),
                    "{a} + {b}"
                );
                assert!(
                    (c * d / (c + d) / target).ln().abs() <= single.max(0.06),
                    "{c} | {d}"
                );
            }
        }
        let (a, b) = Series::E12.best_reciprocal_sum(5_000.0);
        assert!(
            close(a, 10_000.0) && close(b, 10_000.0) || (a * b / (a + b) - 5_000.0).abs() < 50.0
        );
    }

    #[test]
    fn recognises_standard_values() {
        assert!(Series::E24.contains(4_700.0));
        assert!(!Series::E24.contains(4_800.0));
        assert!(Series::E96.contains(4_990.0));
    }
}
