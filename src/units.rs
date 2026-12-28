//! Reading and writing component values the way they appear on schematics.
//!
//! `4k7`, `4.7k`, `4.7 kΩ` and `4700` all read as the same resistance.

use thiserror::Error;

pub const OHM: &str = "Ω";
pub const FARAD: &str = "F";
pub const VOLT: &str = "V";
pub const AMP: &str = "A";
pub const WATT: &str = "W";
pub const HERTZ: &str = "Hz";
pub const DECIBEL: &str = "dB";
pub const PERCENT: &str = "%";
pub const CELSIUS: &str = "°C";
pub const CELSIUS_PER_WATT: &str = "°C/W";
pub const SIEMENS: &str = "S";
/// Plain ratios such as a gain or hFE.
pub const RATIO: &str = "×";

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ParseError {
    #[error("Enter a value")]
    Empty,
    #[error("Can't read “{0}” as a value")]
    Invalid(String),
}

/// Parses a value written with an optional SI prefix and an optional `unit`.
///
/// Prefixes are case-sensitive where it matters: `m` is milli and `M` is mega.
pub fn parse(text: &str, unit: &str) -> Result<f64, ParseError> {
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.is_empty() {
        return Err(ParseError::Empty);
    }
    let invalid = || ParseError::Invalid(text.trim().to_owned());

    let number_text = strip_unit(&compact, unit);
    let (number, rest) = split_number(number_text);
    let (scale, fraction) = split_prefix(rest).ok_or_else(invalid)?;

    let value = if fraction.is_empty() {
        number.parse::<f64>().map_err(|_| invalid())? * scale
    } else {
        // Infix notation: the prefix stands in for the decimal point, as in 4k7.
        let whole_is_plain = number.chars().all(|c| c.is_ascii_digit());
        if !whole_is_plain || !fraction.chars().all(|c| c.is_ascii_digit()) {
            return Err(invalid());
        }
        format!("{number}.{fraction}")
            .parse::<f64>()
            .map_err(|_| invalid())?
            * scale
    };

    if value.is_finite() {
        Ok(value)
    } else {
        Err(invalid())
    }
}

fn strip_unit<'a>(text: &'a str, unit: &str) -> &'a str {
    let aliases: &[&str] = match unit {
        // U+2126 is the dedicated ohm sign; keyboards usually produce U+03A9.
        OHM => &["Ω", "\u{2126}", "ohms", "ohm", "Ohms", "Ohm", "R"],
        HERTZ => &["Hz", "hz", "HZ"],
        DECIBEL => &["dB", "db"],
        CELSIUS => &["°C", "C"],
        CELSIUS_PER_WATT => &["°C/W", "C/W", "K/W"],
        RATIO => &["×", "x"],
        other => return text.strip_suffix(other).unwrap_or(text),
    };
    aliases
        .iter()
        .find_map(|alias| text.strip_suffix(alias))
        .unwrap_or(text)
}

/// Splits off the leading number, including an exponent such as `e-9`.
fn split_number(text: &str) -> (&str, &str) {
    let bytes = text.as_bytes();
    let mut end = 0;
    if matches!(bytes.first(), Some(b'+' | b'-')) {
        end += 1;
    }
    while end < bytes.len() && (bytes[end].is_ascii_digit() || bytes[end] == b'.') {
        end += 1;
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let mut exponent = end + 1;
        if matches!(bytes.get(exponent), Some(b'+' | b'-')) {
            exponent += 1;
        }
        let digits = exponent;
        while exponent < bytes.len() && bytes[exponent].is_ascii_digit() {
            exponent += 1;
        }
        if exponent > digits {
            end = exponent;
        }
    }
    text.split_at(end)
}

/// Reads the prefix at the start of `text`; returns its scale and what follows.
fn split_prefix(text: &str) -> Option<(f64, &str)> {
    let Some(first) = text.chars().next() else {
        return Some((1.0, ""));
    };
    if let Some(head) = text.get(..3)
        && head.eq_ignore_ascii_case("meg")
    {
        return Some((1e6, &text[3..]));
    }
    let scale = match first {
        'p' => 1e-12,
        'n' => 1e-9,
        'u' | 'µ' | 'μ' => 1e-6,
        'm' => 1e-3,
        'R' => 1.0,
        'k' | 'K' => 1e3,
        'M' => 1e6,
        'G' => 1e9,
        _ => return None,
    };
    Some((scale, &text[first.len_utf8()..]))
}

