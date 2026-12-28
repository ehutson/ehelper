//! Finding and reading a schematic with all its sheets.

use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

use eda_view::schematic::{ExtractOptions, LabelStyle, Palette, parse_project_with};
use eda_view::vector::schematic;

use super::{Drawing, Kind, LoadError, Source, project_settings, project_variables};

/// More sheets than any real project, so a mistake can't read a whole disk.
const MAX_SHEETS: usize = 512;

pub const PAPER: [u8; 3] = [245, 244, 239];

/// KiCad's own default colors.
fn palette() -> Palette {
    const RED: [u8; 4] = [132, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 132, 255];
    Palette {
        wire: [0, 150, 0, 255],
        body: RED,
        body_fill: [255, 255, 194, 255],
        pin: RED,
        pin_text: [0, 100, 100, 255],
        field: [0, 100, 100, 255],
        label: [15, 15, 15, 255],
        global_label: RED,
        power: RED,
        no_connect: BLUE,
        sheet: RED,
        frame: RED,
        frame_text: RED,
        graphics: [0, 0, 194, 255],
        notes: [0, 0, 194, 255],
        bus: BLUE,
        not_fitted: [220, 9, 13, 180],
    }
}

pub fn load(path: &Path, folder: &Path) -> Result<Drawing, LoadError> {
    // A sheet makes sense only as part of its project: that is where its
    // references and its connections to other sheets come from.
    for root in possible_roots(path, folder) {
        if root == path {
            break;
        }
        if let Ok(sheets) = Sheets::read(&root, folder)
            && let Some(name) = sheets.name_of(path)
            && let Ok(drawing) = sheets.draw(&root, &name)
        {
            return Ok(drawing);
        }
    }
    let sheets = Sheets::read(path, folder)?;
    let name = sheets.root.clone();
    sheets.draw(path, &name)
}

/// Root schematics of the KiCad projects that `path` may belong to, nearest first.
fn possible_roots(path: &Path, folder: &Path) -> Vec<PathBuf> {
    let mut roots = vec![];
    if path.with_extension("kicad_pro").exists() {
        return vec![path.to_owned()];
    }
    for parent in path.ancestors().skip(1) {
        let mut here: Vec<PathBuf> = fs::read_dir(parent)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|p| p.extension().is_some_and(|e| e == "kicad_pro"))
            .map(|p| p.with_extension("kicad_sch"))
            .filter(|p| p.exists())
            .collect();
        here.sort();
        roots.extend(here);
        if parent == folder || !parent.starts_with(folder) {
            break;
        }
    }
    roots
}

/// The files of a schematic, by their path inside `base`.
struct Sheets {
    base: PathBuf,
    root: String,
    files: HashMap<String, Vec<u8>>,
    sources: Vec<Source>,
}

impl Sheets {
    /// Reads `root` and every sheet it uses.
    fn read(root: &Path, folder: &Path) -> Result<Self, LoadError> {
        let parent = root.parent().unwrap_or(Path::new(""));
        let base = if root.starts_with(folder) {
            folder
        } else {
            parent
        };
        let mut sheets = Self {
            base: base.to_owned(),
            root: key(base, root).unwrap_or_default(),
            files: HashMap::new(),
            sources: vec![],
        };
        let mut pending = vec![root.to_owned()];
        while let Some(path) = pending.pop() {
            let Some(name) = key(base, &path) else {
                continue;
            };
            if sheets.files.contains_key(&name) || sheets.files.len() == MAX_SHEETS {
                continue;
            }
            match Source::read(&path) {
                Ok((source, bytes)) => {
                    let parent = path.parent().unwrap_or(base);
                    let text = String::from_utf8_lossy(&bytes);
                    pending.extend(sheet_files(&text).map(|file| parent.join(file)));
                    sheets.files.insert(name, bytes);
                    sheets.sources.push(source);
                }
                // The drawing says which sheet is missing.
                Err(_) if path != root => {}
                Err(error) => return Err(error),
            }
        }
        Ok(sheets)
    }

    fn name_of(&self, path: &Path) -> Option<String> {
        key(&self.base, path).filter(|name| self.files.contains_key(name))
    }

