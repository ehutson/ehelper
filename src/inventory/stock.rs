//! The list of parts, in the database and in memory, with undo.

use std::rc::Rc;

use rusqlite::{Connection, params};

use super::{Entry, Level, Specs, category};
use crate::parts::{self, Part};

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub entry: Entry,
    pub level: Level,
}

/// What a typed part stands for.
#[derive(Debug, PartialEq)]
pub enum Meaning {
    One(Entry),
    /// Several listed parts fit what was typed.
    Several(Vec<Entry>),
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
            .prepare("SELECT name, level, category FROM stock")?
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut items: Vec<Item> = vec![];
        for (name, level, category) in &rows {
            let entry = Entry::stored(name, category.as_deref());
            let (Some(mut entry), Some(level)) = (entry, Level::from_name(level)) else {
                continue;
            };
            if entry.name != *name {
                // This version knows more types than the one that stored it, such as "carbon"
                // for carbon film. Two parts that turn out to be the same both stay.
                let is_taken = rows.iter().any(|(other, ..)| *other == entry.name);
                if is_taken {
                    entry.name.clone_from(name);
                } else {
                    connection.execute(
                        "UPDATE OR IGNORE stock SET name = ?2 WHERE name = ?1",
                        params![name, entry.name],
                    )?;
                }
            }
            if !items.iter().any(|item: &Item| item.entry == entry) {
                items.push(Item { entry, level });
            }
        }
        sort(&mut items);
        Ok(Self {
            connection,
            items,
            undo: Vec::new(),
            problem: None,
        })
    }

    /// Reads each part again, after a change to the part lookup.
    pub fn refresh(&mut self) {
        let listed = self.items.iter_mut().map(|item| &mut item.entry);
        let undone = self.undo.iter_mut().flat_map(|change| &mut change.before);
        for entry in listed.chain(undone.map(|(entry, _)| entry)) {
            let category = entry.is_moved.then_some(entry.group);
            if let Some(read) = Entry::stored(&entry.name, category) {
                *entry = Entry {
                    name: std::mem::take(&mut entry.name),
                    ..read
                };
            }
        }
        sort(&mut self.items);
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    fn listed(&self, entry: &Entry) -> Option<&Item> {
        self.items.iter().find(|item| item.entry == *entry)
    }

    pub fn level(&self, entry: &Entry) -> Option<Level> {
        self.listed(entry).map(|item| item.level)
    }

    /// The built-in categories, and those that the user came up with.
    pub fn categories(&self) -> Vec<&'static str> {
        let mut all = category::ALL.to_vec();
        let moved = self.items.iter().filter(|item| item.entry.is_moved);
        for group in moved.map(|item| item.entry.group).chain(parts::groups()) {
            if !all.contains(&group) {
                all.push(group);
            }
        }
        all
    }

    /// Finds what is meant by a part that may have been typed without its specs. New parts get
    /// the `usual` specs where nothing else was typed.
    pub fn settle(&self, typed: &Entry, level: Level, usual: &Specs) -> Meaning {
        if typed.value.is_none() {
            return Meaning::One(typed.clone());
        }
        let full = typed.filled(usual);
        // "10k low" is about a part that is there already.
        if full != *typed && (level == Level::Have || self.level(&full).is_some()) {
            return Meaning::One(full);
        }
        if self.level(typed).is_some() {
            return Meaning::One(typed.clone());
        }
        let mut listed = self.with_value(typed);
        match listed.len() {
            0 => Meaning::One(full),
            1 => Meaning::One(listed.remove(0)),
            _ => Meaning::Several(listed),
        }
    }

    /// The listed parts of the same value that say at least as much.
    pub fn with_value(&self, entry: &Entry) -> Vec<Entry> {
        let mut found: Vec<Entry> = vec![];
        for item in &self.items {
            if item.entry.is_version_of(entry) {
                found.push(item.entry.clone());
            }
        }
        found
    }

    /// Puts other parts in the place of listed ones. Each keeps its level.
    pub fn replace(&mut self, parts: &[(Entry, Entry)]) {
        let mut changes: Vec<(Entry, Option<Level>)> = vec![];
        let mut changed = vec![];
        for (old, new) in parts {
            let Some(level) = self.level(old) else {
                continue;
            };
            if new != old {
                changes.push((old.clone(), None));
            } else if new.name == old.name && new.group == old.group {
                continue;
            }
            changes.push((new.clone(), Some(level)));
            changed.push((old, new));
        }
        let count = changed.len();
        let description = match changed.as_slice() {
            [(old, new)] if old.name == new.name => {
                format!("Moved {} to {}", new.name, new.group)
            }
            [(_, new)] => format!("Changed to {}", new.full_name()),
            [(_, first), rest @ ..]
                if changed.iter().all(|(old, new)| old == new)
                    && rest.iter().all(|(_, new)| new.group == first.group) =>
            {
                format!("Moved {count} parts to {}", first.group)
            }
            _ => format!("Changed {count} parts"),
        };
        self.change(description, changes);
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
            // The listed one may be in a category of the user's choice.
            .map(|(entry, level)| match self.listed(&entry) {
                Some(item) => (item.entry.clone(), level),
                None => (entry, level),
            })
            .collect();
        let description = self.describe(&changes);
        self.change(description, changes);
    }

    fn change(&mut self, description: String, changes: Vec<(Entry, Option<Level>)>) {
        if changes.is_empty() {
            return;
        }
        let before = changes
            .iter()
            .map(|(entry, _)| match self.listed(entry) {
                Some(item) => (item.entry.clone(), Some(item.level)),
                None => (entry.clone(), None),
            })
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
            let name = entry.full_name();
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
                (Some(index), Some(level)) => self.items[index] = Item { entry, level },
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
            // The stored name may differ in upper and lower case.
            if let Some(item) = self.listed(entry) {
                transaction.execute("DELETE FROM stock WHERE name = ?1", [&item.entry.name])?;
            }
            if let Some(level) = level {
                let category = entry.is_moved.then_some(entry.group);
                transaction.execute(
                    "INSERT OR REPLACE INTO stock (name, level, category) VALUES (?1, ?2, ?3)",
                    params![entry.name, level.name(), category],
                )?;
            }
        }
        transaction.commit()
    }
}

