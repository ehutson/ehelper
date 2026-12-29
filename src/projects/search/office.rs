//! The text in LibreOffice and newer Microsoft Office files.

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use roxmltree::{Document, Node};
use zip::ZipArchive;

/// Much more than any real document, so that a tiny file can't fill the memory.
const MAX_UNPACKED: u64 = 50_000_000;

type Archive = ZipArchive<BufReader<File>>;

/// Reads the text line by line. The cells of a table row are separated by tabs.
/// `None` if the file is damaged or has a password.
pub fn read(path: &Path) -> Option<String> {
    let mut archive = ZipArchive::new(BufReader::new(File::open(path).ok()?)).ok()?;
    let mut text = String::new();
    if let Some(xml) = unpack(&mut archive, "word/document.xml") {
        paragraphs(Document::parse(&xml).ok()?.root(), &mut text);
    } else if let Some(xml) = unpack(&mut archive, "content.xml") {
        paragraphs(Document::parse(&xml).ok()?.root(), &mut text);
    } else {
        spreadsheet(&mut archive, &mut text)?;
    }
    Some(text)
}

fn unpack(archive: &mut Archive, name: &str) -> Option<String> {
    let mut xml = String::new();
    let file = archive.by_name(name).ok()?;
    file.take(MAX_UNPACKED).read_to_string(&mut xml).ok()?;
    Some(xml)
}

fn is(node: &Node, name: &str) -> bool {
    node.tag_name().name() == name
}

/// Both formats call a paragraph `p`, and LibreOffice also has `h` for headings.
fn paragraphs(node: Node, text: &mut String) {
    for child in node.children() {
        if child.is_text() {
            // Only Word writes spaces between its elements that mean nothing.
            let in_word = node
                .tag_name()
                .namespace()
                .is_some_and(|n| n.contains("word"));
            if !in_word || is(&node, "t") {
                text.push_str(child.text().unwrap_or_default());
            }
            continue;
        }
        match child.tag_name().name() {
            "tab" | "s" | "br" | "line-break" => text.push(' '),
            // Tracked deletions are no longer part of the text.
            "del" | "tracked-changes" => {}
            _ => paragraphs(child, text),
        }
        match child.tag_name().name() {
            "p" | "h" => text.push('\n'),
            _ => {}
        }
    }
}

fn spreadsheet(archive: &mut Archive, text: &mut String) -> Option<()> {
    // Excel keeps each different text once, and cells refer to it by number.
    let mut shared = vec![];
    if let Some(xml) = unpack(archive, "xl/sharedStrings.xml") {
        let document = Document::parse(&xml).ok()?;
        let items = document.descendants().filter(|node| is(node, "si"));
        shared.extend(items.map(|item| words(&item)));
    }
    let mut sheets: Vec<String> = archive
        .file_names()
        .filter_map(|name| Some(name.ok()?.into_owned()))
        .filter(|name| name.starts_with("xl/worksheets/") && name.ends_with(".xml"))
        .collect();
    sheets.sort_by_key(|name| (name.len(), name.clone()));
    if sheets.is_empty() {
        return None;
    }
    for sheet in sheets {
        let xml = unpack(archive, &sheet)?;
        let document = Document::parse(&xml).ok()?;
        for row in document.descendants().filter(|node| is(node, "row")) {
            for cell in row.children().filter(|node| is(node, "c")) {
                let value = cell.children().find(|node| is(node, "v"));
                let value = value.and_then(|v| v.text()).unwrap_or_default();
                match cell.attribute("t") {
                    Some("s") => {
                        let index = value.parse::<usize>().ok();
                        let value = index.and_then(|index| shared.get(index));
                        text.push_str(value.map_or("", String::as_str));
                    }
                    Some("inlineStr") => text.push_str(&words(&cell)),
                    _ => text.push_str(value),
                }
                text.push('\t');
            }
            text.push('\n');
        }
    }
    Some(())
}

fn words(node: &Node) -> String {
    let texts = node.descendants().filter(|node| is(node, "t"));
    texts.filter_map(|t| t.text()).collect()
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    use super::*;

    fn read_files(files: &[(&str, &str)]) -> Option<String> {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a");
        let mut archive = ZipWriter::new(File::create(&path).unwrap());
        for (name, contents) in files {
            archive
                .start_file(*name, SimpleFileOptions::default())
                .unwrap();
            archive.write_all(contents.as_bytes()).unwrap();
        }
        archive.finish().unwrap();
        read(&path)
    }

    #[test]
    fn reads_word_documents() {
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:body><w:p><w:r><w:t>Bias at </w:t></w:r> <w:r><w:t>4.5 V</w:t></w:r></w:p>
            <w:p><w:del><w:r><w:delText>gone</w:delText></w:r></w:del><w:r><w:t>End</w:t></w:r></w:p>
            </w:body></w:document>"#;
        let text = read_files(&[("word/document.xml", xml)]);
        assert_eq!(text.as_deref(), Some("Bias at 4.5 V\nEnd\n"));
    }

    #[test]
    fn reads_libreoffice_documents() {
        let xml = r#"<o:body xmlns:o="o" xmlns:t="t"><t:h>Fuzz</t:h><t:p>Use a <t:span>2N3904</t:span><t:s/>here</t:p></o:body>"#;
        let text = read_files(&[("content.xml", xml)]);
        assert_eq!(text.as_deref(), Some("Fuzz\nUse a 2N3904 here\n"));
    }

    #[test]
    fn reads_excel_sheets() {
        let shared = "<sst><si><t>Ref</t></si><si><r><t>R</t></r><r><t>1</t></r></si></sst>";
        let sheet = r#"<worksheet><row><c t="s"><v>0</v></c><c t="s"><v>1</v></c><c><v>4700</v></c>
            <c t="inlineStr"><is><t>1%</t></is></c></row></worksheet>"#;
        let text = read_files(&[
            ("xl/sharedStrings.xml", shared),
            ("xl/worksheets/sheet1.xml", sheet),
        ]);
        assert_eq!(text.as_deref(), Some("Ref\tR1\t4700\t1%\t\n"));
    }

    #[test]
    fn other_archives_are_not_documents() {
        assert_eq!(read_files(&[("a.txt", "x")]), None);
    }
}
