//! SQLite storage: daily disk snapshots, growth comparison, cleanup history, and settings.

use contracts::{
    AppError, AppResult, Actor, DAY, FolderTotal, Growth, GrowthReport, HistoryEntry, HistorySink,
    OutcomeStatus, RemovalMethod, SnapshotInfo, Timestamp,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Serialize, de::DeserializeOwned};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

/// Version 1 is the first schema. Later releases add migrations above it.
const SCHEMA_VERSION: i64 = 1;

pub struct Store {
    conn: Mutex<Connection>,
}

fn db(e: rusqlite::Error) -> AppError {
    AppError::Other(format!("database error: {e}"))
}

fn to_i64(v: u64) -> AppResult<i64> {
    i64::try_from(v).map_err(|_| AppError::Invalid(format!("size {v} is too large to store")))
}

fn to_u64(v: i64) -> AppResult<u64> {
    u64::try_from(v).map_err(|_| AppError::Other(format!("stored size {v} is negative")))
}

fn limit_i64(limit: usize) -> i64 {
    i64::try_from(limit).unwrap_or(i64::MAX)
}

/// The text stored for a unit enum, such as `removed`. Same spelling as the JSON form.
fn enum_text<T: Serialize>(value: &T) -> AppResult<String> {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(s)) => Ok(s),
        _ => Err(AppError::Other("enum is not stored as text".into())),
    }
}

fn enum_from_text<T: DeserializeOwned>(text: &str) -> AppResult<T> {
    serde_json::from_value(serde_json::Value::String(text.to_owned()))
        .map_err(|e| AppError::Other(format!("stored value '{text}' is not known: {e}")))
}

/// Case-insensitive drive key, so `c:` and `C:` are the same drive.
fn drive_key(drive: &str) -> String {
    drive.to_lowercase()
}

/// Path without a trailing separator, so `C:\` and `C:` name the same folder.
fn folder_key(path: &str) -> &str {
    path.trim_end_matches('\\')
}

