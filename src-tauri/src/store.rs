use crate::model::{CategoryTotal, Comparison, Entry, EntryChange, FolderView, IndexedFolder, MapBranch, Scan, SearchHit};
use rusqlite::{params, Connection, OptionalExtension, Row, TransactionBehavior};
use std::{collections::HashSet, path::Path, sync::{atomic::{AtomicBool, Ordering}, Arc}, time::{Duration, Instant}};

pub const HISTORY_LIMIT: usize = 8;
const SCAN_COLUMNS: &str = "id, root_id, root, created_at, files, folders, bytes,
    logical_bytes, skipped, estimated_files, duration_ms, source, free_bytes, pinned";
pub(crate) const ENTRY_COLUMNS: &str = "id, parent_id, name, path, directory, bytes,
    logical_bytes, rule, estimated, shared";
pub const CLEANUP_LIMIT: usize = 1000;

pub fn connect(path: &Path) -> rusqlite::Result<Connection> {
    let connection = Connection::open(path)?;
    connection.busy_timeout(Duration::from_secs(3))?;
    connection.pragma_update(None, "foreign_keys", "ON")?;
    Ok(connection)
}

pub fn initialize(path: &Path) -> rusqlite::Result<()> {
    let mut connection = connect(path)?;
    connection.pragma_update(None, "auto_vacuum", "INCREMENTAL")?;
    connection.pragma_update(None, "journal_mode", "WAL")?;
    let schema = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    schema.execute_batch(
        "CREATE TABLE IF NOT EXISTS scans (
            id INTEGER PRIMARY KEY,
            root_id INTEGER NOT NULL DEFAULT 0,
            root TEXT NOT NULL,
            source TEXT,
            free_bytes INTEGER,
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
        CREATE TABLE IF NOT EXISTS scan_issues (
            scan_id INTEGER NOT NULL REFERENCES scans(id) ON DELETE CASCADE,
            reason TEXT NOT NULL,
            total INTEGER NOT NULL,
            PRIMARY KEY(scan_id,reason)
        );
        CREATE TABLE IF NOT EXISTS scan_issue_paths (
            scan_id INTEGER NOT NULL,
            reason TEXT NOT NULL,
            path TEXT NOT NULL,
            PRIMARY KEY(scan_id,reason,path),
            FOREIGN KEY(scan_id,reason) REFERENCES scan_issues(scan_id,reason) ON DELETE CASCADE
        );
        CREATE TABLE IF NOT EXISTS totals (
            scan_id INTEGER NOT NULL REFERENCES scans(id) ON DELETE CASCADE,
            category TEXT NOT NULL,
            bytes INTEGER NOT NULL,
            PRIMARY KEY (scan_id, category)
        );
        CREATE TABLE IF NOT EXISTS scan_sequence (singleton INTEGER PRIMARY KEY, last_id INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS scan_usn (
            scan_id INTEGER PRIMARY KEY REFERENCES scans(id) ON DELETE CASCADE,
            payload BLOB NOT NULL
        );
        CREATE TABLE IF NOT EXISTS disk_benchmarks (
            id INTEGER PRIMARY KEY,
            volume TEXT NOT NULL,
            measured_at INTEGER NOT NULL,
            bytes INTEGER NOT NULL,
            read_mb_per_second REAL NOT NULL,
            write_mb_per_second REAL NOT NULL
        );
        CREATE INDEX IF NOT EXISTS disk_benchmarks_volume ON disk_benchmarks(volume, id DESC);
        INSERT OR IGNORE INTO scan_sequence VALUES (1, 0);",
    )?;
    for (column, declaration) in [("source", "source TEXT"), ("free_bytes", "free_bytes INTEGER")] {
        let exists: bool = schema.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('scans') WHERE name = ?1)",
            [column], |row| row.get(0),
        )?;
        if !exists {
            schema.execute_batch(&format!("ALTER TABLE scans ADD COLUMN {declaration};"))?;
        }
    }
    if !schema.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('entries') WHERE name = 'modified_ms')",
        [], |row| row.get::<_, bool>(0))? {
        schema.execute_batch("ALTER TABLE entries ADD COLUMN modified_ms INTEGER;")?;
    }
    if !schema.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('scans') WHERE name = 'pinned')",
        [], |row| row.get::<_, bool>(0))? {
        schema.execute_batch("ALTER TABLE scans ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;")?;
    }
    schema.execute_batch("CREATE TABLE IF NOT EXISTS usage_samples (
        root TEXT NOT NULL, stamp INTEGER NOT NULL, bytes INTEGER NOT NULL, used INTEGER,
        PRIMARY KEY(root,stamp));")?;
    for (column, default) in [("random_io",0),("passes",1)]{
        if !schema.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('disk_benchmarks') WHERE name=?1)",[column],|row|row.get::<_,bool>(0))?{
            schema.execute_batch(&format!("ALTER TABLE disk_benchmarks ADD COLUMN {column} INTEGER NOT NULL DEFAULT {default}"))?;
        }
    }
    schema.execute_batch("CREATE TABLE IF NOT EXISTS drive_health (
        device TEXT NOT NULL, stamp INTEGER NOT NULL, status TEXT NOT NULL, temperature INTEGER, wear INTEGER,
        PRIMARY KEY(device,stamp))")?;
    schema.commit()
}

