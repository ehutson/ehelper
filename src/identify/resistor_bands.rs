//! Resistor color bands (IEC 60062), in both directions.

use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Color {
    Black,
    Brown,
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Violet,
    Grey,
    White,
    Gold,
    Silver,
}

use Color::*;

impl Color {
    pub const ALL: [Self; 12] = [
        Black, Brown, Red, Orange, Yellow, Green, Blue, Violet, Grey, White, Gold, Silver,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Black => "Black",
            Brown => "Brown",
            Red => "Red",
            Orange => "Orange",
            Yellow => "Yellow",
            Green => "Green",
            Blue => "Blue",
            Violet => "Violet",
            Grey => "Grey",
            White => "White",
            Gold => "Gold",
            Silver => "Silver",
        }
    }

    fn digit(self) -> Option<u32> {
        match self {
            Gold | Silver => None,
            digit => Some(digit as u32),
        }
    }

    fn from_digit(digit: u32) -> Self {
        Self::ALL[digit as usize]
    }

    fn exponent(self) -> i32 {
        match self {
            Gold => -1,
            Silver => -2,
            digit => digit as i32,
        }
    }

    fn from_exponent(exponent: i32) -> Option<Self> {
        match exponent {
            -2 => Some(Silver),
            -1 => Some(Gold),
            0..=9 => Some(Self::from_digit(exponent as u32)),
            _ => None,
        }
    }

    /// Tolerance in percent.
    pub fn tolerance(self) -> Option<f64> {
        Some(match self {
            Brown => 1.0,
            Red => 2.0,
            Orange => 0.05,
            Yellow => 0.02,
            Green => 0.5,
            Blue => 0.25,
            Violet => 0.1,
            Grey => 0.01,
            Gold => 5.0,
            Silver => 10.0,
            Black | White => return None,
        })
    }

    /// Temperature coefficient in ppm per kelvin.
    pub fn temperature_coefficient(self) -> Option<u32> {
        Some(match self {
            Black => 250,
            Brown => 100,
            Red => 50,
            Orange => 15,
            Yellow => 25,
            Green => 20,
            Blue => 10,
            Violet => 5,
            Grey => 1,
            White | Gold | Silver => return None,
        })
    }
}

/// What a band stands for, given how many bands the resistor has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Digit,
    Multiplier,
    Tolerance,
    TemperatureCoefficient,
}

impl Role {
    pub fn name(self) -> &'static str {
        match self {
            Self::Digit => "Digit",
            Self::Multiplier => "Multiplier",
            Self::Tolerance => "Tolerance",
            Self::TemperatureCoefficient => "Temp. coefficient",
        }
    }

    pub fn allows(self, color: Color) -> bool {
        match self {
            Self::Digit => color.digit().is_some(),
            Self::Multiplier => true,
            Self::Tolerance => color.tolerance().is_some(),
            Self::TemperatureCoefficient => color.temperature_coefficient().is_some(),
        }
    }
}

/// The meaning of each band on a resistor with 3 to 6 bands.
pub fn roles(band_count: usize) -> &'static [Role] {
    use Role::*;
    match band_count {
        3 => &[Digit, Digit, Multiplier],
        4 => &[Digit, Digit, Multiplier, Tolerance],
        5 => &[Digit, Digit, Digit, Multiplier, Tolerance],
        6 => &[
            Digit,
            Digit,
            Digit,
            Multiplier,
            Tolerance,
            TemperatureCoefficient,
        ],
        _ => &[],
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    pub ohms: f64,
    /// In percent.
    pub tolerance: f64,
    /// In ppm per kelvin.
    pub temperature_coefficient: Option<u32>,
}

/// Reads bands from left to right. Returns `None` if a color can't be in its place.
pub fn decode(bands: &[Color]) -> Option<Reading> {
    let roles = roles(bands.len());
    if roles.is_empty() {
        return None;
    }
    let mut digits = 0;
    let mut reading = Reading {
        ohms: 0.0,
        // Resistors without a tolerance band are 20% parts.
        tolerance: 20.0,
        temperature_coefficient: None,
    };
    for (band, role) in bands.iter().zip(roles) {
        match role {
            Role::Digit => digits = digits * 10 + band.digit()?,
            Role::Multiplier => reading.ohms = scale(digits, band.exponent()),
            Role::Tolerance => reading.tolerance = band.tolerance()?,
            Role::TemperatureCoefficient => {
                reading.temperature_coefficient = Some(band.temperature_coefficient()?);
            }
        }
    }
    Some(reading)
}

