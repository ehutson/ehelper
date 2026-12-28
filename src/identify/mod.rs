//! Reading the markings on parts, and working out the marking for a value.

pub mod capacitor;
pub mod resistor_bands;
pub mod smd;
pub mod ui;

/// Writes `value` as whole significant digits times a power of ten.
///
/// Returns `None` when the value needs more than `digits` digits.
fn digits_and_exponent(value: f64, digits: u32) -> Option<(u32, i32)> {
    if !(value.is_finite() && value > 0.0) {
        return None;
    }
    let mut exponent = value.log10().floor() as i32 - (digits as i32 - 1);
    let mut significant = (value / 10f64.powi(exponent)).round();
    if significant >= 10f64.powi(digits as i32) {
        significant /= 10.0;
        exponent += 1;
    }
    let written = significant * 10f64.powi(exponent);
    ((written / value - 1.0).abs() < 1e-6).then_some((significant as u32, exponent))
}
