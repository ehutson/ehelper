//! Projects and their saved calculations in the database.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use rusqlite::{Connection, ErrorCode, params};
use thiserror::Error;

use crate::calculators::{Inputs, ResultLine};
use crate::inventory::Stock;
use crate::parts::Changes;
use crate::simulation::saved::Saved;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("Give the project a name")]
    NoName,
    #[error("There is no folder at {0}")]
    NoFolder(PathBuf),
    #[error("Another project already uses {0}")]
    FolderTaken(PathBuf),
    #[error("The folder's path contains characters that can't be stored")]
    UnreadablePath,
    #[error("Can't use that folder: {0}")]
    Folder(#[from] std::io::Error),
    #[error("The database reported a problem: {0}")]
    Database(#[from] rusqlite::Error),
}

pub type Result<T> = std::result::Result<T, StoreError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub id: i64,
    pub name: String,
    pub folder: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Calculation {
    pub id: i64,
    pub project_id: i64,
    /// The calculator's id. It may be unknown if a newer version saved it.
    pub calculator: String,
    pub title: String,
    pub inputs: Inputs,
    /// The results as they were when saved.
    pub results: Vec<ResultLine>,
    /// Local date and time.
    pub saved_at: String,
}

/// A calculation that is about to be stored.
pub struct Draft<'a> {
    pub calculator: &'a str,
    pub title: &'a str,
    pub inputs: &'a Inputs,
    pub results: &'a [ResultLine],
}

pub struct Store {
    connection: Rc<Connection>,
}

impl Store {
    pub fn new(connection: Connection) -> Self {
        Self {
            connection: Rc::new(connection),
        }
    }

    /// What simulations keep, in the same database.
    pub fn simulations(&self) -> Saved {
        Saved::new(self.connection.clone())
    }

    /// The changes to the part lookup, in the same database.
    pub fn part_changes(&self) -> Result<Changes> {
        Ok(Changes::new(self.connection.clone())?)
    }

    /// The parts inventory, in the same database. Load the part lookup first, because it
    /// decides how parts are read.
    pub fn stock(&self) -> Result<Stock> {
        Ok(Stock::new(self.connection.clone())?)
    }

