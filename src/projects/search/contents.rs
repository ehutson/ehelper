//! The text of a project file, divided into places that can be shown.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::process::{Command, Stdio};

use super::office;
use crate::kicad::texts::{self, Place};
use crate::kicad::{self, Kind};
use crate::projects::files::{FileKind, ProjectFile, format_size};
use crate::projects::table::Table;

const MAX_TEXT: u64 = 10_000_000;
const MAX_DRAWING: u64 = 100_000_000;
/// Seconds after which a PDF that can't be read is given up.
const PDF_TIMEOUT: &str = "60";

/// A part of a file in which a phrase can be found.
#[derive(Debug, PartialEq)]
pub struct Section {
    pub text: String,
    pub kind: SectionKind,
}

#[derive(Debug, PartialEq)]
pub enum SectionKind {
    /// A whole text file.
    Lines,
    /// A whole document of which the lines or pages aren't known.
    Document,
    /// A page of a PDF, starting at 1.
    Page(usize),
    /// A row of a table, with tabs between the cells, and where each cell starts.
    Row { row: usize, cells: Vec<usize> },
    /// Something on a KiCad drawing.
    Drawing(Place),
}

/// Reads the text of a file.
///
/// Files that aren't documents, such as pictures, have none. An error says why
/// a document can't be searched, for after the file's name.
pub fn read(file: &ProjectFile) -> Result<Vec<Section>, String> {
    if let Some(kind) = Kind::of(&file.path) {
        return drawing(file, kind);
    }
    let extension = file.path.extension().unwrap_or_default();
    let extension = extension.to_string_lossy().to_lowercase();
    match (extension.as_str(), file.kind) {
        ("pdf", _) => pdf(&file.path),
        ("docx" | "odt" | "ods" | "xlsx", _) => {
            let text = office::read(&file.path).ok_or("can't be read")?;
            Ok(vec![Section {
                text,
                kind: SectionKind::Document,
            }])
        }
        ("doc" | "xls", _) => Err("is in an old Office format".to_owned()),
        // The voltages that a simulation wrote.
        ("raw", _) => Ok(vec![]),
        (_, FileKind::Table) => Ok(text_of(file)?.map_or_else(Vec::new, |text| rows(&text))),
        (_, FileKind::Note | FileKind::Simulation | FileKind::Document | FileKind::Code) => {
            Ok(lines(text_of(file)?))
        }
        // An unknown file is often a text, but it is no surprise if it isn't.
        (_, FileKind::Other) if file.size <= MAX_TEXT => Ok(lines(text_of(file)?)),
        _ => Ok(vec![]),
    }
}

fn lines(text: Option<String>) -> Vec<Section> {
    let section = |text| Section {
        text,
        kind: SectionKind::Lines,
    };
    text.map(section).into_iter().collect()
}

fn read_bytes(file: &ProjectFile, limit: u64) -> Result<Vec<u8>, String> {
    if file.size > limit {
        return Err(format!("is too large ({})", format_size(file.size)));
    }
    fs::read(&file.path).map_err(|error| match error.kind() {
        ErrorKind::PermissionDenied => "can't be read without permission".to_owned(),
        _ => "can't be read".to_owned(),
    })
}

/// `None` if the file isn't text.
fn text_of(file: &ProjectFile) -> Result<Option<String>, String> {
    Ok(decode(read_bytes(file, MAX_TEXT)?))
}

fn decode(bytes: Vec<u8>) -> Option<String> {
    let wide = |read: fn([u8; 2]) -> u16| {
        let (pairs, _) = bytes[2..].as_chunks::<2>();
        let units: Vec<u16> = pairs.iter().map(|pair| read(*pair)).collect();
        String::from_utf16_lossy(&units)
    };
    // LTspice writes these for schematics with special characters.
    match bytes.get(..2) {
        Some([0xff, 0xfe]) => return Some(wide(u16::from_le_bytes)),
        Some([0xfe, 0xff]) => return Some(wide(u16::from_be_bytes)),
        _ => {}
    }
    if bytes.contains(&0) {
        return None;
    }
    let text = String::from_utf8(bytes);
    // Otherwise it is most likely in the old Western encoding, as older models are.
    Some(text.unwrap_or_else(|error| error.as_bytes().iter().map(|b| char::from(*b)).collect()))
}

