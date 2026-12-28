//! Codes printed on surface-mount resistors.

use super::digits_and_exponent;
use crate::calculators::Series;

const EIA96_MULTIPLIERS: [(char, i32); 12] = [
    ('Z', -3),
    ('Y', -2),
    ('R', -2),
    ('X', -1),
    ('S', -1),
    ('A', 0),
    ('B', 1),
    ('H', 1),
    ('C', 2),
    ('D', 3),
    ('E', 4),
    ('F', 5),
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    pub ohms: f64,
    /// How the code is written, which also says the usual tolerance.
    pub style: &'static str,
}

/// Reads a code. Returns `None` if it isn't one.
pub fn decode(code: &str) -> Option<Reading> {
    let code = code.trim().to_ascii_uppercase();
    if !code.is_ascii() || code.is_empty() {
        return None;
    }
    if code.bytes().all(|b| b == b'0') {
        return Some(Reading {
            ohms: 0.0,
            style: "Zero-ohm link",
        });
    }
    if code.bytes().all(|b| b.is_ascii_digit()) {
        let style = match code.len() {
            3 => "Three digits, usually 5%",
            4 => "Four digits, usually 1%",
            _ => return None,
        };
        let (digits, exponent) = code.split_at(code.len() - 1);
        let digits: f64 = digits.parse().ok()?;
        let ohms = digits * 10f64.powi(exponent.parse().ok()?);
        return (ohms > 0.0).then_some(Reading { ohms, style });
    }
    decode_eia96(&code).or_else(|| decode_decimal(&code))
}

fn decode_eia96(code: &str) -> Option<Reading> {
    if code.len() != 3 {
        return None;
    }
    let index: usize = code[..2].parse().ok()?;
    let value = *Series::E96.decade().get(index.checked_sub(1)?)?;
    let letter = code.chars().last()?;
    let (_, exponent) = EIA96_MULTIPLIERS.iter().find(|(l, _)| *l == letter)?;
    // The table holds three-digit values, so 1.00 stands for 100.
    Some(Reading {
        ohms: value * 10f64.powi(exponent + 2),
        style: "EIA-96, 1%",
    })
}

fn decode_decimal(code: &str) -> Option<Reading> {
    let (letter, scale, style) = if code.contains('R') {
        ('R', 1.0, "R marks the decimal point")
    } else {
        ('L', 1e-3, "L marks the decimal point, in milliohms")
    };
    let (whole, fraction) = code.split_once(letter)?;
    let all_digits = |text: &str| text.bytes().all(|b| b.is_ascii_digit());
    if !all_digits(whole) || !all_digits(fraction) || code.len() == 1 {
        return None;
    }
    let ohms = format!("0{whole}.{fraction}0").parse::<f64>().ok()? * scale;
    (ohms > 0.0).then_some(Reading { ohms, style })
}

/// Every code that would be printed for a value, with its style.
pub fn codes_for(ohms: f64) -> Vec<(&'static str, String)> {
    if ohms == 0.0 {
        return vec![
            ("Three digits", "000".into()),
            ("Four digits", "0000".into()),
        ];
    }
    let mut codes = Vec::new();
    for (name, digits) in [("Three digits", 2), ("Four digits", 3)] {
        if let Some((significant, exponent)) = digits_and_exponent(ohms, digits) {
            if (0..=9).contains(&exponent) {
                codes.push((name, format!("{significant}{exponent}")));
            } else if let Some(code) = with_decimal_point(significant, exponent, digits as i32) {
                codes.push((name, code));
            }
        }
    }
    if let Some((significant, exponent)) = digits_and_exponent(ohms, 3)
        && let Some(index) = Series::E96
            .decade()
            .iter()
            .position(|v| (v * 100.0).round() as u32 == significant)
        && let Some((letter, _)) = EIA96_MULTIPLIERS.iter().find(|(_, e)| *e == exponent)
    {
        codes.push(("EIA-96 (1%)", format!("{:02}{letter}", index + 1)));
    }
    codes
}

/// Puts an `R` where the decimal point goes: 47 × 10⁻¹ becomes `4R7`.
fn with_decimal_point(significant: u32, exponent: i32, digits: i32) -> Option<String> {
    if exponent >= 0 {
        return None;
    }
    let text = significant.to_string();
    let whole = digits + exponent;
    if whole >= 0 {
        let (whole, fraction) = text.split_at(whole as usize);
        Some(format!("{whole}R{fraction}"))
    } else {
        Some(format!("R{}{text}", "0".repeat(-whole as usize)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ohms(code: &str) -> f64 {
        decode(code)
            .unwrap_or_else(|| panic!("can't read {code}"))
            .ohms
    }

    #[test]
    fn reads_each_style() {
        for (code, expected) in [
            ("472", 4_700.0),
            ("4701", 4_700.0),
            ("100", 10.0),
            ("4R7", 4.7),
            ("R047", 0.047),
            ("R22", 0.22),
            ("0R5", 0.5),
            ("5L00", 0.005),
            ("01C", 10_000.0),
            ("68X", 49.9),
            ("01y", 1.0),
            ("0", 0.0),
        ] {
            assert!((ohms(code) - expected).abs() <= expected * 1e-9, "{code}");
        }
    }

    #[test]
    fn rejects_other_text() {
        for code in [
            "", "47", "R", "97A", "00A", "ABC", "4Q7", "12345", "Ω47", "4R7R",
        ] {
            assert_eq!(decode(code), None, "{code}");
        }
    }

    #[test]
    fn writes_every_code_for_a_value() {
        assert_eq!(
            codes_for(10e3),
            [
                ("Three digits", "103".to_owned()),
                ("Four digits", "1002".to_owned()),
                ("EIA-96 (1%)", "01C".to_owned()),
            ]
        );
        assert_eq!(codes_for(4.7)[0].1, "4R7");
        assert_eq!(codes_for(0.047)[0].1, "R047");
        assert_eq!(
            codes_for(49.9),
            [
                ("Four digits", "49R9".to_owned()),
                ("EIA-96 (1%)", "68X".to_owned())
            ]
        );
    }

    #[test]
    fn written_codes_read_back() {
        for series in [Series::E24, Series::E96] {
            for value in series.decade() {
                for exponent in -2..6 {
                    let expected = value * 10f64.powi(exponent);
                    for (_, code) in codes_for(expected) {
                        let read = ohms(&code);
                        assert!(
                            (read / expected - 1.0).abs() < 1e-6,
                            "{code}: {read} vs {expected}"
                        );
                    }
                }
            }
        }
    }
}
