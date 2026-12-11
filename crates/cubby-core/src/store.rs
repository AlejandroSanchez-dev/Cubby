//! SQLite storage: learned rules and the move history used for Undo.

use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension};

use crate::error::Result;

/// A learned rule: files that come from `host` go to `dest_dir`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub host: String,
    pub dest_dir: PathBuf,
}

/// What a recorded action did to the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveKind {
    /// Moved to another folder.
    Moved,
    /// Sent to the trash (an identical copy already existed). `to` is the
    /// original folder's trash entry; the file is restored by its `from` path.
    Trashed,
}

/// One recorded action, enough to put the file back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveRecord {
    pub id: i64,
    pub kind: MoveKind,
    pub from: PathBuf,
    pub to: PathBuf,
}

/// One line of `cubby history`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    pub id: i64,
    pub kind: MoveKind,
    pub from: PathBuf,
    pub to: PathBuf,
    /// Unix time of the action.
    pub at_secs: i64,
    pub undone: bool,
}

pub struct Store {
    conn: Connection,
}

impl Store {
    /// Opens (creating if needed) the database at `path`.
    pub fn open(path: &Path) -> Result<Store> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        Self::init(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Store> {
        Self::init(Connection::open_in_memory()?)
    }

    /// Default location: `~/.local/share/cubby/cubby.db`.
    pub fn default_path() -> PathBuf {
        dirs::data_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("cubby")
            .join("cubby.db")
    }

    fn init(conn: Connection) -> Result<Store> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS rules (
                 host     TEXT PRIMARY KEY,
                 dest_dir TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS moves (
                 id      INTEGER PRIMARY KEY AUTOINCREMENT,
                 src     TEXT NOT NULL,
                 dest    TEXT NOT NULL,
                 at_secs INTEGER NOT NULL DEFAULT (unixepoch()),
                 undone  INTEGER NOT NULL DEFAULT 0,
                 undone_at INTEGER,
                 kind    TEXT NOT NULL DEFAULT 'move'
             );",
        )?;
        // Databases created by older versions lack the `kind` column.
        if !has_column(&conn, "moves", "kind")? {
            conn.execute("ALTER TABLE moves ADD COLUMN kind TEXT NOT NULL DEFAULT 'move'", [])?;
        }
        Ok(Store { conn })
    }

    /// Saves (or replaces) the rule for `host`.
    pub fn learn_rule(&self, host: &str, dest_dir: &Path) -> Result<()> {
        self.conn.execute(
            "INSERT INTO rules (host, dest_dir) VALUES (?1, ?2)
             ON CONFLICT(host) DO UPDATE SET dest_dir = excluded.dest_dir",
            params![host, dest_dir.to_string_lossy()],
        )?;
        Ok(())
    }

    pub fn rule_for(&self, host: &str) -> Result<Option<Rule>> {
        Ok(self
            .conn
            .query_row("SELECT host, dest_dir FROM rules WHERE host = ?1", [host], row_to_rule)
            .optional()?)
    }

