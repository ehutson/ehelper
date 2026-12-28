//! Markdown notes, stored as ordinary files in the project folder.

use std::fs;
use std::io;
use std::path::Path;

use super::text_file::TextFile;

/// Where new notes go inside a project folder.
const NOTES_FOLDER: &str = "notes";

/// Creates `notes/<title>.md` in the project folder, without replacing a file.
pub fn create(project_folder: &Path, title: &str) -> io::Result<TextFile> {
    let title = title.trim();
    let folder = project_folder.join(NOTES_FOLDER);
    // Only the notes folder: a missing project folder must stay missing.
    match fs::create_dir(&folder) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    let path = folder.join(format!("{}.md", file_stem(title)));
    TextFile::create(&path, &format!("# {title}\n\n"))
}

/// Turns a title into a tidy file name.
fn file_stem(title: &str) -> String {
    let words: Vec<String> = title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    if words.is_empty() {
        "note".to_owned()
    } else {
        words.join("-").chars().take(80).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_notes_without_replacing_any() {
        let folder = tempfile::tempdir().unwrap();
        let note = create(folder.path(), " Bias / tone ideas! ").unwrap();
        assert_eq!(note.path(), folder.path().join("notes/bias-tone-ideas.md"));
        assert_eq!(
            fs::read_to_string(note.path()).unwrap(),
            "# Bias / tone ideas!\n\n"
        );
        let again = create(folder.path(), "bias tone ideas").unwrap_err();
        assert_eq!(again.kind(), io::ErrorKind::AlreadyExists);
        assert!(create(&folder.path().join("gone"), "x").is_err());
    }
}