fn scan(row: &Row<'_>) -> rusqlite::Result<Scan> {
    Ok(Scan {
        id: row.get(0)?,
        root_id: row.get(1)?,
        root: row.get(2)?,
        source: row.get(11)?,
        created_at: row.get(3)?,
        files: row.get(4)?,
        folders: row.get(5)?,
        bytes: row.get(6)?,
        logical_bytes: row.get(7)?,
        skipped: row.get(8)?,
        estimated_files: row.get(9)?,
        duration_ms: row.get(10)?,
        free_bytes: row.get(12)?,
        pinned: row.get(13)?,
        reused: false,
        timings: None,
    })
}

pub(crate) fn entry(row: &Row<'_>) -> rusqlite::Result<Entry> {
    entry_at(row, 0)
}

fn entry_at(row: &Row<'_>, offset: usize) -> rusqlite::Result<Entry> {
    Ok(Entry {
        id: row.get(offset)?,
        parent_id: row.get(offset + 1)?,
        name: row.get(offset + 2)?,
        path: row.get(offset + 3)?,
        directory: row.get(offset + 4)?,
        bytes: row.get(offset + 5)?,
        logical_bytes: row.get(offset + 6)?,
        rule: row.get(offset + 7)?,
        estimated: row.get(offset + 8)?,
        shared: row.get(offset + 9)?,
    })
}

pub fn history(path: &Path) -> rusqlite::Result<Vec<Scan>> {
    let connection = connect(path)?;
    let mut statement = connection.prepare(&format!(
        "SELECT {SCAN_COLUMNS} FROM scans ORDER BY id DESC"
    ))?;
    let rows = statement.query_map([], scan)?;
    rows.collect()
}