    pub fn rules(&self) -> Result<Vec<Rule>> {
        let mut stmt = self.conn.prepare("SELECT host, dest_dir FROM rules ORDER BY host")?;
        let rules = stmt.query_map([], row_to_rule)?.collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rules)
    }

    /// Deletes the rule for `host`. Returns whether there was one.
    pub fn forget_rule(&self, host: &str) -> Result<bool> {
        Ok(self.conn.execute("DELETE FROM rules WHERE host = ?1", [host])? > 0)
    }

    pub fn record_move(&self, from: &Path, to: &Path) -> Result<i64> {
        self.insert(from, to, "move")
    }

    /// Records that `file` was sent to the trash because `kept` is identical.
    pub fn record_trashed(&self, file: &Path, kept: &Path) -> Result<i64> {
        self.insert(file, kept, "trash")
    }

    fn insert(&self, from: &Path, to: &Path, kind: &str) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO moves (src, dest, kind) VALUES (?1, ?2, ?3)",
            params![from.to_string_lossy(), to.to_string_lossy(), kind],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// The latest `limit` actions, newest first (undone ones included).
    pub fn recent(&self, limit: usize) -> Result<Vec<HistoryEntry>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, src, dest, at_secs, undone, kind FROM moves ORDER BY id DESC LIMIT ?1")?;
        let rows = stmt.query_map([limit as i64], |r| {
            let kind: String = r.get(5)?;
            Ok(HistoryEntry {
                id: r.get(0)?,
                kind: if kind == "trash" { MoveKind::Trashed } else { MoveKind::Moved },
                from: PathBuf::from(r.get::<_, String>(1)?),
                to: PathBuf::from(r.get::<_, String>(2)?),
                at_secs: r.get(3)?,
                undone: r.get::<_, i64>(4)? != 0,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// The most recent move that has not been undone yet.
    pub fn last_undoable(&self) -> Result<Option<MoveRecord>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, src, dest, kind FROM moves WHERE undone = 0 ORDER BY id DESC LIMIT 1",
                [],
                row_to_move,
            )
            .optional()?)
    }

    /// A specific move, if it exists and has not been undone.
    pub fn undoable(&self, id: i64) -> Result<Option<MoveRecord>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, src, dest, kind FROM moves WHERE id = ?1 AND undone = 0",
                [id],
                row_to_move,
            )
            .optional()?)
    }

    /// Whether `path` was put back by an Undo in the last `secs` seconds. The
    /// watcher sees an undone file "arrive" again; this stops the rules from
    /// immediately moving it back.
    pub fn recently_undone(&self, path: &Path, secs: i64) -> Result<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT 1 FROM moves WHERE src = ?1 AND undone = 1 AND undone_at >= unixepoch() - ?2 LIMIT 1",
                params![path.to_string_lossy(), secs],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    pub fn mark_undone(&self, id: i64) -> Result<()> {
        self.conn.execute("UPDATE moves SET undone = 1, undone_at = unixepoch() WHERE id = ?1", [id])?;
        Ok(())
    }
}

fn has_column(conn: &Connection, table: &str, column: &str) -> Result<bool> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let names = stmt.query_map([], |r| r.get::<_, String>(1))?.collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(names.iter().any(|n| n == column))
}

fn row_to_move(r: &rusqlite::Row<'_>) -> rusqlite::Result<MoveRecord> {
    let kind = match r.get::<_, String>(3)?.as_str() {
        "trash" => MoveKind::Trashed,
        _ => MoveKind::Moved,
    };
    Ok(MoveRecord {
        id: r.get(0)?,
        kind,
        from: PathBuf::from(r.get::<_, String>(1)?),
        to: PathBuf::from(r.get::<_, String>(2)?),
    })
}

fn row_to_rule(r: &rusqlite::Row<'_>) -> rusqlite::Result<Rule> {
    Ok(Rule {
        host: r.get(0)?,
        dest_dir: PathBuf::from(r.get::<_, String>(1)?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_are_learned_replaced_and_forgotten() {
        let s = Store::open_in_memory().unwrap();
        assert_eq!(s.rule_for("a.com").unwrap(), None);
        s.learn_rule("a.com", Path::new("/x")).unwrap();
        s.learn_rule("a.com", Path::new("/y")).unwrap();
        assert_eq!(s.rule_for("a.com").unwrap().unwrap().dest_dir, PathBuf::from("/y"));
        assert_eq!(s.rules().unwrap().len(), 1);
        assert!(s.forget_rule("a.com").unwrap());
        assert!(!s.forget_rule("a.com").unwrap());
    }

    #[test]
    fn undo_history_is_a_stack() {
        let s = Store::open_in_memory().unwrap();
        let a = s.record_move(Path::new("/d/a"), Path::new("/x/a")).unwrap();
        let b = s.record_move(Path::new("/d/b"), Path::new("/x/b")).unwrap();
        assert_eq!(s.last_undoable().unwrap().unwrap().id, b);
        s.mark_undone(b).unwrap();
        assert_eq!(s.last_undoable().unwrap().unwrap().id, a);
        s.mark_undone(a).unwrap();
        assert_eq!(s.last_undoable().unwrap(), None);
    }

    #[test]
    fn history_lists_newest_first_and_marks_undone() {
        let store = Store::open_in_memory().unwrap();
        let a = store.record_move(Path::new("/in/a.pdf"), Path::new("/out/a.pdf")).unwrap();
        store.record_trashed(Path::new("/in/b.pdf"), Path::new("/out/b.pdf")).unwrap();
        store.mark_undone(a).unwrap();
        let h = store.recent(10).unwrap();
        assert_eq!(h.len(), 2);
        assert_eq!(h[0].kind, MoveKind::Trashed);
        assert!(!h[0].undone && h[1].undone);
        assert_eq!(store.recent(1).unwrap().len(), 1);
    }
}
