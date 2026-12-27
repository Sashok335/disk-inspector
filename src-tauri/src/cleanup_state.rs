use crate::{platform, store};
use rusqlite::{params, Connection};
use serde::Serialize;
use std::{path::Path, time::{SystemTime, UNIX_EPOCH}};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JournalEntry {
    id: i64,
    created_at: i64,
    path: String,
    bytes: u64,
    status: String,
    detail: Option<String>,
}

pub fn initialize(path: &Path) -> rusqlite::Result<()> {
    let db = store::connect(path)?;
    db.pragma_update(None, "journal_mode", "WAL")?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS protected_folders (
        path_key TEXT PRIMARY KEY, path TEXT NOT NULL
    );
    CREATE TABLE IF NOT EXISTS cleanup_journal (
        id INTEGER PRIMARY KEY, created_at INTEGER NOT NULL, path TEXT NOT NULL,
        bytes INTEGER NOT NULL, status TEXT NOT NULL, detail TEXT
    );")
}

fn path_key(path: &str) -> String {
    #[cfg(windows)]
    return path.replace('\\', "/").trim_end_matches('/').to_lowercase();
    #[cfg(not(windows))]
    return path.trim_end_matches('/').to_owned();
}

pub fn protected(db: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut statement = db.prepare("SELECT path FROM protected_folders ORDER BY path_key")?;
    let rows = statement.query_map([], |row| row.get(0))?;
    rows.collect()
}

pub fn set_protected(database: &Path, path: &str, enabled: bool) -> Result<Vec<String>, String> {
    let db = store::connect(database).map_err(|error| error.to_string())?;
    if enabled {
        if !Path::new(path).is_absolute() {
            return Err("Выбери папку с абсолютным путём.".into());
        }
        let canonical = std::fs::canonicalize(path).map_err(|error| format!("Не удалось открыть папку: {error}"))?;
        if !canonical.is_dir() {
            return Err("Для защиты нужно выбрать папку.".into());
        }
        let path = platform::display_path(&canonical);
        db.execute("INSERT OR IGNORE INTO protected_folders (path_key, path) VALUES (?1, ?2)", params![path_key(&path), path])
            .map_err(|error| error.to_string())?;
    } else {
        db.execute("DELETE FROM protected_folders WHERE path_key = ?1", [path_key(path)])
            .map_err(|error| error.to_string())?;
    }
    protected(&db).map_err(|error| error.to_string())
}

#[cfg(any(windows, test))]
pub fn protected_by<'a>(path: &str, folders: &'a [String]) -> Option<&'a str> {
    let candidate = path_key(path);
    folders.iter().find(|folder| {
        let root = path_key(folder);
        candidate == root || candidate.strip_prefix(&root).is_some_and(|rest| rest.starts_with('/'))
    }).map(String::as_str)
}

#[cfg(windows)]
pub fn begin(db: &Connection, path: &str, bytes: u64) -> rusqlite::Result<i64> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as i64;
    db.execute("INSERT INTO cleanup_journal (created_at, path, bytes, status) VALUES (?1, ?2, ?3, 'pending')", params![now, path, bytes])?;
    Ok(db.last_insert_rowid())
}

#[cfg(windows)]
pub fn finish(db: &Connection, id: i64, status: &str, detail: Option<&str>) -> rusqlite::Result<()> {
    db.execute("UPDATE cleanup_journal SET status = ?2, detail = ?3 WHERE id = ?1", params![id, status, detail])?;
    Ok(())
}

pub fn journal(path: &Path, before: Option<i64>) -> rusqlite::Result<Vec<JournalEntry>> {
    let db = store::connect(path)?;
    let mut statement = db.prepare("SELECT id, created_at, path, bytes, status, detail FROM cleanup_journal
        WHERE id < ?1 ORDER BY id DESC LIMIT 101")?;
    let entries = statement.query_map([before.unwrap_or(i64::MAX)], |row| Ok(JournalEntry {
        id: row.get(0)?, created_at: row.get(1)?, path: row.get(2)?,
        bytes: row.get(3)?, status: row.get(4)?, detail: row.get(5)?,
    }))?;
    entries.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protection_matches_folder_boundaries() {
        let folders = ["/games/work".to_owned()];
        assert!(protected_by("/games/work/file.txt", &folders).is_some());
        assert!(protected_by("/games/work", &folders).is_some());
        assert!(protected_by("/games/work-backup/file.txt", &folders).is_none());
    }
}
