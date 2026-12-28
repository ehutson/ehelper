//! Capacitor markings such as `104K`, `4n7`, `.047` and `2A104J`.

use crate::units::{self, FARAD};

#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub farads: f64,
    pub tolerance: Option<&'static str>,
    pub volts: Option<f64>,
    /// Set when the marking alone doesn't settle the value.
    pub caution: Option<&'static str>,
}

/// Two-character DC voltage codes used on film and some ceramic capacitors.
const VOLTAGE_CODES: [(&str, f64); 25] = [
    ("0G", 4.0),
    ("0L", 5.5),
    ("0J", 6.3),
    ("1A", 10.0),
    ("1C", 16.0),
    ("1D", 20.0),
    ("1E", 25.0),
    ("1V", 35.0),
    ("1H", 50.0),
    ("1J", 63.0),
    ("1K", 80.0),
    ("2A", 100.0),
    ("2Q", 110.0),
    ("2B", 125.0),
    ("2C", 160.0),
    ("2Z", 180.0),
    ("2D", 200.0),
    ("2P", 220.0),
    ("2E", 250.0),
    ("2F", 315.0),
    ("2V", 350.0),
    ("2G", 400.0),
    ("2W", 450.0),
    ("2J", 630.0),
    ("3A", 1000.0),
];

fn tolerance(letter: char) -> Option<&'static str> {
    Some(match letter {
        'B' => "±0.1 pF",
        'C' => "±0.25 pF",
        'D' => "±0.5 pF",
        'F' => "±1%",
        'G' => "±2%",
        'H' => "±3%",
        'J' => "±5%",
        'K' => "±10%",
        'M' => "±20%",
        'Z' => "−20% to +80%",
        _ => return None,
    })
}

/// Reads a marking. Returns `None` if it isn't one this understands.
pub fn decode(marking: &str) -> Option<Reading> {
    let compact: String = marking.chars().filter(|c| !c.is_whitespace()).collect();
    // A voltage code only counts when a three-digit value follows it.
    if let Some((code, rest)) = compact.split_at_checked(2)
        && let Some((_, volts)) = VOLTAGE_CODES
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(code))
        && rest.len() >= 3
        && rest.as_bytes()[..3].iter().all(u8::is_ascii_digit)
        && let Some(reading) = decode_value(rest)
    {
        return Some(Reading {
            volts: Some(*volts),
            ..reading
        });
    }
    decode_value(&compact)
}

fn decode_value(text: &str) -> Option<Reading> {
    let number_end = text
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(text.len());
    let (number, rest) = text.split_at(number_end);

    let (farads, rest, caution) = match rest.chars().next() {
        // `R` marks the decimal point in picofarads, as in 4R7.
        Some('R' | 'r') => {
            let (value, rest) = take_infix(number, &rest[1..])?;
            (value * 1e-12, rest, None)
        }
        Some(prefix @ ('p' | 'n' | 'u' | 'µ' | 'μ' | 'm')) => {
            let scale = match prefix {
                'p' => 1e-12,
                'n' => 1e-9,
                'm' => 1e-3,
                _ => 1e-6,
            };
            let after = &rest[prefix.len_utf8()..];
            // Right after a prefix, F is farads rather than a 1% tolerance.
            if let Some(after) = after.strip_prefix('F') {
                (number.parse::<f64>().ok()? * scale, after, None)
            } else {
                let (value, rest) = take_infix(number, after)?;
                (value * scale, rest, None)
            }
        }
        _ => {
            let (farads, caution) = decode_bare_number(number)?;
            (farads, rest, caution)
        }
    };
    if farads <= 0.0 {
        return None;
    }

    let mut rest = rest;
    let mut found = None;
    if let Some(letter) = rest.chars().next()
        && let Some(meaning) = tolerance(letter.to_ascii_uppercase())
    {
        // Below 10 pF these letters mean picofarads instead of percent.
        found = Some(match letter.to_ascii_uppercase() {
            'F' if farads < 9.999e-12 => "±1 pF",
            'G' if farads < 9.999e-12 => "±2 pF",
            _ => meaning,
        });
        rest = &rest[1..];
    }
    let volts = if rest.is_empty() {
        None
    } else {
        let digits = rest.trim_end_matches(['V', 'v']);
        if !digits.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
            return None;
        }
        Some(digits.parse().ok()?)
    };
    Some(Reading {
        farads,
        tolerance: found,
        volts,
        caution,
    })
}

/// Reads the digits after a letter that stands in for the decimal point.
fn take_infix<'a>(whole: &str, after: &'a str) -> Option<(f64, &'a str)> {
    let end = after
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(after.len());
    let (fraction, rest) = after.split_at(end);
    let value = if fraction.is_empty() || whole.contains('.') {
        // 47n100 V would be ambiguous, but 0.1u100 can only be a voltage.
        return Some((whole.parse().ok()?, after));
    } else {
        format!("{whole}.{fraction}").parse().ok()?
    };
    Some((value, rest))
}

/// Reads a number that has no unit next to it.
fn decode_bare_number(number: &str) -> Option<(f64, Option<&'static str>)> {
    const BELOW_ONE: &str = "Read as microfarads, the custom for film capacitors.";
    const SMALL: &str = "Read as picofarads. On an electrolytic this would be microfarads.";
    let value: f64 = number.parse().ok()?;
    if number.contains('.') {
        return Some(if value < 1.0 {
            (value * 1e-6, Some(BELOW_ONE))
        } else {
            (value * 1e-12, Some(SMALL))
        });
    }
    if number.len() != 3 {
        return Some((value * 1e-12, Some(SMALL)));
    }
    let significant: f64 = number[..2].parse().ok()?;
    let exponent = match number.as_bytes()[2] - b'0' {
        // 8 and 9 mean hundredths and tenths of a picofarad.
        8 => -2,
        9 => -1,
        exponent => i32::from(exponent),
    };
    Some((significant * 10f64.powi(exponent - 12), None))
}

