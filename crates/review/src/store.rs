use std::collections::HashSet;
use std::path::Path;
use std::sync::Mutex;

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use crate::error::ReviewError;
use crate::host::LineSide;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MrKey {
    pub project: String,
    pub iid: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommentKind {
    General,
    Line,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewComment {
    pub kind: CommentKind,
    pub body: String,
    pub change_id: Option<String>,
    pub old_path: Option<String>,
    pub new_path: Option<String>,
    pub side: Option<LineSide>,
    pub line: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingComment {
    pub id: i64,
    #[serde(flatten)]
    pub comment: NewComment,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecentMr {
    pub project: String,
    pub iid: u64,
    pub title: String,
    pub web_url: String,
}

pub struct Store {
    conn: Mutex<Connection>,
}

fn db(e: impl std::fmt::Display) -> ReviewError {
    ReviewError::Store(e.to_string())
}

const MIGRATIONS: &[&str] = &["
    CREATE TABLE marks (
        project TEXT NOT NULL, iid INTEGER NOT NULL, change_id TEXT NOT NULL,
        PRIMARY KEY (project, iid, change_id)
    );
    CREATE TABLE comments (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        project TEXT NOT NULL, iid INTEGER NOT NULL,
        kind TEXT NOT NULL, body TEXT NOT NULL,
        change_id TEXT, old_path TEXT, new_path TEXT, side TEXT, line INTEGER
    );
    CREATE INDEX comments_mr ON comments (project, iid);
    CREATE TABLE recent (
        project TEXT NOT NULL, iid INTEGER NOT NULL,
        title TEXT NOT NULL, web_url TEXT NOT NULL,
        opened_at INTEGER NOT NULL,
        PRIMARY KEY (project, iid)
    );
"];

fn side_text(s: LineSide) -> &'static str {
    match s {
        LineSide::Old => "old",
        LineSide::New => "new",
    }
}

impl Store {
    pub fn open(path: &Path) -> Result<Store, ReviewError> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(db)?;
        }
        Self::init(Connection::open(path).map_err(db)?)
    }

    pub fn in_memory() -> Result<Store, ReviewError> {
        Self::init(Connection::open_in_memory().map_err(db)?)
    }

    fn init(conn: Connection) -> Result<Store, ReviewError> {
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(db)?;
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
            let tx = format!("BEGIN; {sql} PRAGMA user_version = {}; COMMIT;", i + 1);
            conn.execute_batch(&tx).map_err(db)?;
        }
        Ok(Store {
            conn: Mutex::new(conn),
        })
    }

    fn conn(&self) -> Result<std::sync::MutexGuard<'_, Connection>, ReviewError> {
        self.conn.lock().map_err(|_| db("store lock poisoned"))
    }

    pub fn reviewed(&self, k: &MrKey) -> Result<HashSet<String>, ReviewError> {
        let c = self.conn()?;
        let mut st = c
            .prepare("SELECT change_id FROM marks WHERE project = ?1 AND iid = ?2")
            .map_err(db)?;
        let rows = st
            .query_map(params![k.project, k.iid as i64], |r| r.get::<_, String>(0))
            .map_err(db)?;
        rows.collect::<Result<_, _>>().map_err(db)
    }

    pub fn set_reviewed(
        &self,
        k: &MrKey,
        change_id: &str,
        reviewed: bool,
    ) -> Result<(), ReviewError> {
        let c = self.conn()?;
        if reviewed {
            c.execute(
                "INSERT OR IGNORE INTO marks (project, iid, change_id) VALUES (?1, ?2, ?3)",
                params![k.project, k.iid as i64, change_id],
            )
        } else {
            c.execute(
                "DELETE FROM marks WHERE project = ?1 AND iid = ?2 AND change_id = ?3",
                params![k.project, k.iid as i64, change_id],
            )
        }
        .map(|_| ())
        .map_err(db)
    }

    /// A merge request has at most one general comment; adding another replaces it.
    pub fn add_comment(&self, k: &MrKey, c: &NewComment) -> Result<i64, ReviewError> {
        let conn = self.conn()?;
        if c.kind == CommentKind::General {
            conn.execute(
                "DELETE FROM comments WHERE project = ?1 AND iid = ?2 AND kind = 'general'",
                params![k.project, k.iid as i64],
            )
            .map_err(db)?;
        }
        conn.execute(
            "INSERT INTO comments (project, iid, kind, body, change_id, old_path, new_path, side, line)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                k.project,
                k.iid as i64,
                match c.kind {
                    CommentKind::General => "general",
                    CommentKind::Line => "line",
                },
                c.body,
                c.change_id,
                c.old_path,
                c.new_path,
                c.side.map(side_text),
                c.line,
            ],
        )
        .map_err(db)?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_comments(&self, k: &MrKey) -> Result<Vec<PendingComment>, ReviewError> {
        let c = self.conn()?;
        let mut st = c
            .prepare(
                "SELECT id, kind, body, change_id, old_path, new_path, side, line
                 FROM comments WHERE project = ?1 AND iid = ?2 ORDER BY id",
            )
            .map_err(db)?;
        let rows = st
            .query_map(params![k.project, k.iid as i64], |r| {
                let kind: String = r.get(1)?;
                let side: Option<String> = r.get(6)?;
                Ok(PendingComment {
                    id: r.get(0)?,
                    comment: NewComment {
                        kind: if kind == "general" {
                            CommentKind::General
                        } else {
                            CommentKind::Line
                        },
                        body: r.get(2)?,
                        change_id: r.get(3)?,
                        old_path: r.get(4)?,
                        new_path: r.get(5)?,
                        side: side.map(|s| {
                            if s == "old" {
                                LineSide::Old
                            } else {
                                LineSide::New
                            }
                        }),
                        line: r.get(7)?,
                    },
                })
            })
            .map_err(db)?;
        rows.collect::<Result<_, _>>().map_err(db)
    }

    pub fn update_comment(&self, id: i64, body: &str) -> Result<(), ReviewError> {
        self.conn()?
            .execute(
                "UPDATE comments SET body = ?1 WHERE id = ?2",
                params![body, id],
            )
            .map(|_| ())
            .map_err(db)
    }

    pub fn delete_comment(&self, id: i64) -> Result<(), ReviewError> {
        self.conn()?
            .execute("DELETE FROM comments WHERE id = ?1", params![id])
            .map(|_| ())
            .map_err(db)
    }

    pub fn clear_comments(&self, k: &MrKey) -> Result<(), ReviewError> {
        self.conn()?
            .execute(
                "DELETE FROM comments WHERE project = ?1 AND iid = ?2",
                params![k.project, k.iid as i64],
            )
            .map(|_| ())
            .map_err(db)
    }

    pub fn touch_recent(&self, k: &MrKey, title: &str, web_url: &str) -> Result<(), ReviewError> {
        let c = self.conn()?;
        let next: i64 = c
            .query_row(
                "SELECT COALESCE(MAX(opened_at), 0) + 1 FROM recent",
                [],
                |r| r.get(0),
            )
            .map_err(db)?;
        c.execute(
            "INSERT INTO recent (project, iid, title, web_url, opened_at) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (project, iid) DO UPDATE SET title = ?3, web_url = ?4, opened_at = ?5",
            params![k.project, k.iid as i64, title, web_url, next],
        )
        .map(|_| ())
        .map_err(db)
    }

    pub fn recent(&self, limit: usize) -> Result<Vec<RecentMr>, ReviewError> {
        let c = self.conn()?;
        let mut st = c
            .prepare(
                "SELECT project, iid, title, web_url FROM recent ORDER BY opened_at DESC LIMIT ?1",
            )
            .map_err(db)?;
        let rows = st
            .query_map(params![limit as i64], |r| {
                Ok(RecentMr {
                    project: r.get(0)?,
                    iid: r.get::<_, i64>(1)? as u64,
                    title: r.get(2)?,
                    web_url: r.get(3)?,
                })
            })
            .map_err(db)?;
        rows.collect::<Result<_, _>>().map_err(db)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(iid: u64) -> MrKey {
        MrKey {
            project: "team/shop".into(),
            iid,
        }
    }

    fn line_comment(body: &str, n: u32) -> NewComment {
        NewComment {
            kind: CommentKind::Line,
            body: body.into(),
            change_id: Some("c1".into()),
            old_path: Some("A.java".into()),
            new_path: Some("A.java".into()),
            side: Some(LineSide::New),
            line: Some(n),
        }
    }

    fn general(body: &str) -> NewComment {
        NewComment {
            kind: CommentKind::General,
            body: body.into(),
            change_id: None,
            old_path: None,
            new_path: None,
            side: None,
            line: None,
        }
    }

    #[test]
    fn marks_roundtrip_and_are_per_mr() {
        let s = Store::in_memory().unwrap();
        s.set_reviewed(&key(1), "a", true).unwrap();
        s.set_reviewed(&key(1), "a", true).unwrap();
        s.set_reviewed(&key(2), "b", true).unwrap();
        assert_eq!(
            s.reviewed(&key(1)).unwrap(),
            HashSet::from(["a".to_string()])
        );
        assert_eq!(
            s.reviewed(&key(2)).unwrap(),
            HashSet::from(["b".to_string()])
        );
    }

    #[test]
    fn unmark_removes() {
        let s = Store::in_memory().unwrap();
        s.set_reviewed(&key(1), "a", true).unwrap();
        s.set_reviewed(&key(1), "a", false).unwrap();
        assert!(s.reviewed(&key(1)).unwrap().is_empty());
    }

    #[test]
    fn hash_survives_push_edited_change_does_not() {
        let s = Store::in_memory().unwrap();
        s.set_reviewed(&key(1), "hash-of-untouched", true).unwrap();
        s.set_reviewed(&key(1), "hash-of-edited-v1", true).unwrap();
        let after_push = s.reviewed(&key(1)).unwrap();
        assert!(after_push.contains("hash-of-untouched"));
        assert!(!after_push.contains("hash-of-edited-v2"));
    }

    #[test]
    fn comments_persist_across_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/review.db");
        {
            let s = Store::open(&path).unwrap();
            s.add_comment(&key(1), &line_comment("why?", 12)).unwrap();
            s.add_comment(&key(1), &general("overall")).unwrap();
            s.set_reviewed(&key(1), "x", true).unwrap();
        }
        let s = Store::open(&path).unwrap();
        let list = s.list_comments(&key(1)).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].comment, line_comment("why?", 12));
        assert_eq!(list[1].comment.kind, CommentKind::General);
        assert!(s.reviewed(&key(1)).unwrap().contains("x"));
        assert!(s.list_comments(&key(2)).unwrap().is_empty());
    }

    #[test]
    fn general_comment_is_single_and_editable() {
        let s = Store::in_memory().unwrap();
        s.add_comment(&key(1), &general("first")).unwrap();
        let id = s.add_comment(&key(1), &general("second")).unwrap();
        let list = s.list_comments(&key(1)).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].comment.body, "second");
        s.update_comment(id, "edited").unwrap();
        assert_eq!(s.list_comments(&key(1)).unwrap()[0].comment.body, "edited");
        s.delete_comment(id).unwrap();
        assert!(s.list_comments(&key(1)).unwrap().is_empty());
    }

    #[test]
    fn clear_comments_only_clears_that_mr() {
        let s = Store::in_memory().unwrap();
        s.add_comment(&key(1), &line_comment("a", 1)).unwrap();
        s.add_comment(&key(2), &line_comment("b", 1)).unwrap();
        s.clear_comments(&key(1)).unwrap();
        assert!(s.list_comments(&key(1)).unwrap().is_empty());
        assert_eq!(s.list_comments(&key(2)).unwrap().len(), 1);
    }

    #[test]
    fn recent_lists_latest_first_and_dedupes() {
        let s = Store::in_memory().unwrap();
        s.touch_recent(&key(1), "one", "u1").unwrap();
        s.touch_recent(&key(2), "two", "u2").unwrap();
        s.touch_recent(&key(1), "one v2", "u1").unwrap();
        let r = s.recent(10).unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!((r[0].iid, r[0].title.as_str()), (1, "one v2"));
        assert_eq!(r[1].iid, 2);
        assert_eq!(s.recent(1).unwrap().len(), 1);
    }

    #[test]
    fn migration_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("r.db");
        Store::open(&path).unwrap();
        Store::open(&path).unwrap();
    }
}