/// Formats a value with an SI prefix and up to four significant digits.
pub fn format(value: f64, unit: &str) -> String {
    if !value.is_finite() {
        return "–".to_owned();
    }
    if matches!(unit, DECIBEL | PERCENT | CELSIUS | CELSIUS_PER_WATT | RATIO) {
        let number = significant(value);
        return if unit == PERCENT || unit == RATIO {
            format!("{number}{unit}")
        } else {
            format!("{number} {unit}")
        };
    }
    if value == 0.0 {
        return format!("0 {unit}");
    }

    const PREFIXES: [(i32, &str); 8] = [
        (-12, "p"),
        (-9, "n"),
        (-6, "µ"),
        (-3, "m"),
        (0, ""),
        (3, "k"),
        (6, "M"),
        (9, "G"),
    ];
    // Capacitors are marked 2200 µF, never 2.2 mF, and sub-ohm resistors 0.22 Ω.
    let usable = match unit {
        FARAD => &PREFIXES[..3],
        OHM => &PREFIXES[4..],
        _ => &PREFIXES[..],
    };
    // Round first so that 999.96 becomes 1 k rather than 1000.
    let rounded = round_significant(value, 4);
    let (exponent, prefix) = usable
        .iter()
        .rev()
        .find(|(exponent, _)| rounded.abs() >= 10f64.powi(*exponent) * (1.0 - 1e-9))
        .unwrap_or(&usable[0]);
    format!(
        "{} {prefix}{unit}",
        significant(value / 10f64.powi(*exponent))
    )
}

fn round_significant(value: f64, digits: i32) -> f64 {
    if value == 0.0 {
        return 0.0;
    }
    let scale = 10f64.powi(digits - 1 - value.abs().log10().floor() as i32);
    (value * scale).round() / scale
}

fn significant(value: f64) -> String {
    let rounded = round_significant(value, 4);
    let decimals = if rounded == 0.0 {
        0
    } else {
        (3 - rounded.abs().log10().floor() as i32).clamp(0, 6) as usize
    };
    let text = format!("{rounded:.decimals$}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_reads(text: &str, unit: &str, expected: f64) {
        let value = parse(text, unit).unwrap_or_else(|e| panic!("{text}: {e}"));
        assert!(
            (value - expected).abs() <= expected.abs() * 1e-12,
            "{text} read as {value}, expected {expected}"
        );
    }

    #[test]
    fn reads_schematic_notation() {
        for text in [
            "4k7", "4.7k", "4.7K", "4.7 kΩ", "4700", "4700R", "4.7e3", "4k7Ω",
        ] {
            assert_reads(text, OHM, 4700.0);
        }
        assert_reads("R47", OHM, 0.47);
        assert_reads("2R2", OHM, 2.2);
        assert_reads("1M", OHM, 1e6);
        assert_reads("1meg", OHM, 1e6);
        assert_reads("2M2", OHM, 2.2e6);
        assert_reads("4n7", FARAD, 4.7e-9);
        assert_reads("0.047u", FARAD, 47e-9);
        assert_reads("100nF", FARAD, 100e-9);
        assert_reads("2.2 µF", FARAD, 2.2e-6);
        assert_reads("20 mA", AMP, 0.02);
        assert_reads("-12", VOLT, -12.0);
        assert_reads("60hz", HERTZ, 60.0);
        assert_reads("5%", PERCENT, 5.0);
    }

    #[test]
    fn milli_and_mega_are_different() {
        assert_reads("1m", AMP, 1e-3);
        assert_reads("1M", HERTZ, 1e6);
    }

    #[test]
    fn rejects_what_it_cannot_read() {
        assert_eq!(parse("  ", OHM), Err(ParseError::Empty));
        for text in [
            "k", "abc", "1.2.3", "4.7k7", "10kV", "1,000", "-", "1e999", "4k7k", "é",
        ] {
            assert!(parse(text, OHM).is_err(), "{text} should be rejected");
        }
    }

    #[test]
    fn formats_with_prefixes() {
        assert_eq!(format(4700.0, OHM), "4.7 kΩ");
        assert_eq!(format(0.22, OHM), "0.22 Ω");
        assert_eq!(format(999.96, OHM), "1 kΩ");
        assert_eq!(format(1e6, OHM), "1 MΩ");
        assert_eq!(format(47e-9, FARAD), "47 nF");
        assert_eq!(format(100e-9, FARAD), "100 nF");
        assert_eq!(format(2200e-6, FARAD), "2200 µF");
        assert_eq!(format(1e-9, FARAD), "1 nF");
        assert_eq!(format(0.0, VOLT), "0 V");
        assert_eq!(format(-0.5, VOLT), "-500 mV");
        assert_eq!(format(720.48, HERTZ), "720.5 Hz");
        assert_eq!(format(41.4523, DECIBEL), "41.45 dB");
        assert_eq!(format(f64::INFINITY, OHM), "–");
    }

    #[test]
    fn formatted_values_can_be_read_back() {
        for value in [1.0, 4.7e3, 9.1e6, 680.0] {
            assert_reads(&format(value, OHM), OHM, value);
        }
        for value in [4.7e-12, 47e-9, 2200e-6] {
            assert_reads(&format(value, FARAD), FARAD, value);
        }
    }
}