fn sort(items: &mut [Item]) {
    items.sort_by(|a, b| a.entry.compare(&b.entry));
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
            ("red LED", Level::Out),
            ("TL072", Level::Have),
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
    fn keeps_a_chosen_category() {
        let connection = Rc::new(crate::db::open_in_memory().unwrap());
        let mut stock = Stock::new(connection.clone()).unwrap();
        add(&mut stock, "D882X, gizmo low, 10k");
        let groups = |stock: &Stock| -> Vec<(String, &str)> {
            let items = stock.items().iter().filter(|i| i.entry.value.is_none());
            items
                .map(|i| (i.entry.name.clone(), i.entry.group))
                .collect()
        };
        let pair = |name: &str, group| (name.to_owned(), group);
        let gizmo = Entry::read("gizmo").unwrap();
        stock.replace(&[(gizmo.clone(), gizmo.clone().moved_to("Synth parts"))]);
        assert_eq!(stock.last_change(), Some("Moved gizmo to Synth parts"));
        assert_eq!(stock.level(&gizmo), Some(Level::Low));
        assert_eq!(stock.categories().last(), Some(&"Synth parts"));
        // Typing it again is about the same part, so it stays where it is.
        add(&mut stock, "GIZMO");
        let moved = [
            pair("D882X", "Bipolar transistors"),
            pair("gizmo", "Synth parts"),
        ];
        assert_eq!(groups(&stock), moved);
        assert_eq!(groups(&Stock::new(connection.clone()).unwrap()), moved);

        // Only the case changes, which is still the same part.
        let listed = stock.items().last().unwrap().entry.clone();
        let renamed = Entry::read("Gizmo").unwrap().moved_to(listed.group);
        stock.replace(&[(listed, renamed)]);
        assert_eq!(
            groups(&Stock::new(connection.clone()).unwrap())[1].0,
            "Gizmo"
        );
        for _ in 0..3 {
            stock.undo();
        }
        assert_eq!(groups(&stock)[1], pair("gizmo", "Other parts"));
        assert_eq!(groups(&Stock::new(connection).unwrap()), groups(&stock));
    }

    #[test]
    fn finds_the_part_that_is_meant() {
        let connection = Rc::new(crate::db::open_in_memory().unwrap());
        let mut stock = Stock::new(connection).unwrap();
        add(&mut stock, "10k mf 1%, 22k mf, 22k carbon, 100n");
        let specs = |text| Specs::named(text).remove(0).1;
        let (none, film, carbon) = (Specs::default(), specs("mf"), specs("carbon"));
        let settle =
            |text, level, usual| match stock.settle(&Entry::read(text).unwrap(), level, usual) {
                Meaning::One(entry) => entry.name,
                Meaning::Several(entries) => format!("{} parts", entries.len()),
            };
        let (exact, audio) = (specs("mf 1%"), specs("audio"));
        let (have, low) = (Level::Have, Level::Low);
        assert_eq!(settle("10k", low, &none), "10 kΩ metal film 1%");
        assert_eq!(settle("10k", have, &none), "10 kΩ metal film 1%");
        assert_eq!(settle("22k", low, &none), "2 parts");
        assert_eq!(settle("22k carbon", low, &film), "22 kΩ carbon film");
        assert_eq!(settle("22k", low, &film), "22 kΩ metal film");
        assert_eq!(settle("47k", have, &film), "47 kΩ metal film");
        assert_eq!(settle("47k", have, &none), "47 kΩ");
        // The usual type is for new parts, so this is still about the one that is listed.
        assert_eq!(settle("10k", low, &carbon), "10 kΩ metal film 1%");
        assert_eq!(settle("10k", have, &carbon), "10 kΩ carbon film");
        assert_eq!(settle("tl072", have, &film), "TL072");
        assert_eq!(settle("22k mf", low, &none), "22 kΩ metal film");
        assert_eq!(settle("10k mf", low, &none), "10 kΩ metal film 1%");
        assert_eq!(settle("47k 5%", have, &exact), "47 kΩ metal film 5%");
        assert_eq!(settle("100k", have, &audio), "A100K");
    }

    #[test]
    fn changes_types_and_undoes_it_in_one_step() {
        let connection = Rc::new(crate::db::open_in_memory().unwrap());
        let mut stock = Stock::new(connection.clone()).unwrap();
        add(&mut stock, "10k low, 22k 1%");
        let film = Specs::named("mf").remove(0).1;
        let items = stock.items().iter();
        let parts: Vec<_> = items
            .map(|item| (item.entry.clone(), item.entry.filled(&film)))
            .collect();
        stock.replace(&parts);
        let changed = [
            ("10 kΩ metal film", Level::Low),
            ("22 kΩ metal film 1%", Level::Have),
        ];
        assert_eq!(list(&stock), changed);
        assert_eq!(stock.last_change(), Some("Changed 2 parts"));
        assert_eq!(list(&Stock::new(connection).unwrap()), changed);
        stock.undo();
        assert_eq!(
            list(&stock),
            [("10 kΩ", Level::Low), ("22 kΩ 1%", Level::Have)]
        );
    }

    #[test]
    fn types_stored_as_plain_words_are_recognized() {
        let connection = Rc::new(crate::db::open_in_memory().unwrap());
        for name in ["10 kΩ carbon", "22 kΩ carbon", "22 kΩ carbon film"] {
            let sql = "INSERT INTO stock (name, level) VALUES (?1, 'Low')";
            connection.execute(sql, [name]).unwrap();
        }
        let expected = [
            ("10 kΩ carbon film", Level::Low),
            ("22 kΩ carbon", Level::Low),
            ("22 kΩ carbon film", Level::Low),
        ];
        for _ in 0..2 {
            assert_eq!(list(&Stock::new(connection.clone()).unwrap()), expected);
        }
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

    #[test]
    fn follows_changes_to_the_part_lookup() {
        let connection = Rc::new(crate::db::open_in_memory().unwrap());
        let mut lookup = crate::parts::Changes::new(connection.clone()).unwrap();
        let mut stock = Stock::new(connection).unwrap();
        add(&mut stock, "tl072cp low");
        let built_in = stock.items()[0].entry.part.unwrap();
        let mut moved = built_in.clone();
        moved.group = "Favorites".to_owned();
        let moved = lookup.save(Some(built_in), &moved).unwrap();
        stock.refresh();
        assert_eq!(stock.items()[0].entry.group, "Favorites");
        assert_eq!(stock.versions(moved).len(), 1);
        assert_eq!(list(&stock), [("TL072CP", Level::Low)]);
        assert!(stock.categories().contains(&"Favorites"));

        // A category chosen for this part alone counts more.
        let entry = stock.items()[0].entry.clone();
        stock.replace(&[(entry.clone(), entry.moved_to("Chips"))]);
        lookup.undo().unwrap();
        stock.refresh();
        assert_eq!(stock.items()[0].entry.group, "Chips");
    }
}
