//! Text files that are edited in the app without losing changes made elsewhere.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// A text file that is open for editing.
#[derive(Debug)]
pub struct TextFile {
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

impl TextFile {
    pub fn open(path: &Path) -> io::Result<Self> {
        let text = fs::read_to_string(path)?;
        Ok(Self {
            path: path.to_owned(),
            on_disk: text.clone(),
            text,
        })
    }

    /// Creates a file, or fails if there already is one.
    pub fn create(path: &Path, text: &str) -> io::Result<Self> {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?
            .write_all(text.as_bytes())?;
        Ok(Self {
            path: path.to_owned(),
            on_disk: text.to_owned(),
            text: text.to_owned(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn is_changed(&self) -> bool {
        self.text != self.on_disk
    }

    /// Writes the file unless the file changed since it was last read.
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

    /// Writes the file whatever it holds now.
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

/// Writes through a temporary file, so a crash or full disk can't leave half a file.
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

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> (tempfile::TempDir, TextFile) {
        let folder = tempfile::tempdir().unwrap();
        let file = TextFile::create(&folder.path().join("a.md"), "old ").unwrap();
        (folder, file)
    }

    fn on_disk(file: &TextFile) -> String {
        fs::read_to_string(file.path()).unwrap()
    }

    #[test]
    fn saves_edits() {
        let (folder, mut file) = sample();
        file.text.push_str("R5 = 4k7");
        assert!(file.is_changed());
        assert_eq!(file.save().unwrap(), SaveOutcome::Saved);
        assert!(!file.is_changed());
        assert_eq!(on_disk(&file), "old R5 = 4k7");
        let left = fs::read_dir(folder.path()).unwrap().count();
        assert_eq!(left, 1, "no temporary file is left behind");
    }

    #[test]
    fn never_silently_overwrites_an_outside_change() {
        let (_folder, mut file) = sample();
        file.text.push_str("mine");
        fs::write(file.path(), "theirs").unwrap();
        assert_eq!(file.save().unwrap(), SaveOutcome::ChangedOnDisk);
        assert_eq!(on_disk(&file), "theirs");

        file.overwrite().unwrap();
        assert_eq!(on_disk(&file), "old mine");

        fs::write(file.path(), "theirs").unwrap();
        file.reload().unwrap();
        assert_eq!(file.text, "theirs");
    }

    #[test]
    fn notices_a_deleted_file() {
        let (_folder, mut file) = sample();
        fs::remove_file(file.path()).unwrap();
        file.text.push('x');
        assert_eq!(file.save().unwrap(), SaveOutcome::ChangedOnDisk);
    }
}