fn rows(text: &str) -> Vec<Section> {
    let table = Table::parse(text);
    let columns = table.column_count();
    let row = |row| {
        let mut text = String::new();
        let mut cells = vec![];
        for column in 0..columns {
            if column > 0 {
                text.push('\t');
            }
            cells.push(text.len());
            text.push_str(table.cell(row, column));
        }
        Section {
            text,
            kind: SectionKind::Row { row, cells },
        }
    };
    (0..table.row_count()).map(row).collect()
}

fn drawing(file: &ProjectFile, kind: kicad::Kind) -> Result<Vec<Section>, String> {
    let bytes = read_bytes(file, MAX_DRAWING)?;
    let texts = texts::read(kind, &String::from_utf8_lossy(&bytes)).ok_or("can't be read")?;
    let section = |found: texts::DrawingText| Section {
        text: found.text,
        kind: SectionKind::Drawing(found.place),
    };
    Ok(texts.into_iter().map(section).collect())
}

/// Reads a PDF in reading order, so that a phrase stays together in columns.
fn pdf(path: &Path) -> Result<Vec<Section>, String> {
    let text = pdf_text(path, PDF_TIMEOUT, &[])?;
    if !text.contains(char::is_alphanumeric) {
        return Err("is a scan or picture without text".to_owned());
    }
    // Every page ends with a form feed.
    let pages = text.split('\u{c}').enumerate();
    let pages = pages.filter(|(_, text)| !text.trim().is_empty());
    Ok(pages
        .map(|(index, text)| Section {
            text: text.to_owned(),
            kind: SectionKind::Page(index + 1),
        })
        .collect())
}

/// The words of one page where they are on the paper, so that tables can be read.
pub fn pdf_page(path: &Path, page: usize) -> Option<String> {
    let page = page.to_string();
    // The window waits for this, but a single page takes a few milliseconds.
    let text = pdf_text(path, "3", &["-layout", "-f", &page, "-l", &page]).ok()?;
    Some(text.trim_end().to_owned())
}

/// Reads a PDF with Poppler, which Ubuntu's own document viewer uses too. It is a
/// separate program, so a damaged file can't take the app down with it.
fn pdf_text(path: &Path, timeout: &str, options: &[&str]) -> Result<String, String> {
    let output = Command::new("timeout")
        .args([timeout, "pdftotext", "-q", "-enc", "UTF-8"])
        .args(options)
        .arg(path)
        .arg("-")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| "can't be read".to_owned())?;
    match output.status.code() {
        Some(0) => Ok(String::from_utf8_lossy(&output.stdout).into_owned()),
        // What `timeout` answers if there is no such program.
        Some(127) => Err("needs the package poppler-utils".to_owned()),
        Some(124) => Err("takes too long to read".to_owned()),
        _ => Err("is damaged or has a password".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_file(name: &str, contents: &[u8]) -> Result<Vec<Section>, String> {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(name);
        fs::write(&path, contents).unwrap();
        read(&ProjectFile {
            name: name.to_owned(),
            kind: FileKind::of(&path),
            size: contents.len() as u64,
            path,
        })
    }

    fn text(name: &str, contents: &[u8]) -> String {
        read_file(name, contents).unwrap().remove(0).text
    }

    #[test]
    fn reads_text_in_any_encoding() {
        assert_eq!(text("a.md", "4.7 µF".as_bytes()), "4.7 µF");
        assert_eq!(text("a.asc", b"4.7\xb5"), "4.7µ");
        assert_eq!(text("a.asc", b"\xff\xfe4\x00\xb5\x00"), "4µ");
        assert_eq!(text("LICENSE", b"free"), "free");
    }

    #[test]
    fn skips_what_is_not_text() {
        assert_eq!(read_file("a.bin", b"a\0b"), Ok(vec![]));
        assert_eq!(read_file("a.png", b"text"), Ok(vec![]));
        assert_eq!(read_file("a.gbr", b"text"), Ok(vec![]));
        assert!(read_file("a.doc", b"text").is_err());
        assert!(read_file("a.pdf", b"text").is_err());
        assert!(read_file("a.docx", b"text").is_err());
    }

    #[test]
    fn a_table_is_read_by_row() {
        let sections = read_file("a.csv", b"Ref,Value\nR1,\"4k7, 1%\"\n").unwrap();
        assert_eq!(sections[1].text, "R1\t4k7, 1%");
        let cells = vec![0, 3];
        assert_eq!(sections[1].kind, SectionKind::Row { row: 1, cells });
    }
}
