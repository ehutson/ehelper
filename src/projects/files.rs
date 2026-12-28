//! Finding and sorting the files in a project folder.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Stops a mistaken choice, such as the home folder, from listing everything.
const MAX_FILES: usize = 5_000;
const MAX_DEPTH: usize = 8;

/// Kinds of file, in the order the project page shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FileKind {
    Note,
    Schematic,
    Board,
    KicadProject,
    Simulation,
    Image,
    Table,
    Document,
    Fabrication,
    Code,
    Other,
}

impl FileKind {
    pub fn title(self) -> &'static str {
        match self {
            Self::Note => "Notes",
            Self::Schematic => "Schematics",
            Self::Board => "Boards",
            Self::KicadProject => "KiCad projects",
            Self::Simulation => "Simulation",
            Self::Image => "Images",
            Self::Table => "Tables",
            Self::Document => "Documents and datasheets",
            Self::Fabrication => "Fabrication",
            Self::Code => "Code",
            Self::Other => "Other files",
        }
    }

    /// Whether the app shows these files itself.
    pub fn opens_in_app(self) -> bool {
        matches!(self, Self::Note | Self::Table | Self::Image)
    }

    pub fn of(path: &Path) -> Self {
        let extension = path
            .extension()
            .and_then(OsStr::to_str)
            .unwrap_or_default()
            .to_ascii_lowercase();
        match extension.as_str() {
            "md" | "markdown" => Self::Note,
            "kicad_sch" | "sch" | "schdoc" | "dsn" | "diy" => Self::Schematic,
            "kicad_pcb" | "brd" | "pcbdoc" => Self::Board,
            "kicad_pro" | "pro" => Self::KicadProject,
            "cir" | "ckt" | "net" | "sp" | "spice" | "asc" | "lib" | "mod" | "sub" | "raw" => {
                Self::Simulation
            }
            "png" | "jpg" | "jpeg" | "webp" | "svg" => Self::Image,
            "csv" | "tsv" => Self::Table,
            "pdf" | "txt" | "odt" | "ods" | "doc" | "docx" | "xls" | "xlsx" => Self::Document,
            "gbr" | "gbl" | "gtl" | "gbs" | "gts" | "gbo" | "gto" | "gko" | "gm1" | "gbrjob"
            | "drl" | "xln" | "pos" | "dxf" | "stl" | "step" | "stp" => Self::Fabrication,
            "ino" | "c" | "h" | "cpp" | "hpp" | "rs" | "py" | "yaml" | "yml" | "toml" => Self::Code,
            _ => Self::Other,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectFile {
    pub path: PathBuf,
    /// The path inside the project folder, for display.
    pub name: String,
    pub kind: FileKind,
    pub size: u64,
}

#[derive(Debug, Default)]
pub struct Listing {
    /// Sorted by kind, then name.
    pub files: Vec<ProjectFile>,
    /// Whether some files were left out because there are too many.
    pub truncated: bool,
    /// How many subfolders couldn't be read.
    pub unreadable: usize,
}

/// Lists a project folder and its subfolders. Links are not followed.
pub fn scan(root: &Path) -> io::Result<Listing> {
    let mut listing = Listing::default();
    let mut pending = vec![(fs::read_dir(root)?, 0)];
    'folders: while let Some((entries, depth)) = pending.pop() {
        for entry in entries {
            let Ok(entry) = entry else {
                listing.unreadable += 1;
                continue;
            };
            // Neither call follows links. A file can also vanish while we look.
            let (Ok(file_type), Ok(metadata)) = (entry.file_type(), entry.metadata()) else {
                continue;
            };
            let path = entry.path();
            if is_clutter(&entry.file_name(), file_type.is_dir()) {
                continue;
            }
            if file_type.is_dir() {
                if depth + 1 >= MAX_DEPTH {
                    listing.truncated = true;
                } else if let Ok(entries) = fs::read_dir(&path) {
                    pending.push((entries, depth + 1));
                } else {
                    listing.unreadable += 1;
                }
            } else if file_type.is_file() {
                if listing.files.len() == MAX_FILES {
                    listing.truncated = true;
                    break 'folders;
                }
                listing.files.push(ProjectFile {
                    name: path
                        .strip_prefix(root)
                        .unwrap_or(&path)
                        .to_string_lossy()
                        .into_owned(),
                    kind: FileKind::of(&path),
                    size: metadata.len(),
                    path,
                });
            }
        }
    }
    listing
        .files
        .sort_by_cached_key(|file| (file.kind, file.name.to_lowercase(), file.name.clone()));
    Ok(listing)
}

/// Hidden files, backups, lock files and build output.
fn is_clutter(name: &OsStr, is_dir: bool) -> bool {
    let name = name.to_string_lossy();
    if name.starts_with('.') || name.starts_with('~') || name.ends_with('~') {
        return true;
    }
    if is_dir {
        name.ends_with("-backups") || matches!(&*name, "target" | "node_modules" | "__pycache__")
    } else {
        name == "fp-info-cache"
            || [".lck", ".kicad_prl", ".bak", "-bak"]
                .iter()
                .any(|ending| name.ends_with(ending))
    }
}

pub fn format_size(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{:.0} kB", bytes as f64 / 1e3),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder_with(files: &[&str]) -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        for file in files {
            let path = folder.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "x").unwrap();
        }
        folder
    }

    fn names(listing: &Listing) -> Vec<&str> {
        listing.files.iter().map(|f| f.name.as_str()).collect()
    }

    #[test]
    fn groups_files_by_kind() {
        let folder = folder_with(&[
            "zeta.txt",
            "fuzz.kicad_pcb",
            "fuzz.kicad_sch",
            "docs/BC108.PDF",
            "notes/ideas.md",
        ]);
        let listing = scan(folder.path()).unwrap();
        assert_eq!(
            names(&listing),
            [
                "notes/ideas.md",
                "fuzz.kicad_sch",
                "fuzz.kicad_pcb",
                "docs/BC108.PDF",
                "zeta.txt"
            ]
        );
    }

    #[test]
    fn skips_clutter() {
        let folder = folder_with(&[
            "fuzz.kicad_sch",
            ".git/config",
            "fuzz-backups/old.zip",
            "~fuzz.kicad_sch.lck",
            "fuzz.kicad_prl",
            "fp-info-cache",
        ]);
        assert_eq!(names(&scan(folder.path()).unwrap()), ["fuzz.kicad_sch"]);
    }

    #[test]
    fn does_not_follow_links() {
        let folder = folder_with(&["a.txt"]);
        std::os::unix::fs::symlink(folder.path(), folder.path().join("loop")).unwrap();
        assert_eq!(names(&scan(folder.path()).unwrap()), ["a.txt"]);
    }

    #[test]
    fn a_missing_folder_is_an_error() {
        assert!(scan(Path::new("/no/such/folder")).is_err());
    }
}
