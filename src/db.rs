//! The SQLite file that holds everything except the project files themselves.

use std::path::Path;

use rusqlite::Connection;

/// Applied in order; `user_version` records how many have run.
/// Never edit a released entry. Add a new one instead.
const MIGRATIONS: &[&str] = &[
    "
    CREATE TABLE project (
        id         INTEGER PRIMARY KEY,
        name       TEXT NOT NULL,
        folder     TEXT NOT NULL UNIQUE,
        created_at INTEGER NOT NULL DEFAULT (unixepoch())
    ) STRICT;

    CREATE TABLE calculation (
        id         INTEGER PRIMARY KEY,
        project_id INTEGER NOT NULL REFERENCES project (id) ON DELETE CASCADE,
        calculator TEXT NOT NULL,
        title      TEXT NOT NULL,
        inputs     TEXT NOT NULL,
        results    TEXT NOT NULL,
        saved_at   INTEGER NOT NULL DEFAULT (unixepoch())
    ) STRICT;

    CREATE INDEX calculation_by_project ON calculation (project_id);
",
    "
    CREATE TABLE simulation (
        schematic TEXT PRIMARY KEY,
        setup     TEXT NOT NULL
    ) STRICT;

    CREATE TABLE model_file (
        name     TEXT PRIMARY KEY,
        contents TEXT NOT NULL
    ) STRICT;
",
    "
    CREATE TABLE stock (
        name  TEXT PRIMARY KEY,
        level TEXT NOT NULL
    ) STRICT;
",
    "
    -- Only where the user chose one.
    ALTER TABLE stock ADD COLUMN category TEXT;
",
    "
    CREATE TABLE part_change (
        id       INTEGER PRIMARY KEY,
        built_in TEXT UNIQUE,
        contents TEXT,
        CHECK (built_in IS NOT NULL OR contents IS NOT NULL)
    ) STRICT;
",
];

pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    prepare(Connection::open(path)?)
}

pub fn open_in_memory() -> rusqlite::Result<Connection> {
    prepare(Connection::open_in_memory()?)
}

fn prepare(mut connection: Connection) -> rusqlite::Result<Connection> {
    connection.pragma_update(None, "foreign_keys", true)?;
    let applied: u32 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    for (version, migration) in (1u32..).zip(MIGRATIONS).skip(applied as usize) {
        let transaction = connection.transaction()?;
        transaction.execute_batch(migration)?;
        transaction.pragma_update(None, "user_version", version)?;
        transaction.commit()?;
    }
    Ok(connection)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reopening_keeps_the_data() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("test.db");
        open(&path)
            .unwrap()
            .execute(
                "INSERT INTO project (name, folder) VALUES ('Fuzz', '/x')",
                [],
            )
            .unwrap();
        let count: i64 = open(&path)
            .unwrap()
            .query_row("SELECT count(*) FROM project", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }
}
