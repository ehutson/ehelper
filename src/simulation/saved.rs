//! The setup of each schematic and the imported model files, in the database.

use std::path::Path;
use std::rc::Rc;

use rusqlite::{Connection, OptionalExtension, params};

use super::models::{Library, ModelFile};
use super::setup::Setup;

#[derive(Clone)]
pub struct Saved {
    connection: Rc<Connection>,
}

impl Saved {
    pub fn new(connection: Rc<Connection>) -> Self {
        Self { connection }
    }

    pub fn setup(&self, schematic: &Path) -> rusqlite::Result<Option<Setup>> {
        let text: Option<String> = self
            .connection
            .query_row(
                "SELECT setup FROM simulation WHERE schematic = ?1",
                [schematic.to_string_lossy()],
                |row| row.get(0),
            )
            .optional()?;
        // One that can't be read is as good as none.
        Ok(text.and_then(|text| serde_json::from_str(&text).ok()))
    }

    pub fn save_setup(&self, schematic: &Path, setup: &Setup) -> rusqlite::Result<()> {
        self.connection.execute(
            "INSERT INTO simulation (schematic, setup) VALUES (?1, ?2)
             ON CONFLICT (schematic) DO UPDATE SET setup = excluded.setup",
            params![
                schematic.to_string_lossy(),
                serde_json::json!(setup).to_string()
            ],
        )?;
        Ok(())
    }

    pub fn library(&self) -> rusqlite::Result<Library> {
        let mut statement = self
            .connection
            .prepare("SELECT name, contents FROM model_file ORDER BY name")?;
        let files = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Library {
            files: files
                .iter()
                // Checked again, because what is safe may have been decided anew.
                .filter_map(|(name, contents)| ModelFile::read(name, contents).ok())
                .collect(),
        })
    }

    /// Adds a file, or replaces the one with its name.
    pub fn add_file(&self, file: &ModelFile) -> rusqlite::Result<()> {
        self.connection.execute(
            "INSERT INTO model_file (name, contents) VALUES (?1, ?2)
             ON CONFLICT (name) DO UPDATE SET contents = excluded.contents",
            params![file.name, file.text],
        )?;
        Ok(())
    }

    pub fn remove_file(&self, name: &str) -> rusqlite::Result<()> {
        self.connection
            .execute("DELETE FROM model_file WHERE name = ?1", [name])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_setups_and_files() {
        let saved = Saved::new(Rc::new(crate::db::open_in_memory().unwrap()));
        let path = Path::new("/x/fuzz.kicad_sch");
        assert_eq!(saved.setup(path).unwrap(), None);
        let mut setup = Setup::default();
        for load in ["1M", "10k"] {
            load.clone_into(&mut setup.load);
            saved.save_setup(path, &setup).unwrap();
        }
        assert_eq!(saved.setup(path).unwrap(), Some(setup));

        let file = ModelFile::read("a.lib", ".model X NPN(BF=1)").unwrap();
        saved.add_file(&file).unwrap();
        saved.add_file(&file).unwrap();
        assert_eq!(saved.library().unwrap().files, [file]);
        saved.remove_file("a.lib").unwrap();
        assert_eq!(saved.library().unwrap(), Library::default());
    }
}
