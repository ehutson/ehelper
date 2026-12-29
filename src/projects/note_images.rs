//! Finding the pictures that a note links to.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use eframe::egui;
use eframe::egui::load::{Bytes, BytesLoadResult, BytesLoader, BytesPoll, LoadError};

/// Put in front of links without a scheme, so that they come to this loader. The usual `file://`
/// would look in the folder the app was started from.
pub const SCHEME: &str = "note-image://";

/// Reads the pictures of the note on display.
#[derive(Clone, Default)]
pub struct NoteImages(Arc<Mutex<Shared>>);

#[derive(Default)]
struct Shared {
    note_folder: PathBuf,
    project_folder: PathBuf,
    /// The files read so far. Failures are left out, so a missing picture shows up once it exists.
    files: HashMap<String, Bytes>,
}

impl NoteImages {
    /// Call this before showing a note.
    pub fn look_in(&self, ctx: &egui::Context, note_folder: &Path, project_folder: &Path) {
        if !ctx.is_loader_installed(Self::ID) {
            ctx.add_bytes_loader(Arc::new(self.clone()));
        }
        let mut shared = self.shared();
        if shared.note_folder == note_folder && shared.project_folder == project_folder {
            return;
        }
        note_folder.clone_into(&mut shared.note_folder);
        project_folder.clone_into(&mut shared.project_folder);
        drop(shared);
        // The same link can mean another file now.
        self.refresh(ctx);
    }

    /// Reads the pictures again, in case they have changed.
    pub fn refresh(&self, ctx: &egui::Context) {
        let files = std::mem::take(&mut self.shared().files);
        // This calls `forget` below, so the lock must be free.
        for uri in files.keys() {
            ctx.forget_image(uri);
        }
    }

    const ID: &'static str = egui::generate_loader_id!(NoteImages);

    fn shared(&self) -> MutexGuard<'_, Shared> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl BytesLoader for NoteImages {
    fn id(&self) -> &str {
        Self::ID
    }

    fn load(&self, _ctx: &egui::Context, uri: &str) -> BytesLoadResult {
        let link = uri.strip_prefix(SCHEME).ok_or(LoadError::NotSupported)?;
        let mut shared = self.shared();
        let bytes = if let Some(bytes) = shared.files.get(uri) {
            bytes.clone()
        } else {
            let bytes: Bytes = read(link, &shared.note_folder, &shared.project_folder)
                .map_err(LoadError::Loading)?
                .into();
            shared.files.insert(uri.to_owned(), bytes.clone());
            bytes
        };
        Ok(BytesPoll::Ready {
            size: None,
            bytes,
            mime: None,
        })
    }

    fn forget(&self, uri: &str) {
        self.shared().files.remove(uri);
    }

    fn forget_all(&self) {
        self.shared().files.clear();
    }

    fn byte_size(&self) -> usize {
        self.shared().files.values().map(|bytes| bytes.len()).sum()
    }
}

fn read(link: &str, note_folder: &Path, project_folder: &Path) -> Result<Vec<u8>, String> {
    let places = places(link, note_folder, project_folder);
    for place in &places {
        match fs::read(place) {
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) => {}
            Err(error) => return Err(format!("{}: {error}", place.display())),
            Ok(bytes) => return Ok(bytes),
        }
    }
    Err(format!("there is no file {}", places[0].display()))
}

/// Where the file of a link can be, the most likely place first. Never empty.
fn places(link: &str, note_folder: &Path, project_folder: &Path) -> Vec<PathBuf> {
    let decoded: Vec<u8> = percent_encoding::percent_decode_str(link).collect();
    let mut places = Vec::new();
    // A file name can also really contain "%20".
    for link in [OsStr::from_bytes(&decoded), OsStr::new(link)] {
        let link = Path::new(link);
        // Joining an absolute path gives that path.
        places.push(note_folder.join(link));
        // The app shows file names from the project folder, and GitHub starts there after a "/".
        places.push(project_folder.join(link.strip_prefix("/").unwrap_or(link)));
    }
    places
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_linked_files() {
        let folder = tempfile::tempdir().unwrap();
        let project = folder.path();
        let notes = project.join("notes");
        fs::create_dir_all(notes.join("photos")).unwrap();
        fs::create_dir(project.join("photos")).unwrap();
        for name in [
            "notes/a.png",
            "notes/photos/both.png",
            "photos/both.png",
            "photos/board.png",
            "notes/my board é.png",
            "notes/50%25.png",
        ] {
            fs::write(project.join(name), name).unwrap();
        }
        let absolute = project.join("photos/board.png").display().to_string();
        for (link, file) in [
            ("a.png", "notes/a.png"),
            ("./a.png", "notes/a.png"),
            ("../photos/board.png", "photos/board.png"),
            (&absolute, "photos/board.png"),
            // From the project folder, unless the note's own folder has it too.
            ("photos/board.png", "photos/board.png"),
            ("/photos/board.png", "photos/board.png"),
            ("photos/both.png", "notes/photos/both.png"),
            ("my%20board%20%C3%A9.png", "notes/my board é.png"),
            ("my board é.png", "notes/my board é.png"),
            ("50%25.png", "notes/50%25.png"),
        ] {
            let found = read(link, &notes, project);
            assert_eq!(found.as_deref(), Ok(file.as_bytes()), "{link}");
        }
        let error = read("gone%201.png", &notes, project).unwrap_err();
        assert!(error.ends_with("notes/gone 1.png"), "{error}");
    }
}
