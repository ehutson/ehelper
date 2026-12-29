//! The list of parts, in the database and in memory, with undo.

use std::rc::Rc;

use rusqlite::{Connection, params};

use super::{Entry, Level};
use crate::parts::Part;

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub entry: Entry,
    pub level: Level,
}

pub struct Stock {
    connection: Rc<Connection>,
    /// In the order they are shown.
    items: Vec<Item>,
    undo: Vec<Change>,
    problem: Option<String>,
}

struct Change {
    description: String,
    /// What each part was before. `None` means it wasn't listed.
    before: Vec<(Entry, Option<Level>)>,
}

impl Stock {
    pub fn new(connection: Rc<Connection>) -> rusqlite::Result<Self> {
        let rows = connection
            .prepare("SELECT name, level FROM stock")?
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut items: Vec<Item> = rows
            .iter()
            .filter_map(|(name, level)| {
                Some(Item {
                    // Keep the stored name, even if a later version would read it differently.
                    entry: Entry {
                        name: name.clone(),
                        ..Entry::read(name)?
                    },
                    level: Level::from_name(level)?,
                })
            })
            .collect();
        sort(&mut items);
        Ok(Self {
            connection,
            items,
            undo: Vec::new(),
            problem: None,
        })
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn level(&self, entry: &Entry) -> Option<Level> {
        self.items
            .iter()
            .find(|item| item.entry == *entry)
            .map(|item| item.level)
    }

    /// The versions of a part from the lookup page that are listed.
    pub fn versions(&self, part: &'static Part) -> Vec<Entry> {
        self.items
            .iter()
            .filter(|item| {
                item.entry
                    .part
                    .is_some_and(|listed| std::ptr::eq(listed, part))
            })
            .map(|item| item.entry.clone())
            .collect()
    }

    /// Sets the level of each part, adding those that aren't listed. `None` removes a part.
    pub fn set(&mut self, changes: Vec<(Entry, Option<Level>)>) {
        let changes: Vec<_> = changes
            .into_iter()
            .filter(|(entry, level)| self.level(entry) != *level)
            .collect();
        if changes.is_empty() {
            return;
        }
        let description = self.describe(&changes);
        let before = changes
            .iter()
            .map(|(entry, _)| (entry.clone(), self.level(entry)))
            .collect();
        if self.apply(changes) {
            self.undo.push(Change {
                description,
                before,
            });
        }
    }

    pub fn last_change(&self) -> Option<&str> {
        self.undo.last().map(|change| change.description.as_str())
    }

    pub fn undo(&mut self) {
        if let Some(change) = self.undo.pop()
            && !self.apply(change.before.clone())
        {
            self.undo.push(change);
        }
    }

    /// Why the last change wasn't stored, once.
    pub fn take_problem(&mut self) -> Option<String> {
        self.problem.take()
    }

    fn describe(&self, changes: &[(Entry, Option<Level>)]) -> String {
        if let [(entry, level)] = changes {
            let name = &entry.name;
            return match level {
                None => format!("Removed {name}"),
                Some(Level::Have) if self.level(entry).is_none() => format!("Added {name}"),
                Some(level) => format!("{name}: {}", level.name().to_lowercase()),
            };
        }
        let count = changes.len();
        if changes.iter().all(|(entry, _)| self.level(entry).is_none()) {
            format!("Added {count} parts")
        } else {
            format!("Changed {count} parts")
        }
    }

    fn apply(&mut self, changes: Vec<(Entry, Option<Level>)>) -> bool {
        if let Err(error) = self.store(&changes) {
            self.problem = Some(format!("Can't save your parts: {error}"));
            return false;
        }
        for (entry, level) in changes {
            let index = self.items.iter().position(|item| item.entry == entry);
            match (index, level) {
                (Some(index), Some(level)) => self.items[index].level = level,
                (Some(index), None) => {
                    self.items.remove(index);
                }
                (None, Some(level)) => self.items.push(Item { entry, level }),
                (None, None) => {}
            }
        }
        sort(&mut self.items);
        true
    }

    /// All or nothing, so that the list on screen is always the one on disk.
    fn store(&self, changes: &[(Entry, Option<Level>)]) -> rusqlite::Result<()> {
        let transaction = self.connection.unchecked_transaction()?;
        for (entry, level) in changes {
            // The name as it was first stored: a match may differ in upper and lower case.
            let listed = self.items.iter().find(|item| item.entry == *entry);
            let name = listed.map_or(&entry.name, |item| &item.entry.name);
            match level {
                Some(level) => transaction.execute(
                    "INSERT INTO stock (name, level) VALUES (?1, ?2)
                     ON CONFLICT (name) DO UPDATE SET level = excluded.level",
                    params![name, level.name()],
                )?,
                None => transaction.execute("DELETE FROM stock WHERE name = ?1", [name])?,
            };
        }
        transaction.commit()
    }
}

fn sort(items: &mut [Item]) {
    items.sort_by(|a, b| {
        let (a, b) = (a.entry.order(), b.entry.order());
        a.0.cmp(&b.0)
            .then(a.1.total_cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
    });
}

#[cfg(test)]
mod tests {
    use super::super::read;
    use super::*;

    fn add(stock: &mut Stock, text: &str) {
        let changes = read(text).into_iter().map(|(e, level)| (e, Some(level)));
        stock.set(changes.collect());
    }

    fn list(stock: &Stock) -> Vec<(&str, Level)> {
        let items = stock.items().iter();
        items.map(|i| (i.entry.name.as_str(), i.level)).collect()
    }

    #[test]
    fn stores_changes_and_undoes_them() {
        let connection = Rc::new(crate::db::open_in_memory().unwrap());
        let mut stock = Stock::new(connection.clone()).unwrap();
        add(&mut stock, "red LED, tl072, 47n, 10k, 4k7 low");
        assert_eq!(stock.last_change(), Some("Added 5 parts"));
        // The same part in another spelling, and nothing new.
        add(&mut stock, "RED LED, 4700 low");
        assert_eq!(stock.last_change(), Some("Added 5 parts"));
        add(&mut stock, "Red led out");
        let all = [
            ("4.7 kΩ", Level::Low),
            ("10 kΩ", Level::Have),
            ("47 nF", Level::Have),
            ("TL072", Level::Have),
            ("red LED", Level::Out),
        ];
        assert_eq!(list(&stock), all);
        assert_eq!(list(&Stock::new(connection.clone()).unwrap()), all);

        stock.set(vec![(Entry::read("tl072").unwrap(), None)]);
        assert_eq!(stock.last_change(), Some("Removed TL072"));
        assert_eq!(list(&stock).len(), 4);
        stock.undo();
        assert_eq!(list(&stock), all);
        stock.undo();
        stock.undo();
        assert_eq!(stock.last_change(), None);
        assert!(list(&stock).is_empty());
        assert!(list(&Stock::new(connection).unwrap()).is_empty());
    }

    #[test]
    fn a_failed_save_changes_nothing() {
        let connection = Rc::new(crate::db::open_in_memory().unwrap());
        let mut stock = Stock::new(connection.clone()).unwrap();
        connection.execute("DROP TABLE stock", []).unwrap();
        add(&mut stock, "10k");
        assert!(stock.items().is_empty());
        assert_eq!(stock.last_change(), None);
        assert!(stock.take_problem().is_some());
    }
}