fn scale(digits: u32, exponent: i32) -> f64 {
    // Dividing by a whole power of ten keeps values such as 4.7 exact.
    if exponent < 0 {
        f64::from(digits) / 10f64.powi(-exponent)
    } else {
        f64::from(digits) * 10f64.powi(exponent)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum EncodeError {
    #[error("That value needs a third digit, so use 5 or 6 bands")]
    NeedsThreeDigits,
    #[error("That value has more digits than color bands can show")]
    TooPrecise,
    #[error("Color bands can't show a value that small or large")]
    OutOfRange,
}

/// Changes the value bands to show `ohms`, and keeps the tolerance bands as they are.
pub fn set_value(bands: &mut [Color], ohms: f64) -> Result<(), EncodeError> {
    let digit_count = roles(bands.len())
        .iter()
        .filter(|role| **role == Role::Digit)
        .count() as u32;
    if ohms == 0.0 {
        bands[..=digit_count as usize].fill(Black);
        return Ok(());
    }
    if !(0.01..1e12).contains(&ohms) {
        return Err(EncodeError::OutOfRange);
    }
    let Some((digits, exponent)) = super::digits_and_exponent(ohms, digit_count) else {
        return Err(
            if digit_count == 2 && super::digits_and_exponent(ohms, 3).is_some() {
                EncodeError::NeedsThreeDigits
            } else {
                EncodeError::TooPrecise
            },
        );
    };
    // Very small values need leading black bands, as in 0.05 Ω.
    let (digits, exponent) = shift_into_range(digits, exponent).ok_or(EncodeError::OutOfRange)?;
    let multiplier = Color::from_exponent(exponent).ok_or(EncodeError::OutOfRange)?;
    for place in 0..digit_count {
        let digit = digits / 10u32.pow(digit_count - 1 - place) % 10;
        bands[place as usize] = Color::from_digit(digit);
    }
    bands[digit_count as usize] = multiplier;
    Ok(())
}

fn shift_into_range(mut digits: u32, mut exponent: i32) -> Option<(u32, i32)> {
    while exponent < -2 {
        if !digits.is_multiple_of(10) {
            return None;
        }
        digits /= 10;
        exponent += 1;
    }
    Some((digits, exponent))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_common_resistors() {
        let cases: [(&[Color], f64, f64); 6] = [
            (&[Yellow, Violet, Red, Gold], 4700.0, 5.0),
            (&[Brown, Black, Orange, Silver], 10e3, 10.0),
            (&[Yellow, Violet, Gold, Gold], 4.7, 5.0),
            (&[Red, Red, Silver, Gold], 0.22, 5.0),
            (&[Yellow, Violet, Black, Brown, Brown], 4700.0, 1.0),
            (&[Brown, Black, Green], 1e6, 20.0),
        ];
        for (bands, ohms, tolerance) in cases {
            let reading = decode(bands).unwrap();
            assert_eq!((reading.ohms, reading.tolerance), (ohms, tolerance));
        }
        let six = decode(&[Red, Red, Black, Red, Brown, Red]).unwrap();
        assert_eq!(six.ohms, 22e3);
        assert_eq!(six.temperature_coefficient, Some(50));
    }

    #[test]
    fn rejects_colors_in_the_wrong_place() {
        assert_eq!(decode(&[Gold, Violet, Red, Gold]), None);
        assert_eq!(decode(&[Yellow, Violet, Red, Black]), None);
        assert_eq!(decode(&[Yellow, Violet]), None);
    }

    #[test]
    fn writes_values_as_bands() {
        let mut four = [Black, Black, Black, Gold];
        set_value(&mut four, 4700.0).unwrap();
        assert_eq!(four, [Yellow, Violet, Red, Gold]);
        set_value(&mut four, 0.05).unwrap();
        assert_eq!(four, [Black, Green, Silver, Gold]);
        set_value(&mut four, 0.0).unwrap();
        assert_eq!(four, [Black, Black, Black, Gold]);

        let mut five = [Black, Black, Black, Black, Brown];
        set_value(&mut five, 49.9).unwrap();
        assert_eq!(five, [Yellow, White, White, Gold, Brown]);
    }

    #[test]
    fn explains_values_that_do_not_fit() {
        let mut four = [Brown, Black, Black, Gold];
        assert_eq!(
            set_value(&mut four, 4990.0),
            Err(EncodeError::NeedsThreeDigits)
        );
        assert_eq!(set_value(&mut four, 4999.0), Err(EncodeError::TooPrecise));
        assert_eq!(set_value(&mut four, 1e13), Err(EncodeError::OutOfRange));
        assert_eq!(four, [Brown, Black, Black, Gold], "bands stay as they were");
    }

    #[test]
    fn every_standard_value_survives_a_round_trip() {
        use crate::calculators::Series;
        for (series, count) in [(Series::E24, 4), (Series::E96, 5)] {
            for value in series.decade() {
                for exponent in 0..7 {
                    let ohms = value * 10f64.powi(exponent);
                    let mut bands = vec![Gold; count];
                    set_value(&mut bands, ohms).unwrap();
                    let read = decode(&bands).unwrap().ohms;
                    assert!((read / ohms - 1.0).abs() < 1e-9, "{ohms} read as {read}");
                }
            }
        }
    }
}
