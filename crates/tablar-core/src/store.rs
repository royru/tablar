//! SQLite persistence. The in-memory model in [`crate::Tablar`] is the source
//! of truth while the app runs; every mutation is written through here.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};

use crate::model::{Favicon, Group, Millis, PageMeta, now_ms};

const SCHEMA_VERSION: i32 = 1;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS groups (
    id          TEXT PRIMARY KEY,
    label       TEXT NOT NULL DEFAULT '',
    is_starred  INTEGER NOT NULL DEFAULT 0,
    ts_saved    INTEGER NOT NULL,
    ts_modified INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS group_pages (
    group_id TEXT NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    url      TEXT NOT NULL,
    PRIMARY KEY (group_id, url)
);
CREATE INDEX IF NOT EXISTS group_pages_url ON group_pages(url);
CREATE TABLE IF NOT EXISTS pages (
    url   TEXT PRIMARY KEY,
    title TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS visits (
    id    INTEGER PRIMARY KEY,
    url   TEXT NOT NULL,
    start INTEGER NOT NULL,
    end   INTEGER
);
CREATE INDEX IF NOT EXISTS visits_url ON visits(url);
CREATE TABLE IF NOT EXISTS favicons (
    host         TEXT PRIMARY KEY,
    favicon_url  TEXT NOT NULL,
    content_type TEXT NOT NULL,
    data         BLOB NOT NULL
);
";

pub struct Store {
    conn: Connection,
}

/// Write operations, usable on the plain connection or inside a transaction.
pub struct Writer<'a>(&'a Connection);

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        let conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "foreign_keys", true)?;
        let version: i32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        anyhow::ensure!(
            version <= SCHEMA_VERSION,
            "database schema version {version} is newer than this app supports ({SCHEMA_VERSION})"
        );
        conn.execute_batch(SCHEMA)?;
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        Ok(Store { conn })
    }

    pub fn writer(&self) -> Writer<'_> {
        Writer(&self.conn)
    }

    /// Runs `f` in a single transaction (used by the importer for speed).
    pub fn transaction<T>(&mut self, f: impl FnOnce(&Writer) -> Result<T>) -> Result<T> {
        let tx = self.conn.transaction()?;
        let out = f(&Writer(&tx))?;
        tx.commit()?;
        Ok(out)
    }

    pub fn load_groups(&self) -> Result<Vec<Group>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, label, is_starred, ts_saved, ts_modified FROM groups")?;
        let mut groups: Vec<Group> = stmt
            .query_map([], |r| {
                Ok(Group {
                    id: r.get(0)?,
                    label: r.get(1)?,
                    is_starred: r.get(2)?,
                    ts_saved: r.get(3)?,
                    ts_modified: r.get(4)?,
                    pages: Vec::new(),
                })
            })?
            .collect::<rusqlite::Result<_>>()?;

        let mut pages = self
            .conn
            .prepare("SELECT url FROM group_pages WHERE group_id = ? ORDER BY position")?;
        for g in &mut groups {
            g.pages = pages
                .query_map([&g.id], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
        }
        Ok(groups)
    }

    /// Titles and most recent visit start for every known page.
    pub fn load_pages(&self) -> Result<Vec<(String, PageMeta)>> {
        let mut stmt = self.conn.prepare(
            "SELECT p.url, p.title, v.last_visit
             FROM pages p LEFT JOIN (SELECT url, MAX(start) AS last_visit FROM visits GROUP BY url) v
             ON v.url = p.url",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    PageMeta {
                        title: r.get(1)?,
                        last_visit: r.get(2)?,
                    },
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    pub fn load_favicon(&self, host: &str) -> Result<Option<Favicon>> {
        Ok(self
            .conn
            .query_row(
                "SELECT favicon_url, content_type, data FROM favicons WHERE host = ?",
                [host],
                |r| {
                    Ok(Favicon {
                        favicon_url: r.get(0)?,
                        content_type: r.get(1)?,
                        data: r.get(2)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn favicon_url(&self, host: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT favicon_url FROM favicons WHERE host = ?",
                [host],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn count_groups(&self) -> Result<usize> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM groups", [], |r| r.get(0))?)
    }

    /// Writes a consistent copy of the database to `dir/tablar-<ts>.sqlite`
    /// and deletes backups older than `keep_days`.
    pub fn backup(&self, dir: &Path, keep_days: i64) -> Result<PathBuf> {
        std::fs::create_dir_all(dir)?;
        let now = now_ms();
        let path = dir.join(format!("tablar-{now}.sqlite"));
        self.conn
            .execute("VACUUM INTO ?", [path.to_string_lossy()])?;

        for entry in std::fs::read_dir(dir)?.flatten() {
            let name = entry.file_name();
            let Some(ts) = name
                .to_str()
                .and_then(|n| n.strip_prefix("tablar-"))
                .and_then(|n| n.strip_suffix(".sqlite"))
                .and_then(|n| n.parse::<Millis>().ok())
            else {
                continue;
            };
            if now - ts > keep_days * 24 * 60 * 60 * 1000 {
                let _ = std::fs::remove_file(entry.path());
            }
        }
        Ok(path)
    }
}

impl Writer<'_> {
    pub fn save_group(&self, g: &Group) -> Result<()> {
        self.0.execute(
            "INSERT INTO groups (id, label, is_starred, ts_saved, ts_modified) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET label = ?2, is_starred = ?3, ts_saved = ?4, ts_modified = ?5",
            params![g.id, g.label, g.is_starred, g.ts_saved, g.ts_modified],
        )?;
        self.0
            .execute("DELETE FROM group_pages WHERE group_id = ?", [&g.id])?;
        let mut insert = self.0.prepare_cached(
            "INSERT OR IGNORE INTO group_pages (group_id, position, url) VALUES (?, ?, ?)",
        )?;
        for (i, url) in g.pages.iter().enumerate() {
            insert.execute(params![g.id, i as i64, url])?;
        }
        Ok(())
    }

    pub fn delete_group(&self, id: &str) -> Result<()> {
        self.0.execute("DELETE FROM groups WHERE id = ?", [id])?;
        Ok(())
    }

    pub fn save_page_title(&self, url: &str, title: &str) -> Result<()> {
        self.0
            .prepare_cached("INSERT INTO pages (url, title) VALUES (?1, ?2) ON CONFLICT(url) DO UPDATE SET title = ?2")?
            .execute(params![url, title])?;
        Ok(())
    }

    pub fn insert_visit(&self, url: &str, start: Millis, end: Option<Millis>) -> Result<()> {
        self.0
            .prepare_cached("INSERT INTO visits (url, start, end) VALUES (?, ?, ?)")?
            .execute(params![url, start, end])?;
        Ok(())
    }

    pub fn save_favicon(&self, host: &str, f: &Favicon) -> Result<()> {
        self.0.execute(
            "INSERT INTO favicons (host, favicon_url, content_type, data) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(host) DO UPDATE SET favicon_url = ?2, content_type = ?3, data = ?4",
            params![host, f.favicon_url, f.content_type, f.data],
        )?;
        Ok(())
    }
}

/// Backs up the database at `db_path` into `dir` unless a backup from the
/// last 24 hours exists. Opens its own connection, so it can run on any thread.
pub fn backup_daily(db_path: &Path, dir: &Path, keep_days: i64) -> Result<Option<PathBuf>> {
    let day = 24 * 60 * 60 * 1000;
    let now = now_ms();
    let recent = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| {
            e.file_name()
                .to_str()
                .and_then(|n| {
                    n.strip_prefix("tablar-")?
                        .strip_suffix(".sqlite")?
                        .parse::<Millis>()
                        .ok()
                })
                .is_some_and(|ts| now - ts < day)
        });
    if recent {
        return Ok(None);
    }
    Store::open(db_path)?.backup(dir, keep_days).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_groups_pages_and_favicons() -> Result<()> {
        let store = Store::open_in_memory()?;
        let w = store.writer();
        let mut g = Group::new("label", vec!["b".into(), "a".into()]);
        g.is_starred = true;
        w.save_group(&g)?;
        assert_eq!(store.load_groups()?, vec![g.clone()]);

        g.pages = vec!["a".into()];
        w.save_group(&g)?;
        assert_eq!(store.load_groups()?[0].pages, vec!["a"]);

        w.save_page_title("a", "A")?;
        w.save_page_title("a", "A2")?;
        w.insert_visit("a", 10, Some(20))?;
        w.insert_visit("a", 30, None)?;
        assert_eq!(
            store.load_pages()?,
            vec![(
                "a".into(),
                PageMeta {
                    title: "A2".into(),
                    last_visit: Some(30)
                }
            )]
        );

        let fav = Favicon {
            favicon_url: "f".into(),
            content_type: "image/png".into(),
            data: vec![1, 2],
        };
        w.save_favicon("host", &fav)?;
        assert_eq!(store.load_favicon("host")?, Some(fav));
        assert_eq!(store.favicon_url("host")?.as_deref(), Some("f"));

        w.delete_group(&g.id)?;
        assert!(store.load_groups()?.is_empty());
        Ok(())
    }

    #[test]
    fn backup_writes_a_readable_copy() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Store::open(&dir.path().join("db.sqlite"))?;
        store
            .writer()
            .save_group(&Group::new("x", vec!["u".into()]))?;
        let backup = store.backup(&dir.path().join("backups"), 3)?;
        assert_eq!(Store::open(&backup)?.count_groups()?, 1);
        Ok(())
    }
}