    pub fn projects(&self) -> Result<Vec<Project>> {
        let mut statement = self
            .connection
            .prepare("SELECT id, name, folder FROM project ORDER BY name COLLATE NOCASE, id")?;
        let projects = statement
            .query_map([], |row| {
                Ok(Project {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    folder: PathBuf::from(row.get::<_, String>(2)?),
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(projects)
    }

    /// Registers an existing folder as a project. Nothing in the folder changes.
    pub fn add_project(&self, name: &str, folder: &Path) -> Result<i64> {
        let name = checked_name(name)?;
        let folder = checked_folder(folder)?;
        self.connection
            .execute(
                "INSERT INTO project (name, folder) VALUES (?1, ?2)",
                params![name, folder],
            )
            .map_err(|e| folder_taken(e, &folder))?;
        Ok(self.connection.last_insert_rowid())
    }

    /// Renames a project or points it at a folder that has moved.
    pub fn update_project(&self, id: i64, name: &str, folder: &Path) -> Result<()> {
        let name = checked_name(name)?;
        let folder = checked_folder(folder)?;
        self.connection
            .execute(
                "UPDATE project SET name = ?2, folder = ?3 WHERE id = ?1",
                params![id, name, folder],
            )
            .map_err(|e| folder_taken(e, &folder))?;
        Ok(())
    }

    /// Forgets a project and its saved calculations. Its folder stays as it is.
    pub fn remove_project(&self, id: i64) -> Result<()> {
        self.connection
            .execute("DELETE FROM project WHERE id = ?1", [id])?;
        Ok(())
    }

    /// A project's calculations, newest first.
    pub fn calculations(&self, project_id: i64) -> Result<Vec<Calculation>> {
        let mut statement = self.connection.prepare(
            "SELECT id, project_id, calculator, title, inputs, results,
                    strftime('%Y-%m-%d %H:%M', saved_at, 'unixepoch', 'localtime')
             FROM calculation WHERE project_id = ?1 ORDER BY saved_at DESC, id DESC",
        )?;
        let calculations = statement
            .query_map([project_id], |row| {
                Ok(Calculation {
                    id: row.get(0)?,
                    project_id: row.get(1)?,
                    calculator: row.get(2)?,
                    title: row.get(3)?,
                    inputs: Inputs(from_json(4, &row.get::<_, String>(4)?)?),
                    results: from_json::<Vec<(String, String)>>(5, &row.get::<_, String>(5)?)?
                        .into_iter()
                        .map(|(label, value)| ResultLine { label, value })
                        .collect(),
                    saved_at: row.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(calculations)
    }

    pub fn save_calculation(&self, project_id: i64, draft: &Draft<'_>) -> Result<i64> {
        self.connection.execute(
            "INSERT INTO calculation (project_id, calculator, title, inputs, results)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                project_id,
                draft.calculator,
                draft.title.trim(),
                inputs_json(draft),
                results_json(draft),
            ],
        )?;
        Ok(self.connection.last_insert_rowid())
    }

    /// Replaces a saved calculation. Returns `false` if it no longer exists.
    pub fn update_calculation(&self, id: i64, draft: &Draft<'_>) -> Result<bool> {
        let changed = self.connection.execute(
            "UPDATE calculation
             SET calculator = ?2, title = ?3, inputs = ?4, results = ?5, saved_at = unixepoch()
             WHERE id = ?1",
            params![
                id,
                draft.calculator,
                draft.title.trim(),
                inputs_json(draft),
                results_json(draft),
            ],
        )?;
        Ok(changed > 0)
    }

    pub fn delete_calculation(&self, id: i64) -> Result<()> {
        self.connection
            .execute("DELETE FROM calculation WHERE id = ?1", [id])?;
        Ok(())
    }
}

fn checked_name(name: &str) -> Result<&str> {
    let name = name.trim();
    if name.is_empty() {
        Err(StoreError::NoName)
    } else {
        Ok(name)
    }
}

/// Resolves a folder to one absolute path, so that it can't be added twice.
fn checked_folder(folder: &Path) -> Result<String> {
    if !folder.is_dir() {
        return Err(StoreError::NoFolder(folder.to_owned()));
    }
    folder
        .canonicalize()?
        .into_os_string()
        .into_string()
        .map_err(|_| StoreError::UnreadablePath)
}

fn folder_taken(error: rusqlite::Error, folder: &str) -> StoreError {
    match error.sqlite_error_code() {
        Some(ErrorCode::ConstraintViolation) => StoreError::FolderTaken(folder.into()),
        _ => error.into(),
    }
}

fn inputs_json(draft: &Draft<'_>) -> String {
    serde_json::json!(draft.inputs.0).to_string()
}

fn results_json(draft: &Draft<'_>) -> String {
    let pairs: Vec<_> = draft
        .results
        .iter()
        .map(|line| (&line.label, &line.value))
        .collect();
    serde_json::json!(pairs).to_string()
}

fn from_json<T: serde::de::DeserializeOwned>(column: usize, text: &str) -> rusqlite::Result<T> {
    serde_json::from_str(text).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(column, rusqlite::types::Type::Text, Box::new(e))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        Store::new(crate::db::open_in_memory().unwrap())
    }

    fn sample() -> (Inputs, Vec<ResultLine>) {
        let mut inputs = Inputs::default();
        inputs.set("r", "4k7");
        let results = vec![ResultLine {
            label: "Cutoff".into(),
            value: "720.5 Hz".into(),
        }];
        (inputs, results)
    }

    #[test]
    fn adds_renames_and_removes_projects() {
        let store = store();
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let id = store.add_project("  Fuzz ", a.path()).unwrap();
        store.add_project("amp", b.path()).unwrap();
        let names = |store: &Store| -> Vec<String> {
            store
                .projects()
                .unwrap()
                .into_iter()
                .map(|p| p.name)
                .collect()
        };
        assert_eq!(names(&store), ["amp", "Fuzz"]);
        store.update_project(id, "Big fuzz", a.path()).unwrap();
        assert_eq!(names(&store), ["amp", "Big fuzz"]);
        store.remove_project(id).unwrap();
        assert_eq!(names(&store), ["amp"]);
        assert!(a.path().is_dir(), "the folder must stay");
    }

    #[test]
    fn refuses_bad_projects() {
        let store = store();
        let folder = tempfile::tempdir().unwrap();
        assert!(matches!(
            store.add_project(" ", folder.path()),
            Err(StoreError::NoName)
        ));
        assert!(matches!(
            store.add_project("x", &folder.path().join("missing")),
            Err(StoreError::NoFolder(_))
        ));
        store.add_project("one", folder.path()).unwrap();
        let same_folder = folder.path().join(".");
        assert!(matches!(
            store.add_project("two", &same_folder),
            Err(StoreError::FolderTaken(_))
        ));
    }

    #[test]
    fn keeps_calculations_with_their_project() {
        let store = store();
        let folder = tempfile::tempdir().unwrap();
        let project = store.add_project("Fuzz", folder.path()).unwrap();
        let (inputs, results) = sample();
        let mut draft = Draft {
            calculator: "rc-filter",
            title: "Input cap",
            inputs: &inputs,
            results: &results,
        };
        let id = store.save_calculation(project, &draft).unwrap();
        let saved = store.calculations(project).unwrap();
        assert_eq!(saved[0].inputs, inputs);
        assert_eq!(saved[0].results, results);
        assert_eq!(saved[0].saved_at.len(), "2026-01-01 00:00".len());

        draft.title = "Bigger input cap";
        assert!(store.update_calculation(id, &draft).unwrap());
        assert_eq!(
            store.calculations(project).unwrap()[0].title,
            "Bigger input cap"
        );

        store.remove_project(project).unwrap();
        assert!(store.calculations(project).unwrap().is_empty());
        assert!(!store.update_calculation(id, &draft).unwrap());
    }
}
