//! Pictures embedded in a schematic.

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use eda_view::vector::{Image, Point};
use eframe::egui::{Color32, ColorImage};

/// What KiCad assumes when a picture doesn't say.
const PIXELS_PER_INCH: f64 = 300.0;
const MM_PER_INCH: f64 = 25.4;

pub struct Picture {
    pub page: String,
    /// Opposite corners, in millimetres.
    pub corners: [Point; 2],
    pub pixels: ColorImage,
}

pub fn decode(image: &Image) -> Option<Picture> {
    let bytes = BASE64_STANDARD.decode(&image.data).ok()?;
    let pixels = image::load_from_memory(&bytes).ok()?.into_rgba8();
    let (width, height) = pixels.dimensions();
    let mm = MM_PER_INCH / png_resolution(&bytes).unwrap_or(PIXELS_PER_INCH) * image.scale / 2.0;
    let (x, y) = (f64::from(width) * mm, f64::from(height) * mm);
    let [cx, cy] = image.center;
    Some(Picture {
        page: image.page.clone(),
        corners: [[cx - x, cy - y], [cx + x, cy + y]],
        pixels: ColorImage::new(
            [width as usize, height as usize],
            pixels
                .pixels()
                .map(|p| Color32::from_rgba_unmultiplied(p[0], p[1], p[2], p[3]))
                .collect(),
        ),
    })
}

/// Pixels per inch from a PNG's `pHYs` chunk.
fn png_resolution(bytes: &[u8]) -> Option<f64> {
    let mut rest = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
    loop {
        let (length, after) = rest.split_first_chunk::<4>()?;
        let (kind, data) = after.split_first_chunk::<4>()?;
        let length = u32::from_be_bytes(*length) as usize;
        match kind {
            b"pHYs" => {
                let per_meter = u32::from_be_bytes(*data.first_chunk()?);
                let is_meters = data.get(8) == Some(&1);
                let resolution = (f64::from(per_meter) * MM_PER_INCH / 1000.0).round();
                return (is_meters && resolution > 0.0).then_some(resolution);
            }
            b"IDAT" => return None,
            // Skips the data and its checksum.
            _ => rest = data.get(length + 4..)?,
        }
    }
}
