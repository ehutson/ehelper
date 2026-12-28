//! Markdown notes, stored as ordinary files in the project folder.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Where new notes go inside a project folder.
const NOTES_FOLDER: &str = "notes";

/// A note that is open for editing.
#[derive(Debug)]
pub struct Note {
    path: PathBuf,
    pub text: String,
    /// The file's contents when last read or written, to notice outside changes.
    on_disk: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SaveOutcome {
    Saved,
    /// Another program changed or deleted the file, so nothing was written.
    ChangedOnDisk,
}

impl Note {
    pub fn open(path: &Path) -> io::Result<Self> {
        let text = fs::read_to_string(path)?;
        Ok(Self {
            path: path.to_owned(),
            on_disk: text.clone(),
            text,
        })
    }

    /// Creates `notes/<title>.md` in the project folder, without replacing a file.
    pub fn create(project_folder: &Path, title: &str) -> io::Result<Self> {
        let title = title.trim();
        let folder = project_folder.join(NOTES_FOLDER);
        // Only the notes folder: a missing project folder must stay missing.
        match fs::create_dir(&folder) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
        let path = folder.join(format!("{}.md", file_stem(title)));
        let text = format!("# {title}\n\n");
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?
            .write_all(text.as_bytes())?;
        Ok(Self {
            path,
            on_disk: text.clone(),
            text,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn is_changed(&self) -> bool {
        self.text != self.on_disk
    }

    /// Writes the note unless the file changed since it was last read.
    pub fn save(&mut self) -> io::Result<SaveOutcome> {
        if !self.is_changed() {
            return Ok(SaveOutcome::Saved);
        }
        let matches_disk = match fs::read(&self.path) {
            Ok(current) => current == self.on_disk.as_bytes() || current == self.text.as_bytes(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => false,
            Err(e) => return Err(e),
        };
        if !matches_disk {
            return Ok(SaveOutcome::ChangedOnDisk);
        }
        self.overwrite()?;
        Ok(SaveOutcome::Saved)
    }

    /// Writes the note whatever is in the file now.
    pub fn overwrite(&mut self) -> io::Result<()> {
        write_atomically(&self.path, self.text.as_bytes())?;
        self.on_disk.clone_from(&self.text);
        Ok(())
    }

    /// Drops the edits and reads the file again.
    pub fn reload(&mut self) -> io::Result<()> {
        *self = Self::open(&self.path)?;
        Ok(())
    }
}

/// Writes through a temporary file, so a crash or full disk can't leave half a note.
fn write_atomically(path: &Path, contents: &[u8]) -> io::Result<()> {
    let mut name = std::ffi::OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(".ehelper-tmp");
    let temporary = path.with_file_name(name);
    let write = || {
        let mut file = File::create(&temporary)?;
        file.write_all(contents)?;
        if let Ok(existing) = fs::metadata(path) {
            file.set_permissions(existing.permissions())?;
        }
        file.sync_all()?;
        fs::rename(&temporary, path)
    };
    write().inspect_err(|_| {
        // The write error is what matters; a leftover hidden file is harmless.
        let _ = fs::remove_file(&temporary);
    })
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
        let note = Note::create(folder.path(), " Bias / tone ideas! ").unwrap();
        assert_eq!(note.path(), folder.path().join("notes/bias-tone-ideas.md"));
        assert_eq!(
            fs::read_to_string(note.path()).unwrap(),
            "# Bias / tone ideas!\n\n"
        );
        let again = Note::create(folder.path(), "bias tone ideas").unwrap_err();
        assert_eq!(again.kind(), io::ErrorKind::AlreadyExists);
        assert!(Note::create(&folder.path().join("gone"), "x").is_err());
    }

    #[test]
    fn saves_edits() {
        let folder = tempfile::tempdir().unwrap();
        let mut note = Note::create(folder.path(), "a").unwrap();
        note.text.push_str("R5 = 4k7");
        assert!(note.is_changed());
        assert_eq!(note.save().unwrap(), SaveOutcome::Saved);
        assert!(!note.is_changed());
        assert_eq!(fs::read_to_string(note.path()).unwrap(), "# a\n\nR5 = 4k7");
        let left = fs::read_dir(folder.path().join("notes")).unwrap().count();
        assert_eq!(left, 1, "no temporary file is left behind");
    }

    #[test]
    fn never_silently_overwrites_an_outside_change() {
        let folder = tempfile::tempdir().unwrap();
        let mut note = Note::create(folder.path(), "a").unwrap();
        note.text.push_str("mine");
        fs::write(note.path(), "theirs").unwrap();
        assert_eq!(note.save().unwrap(), SaveOutcome::ChangedOnDisk);
        assert_eq!(fs::read_to_string(note.path()).unwrap(), "theirs");

        note.overwrite().unwrap();
        assert_eq!(fs::read_to_string(note.path()).unwrap(), "# a\n\nmine");

        fs::write(note.path(), "theirs").unwrap();
        note.reload().unwrap();
        assert_eq!(note.text, "theirs");
    }

    #[test]
    fn notices_a_deleted_file() {
        let folder = tempfile::tempdir().unwrap();
        let mut note = Note::create(folder.path(), "a").unwrap();
        fs::remove_file(note.path()).unwrap();
        note.text.push('x');
        assert_eq!(note.save().unwrap(), SaveOutcome::ChangedOnDisk);
    }
}
