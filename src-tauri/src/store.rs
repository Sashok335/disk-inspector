use crate::model::{CategoryTotal, Entry, FolderView, Scan};
use rusqlite::{params, Connection, OptionalExtension, Row};
use std::{path::Path, time::Duration};

pub const HISTORY_LIMIT: usize = 8;
const SCAN_COLUMNS: &str = "id, root_id, root, created_at, files, folders, bytes,
    logical_bytes, skipped, estimated_files, duration_ms";
const ENTRY_COLUMNS: &str = "id, parent_id, name, path, directory, bytes,
    logical_bytes, rule, estimated, shared";

pub fn connect(path: &Path) -> rusqlite::Result<Connection> {
    let connection = Connection::open(path)?;
    connection.busy_timeout(Duration::from_secs(3))?;
    connection.pragma_update(None, "foreign_keys", "ON")?;
    Ok(connection)
}

pub fn initialize(path: &Path) -> rusqlite::Result<()> {
    let connection = connect(path)?;
    connection.pragma_update(None, "auto_vacuum", "INCREMENTAL")?;
    connection.pragma_update(None, "journal_mode", "WAL")?;
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS scans (
            id INTEGER PRIMARY KEY,
            root_id INTEGER NOT NULL DEFAULT 0,
            root TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            files INTEGER NOT NULL DEFAULT 0,
            folders INTEGER NOT NULL DEFAULT 0,
            bytes INTEGER NOT NULL DEFAULT 0,
            logical_bytes INTEGER NOT NULL DEFAULT 0,
            skipped INTEGER NOT NULL DEFAULT 0,
            estimated_files INTEGER NOT NULL DEFAULT 0,
            duration_ms INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS entries (
            id INTEGER PRIMARY KEY,
            scan_id INTEGER NOT NULL REFERENCES scans(id) ON DELETE CASCADE,
            parent_id INTEGER,
            name TEXT NOT NULL,
            name_key TEXT NOT NULL,
            path TEXT NOT NULL,
            directory INTEGER NOT NULL,
            bytes INTEGER NOT NULL DEFAULT 0,
            logical_bytes INTEGER NOT NULL DEFAULT 0,
            rule TEXT NOT NULL,
            category TEXT NOT NULL,
            estimated INTEGER NOT NULL DEFAULT 0,
            shared INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS entry_children ON entries(scan_id, parent_id, bytes DESC);
        CREATE INDEX IF NOT EXISTS entry_categories ON entries(scan_id, category, bytes DESC);
        CREATE INDEX IF NOT EXISTS entry_paths ON entries(scan_id, path COLLATE NOCASE);
        CREATE TABLE IF NOT EXISTS totals (
            scan_id INTEGER NOT NULL REFERENCES scans(id) ON DELETE CASCADE,
            category TEXT NOT NULL,
            bytes INTEGER NOT NULL,
            PRIMARY KEY (scan_id, category)
        );",
    )
}

fn scan(row: &Row<'_>) -> rusqlite::Result<Scan> {
    Ok(Scan {
        id: row.get(0)?,
        root_id: row.get(1)?,
        root: row.get(2)?,
        created_at: row.get(3)?,
        files: row.get(4)?,
        folders: row.get(5)?,
        bytes: row.get(6)?,
        logical_bytes: row.get(7)?,
        skipped: row.get(8)?,
        estimated_files: row.get(9)?,
        duration_ms: row.get(10)?,
    })
}

fn entry(row: &Row<'_>) -> rusqlite::Result<Entry> {
    Ok(Entry {
        id: row.get(0)?,
        parent_id: row.get(1)?,
        name: row.get(2)?,
        path: row.get(3)?,
        directory: row.get(4)?,
        bytes: row.get(5)?,
        logical_bytes: row.get(6)?,
        rule: row.get(7)?,
        estimated: row.get(8)?,
        shared: row.get(9)?,
    })
}

pub fn history(path: &Path) -> rusqlite::Result<Vec<Scan>> {
    let connection = connect(path)?;
    let mut statement = connection.prepare(&format!(
        "SELECT {SCAN_COLUMNS} FROM scans ORDER BY id DESC LIMIT {HISTORY_LIMIT}"
    ))?;
    let rows = statement.query_map([], scan)?;
    rows.collect()
}

pub fn categories(path: &Path, scan_id: i64) -> rusqlite::Result<Vec<CategoryTotal>> {
    let connection = connect(path)?;
    let mut statement = connection.prepare(
        "SELECT category, bytes FROM totals WHERE scan_id = ?1 ORDER BY bytes DESC, category",
    )?;
    let rows = statement.query_map([scan_id], |row| {
        Ok(CategoryTotal {
            category: row.get(0)?,
            bytes: row.get(1)?,
        })
    })?;
    rows.collect()
}

pub fn entry_path(path: &Path, scan_id: i64, entry_id: i64) -> rusqlite::Result<String> {
    connect(path)?.query_row(
        "SELECT path FROM entries WHERE scan_id = ?1 AND id = ?2",
        params![scan_id, entry_id],
        |row| row.get(0),
    )
}

pub fn find_folder(database: &Path, scan_id: i64, location: &str) -> rusqlite::Result<Option<i64>> {
    connect(database)?.query_row(
        "SELECT id FROM entries WHERE scan_id = ?1 AND path = ?2 COLLATE NOCASE AND directory = 1",
        params![scan_id, location],
        |row| row.get(0),
    ).optional()
}

pub fn folder_view(
    path: &Path,
    scan_id: i64,
    folder_id: i64,
    search: &str,
    category: Option<&str>,
    limit: u32,
) -> rusqlite::Result<FolderView> {
    let connection = connect(path)?;
    let mut by_id = connection.prepare(&format!(
        "SELECT {ENTRY_COLUMNS} FROM entries
        WHERE scan_id = ?1 AND id = ?2 AND directory = 1"
    ))?;
    let folder = by_id.query_row(params![scan_id, folder_id], entry)?;
    let mut breadcrumbs = Vec::new();
    let mut parent_id = folder.parent_id;
    while let Some(id) = parent_id {
        let Some(parent) = by_id.query_row(params![scan_id, id], entry).optional()? else {
            break;
        };
        parent_id = parent.parent_id;
        breadcrumbs.push(parent);
    }
    breadcrumbs.reverse();

    let key = search.trim().to_lowercase();
    let global = !key.is_empty() || category.is_some();
    let clause = if global {
        "scan_id = ?1 AND (?2 IS NULL OR category = ?2) AND instr(name_key, ?3) > 0 AND parent_id IS NOT NULL"
    } else {
        "scan_id = ?1 AND parent_id = ?2"
    };
    let mut statement = connection.prepare(&format!(
        "SELECT {ENTRY_COLUMNS} FROM entries WHERE {clause} ORDER BY bytes DESC, id LIMIT ?{}",
        if global { 4 } else { 3 }
    ))?;
    let count_sql = format!("SELECT count(*) FROM entries WHERE {clause}");
    let limit = limit.clamp(1, 600);
    let (items, matching) = if global {
        let rows = statement.query_map(params![scan_id, category, key, limit], entry)?;
        let count = connection.query_row(&count_sql, params![scan_id, category, key], |row| {
            row.get(0)
        })?;
        (rows.collect::<rusqlite::Result<_>>()?, count)
    } else {
        let rows = statement.query_map(params![scan_id, folder_id, limit], entry)?;
        let count =
            connection.query_row(&count_sql, params![scan_id, folder_id], |row| row.get(0))?;
        (rows.collect::<rusqlite::Result<_>>()?, count)
    };
    Ok(FolderView {
        folder,
        breadcrumbs,
        items,
        matching,
    })
}
