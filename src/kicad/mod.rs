//! KiCad schematics and boards, drawn without KiCad.

mod board;
mod canvas;
mod details;
pub mod launch;
mod mesh;
mod picture;
mod schematic;
pub mod texts;
pub mod ui;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use eda_view::schematic::text_variables::Variables;
use eda_view::vector::{Item, Prop, Scene};
pub use mesh::{LayerMesh, tessellate};

/// The KiCad file formats this can draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Schematic,
    Board,
}

impl Kind {
    pub fn of(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()? {
            "kicad_sch" => Some(Self::Schematic),
            "kicad_pcb" => Some(Self::Board),
            _ => None,
        }
    }
}

/// A schematic with all its sheets, or a board.
pub struct Drawing {
    pub kind: Kind,
    pub scene: Scene,
    /// The sheet that was asked for. Boards have a single page.
    pub page: String,
    /// What couldn't be drawn, for the user.
    pub warnings: Vec<String>,
    /// The files this was read from, to notice when KiCad saves them.
    sources: Vec<Source>,
}

struct Source {
    path: PathBuf,
    modified: Option<SystemTime>,
}

#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("Can't read {}: {error}", path.display())]
    Read {
        path: PathBuf,
        error: std::io::Error,
    },
    #[error("This schematic can't be read: {0}")]
    Schematic(#[from] eda_view::schematic::Error),
    #[error("This board can't be read: {0}")]
    Board(#[from] kicad_pcb::Error),
    #[error("This isn't a KiCad schematic or board")]
    UnknownKind,
}

/// Reads a schematic or board. `folder` is the project folder, which bounds the
/// search for the schematic that a sheet belongs to.
pub fn load(path: &Path, folder: &Path) -> Result<Drawing, LoadError> {
    match Kind::of(path) {
        Some(Kind::Schematic) => schematic::load(path, folder),
        Some(Kind::Board) => board::load(path),
        None => Err(LoadError::UnknownKind),
    }
}

impl Drawing {
    /// The schematic that all the sheets belong to, or the board.
    pub fn root(&self) -> &Path {
        self.sources
            .first()
            .map_or(Path::new(""), |source| &source.path)
    }

    pub fn is_outdated(&self) -> bool {
        self.sources
            .iter()
            .any(|source| modified(&source.path) != source.modified)
    }
}

impl Source {
    /// Reads a file and remembers which version of it this was.
    fn read(path: &Path) -> Result<(Self, Vec<u8>), LoadError> {
        // Taken first, so a save during the read is noticed later.
        let modified = modified(path);
        let bytes = fs::read(path).map_err(|error| LoadError::Read {
            path: path.to_owned(),
            error,
        })?;
        let path = path.to_owned();
        Ok((Self { path, modified }, bytes))
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// The settings in a `.kicad_pro` file, or nothing if there is none.
fn project_settings(project: &Path) -> serde_json::Value {
    let read = || serde_json::from_slice(&fs::read(project).ok()?).ok();
    read().unwrap_or_default()
}

/// The text variables a KiCad project defines.
fn project_variables(settings: &serde_json::Value) -> Variables {
    settings["text_variables"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_owned())))
        .collect()
}

fn prop<'a>(props: &'a [Prop], key: &str) -> Option<&'a str> {
    let prop = props.iter().find(|prop| prop.key == key)?;
    Some(prop.value.as_str())
}

fn page_of(item: &Item) -> &str {
    prop(&item.props, "page").unwrap_or("/")
}
