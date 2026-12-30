//! Running Poppler's programs, and reading what they answer.

use std::path::Path;
use std::process::{Command, Stdio};

use eframe::egui::{ColorImage, Vec2, vec2};

use super::page_text::PageText;

/// Seconds after which a file or page that can't be read is given up.
const TIMEOUT: &str = "60";
/// Points of a PDF per inch.
const POINTS_PER_INCH: f32 = 72.0;

/// The sizes of all pages, as they are seen, in points of 1/72 inch.
pub fn page_sizes(path: &Path) -> Result<Vec<Vec2>, String> {
    // It stops at the last page, however many there are.
    let output = run("pdfinfo", &["-f", "1", "-l", "1000000"], path, &[])?;
    let sizes = parse_sizes(&String::from_utf8_lossy(&output));
    if sizes.is_empty() {
        return Err("has no pages".to_owned());
    }
    Ok(sizes)
}

fn parse_sizes(info: &str) -> Vec<Vec2> {
    let mut sizes: Vec<Vec2> = vec![];
    for line in info.lines() {
        // Such as `Page    1 size:  612 x 792 pts (letter)` and `Page    1 rot:   90`.
        // The title of the document can't look like that, because its line starts with `Title`.
        let words: Vec<&str> = line.split_whitespace().collect();
        match words[..] {
            ["Page", _, "size:", width, "x", height, ..] => {
                let side = |text: &str| text.parse().unwrap_or(0.0_f32).max(1.0);
                sizes.push(vec2(side(width), side(height)));
            }
            ["Page", _, "rot:", "90" | "270"] => {
                if let Some(size) = sizes.last_mut() {
                    *size = vec2(size.y, size.x);
                }
            }
            _ => {}
        }
    }
    sizes
}

/// A rectangle of a page, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

/// Draws a part of a page, which starts at 1, at `scale` pixels per point.
pub fn draw(path: &Path, page: usize, scale: f32, area: Area) -> Result<ColorImage, String> {
    let resolution = (scale * POINTS_PER_INCH).to_string();
    let page = page.to_string();
    let Area {
        x,
        y,
        width,
        height,
    } = area;
    let [x, y, width, height] = [x, y, width, height].map(|side| side.to_string());
    #[rustfmt::skip]
    let options = [
        "-q", "-cropbox", "-r", &resolution, "-f", &page, "-l", &page,
        "-x", &x, "-y", &y, "-W", &width, "-H", &height,
    ];
    let output = run("pdftoppm", &options, path, &[])?;
    parse_picture(&output).ok_or_else(|| "can't be drawn".to_owned())
}

/// Reads a picture in the PPM format: `P6`, the size, the brightest value, and the pixels.
fn parse_picture(bytes: &[u8]) -> Option<ColorImage> {
    let mut lines = bytes.splitn(4, |byte| *byte == b'\n');
    let (kind, size, depth) = (lines.next()?, lines.next()?, lines.next()?);
    let pixels = lines.next()?;
    let (width, height) = std::str::from_utf8(size).ok()?.split_once(' ')?;
    let size = [width.parse().ok()?, height.parse().ok()?];
    let is_whole = kind == b"P6" && depth == b"255" && pixels.len() == size[0] * size[1] * 3;
    is_whole.then(|| ColorImage::from_rgb(size, pixels))
}

/// The words of a page, which starts at 1, and where they are.
pub fn page_text(path: &Path, page: usize) -> Result<PageText, String> {
    let page = page.to_string();
    let options = ["-cropbox", "-f", &page, "-l", &page];
    // The first has the spaces and line ends as they should be copied, the second the places.
    let text = text(path, &options)?;
    let places = self::text(path, &[&options[..], &["-bbox-layout"]].concat())?;
    let text = text.trim_end_matches('\u{c}').to_owned();
    Ok(PageText::new(text, &places))
}

/// The text of a PDF in reading order, so that a phrase stays together in columns.
/// Every page ends with a form feed.
pub fn text(path: &Path, options: &[&str]) -> Result<String, String> {
    let options = [&["-q", "-enc", "UTF-8"], options].concat();
    let output = run("pdftotext", &options, path, &["-"])?;
    Ok(String::from_utf8_lossy(&output).into_owned())
}

/// An error says what is wrong, for after the file's name.
fn run(program: &str, options: &[&str], path: &Path, rest: &[&str]) -> Result<Vec<u8>, String> {
    let output = Command::new("timeout")
        .args([TIMEOUT, program])
        .args(options)
        .arg(path)
        .args(rest)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| "can't be read".to_owned())?;
    match output.status.code() {
        Some(0) => Ok(output.stdout),
        // What `timeout` answers if there is no such program.
        Some(127) => Err("needs the package poppler-utils".to_owned()),
        Some(124) => Err("takes too long to read".to_owned()),
        _ => Err("is damaged or has a password".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::Color32;

    use super::*;

    #[test]
    fn a_turned_page_has_its_sides_swapped() {
        let info = "Title:  Page 1 size: 5 x 5\nPages:  2\n\
                    Page    1 size:  612 x 792 pts (letter)\nPage    1 rot:   0\n\
                    Page    2 size:  595.28 x 841.89 pts (A4)\nPage    2 rot:   270\n";
        assert_eq!(
            parse_sizes(info),
            [vec2(612.0, 792.0), vec2(841.89, 595.28)]
        );
    }

    #[test]
    fn reads_a_picture_even_if_its_pixels_look_like_line_ends() {
        let picture = parse_picture(b"P6\n2 1\n255\n\n\n\n\xff\x00\x00").unwrap();
        assert_eq!(picture.resolution(), [2, 1]);
        assert_eq!(
            picture.pixels(),
            [Color32::from_rgb(10, 10, 10), Color32::RED]
        );
        assert!(parse_picture(b"P6\n2 1\n255\n\n").is_none(), "cut short");
        assert!(parse_picture(b"").is_none());
    }
}