pub fn previous_scan(db: &Connection, root: &str, source: &str) -> rusqlite::Result<Option<Scan>> {
    db.query_row(&format!("SELECT {SCAN_COLUMNS} FROM scans WHERE root = ?1
        AND coalesce(source, root) = ?2 ORDER BY id DESC LIMIT 1"), params![root, source], scan).optional()
}

pub fn next_scan_id(db: &Connection) -> rusqlite::Result<i64> {
    db.query_row("UPDATE scan_sequence SET last_id = max(last_id, (SELECT coalesce(max(id), 0) FROM scans)) + 1
        RETURNING last_id", [], |row| row.get(0))
}

pub fn clear_history(path: &Path) -> rusqlite::Result<usize> {
    let mut db = connect(path)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute("UPDATE scan_sequence SET last_id = max(last_id, (SELECT coalesce(max(id), 0) FROM scans))", [])?;
    let deleted = tx.execute("DELETE FROM scans", [])?;
    tx.execute("DELETE FROM usage_samples", [])?;
    tx.commit()?;
    let _ = db.execute_batch("PRAGMA incremental_vacuum; PRAGMA wal_checkpoint(PASSIVE);");
    Ok(deleted)
}

#[derive(Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SearchFilters {
    pub drive: String,
    pub extension: String,
    pub min_bytes: Option<i64>,
    pub max_bytes: Option<i64>,
    pub from_ms: Option<i64>,
    pub until_ms: Option<i64>,
}

pub fn stream_search(
    database: &Path,
    search: &str,
    filters: &SearchFilters,
    limit: u32,
    cancelled: Arc<AtomicBool>,
    mut send: impl FnMut(Vec<SearchHit>) -> bool,
) -> rusqlite::Result<()> {
    let search = search.trim().to_lowercase();
    let ext = filters.extension.trim().trim_start_matches('.').to_lowercase();
    let suffix = if ext.is_empty() {
        String::new()
    } else {
        format!(".{ext}")
    };
    let drive = filters.drive.trim().to_ascii_lowercase();
    if search.chars().count() < 2
        && suffix.is_empty()
        && drive.is_empty()
        && filters.min_bytes.is_none()
        && filters.max_bytes.is_none()
        && filters.from_ms.is_none()
        && filters.until_ms.is_none()
    {
        return Ok(());
    }
    let db = connect(database)?;
    let interrupt = cancelled.clone();
    db.progress_handler(1_000, Some(move || interrupt.load(Ordering::Relaxed)));
    let snapshot = db.unchecked_transaction()?;
    let scope = if cfg!(windows) {
        "lower(rtrim(coalesce(source, root), char(92) || '/'))"
    } else {
        "rtrim(coalesce(source, root), '/')"
    };
    let sources = {
        let mut query = snapshot.prepare(&format!(
            "SELECT id, root_id, files + folders FROM scans
            WHERE id IN (SELECT max(id) FROM scans GROUP BY {scope}) ORDER BY id DESC"
        ))?;
        let rows = query.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?, row.get::<_, i64>(2)?))
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    // Report entries occupy one rowid range, allowing SQLite to yield matches without a sort.
    let mut query = snapshot.prepare(&format!(
        "SELECT {ENTRY_COLUMNS} FROM entries NOT INDEXED
        WHERE id > ?1 AND id < ?2 AND scan_id = ?3 AND instr(name_key, ?4) > 0
          AND (?5 = '' OR lower(substr(path,1,length(?5))) = ?5)
          AND (?6 = '' OR (directory = 0 AND substr(name_key, -length(?6)) = ?6))
          AND (?7 IS NULL OR bytes >= ?7) AND (?8 IS NULL OR bytes <= ?8)
          AND (?9 IS NULL OR modified_ms >= ?9) AND (?10 IS NULL OR modified_ms < ?10)
        ORDER BY id"
    ))?;
    let mut seen = HashSet::new();
    let mut batch = Vec::new();
    let mut last_send = Instant::now();
    let limit = limit.clamp(1, 301) as usize;
    for (scan_id, root, entries) in sources {
        let mut rows = query.query(params![
            root,
            root.saturating_add(entries),
            scan_id,
            search,
            drive,
            suffix,
            filters.min_bytes,
            filters.max_bytes,
            filters.from_ms,
            filters.until_ms
        ])?;
        while let Some(row) = rows.next()? {
            if cancelled.load(Ordering::Relaxed) {
                return Ok(());
            }
            let entry = entry(row)?;
            let path = if cfg!(windows) {
                entry.path.to_lowercase()
            } else {
                entry.path.clone()
            };
            if !seen.insert(path) {
                continue;
            }
            batch.push(SearchHit { scan_id, entry });
            let complete = seen.len() == limit;
            if complete || seen.len() == 1 || batch.len() >= 24 || last_send.elapsed() >= Duration::from_millis(40) {
                if !send(std::mem::take(&mut batch)) || complete {
                    return Ok(());
                }
                last_send = Instant::now();
            }
        }
        if !batch.is_empty() && !send(std::mem::take(&mut batch)) {
            return Ok(());
        }
    }
    Ok(())
}

pub fn map_branches(path: &Path, scan_id: i64, folder_id: i64) -> rusqlite::Result<Vec<MapBranch>> {
    fn branch(query: &mut rusqlite::Statement<'_>, scan: i64, folder: i64, caps: &[u32]) -> rusqlite::Result<Vec<MapBranch>> {
        let Some((&limit, rest)) = caps.split_first() else { return Ok(Vec::new()); };
        let entries = query.query_map(params![scan, folder, limit], entry)?.collect::<rusqlite::Result<Vec<_>>>()?;
        entries.into_iter().map(|entry| {
            let children = if entry.directory { branch(query, scan, entry.id, rest)? } else { Vec::new() };
            Ok(MapBranch { entry, children })
        }).collect()
    }
    let db = connect(path)?;
    let mut query = db.prepare(&format!("SELECT {ENTRY_COLUMNS} FROM entries
        WHERE scan_id = ?1 AND parent_id = ?2 AND bytes > 0 ORDER BY bytes DESC, id LIMIT ?3"))?;
    branch(&mut query, scan_id, folder_id, &[14, 6, 3])
}

pub fn search_reports(database: &Path, search: &str, limit: u32) -> rusqlite::Result<Vec<SearchHit>> {
    let search = search.trim().to_lowercase();
    if search.chars().count() < 2 { return Ok(Vec::new()); }
    let db = connect(database)?;
    let scope = if cfg!(windows) { "lower(rtrim(coalesce(source, root), char(92) || '/'))" }
        else { "rtrim(coalesce(source, root), '/')" };
    let mut statement = db.prepare(&format!(
        "WITH latest AS (SELECT max(id) FROM scans GROUP BY {scope}),
        matching AS (
            SELECT {ENTRY_COLUMNS}, scan_id, row_number() OVER (PARTITION BY path ORDER BY scan_id DESC) AS version
            FROM entries WHERE scan_id IN (SELECT * FROM latest) AND parent_id IS NOT NULL
                AND instr(name_key, ?1) > 0
        )
        SELECT {ENTRY_COLUMNS}, scan_id FROM matching WHERE version = 1 ORDER BY bytes DESC, path LIMIT ?2"
    ))?;
    let rows = statement.query_map(params![search, limit.clamp(1, 300) + 1], |row| Ok(SearchHit {
        scan_id: row.get(10)?, entry: entry(row)?,
    }))?;
    rows.collect()
}

pub fn recent_scan_ids(db: &Connection) -> rusqlite::Result<Vec<i64>> {
    let mut statement = db.prepare("SELECT id FROM scans ORDER BY id DESC")?;
    let rows = statement.query_map([], |row| row.get(0))?;
    rows.collect()
}

pub fn indexed_folder(query: &mut rusqlite::Statement<'_>, scan_id: i64, path: &str) -> rusqlite::Result<Option<IndexedFolder>> {
    query.query_row(params![scan_id, path], |row| Ok(IndexedFolder {
        scan_id: row.get(0)?, folder_id: row.get(1)?, bytes: row.get(2)?, estimated: row.get(3)?,
    })).optional()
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

pub fn report_file(path: &Path, scan_id: i64, entry_id: i64) -> rusqlite::Result<Entry> {
    report_file_in(&connect(path)?, scan_id, entry_id)
}

pub fn report_file_in(db:&Connection, scan_id:i64, entry_id:i64) -> rusqlite::Result<Entry> {
    db.prepare_cached(&format!("SELECT {ENTRY_COLUMNS} FROM entries WHERE scan_id = ?1 AND id = ?2
            AND directory = 0 AND rule NOT IN ('windows', 'system-file', 'recycle', 'cloud')"))?
        .query_row(params![scan_id, entry_id],entry)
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
    let (items, matching): (Vec<Entry>, usize) = if global {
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
    let mut largest_folders = Vec::new();
    if !global {
        largest_folders.extend(items.iter().filter(|item| item.directory && item.bytes > 0).take(3).cloned());
        if largest_folders.len() < 3 && items.len() < matching {
            let mut statement = connection.prepare(&format!(
                "SELECT {ENTRY_COLUMNS} FROM entries WHERE scan_id = ?1 AND parent_id = ?2
                AND directory = 1 AND bytes > 0 ORDER BY bytes DESC, id LIMIT 3"
            ))?;
            let folders = statement.query_map(params![scan_id, folder_id], entry)?;
            largest_folders = folders.collect::<rusqlite::Result<_>>()?;
        }
    }
    Ok(FolderView {
        folder,
        breadcrumbs,
        largest_folders,
        items,
        matching,
    })
}

pub fn compare(
    database: &Path,
    before_id: i64,
    after_id: i64,
    folder_path: Option<&str>,
    limit: u32,
) -> Result<Comparison, String> {
    let mut connection = connect(database).map_err(|error| error.to_string())?;
    let snapshot = connection.transaction().map_err(|error| error.to_string())?;
    let load_scan = |id| {
        snapshot.query_row(
            &format!("SELECT {SCAN_COLUMNS} FROM scans WHERE id = ?1"),
            [id],
            scan,
        ).map_err(|error| match error {
            rusqlite::Error::QueryReturnedNoRows => "Этот отчёт уже отсутствует в истории.".into(),
            _ => error.to_string(),
        })
    };
    let before = load_scan(before_id)?;
    let after = load_scan(after_id)?;
    if before.id >= after.id || before.root != after.root {
        return Err("Выбери два сканирования одной и той же папки или диска.".into());
    }

    let folder_id = |report: &Scan| -> rusqlite::Result<Option<i64>> {
        let Some(path) = folder_path else { return Ok(Some(report.root_id)); };
        snapshot.query_row(
            "SELECT id FROM entries WHERE scan_id = ?1 AND path = ?2 COLLATE NOCASE
                AND path = ?2 COLLATE BINARY AND directory = 1",
            params![report.id, path], |row| row.get(0),
        ).optional()
    };
    let limit = limit.clamp(1, 600) as usize;
    let changes = (|| -> rusqlite::Result<Vec<EntryChange>> {
        let mut query = snapshot.prepare(&format!(
            "WITH old AS MATERIALIZED (SELECT {ENTRY_COLUMNS} FROM entries WHERE scan_id = ?1 AND parent_id = ?2),
                  new AS MATERIALIZED (SELECT {ENTRY_COLUMNS} FROM entries WHERE scan_id = ?3 AND parent_id = ?4)
             SELECT old.*, new.*, abs(coalesce(new.bytes, 0) - old.bytes) AS delta, old.name AS sort_name
             FROM old LEFT JOIN new ON old.name = new.name AND old.directory = new.directory
             WHERE new.id IS NULL OR old.bytes != new.bytes
             UNION ALL
             SELECT old.*, new.*, new.bytes, new.name
             FROM new LEFT JOIN old ON old.name = new.name AND old.directory = new.directory
             WHERE old.id IS NULL
             ORDER BY delta DESC, sort_name
             LIMIT ?5"
        ))?;
        let rows = query.query_map(
            params![before.id, folder_id(&before)?, after.id, folder_id(&after)?, limit + 1],
            |row| {
                Ok(EntryChange {
                    before: row.get::<_, Option<i64>>(0)?.map(|_| entry_at(row, 0)).transpose()?,
                    after: row.get::<_, Option<i64>>(10)?.map(|_| entry_at(row, 10)).transpose()?,
                })
            },
        )?;
        rows.collect()
    })().map_err(|error| error.to_string())?;
    let has_more = changes.len() > limit;
    Ok(Comparison { changes: changes.into_iter().take(limit).collect(), has_more })
}

pub fn cleanup_files(database: &Path, scan_id: i64, entry_id: i64) -> Result<Vec<Entry>, String> {
    let connection = connect(database).map_err(|error| error.to_string())?;
    let files = cleanup_files_in(&connection, scan_id, entry_id)?;
    if files.is_empty() {
        return Err("В этом объекте нет доступных для очистки файлов из отчёта.".into());
    }
    Ok(files)
}

pub fn cleanup_files_in(connection:&Connection, scan_id:i64, entry_id:i64) -> Result<Vec<Entry>,String> {
    let mut query = connection.prepare_cached(&format!(
        "WITH RECURSIVE tree(id, directory) AS (
            SELECT id, directory FROM entries WHERE scan_id = ?1 AND id = ?2 AND parent_id IS NOT NULL
                AND rule NOT IN ('windows', 'system-file', 'recycle', 'cloud')
            UNION ALL
            SELECT e.id, e.directory FROM tree JOIN entries e ON e.parent_id = tree.id
                WHERE e.scan_id = ?1 AND tree.directory = 1
                AND e.rule NOT IN ('windows', 'system-file', 'recycle', 'cloud')
        )
        SELECT {ENTRY_COLUMNS} FROM entries WHERE id IN (SELECT id FROM tree WHERE directory = 0 LIMIT ?3)"
    )).map_err(|error| error.to_string())?;
    let rows = query.query_map(params![scan_id, entry_id, CLEANUP_LIMIT + 1], entry)
        .map_err(|error| error.to_string())?;
    let files: Vec<_> = rows.collect::<rusqlite::Result<_>>().map_err(|error| error.to_string())?;
    if files.len() > CLEANUP_LIMIT {
        return Err(format!("В папке больше {CLEANUP_LIMIT} подходящих файлов. Выбери вложенную папку или отдельные файлы."));
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_largest_folders_beyond_the_first_page_of_entries() {
        let directory = std::env::temp_dir().join(format!("disk-inspector-largest-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let db = directory.join("index.sqlite3");
        initialize(&db).unwrap();
        let connection = connect(&db).unwrap();
        connection.execute_batch(
            "INSERT INTO scans (id, root_id, root, created_at) VALUES (1, 1, '/', 0);
             INSERT INTO entries (id, scan_id, parent_id, name, name_key, path, directory, bytes, rule, category)
             VALUES (1, 1, NULL, '/', '/', '/', 1, 25, 'other', 'other'),
                    (2, 1, 1, 'large.bin', 'large.bin', '/large.bin', 0, 15, 'other', 'other'),
                    (3, 1, 1, 'data', 'data', '/data', 1, 8, 'other', 'other'),
                    (4, 1, 1, 'samples', 'samples', '/samples', 1, 2, 'other', 'other'),
                    (5, 1, 1, 'empty', 'empty', '/empty', 1, 0, 'other', 'other');"
        ).unwrap();
        drop(connection);

        let view = folder_view(&db, 1, 1, "", None, 1).unwrap();
        assert_eq!(view.items[0].name, "large.bin");
        let names: Vec<_> = view.largest_folders.iter().map(|item| item.name.as_str()).collect();
        assert_eq!(names, ["data", "samples"]);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn existing_history_survives_the_source_column_migration() {
        let directory = std::env::temp_dir().join(format!("disk-inspector-migrate-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let db = directory.join("index.sqlite3");
        initialize(&db).unwrap();
        let connection = connect(&db).unwrap();
        connection.execute_batch("ALTER TABLE scans DROP COLUMN source;").unwrap();
        connection.execute("INSERT INTO scans (id, root_id, root, created_at, bytes) VALUES (9, 17, ?1, 123, 4096)",
            [r"C:\UserData"]).unwrap();
        drop(connection);

        initialize(&db).unwrap();
        initialize(&db).unwrap();
        let reports = history(&db).unwrap();
        assert_eq!(reports.len(), 1);
        assert_eq!((reports[0].id, reports[0].root_id, reports[0].bytes), (9, 17, 4096));
        assert_eq!(reports[0].root, r"C:\UserData");
        assert!(reports[0].source.is_none());
        std::fs::remove_dir_all(directory).unwrap();
    }
}
