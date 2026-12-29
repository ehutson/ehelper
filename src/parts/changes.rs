//! The user's own parts and changes to the built-in ones, in the database, with undo.

use std::cmp::Reverse;
use std::rc::Rc;

use rusqlite::{Connection, params};
use thiserror::Error;

use super::{ALL, BUILT_IN, CatalogFile, Origin, Part, read_catalog};

#[derive(Debug, Error)]
pub enum ChangeError {
    #[error("{number} is already in the list, under {listed}")]
    InUse { number: String, listed: String },
    #[error("Can't store this part: {0}")]
    Unwritable(#[from] toml::ser::Error),
    #[error("Can't save your parts: {0}")]
    Database(#[from] rusqlite::Error),
}

pub struct Changes {
    connection: Rc<Connection>,
    rows: Vec<Row>,
    undo: Vec<Step>,
}

struct Row {
    id: i64,
    content: Content,
    /// `None` if the part is deleted, or was stored by a later version that knows more.
    part: Option<&'static Part>,
}

/// One change, as stored. At least one of the fields is filled.
#[derive(Debug, Clone, PartialEq)]
struct Content {
    /// The name of the built-in part that this replaces.
    built_in: Option<String>,
    /// A catalog file with one part. `None` if the built-in part is deleted.
    text: Option<String>,
}

struct Step {
    description: String,
    id: i64,
    before: Option<Content>,
}

impl Changes {
    /// Reads the changes and applies them to the list of parts.
    pub fn new(connection: Rc<Connection>) -> rusqlite::Result<Self> {
        let rows = connection
            .prepare("SELECT id, built_in, contents FROM part_change ORDER BY id")?
            .query_map([], |row| {
                let content = Content {
                    built_in: row.get(1)?,
                    text: row.get(2)?,
                };
                Ok(Row::new(row.get(0)?, content))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let changes = Self {
            connection,
            rows,
            undo: Vec::new(),
        };
        changes.publish();
        Ok(changes)
    }

    /// Adds a part, or replaces `original`. Returns the part as it is now listed.
    pub fn save(
        &mut self,
        original: Option<&'static Part>,
        part: &Part,
    ) -> Result<&'static Part, ChangeError> {
        check_numbers(part, original)?;
        let row = original.and_then(|original| self.row(original));
        let built_in = match (row, original) {
            (Some(row), _) => row.content.built_in.clone(),
            (None, original) => original.map(|part| part.name.clone()),
        };
        let content = Content {
            text: Some(write(part)?),
            built_in,
        };
        let id = row.map_or_else(|| self.new_id(), |row| row.id);
        // Changing a part back is the same as never having changed it.
        let source = content.built_in.as_deref().and_then(built_in_part);
        let is_restored = match source {
            Some(source) => content.text == Some(write(source)?),
            None => false,
        };
        let verb = if original.is_some() {
            "Changed"
        } else {
            "Added"
        };
        self.change(
            format!("{verb} {}", part.name),
            id,
            (!is_restored).then_some(content),
        )?;
        let saved = self.rows.iter().find(|row| row.id == id);
        Ok(saved
            .and_then(|row| row.part)
            .or(source)
            .expect("the part was just stored"))
    }

    pub fn delete(&mut self, part: &'static Part) -> Result<(), ChangeError> {
        let description = format!("Deleted {}", part.name);
        let (id, built_in) = match self.row(part) {
            Some(row) => (row.id, row.content.built_in.clone()),
            None => (self.new_id(), Some(part.name.clone())),
        };
        let content = built_in.map(|name| Content {
            built_in: Some(name),
            text: None,
        });
        self.change(description, id, content)
    }

    /// The built-in part that `part` was before the user changed it.
    pub fn original(&self, part: &'static Part) -> Option<&'static Part> {
        built_in_part(self.row(part)?.content.built_in.as_deref()?)
    }

    /// The built-in parts that the user deleted.
    pub fn deleted(&self) -> Vec<&'static Part> {
        self.rows
            .iter()
            .filter(|row| row.content.text.is_none())
            .filter_map(|row| built_in_part(row.content.built_in.as_deref()?))
            .collect()
    }

    /// Goes back to a built-in part that was changed or deleted.
    pub fn restore(&mut self, original: &'static Part) -> Result<(), ChangeError> {
        let replaces = |row: &&Row| row.content.built_in.as_deref() == Some(&original.name);
        let Some(row) = self.rows.iter().find(replaces) else {
            return Ok(());
        };
        let (id, current) = (row.id, row.part);
        check_numbers(original, current)?;
        self.change(format!("Restored {}", original.name), id, None)
    }

    pub fn last_change(&self) -> Option<&str> {
        self.undo.last().map(|step| step.description.as_str())
    }

    /// Returns the part that is back, if there is one.
    pub fn undo(&mut self) -> Result<Option<&'static Part>, ChangeError> {
        let Some(step) = self.undo.pop() else {
            return Ok(None);
        };
        let current = self.rows.iter().find(|row| row.id == step.id);
        let name = current.and_then(|row| row.content.built_in.clone());
        if let Err(error) = self.apply(step.id, step.before.clone()) {
            self.undo.push(step);
            return Err(error.into());
        }
        let row = self.rows.iter().find(|row| row.id == step.id);
        Ok(match row {
            Some(row) => row.part,
            None => name.as_deref().and_then(built_in_part),
        })
    }

    fn row(&self, part: &'static Part) -> Option<&Row> {
        let is_it = |row: &&Row| row.part.is_some_and(|other| std::ptr::eq(other, part));
        self.rows.iter().find(is_it)
    }

    fn new_id(&self) -> i64 {
        self.rows.iter().map(|row| row.id).max().unwrap_or(0) + 1
    }

    fn change(
        &mut self,
        description: String,
        id: i64,
        content: Option<Content>,
    ) -> Result<(), ChangeError> {
        let row = self.rows.iter().find(|row| row.id == id);
        let before = row.map(|row| row.content.clone());
        if before == content {
            return Ok(());
        }
        self.apply(id, content)?;
        self.undo.push(Step {
            description,
            id,
            before,
        });
        Ok(())
    }

    fn apply(&mut self, id: i64, content: Option<Content>) -> rusqlite::Result<()> {
        match &content {
            Some(Content { built_in, text }) => self.connection.execute(
                "INSERT INTO part_change (id, built_in, contents) VALUES (?1, ?2, ?3)
                 ON CONFLICT (id) DO UPDATE
                 SET built_in = excluded.built_in, contents = excluded.contents",
                params![id, built_in, text],
            )?,
            None => self
                .connection
                .execute("DELETE FROM part_change WHERE id = ?1", [id])?,
        };
        self.rows.retain(|row| row.id != id);
        self.rows
            .extend(content.map(|content| Row::new(id, content)));
        self.rows.sort_by_key(|row| row.id);
        self.publish();
        Ok(())
    }

    /// Replaces the list that every page reads.
    ///
    /// The old list and the old part stay in memory until the app closes, so that parts can be
    /// passed around as plain references. That is a few kilobytes for each change made by hand.
    fn publish(&self) {
        let replaced = |part: &Part| {
            let mut rows = self.rows.iter();
            rows.find(|row| row.content.built_in.as_deref() == Some(&part.name))
        };
        let mut parts: Vec<&'static Part> = BUILT_IN
            .iter()
            .filter_map(|part| match replaced(part) {
                None => Some(part),
                Some(row) if row.content.text.is_none() => None,
                Some(row) => row.part.or(Some(part)),
            })
            .collect();
        let is_extra = |row: &&Row| {
            let built_in = row.content.built_in.as_deref();
            built_in.and_then(built_in_part).is_none()
        };
        let mut own: Vec<_> = self.rows.iter().filter(is_extra).collect();
        own.sort_by_key(|row| row.part.map(|part| part.name.to_lowercase()));
        parts.extend(own.into_iter().filter_map(|row| row.part));

        // New categories follow the built-in ones, by name.
        let mut groups: Vec<&str> = Vec::new();
        for part in BUILT_IN.iter() {
            if !groups.contains(&part.group.as_str()) {
                groups.push(&part.group);
            }
        }
        parts.sort_by_cached_key(|part| {
            let known = groups.iter().rev().position(|group| *group == part.group);
            (Reverse(known), part.group.to_lowercase())
        });
        ALL.set(Vec::leak(parts));
    }
}

impl Row {
    fn new(id: i64, content: Content) -> Self {
        let part = content.text.as_deref().and_then(|text| {
            let mut part = read_catalog(text).ok()?.pop()?;
            let is_changed = content
                .built_in
                .as_deref()
                .and_then(built_in_part)
                .is_some();
            part.origin = if is_changed {
                Origin::Changed
            } else {
                Origin::Own
            };
            Some(&*Box::leak(Box::new(part)))
        });
        Self { id, content, part }
    }
}

fn built_in_part(name: &str) -> Option<&'static Part> {
    BUILT_IN.iter().find(|part| part.name == name)
}

fn write(part: &Part) -> Result<String, toml::ser::Error> {
    toml::to_string(&CatalogFile {
        group: part.group.clone(),
        parts: vec![part.clone()],
    })
}

/// A number can only lead to one part.
fn check_numbers(part: &Part, replaces: Option<&'static Part>) -> Result<(), ChangeError> {
    for listed in super::all() {
        if replaces.is_some_and(|replaced| std::ptr::eq(replaced, *listed)) {
            continue;
        }
        if let Some(number) = part
            .numbers()
            .find(|number| listed.numbers().any(|other| other == *number))
        {
            return Err(ChangeError::InUse {
                number,
                listed: listed.name.clone(),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::{all, find, groups};
    use super::*;
    use crate::db;

    fn start() -> (Rc<Connection>, Changes) {
        let connection = Rc::new(db::open_in_memory().unwrap());
        let changes = Changes::new(connection.clone()).unwrap();
        (connection, changes)
    }

    fn part(name: &str, group: &str) -> Part {
        Part {
            group: group.to_owned(),
            origin: Origin::Own,
            name: name.to_owned(),
            aliases: vec![],
            kind: String::new(),
            notes: vec![],
            datasheets: vec![],
        }
    }

    #[test]
    fn an_added_part_is_found_changed_and_deleted() {
        let (connection, mut changes) = start();
        let count = all().len();
        let mut new = part("AC128", "Bipolar transistors");
        new.aliases = vec!["CV7003".to_owned()];
        new.datasheets = find("SS9018").unwrap().datasheets.clone();
        let added = changes.save(None, &new).unwrap();
        assert_eq!((all().len(), added.origin), (count + 1, Origin::Own));
        assert!(std::ptr::eq(find("cv7003").unwrap(), added));

        // Any category can be chosen, also a new one.
        new.group = "Germanium".to_owned();
        let moved = changes.save(Some(added), &new).unwrap();
        assert_eq!(moved.group, "Germanium");
        assert_eq!(groups().last(), Some(&"Germanium"));
        assert_eq!(all().len(), count + 1);

        changes.delete(moved).unwrap();
        assert!(find("AC128").is_none());
        assert!(changes.deleted().is_empty());
        assert_eq!(changes.last_change(), Some("Deleted AC128"));
        assert_eq!(changes.undo().unwrap().unwrap().group, "Germanium");
        assert_eq!(
            changes.undo().unwrap().unwrap().group,
            "Bipolar transistors"
        );
        changes.undo().unwrap();
        assert_eq!((all().len(), changes.last_change()), (count, None));

        // Another start of the app reads the same part.
        let added = changes.save(None, &new).unwrap();
        Changes::new(connection).unwrap();
        assert_eq!(find("AC128").unwrap(), added);
    }

    #[test]
    fn a_built_in_part_can_always_be_restored() {
        let (connection, mut changes) = start();
        let built_in = find("TL072").unwrap();
        let place = |name| all().iter().position(|part| part.name == name);
        let before = place("TL072");
        let mut edited = built_in.clone();
        edited.kind = "My favorite".to_owned();
        let changed = changes.save(Some(built_in), &edited).unwrap();
        assert_eq!(changed.origin, Origin::Changed);
        assert_eq!(place("TL072"), before);
        assert!(std::ptr::eq(changes.original(changed).unwrap(), built_in));

        // Typing the old text again leaves nothing stored.
        let back = changes.save(Some(changed), built_in).unwrap();
        assert!(std::ptr::eq(back, built_in));
        let count = "SELECT count(*) FROM part_change";
        let count = || -> i64 { connection.query_row(count, [], |row| row.get(0)).unwrap() };
        assert_eq!(count(), 0);

        let changed = changes.save(Some(built_in), &edited).unwrap();
        changes.delete(changed).unwrap();
        assert!(find("TL072").is_none());
        assert_eq!(changes.deleted(), [built_in]);
        Changes::new(connection.clone()).unwrap();
        assert!(find("TL072").is_none());
        changes.restore(built_in).unwrap();
        assert!(std::ptr::eq(find("TL072").unwrap(), built_in));
        assert_eq!(count(), 0);
        assert_eq!(changes.undo().unwrap(), None);
        assert_eq!(changes.undo().unwrap(), Some(changed));
        assert_eq!(find("TL072").unwrap().kind, "My favorite");
    }

    #[test]
    fn a_number_leads_to_one_part() {
        let (_connection, mut changes) = start();
        let in_use = |result: Result<_, _>| matches!(result, Err(ChangeError::InUse { .. }));
        let twin = part("bc549", "Bipolar transistors");
        assert!(in_use(changes.save(None, &twin)));
        // Free once the built-in part is gone, but then that can't come back.
        let built_in = find("BC549").unwrap();
        changes.delete(built_in).unwrap();
        let twin = changes.save(None, &twin).unwrap();
        assert!(in_use(changes.restore(built_in).map(|()| twin)));
        changes.delete(twin).unwrap();
        changes.restore(built_in).unwrap();
    }

    #[test]
    fn unreadable_changes_leave_the_built_in_part() {
        let (connection, _) = start();
        connection
            .execute(
                "INSERT INTO part_change (built_in, contents) VALUES ('TL072', '?'), (NULL, '?')",
                [],
            )
            .unwrap();
        let count = BUILT_IN.len();
        Changes::new(connection).unwrap();
        assert_eq!(all().len(), count);
        assert_eq!(find("TL072").unwrap().origin, Origin::BuiltIn);
    }

    #[test]
    fn a_failed_save_changes_nothing() {
        let (connection, mut changes) = start();
        connection.execute("DROP TABLE part_change", []).unwrap();
        assert!(changes.save(None, &part("AC128", "Germanium")).is_err());
        assert!(find("AC128").is_none());
        assert_eq!(changes.last_change(), None);
    }
}