/// The three-digit code for a value, if it has one.
pub fn code_for(farads: f64) -> Option<String> {
    let (digits, exponent) = super::digits_and_exponent(farads * 1e12, 2)?;
    let last = match exponent {
        -2 => 8,
        -1 => 9,
        0..=7 => exponent,
        _ => return None,
    };
    Some(format!("{digits}{last}"))
}

/// The value written in each unit people use for capacitors.
pub fn equivalents(farads: f64) -> String {
    [(1e12, "pF"), (1e9, "nF"), (1e6, "µF")]
        .map(|(scale, unit)| {
            let text = format!("{:.8}", farads * scale);
            let text = text.trim_end_matches('0').trim_end_matches('.');
            format!("{text} {unit}")
        })
        .join(" = ")
}

/// Reads a typed value, taking the same spellings as the calculators.
pub fn parse_value(text: &str) -> Result<f64, String> {
    let farads = units::parse(text, FARAD).map_err(|e| e.to_string())?;
    if farads <= 0.0 {
        Err("Must be more than zero".to_owned())
    } else if farads >= 1.0 {
        // Almost always a forgotten prefix rather than a supercapacitor.
        Err("Add a unit, such as 47n or 0.1u".to_owned())
    } else {
        Ok(farads)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_reads(marking: &str, farads: f64, tolerance: Option<&str>, volts: Option<f64>) {
        let reading = decode(marking).unwrap_or_else(|| panic!("can't read {marking}"));
        assert!(
            (reading.farads / farads - 1.0).abs() < 1e-9,
            "{marking} read as {} F",
            reading.farads
        );
        assert_eq!(reading.tolerance, tolerance, "{marking}");
        assert_eq!(reading.volts, volts, "{marking}");
    }

    #[test]
    fn reads_three_digit_codes() {
        assert_reads("104", 100e-9, None, None);
        assert_reads("473J", 47e-9, Some("±5%"), None);
        assert_reads("101K", 100e-12, Some("±10%"), None);
        assert_reads("479", 4.7e-12, None, None);
        assert_reads("104F", 100e-9, Some("±1%"), None);
        assert_reads("104Z 50V", 100e-9, Some("−20% to +80%"), Some(50.0));
        assert_reads("104K100", 100e-9, Some("±10%"), Some(100.0));
    }

    #[test]
    fn reads_voltage_codes() {
        assert_reads("2A104J", 100e-9, Some("±5%"), Some(100.0));
        assert_reads("2E473K", 47e-9, Some("±10%"), Some(250.0));
        assert_reads("1h222j", 2.2e-9, Some("±5%"), Some(50.0));
    }

    #[test]
    fn reads_written_values() {
        assert_reads("4n7", 4.7e-9, None, None);
        assert_reads("n47", 0.47e-9, None, None);
        assert_reads("47nF", 47e-9, None, None);
        assert_reads("47nJ100", 47e-9, Some("±5%"), Some(100.0));
        assert_reads("4n7K", 4.7e-9, Some("±10%"), None);
        assert_reads("4R7", 4.7e-12, None, None);
        assert_reads("22µF 16V", 22e-6, None, Some(16.0));
        assert_reads(".047", 47e-9, None, None);
        assert_reads("0.1K 250V", 100e-9, Some("±10%"), Some(250.0));
        assert_reads("22", 22e-12, None, None);
    }

    #[test]
    fn small_parts_have_absolute_tolerances() {
        assert_reads("4R7C", 4.7e-12, Some("±0.25 pF"), None);
        assert_reads("5R6F", 5.6e-12, Some("±1 pF"), None);
    }

    #[test]
    fn flags_ambiguous_markings() {
        assert!(decode("104").unwrap().caution.is_none());
        assert!(decode("22").unwrap().caution.is_some());
        assert!(decode(".1").unwrap().caution.is_some());
    }

    #[test]
    fn rejects_other_text() {
        for marking in ["", "abc", "104Q", "1.2.3", "000", "KEMET", "µ", "4n7é"] {
            assert_eq!(decode(marking), None, "{marking}");
        }
    }

    #[test]
    fn writes_codes() {
        assert_eq!(code_for(100e-9).as_deref(), Some("104"));
        assert_eq!(code_for(4.7e-12).as_deref(), Some("479"));
        assert_eq!(code_for(22e-12).as_deref(), Some("220"));
        assert_eq!(code_for(2.2e-9).as_deref(), Some("222"));
        assert_eq!(code_for(123e-9), None);
    }

    #[test]
    fn codes_survive_a_round_trip() {
        use crate::calculators::Series;
        for value in Series::E24.decade() {
            for exponent in -12..=-6 {
                let farads = value * 10f64.powi(exponent);
                assert_reads(&code_for(farads).unwrap(), farads, None, None);
            }
        }
    }

    #[test]
    fn shows_every_unit() {
        assert_eq!(equivalents(100e-9), "100000 pF = 100 nF = 0.1 µF");
        assert_eq!(equivalents(4.7e-12), "4.7 pF = 0.0047 nF = 0.0000047 µF");
    }
}