    fn draw(self, root: &Path, page_file: &str) -> Result<Drawing, LoadError> {
        let settings = project_settings(&root.with_extension("kicad_pro"));
        let drawing = &settings["schematic"]["drawing"];
        let usual = LabelStyle::default();
        let options = ExtractOptions {
            palette: palette(),
            frame_label: None,
            variables: project_variables(&settings),
            labels: LabelStyle {
                box_margin: drawing["label_size_ratio"]
                    .as_f64()
                    .unwrap_or(usual.box_margin),
                text_gap: drawing["text_offset_ratio"]
                    .as_f64()
                    .unwrap_or(usual.text_gap),
            },
        };
        let scene = parse_project_with(&self.root, &self.files, &options)?;
        let pages = schematic::pages(&scene);
        let page = pages.iter().find(|page| page.file == page_file);
        Ok(Drawing {
            kind: Kind::Schematic,
            page: page.map_or_else(|| "/".to_owned(), |page| page.path.clone()),
            warnings: schematic::warnings(&scene)
                .into_iter()
                .map(str::to_owned)
                .collect(),
            scene,
            sources: self.sources,
        })
    }
}

/// The file names in `(property "Sheetfile" "amp.kicad_sch" ...)`.
fn sheet_files(text: &str) -> impl Iterator<Item = String> + '_ {
    // KiCad 6 wrote the name with a space.
    ["\"Sheetfile\"", "\"Sheet file\""]
        .into_iter()
        .flat_map(|name| text.match_indices(name))
        .filter_map(|(at, name)| {
            let value = text[at + name.len()..].trim_start().strip_prefix('"')?;
            let end = value.find('"')?;
            Some(value[..end].to_owned())
        })
}

/// The path of a file inside `base`, with `/` between folders and no `..`.
fn key(base: &Path, path: &Path) -> Option<String> {
    let mut parts: Vec<&str> = vec![];
    for part in path.strip_prefix(base).ok()?.components() {
        match part {
            Component::Normal(name) => parts.push(name.to_str()?),
            Component::ParentDir => {
                parts.pop()?;
            }
            Component::CurDir => {}
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(contents: &str) -> String {
        format!(
            "(kicad_sch (version 20250114) (uuid \"u\") (paper \"A4\") (lib_symbols) {contents})"
        )
    }

    fn uses(name: &str, file: &str) -> String {
        format!(
            "(sheet (at 20 20) (size 30 20) (uuid \"{name}\")
               (property \"Sheetname\" \"{name}\" (at 20 19 0))
               (property \"Sheetfile\" \"{file}\" (at 20 41 0)))"
        )
    }

    #[test]
    fn a_sheet_opens_as_part_of_its_project() {
        let folder = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| {
            let path = folder.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            path
        };
        write("fuzz.kicad_pro", "{}");
        let root = write(
            "fuzz.kicad_sch",
            &sheet(&uses("Amp", "sheets/amp.kicad_sch")),
        );
        let amp = write(
            "sheets/amp.kicad_sch",
            &sheet(&uses("Out", "../out.kicad_sch")),
        );
        write("out.kicad_sch", &sheet(""));
        let alone = write("old/unused.kicad_sch", &sheet(""));

        let page = |path: &Path| load(path, folder.path()).unwrap().page;
        assert_eq!(page(&root), "/");
        assert_eq!(page(&amp), "/Amp");
        assert_eq!(page(&folder.path().join("out.kicad_sch")), "/Amp/Out");
        assert_eq!(page(&alone), "/");
        assert_eq!(load(&amp, folder.path()).unwrap().sources.len(), 3);
    }

    #[test]
    fn a_missing_sheet_is_a_warning() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("fuzz.kicad_sch");
        fs::write(&root, sheet(&uses("Amp", "amp.kicad_sch"))).unwrap();
        let drawing = load(&root, folder.path()).unwrap();
        assert!(drawing.warnings[0].contains("amp.kicad_sch"));
    }

    #[test]
    fn notices_a_save() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("fuzz.kicad_sch");
        fs::write(&root, sheet("")).unwrap();
        let drawing = load(&root, folder.path()).unwrap();
        assert!(!drawing.is_outdated());
        fs::remove_file(&root).unwrap();
        assert!(drawing.is_outdated());
    }
}