impl Store {
    pub fn open(path: &Path) -> AppResult<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| AppError::Other(format!("cannot create {}: {e}", dir.display())))?;
        }
        let conn = Connection::open(path).map_err(db)?;
        conn.busy_timeout(Duration::from_secs(5)).map_err(db)?;
        conn.pragma_update(None, "journal_mode", "WAL").map_err(db)?;
        conn.pragma_update(None, "synchronous", "FULL").map_err(db)?;
        Self::from_connection(conn)
    }

    pub fn in_memory() -> AppResult<Self> {
        let conn = Connection::open_in_memory().map_err(db)?;
        conn.busy_timeout(Duration::from_secs(5)).map_err(db)?;
        conn.pragma_update(None, "synchronous", "FULL").map_err(db)?;
        Self::from_connection(conn)
    }

    fn from_connection(mut conn: Connection) -> AppResult<Self> {
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(db)?;
        if version > SCHEMA_VERSION {
            return Err(AppError::Other(format!(
                "this data was saved by a newer version of space-saver (format {version}); update the app to open it"
            )));
        }
        if version < SCHEMA_VERSION {
            let tx = conn.transaction().map_err(db)?;
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS snapshots (
                    id INTEGER PRIMARY KEY,
                    drive TEXT NOT NULL,
                    drive_key TEXT NOT NULL,
                    day INTEGER NOT NULL,
                    taken_at INTEGER NOT NULL,
                    used INTEGER NOT NULL,
                    UNIQUE (drive_key, day)
                );
                CREATE TABLE IF NOT EXISTS snapshot_folders (
                    snapshot_id INTEGER NOT NULL REFERENCES snapshots(id) ON DELETE CASCADE,
                    path TEXT NOT NULL,
                    allocated INTEGER NOT NULL,
                    PRIMARY KEY (snapshot_id, path)
                );
                CREATE TABLE IF NOT EXISTS history (
                    id TEXT PRIMARY KEY,
                    at INTEGER NOT NULL,
                    path TEXT NOT NULL,
                    allocated INTEGER NOT NULL,
                    asked_by TEXT NOT NULL,
                    method TEXT NOT NULL,
                    status TEXT NOT NULL,
                    note TEXT,
                    recipe_id TEXT
                );
                CREATE INDEX IF NOT EXISTS history_status ON history (status);
                CREATE TABLE IF NOT EXISTS settings (
                    key TEXT PRIMARY KEY,
                    value TEXT NOT NULL
                );",
            )
            .map_err(db)?;
            tx.pragma_update(None, "user_version", SCHEMA_VERSION).map_err(db)?;
            tx.commit().map_err(db)?;
        }
        Ok(Self { conn: Mutex::new(conn) })
    }

    fn lock(&self) -> AppResult<MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|_| AppError::Other("storage lock was poisoned by an earlier failure".into()))
    }

    /// Stores one snapshot per drive per UTC day. Returns `None` if that day already has one.
    pub fn save_snapshot(
        &self,
        drive: &str,
        taken_at: Timestamp,
        used: u64,
        folders: &[FolderTotal],
    ) -> AppResult<Option<SnapshotInfo>> {
        let key = drive_key(drive);
        let day = taken_at.div_euclid(DAY);
        let used_i = to_i64(used)?;
        let mut conn = self.lock()?;
        let tx = conn.transaction().map_err(db)?;
        let exists: bool = tx
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM snapshots WHERE drive_key = ?1 AND day = ?2)",
                params![key, day],
                |r| r.get(0),
            )
            .map_err(db)?;
        if exists {
            return Ok(None);
        }
        tx.execute(
            "INSERT INTO snapshots (drive, drive_key, day, taken_at, used) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![drive, key, day, taken_at, used_i],
        )
        .map_err(db)?;
        let id = tx.last_insert_rowid();
        {
            let mut stmt = tx
                .prepare(
                    "INSERT OR REPLACE INTO snapshot_folders (snapshot_id, path, allocated) VALUES (?1, ?2, ?3)",
                )
                .map_err(db)?;
            for f in folders {
                stmt.execute(params![id, f.path, to_i64(f.allocated)?]).map_err(db)?;
            }
        }
        tx.commit().map_err(db)?;
        Ok(Some(SnapshotInfo { id, drive: drive.to_owned(), taken_at, used }))
    }

    /// Newest first.
    pub fn snapshots(&self, drive: &str) -> AppResult<Vec<SnapshotInfo>> {
        let conn = self.lock()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, drive, taken_at, used FROM snapshots WHERE drive_key = ?1 ORDER BY taken_at DESC, id DESC",
            )
            .map_err(db)?;
        let rows = stmt
            .query_map(params![drive_key(drive)], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?))
            })
            .map_err(db)?;
        let mut out = Vec::new();
        for row in rows {
            let (id, drive, taken_at, used) = row.map_err(db)?;
            out.push(SnapshotInfo { id, drive, taken_at, used: to_u64(used)? });
        }
        Ok(out)
    }

    /// Folder totals of one snapshot, keyed by path.
    fn folder_totals(conn: &Connection, id: i64) -> AppResult<BTreeMap<String, i64>> {
        let mut stmt = conn
            .prepare("SELECT path, allocated FROM snapshot_folders WHERE snapshot_id = ?1")
            .map_err(db)?;
        let rows = stmt
            .query_map(params![id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
            .map_err(db)?;
        let mut map = BTreeMap::new();
        for row in rows {
            let (path, allocated) = row.map_err(db)?;
            map.insert(path, allocated);
        }
        Ok(map)
    }

    fn snapshot_info(conn: &Connection, id: i64) -> AppResult<SnapshotInfo> {
        let row = conn
            .query_row(
                "SELECT drive, taken_at, used FROM snapshots WHERE id = ?1",
                params![id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)),
            )
            .optional()
            .map_err(db)?;
        match row {
            Some((drive, taken_at, used)) => Ok(SnapshotInfo { id, drive, taken_at, used: to_u64(used)? }),
            None => Err(AppError::NotFound(format!("snapshot {id}"))),
        }
    }

    /// Folders that grew between two snapshots, largest growth first. A folder is left out
    /// when one of its descendants in the list explains at least 90% of its growth.
    pub fn compare(&self, from: i64, to: i64, limit: usize) -> AppResult<GrowthReport> {
        let conn = self.lock()?;
        let from_info = Self::snapshot_info(&conn, from)?;
        let to_info = Self::snapshot_info(&conn, to)?;
        let before = Self::folder_totals(&conn, from)?;
        let after = Self::folder_totals(&conn, to)?;

        let mut all: BTreeMap<&str, (i64, i64)> = BTreeMap::new();
        for (path, &b) in &before {
            all.entry(path.as_str()).or_insert((0, 0)).0 = b;
        }
        for (path, &a) in &after {
            all.entry(path.as_str()).or_insert((0, 0)).1 = a;
        }
        let growing: Vec<(&str, i64, i64)> = all
            .into_iter()
            .filter(|(_, (b, a))| a > b)
            .map(|(p, (b, a))| (p, b, a))
            .collect();

        let delta_by_key: HashMap<&str, i128> = growing
            .iter()
            .map(|&(p, b, a)| (folder_key(p), a as i128 - b as i128))
            .collect();

        // Each growing folder that explains most of a growing ancestor makes that ancestor redundant.
        let mut hidden: HashSet<&str> = HashSet::new();
        for &(path, b, a) in &growing {
            let child = a as i128 - b as i128;
            for (i, _) in path.match_indices('\\') {
                if i == 0 || i + 1 >= path.len() {
                    continue;
                }
                let ancestor = folder_key(&path[..i]);
                if let Some(&parent) = delta_by_key.get(ancestor)
                    && child * 10 >= parent * 9 {
                        hidden.insert(ancestor);
                    }
            }
        }

        let mut rows: Vec<Growth> = growing
            .iter()
            .filter(|(p, _, _)| !hidden.contains(folder_key(p)))
            .map(|&(p, b, a)| Growth { path: p.to_owned(), before: b as u64, after: a as u64 })
            .collect();
        rows.sort_by(|x, y| y.delta().cmp(&x.delta()).then_with(|| x.path.cmp(&y.path)));
        rows.truncate(limit);
        Ok(GrowthReport { from: from_info, to: to_info, rows })
    }

    /// The newest snapshot at least `days` old (or the oldest one if none is that old), and the latest one.
    pub fn pick_since(&self, drive: &str, days: u32, now: Timestamp) -> AppResult<(SnapshotInfo, SnapshotInfo)> {
        let all = self.snapshots(drive)?;
        let (latest, older) = match all.split_first() {
            Some((latest, older)) if !older.is_empty() => (latest.clone(), older),
            _ => {
                return Err(AppError::NotFound(format!(
                    "need at least two snapshots of {drive} to compare; keep scanning and check again later"
                )));
            }
        };
        let cutoff = now - i64::from(days) * DAY;
        let start = older
            .iter()
            .find(|s| s.taken_at <= cutoff)
            .or_else(|| older.last())
            .cloned()
            .ok_or_else(|| AppError::NotFound(format!("no older snapshot of {drive}")))?;
        Ok((start, latest))
    }

    /// Newest first. Entries with the same ID are replaced.
    pub fn history(&self, limit: usize) -> AppResult<Vec<HistoryEntry>> {
        self.history_where(None, limit)
    }

    /// Cleanups that were started but never finished, newest first. Seeing one means the app stopped midway.
    pub fn unfinished(&self) -> AppResult<Vec<HistoryEntry>> {
        self.history_where(Some(enum_text(&OutcomeStatus::Started)?), usize::MAX)
    }

    fn history_where(&self, status: Option<String>, limit: usize) -> AppResult<Vec<HistoryEntry>> {
        let conn = self.lock()?;
        let sql = "SELECT id, at, path, allocated, asked_by, method, status, note, recipe_id FROM history
                   WHERE (?1 IS NULL OR status = ?1) ORDER BY at DESC, rowid DESC LIMIT ?2";
        let mut stmt = conn.prepare(sql).map_err(db)?;
        let rows = stmt
            .query_map(params![status, limit_i64(limit)], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, Option<String>>(7)?,
                    r.get::<_, Option<String>>(8)?,
                ))
            })
            .map_err(db)?;
        let mut out = Vec::new();
        for row in rows {
            let (id, at, path, allocated, asked_by, method, status, note, recipe_id) = row.map_err(db)?;
            out.push(HistoryEntry {
                id,
                at,
                path,
                allocated: to_u64(allocated)?,
                asked_by: enum_from_text::<Actor>(&asked_by)?,
                method: enum_from_text::<RemovalMethod>(&method)?,
                status: enum_from_text::<OutcomeStatus>(&status)?,
                note,
                recipe_id,
            });
        }
        Ok(out)
    }

    pub fn setting<T: DeserializeOwned>(&self, key: &str) -> AppResult<Option<T>> {
        let conn = self.lock()?;
        let text: Option<String> = conn
            .query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| r.get(0))
            .optional()
            .map_err(db)?;
        match text {
            None => Ok(None),
            Some(text) => serde_json::from_str(&text)
                .map(Some)
                .map_err(|e| AppError::Other(format!("setting '{key}' cannot be read: {e}"))),
        }
    }

    pub fn set_setting<T: Serialize>(&self, key: &str, value: &T) -> AppResult<()> {
        let text = serde_json::to_string(value)
            .map_err(|e| AppError::Other(format!("setting '{key}' cannot be saved: {e}")))?;
        let conn = self.lock()?;
        conn.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
            params![key, text],
        )
        .map_err(db)?;
        Ok(())
    }
}

impl HistorySink for Store {
    fn record(&self, entry: &HistoryEntry) -> AppResult<()> {
        let allocated = to_i64(entry.allocated)?;
        let asked_by = enum_text(&entry.asked_by)?;
        let method = enum_text(&entry.method)?;
        let status = enum_text(&entry.status)?;
        let conn = self.lock()?;
        conn.execute(
            "INSERT OR REPLACE INTO history (id, at, path, allocated, asked_by, method, status, note, recipe_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                entry.id,
                entry.at,
                entry.path,
                allocated,
                asked_by,
                method,
                status,
                entry.note,
                entry.recipe_id
            ],
        )
        .map_err(db)?;
        Ok(())
    }
}
