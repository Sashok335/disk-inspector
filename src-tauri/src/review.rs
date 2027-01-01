use crate::{
    apps, cleanup_state,
    model::Entry,
    platform,
    store::{self, ENTRY_COLUMNS},
};
use rusqlite::params;
use serde::Serialize;
use std::{
    collections::HashMap,
    fs::{self, File},
    io::Read,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Instant, SystemTime, UNIX_EPOCH},
};

fn error(e: rusqlite::Error) -> String {
    e.to_string()
}

#[derive(Default, Serialize)]
pub struct Candidates {
    count: usize,
    bytes: u64,
    files: Vec<Entry>,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    cache: Candidates,
    temporary: Candidates,
    installers: Candidates,
    system: u64,
    leftovers: Vec<(String, Entry)>,
    catalog_incomplete: bool,
    dates_missing: bool,
}

pub(crate) fn excluded(path: &str) -> bool {
    path.split(['\\', '/']).any(|s| {
        [
            "windows",
            "$recycle.bin",
            "system volume information",
            "program files",
            "program files (x86)",
            "programdata",
            "windowsapps",
            ".trash",
        ]
        .iter()
        .any(|name| s.eq_ignore_ascii_case(name))
    })
}

pub fn recommendations(
    database: &Path,
    cleanup: &Path,
    scan: i64,
    catalog: apps::Catalog,
) -> Result<Review, String> {
    let rules =
        cleanup_state::effective(&store::connect(cleanup).map_err(error)?).map_err(error)?;
    let db = store::connect(database).map_err(error)?;
    let snapshot = db.unchecked_transaction().map_err(error)?;
    let mut result = Review::default();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64;
    let cutoff = now - 30 * 86_400_000;
    result.system = snapshot
        .query_row(
            "SELECT coalesce((SELECT bytes FROM totals WHERE scan_id=?1 AND category='system'),0)
        FROM scans WHERE id=?1",
            [scan],
            |row| row.get(0),
        )
        .map_err(error)?;
    let mut statement = snapshot
        .prepare(&format!(
            "SELECT {ENTRY_COLUMNS}, modified_ms FROM entries
        WHERE scan_id=?1 AND category IN ('installers','cache') AND rule IN ('cache','installer')
        AND directory=0 AND shared=0 AND bytes>0 ORDER BY bytes DESC,id"
        ))
        .map_err(error)?;
    let mut rows = statement.query([scan]).map_err(error)?;
    while let Some(row) = rows.next().map_err(error)? {
        let item = store::entry(row).map_err(error)?;
        if excluded(&item.path) || cleanup_state::protected_by(&item.path, &rules).is_some() {
            continue;
        }
        let group = if item.rule == "installer" {
            let Some(modified) = row.get::<_, Option<i64>>(10).map_err(error)? else {
                result.dates_missing = true;
                continue;
            };
            if modified > cutoff
                || !item.name.to_lowercase().ends_with(".exe")
                    && !matches!(
                        item.name
                            .rsplit('.')
                            .next()
                            .unwrap_or("")
                            .to_ascii_lowercase()
                            .as_str(),
                        "msi" | "msix" | "msixbundle" | "appx"
                    )
            {
                continue;
            }
            &mut result.installers
        } else if item
            .path
            .split(['\\', '/'])
            .any(|s| s.eq_ignore_ascii_case("temp") || s.eq_ignore_ascii_case("tmp"))
        {
            &mut result.temporary
        } else {
            &mut result.cache
        };
        group.count += 1;
        group.bytes += item.bytes;
        if group.files.len() < store::CLEANUP_LIMIT {
            group.files.push(item);
        }
    }
    result.catalog_incomplete = catalog.apps.is_empty() || catalog.warning.is_some();
    if !result.catalog_incomplete {
        for (name, path) in apps::unclaimed_profiles(&catalog) {
            if let Some(id) = store::find_folder(database, scan, &path).map_err(error)? {
                let item = snapshot
                    .query_row(
                        &format!("SELECT {ENTRY_COLUMNS} FROM entries WHERE id=?1 AND scan_id=?2"),
                        params![id, scan],
                        store::entry,
                    )
                    .map_err(error)?;
                if item.bytes > 0 && cleanup_state::protected_by(&item.path, &rules).is_none() {
                    result.leftovers.push((name, item));
                }
            }
        }
        result
            .leftovers
            .sort_by_key(|(_, item)| std::cmp::Reverse(item.bytes));
    }
    Ok(result)
}

// Open only a regular local file matching the report. On Windows deny writes and
// replacement while reading. Skip aliases so they cannot count as independent copies.
pub(crate) fn open_local(entry: &Entry) -> Option<File> {
    let path = Path::new(&entry.path);
    if entry.directory || entry.shared || excluded(&entry.path) || !path.is_absolute() {
        return None;
    }
    #[cfg(windows)]
    if !crate::cleanup::local_fixed(&entry.path) {
        return None;
    }
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || platform::offline(&meta) || meta.len() != entry.logical_bytes {
        return None;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return None;
        }
    }
    if platform::display_path(&fs::canonicalize(path).ok()?) != entry.path {
        return None;
    }
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
        };
        options
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path).ok()?;
    let actual = file.metadata().ok()?;
    if !actual.is_file() || actual.len() != entry.logical_bytes || platform::offline(&actual) {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if actual.nlink() != 1 {
            return None;
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT,
        };
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
            || info.nNumberOfLinks != 1
            || info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        {
            return None;
        }
    }
    Some(file)
}

pub(crate) fn digest(item: &Entry, cancelled: &AtomicBool, buffer: &mut [u8]) -> Option<(blake3::Hash, File)> {
    let mut file = open_local(item)?;
    let mut hasher = blake3::Hasher::new();
    let mut total = 0;
    while !cancelled.load(Ordering::Relaxed) {
        let n = file.read(buffer).ok()?;
        if n == 0 {
            return (total == item.logical_bytes).then(|| (hasher.finalize(), file));
        }
        total += n as u64;
        if total > item.logical_bytes {
            return None;
        }
        hasher.update(&buffer[..n]);
    }
    None
}

#[derive(Serialize)]
pub struct Group {
    hash: String,
    files: Vec<Entry>,
}

#[derive(Serialize, Default)]
pub struct Matches {
    groups: Vec<Group>,
    checked: usize,
    skipped: usize,
    truncated: bool,
}

pub fn duplicates(
    database: &Path,
    scan: i64,
    scope: Option<i64>,
    minimum: u64,
    cancelled: Arc<AtomicBool>,
    mut progress: impl FnMut(usize) -> bool,
) -> Result<Matches, String> {
    let db = store::connect(database).map_err(error)?;
    let interrupt = cancelled.clone();
    db.progress_handler(2000, Some(move || interrupt.load(Ordering::Relaxed)));
    let snapshot = db.unchecked_transaction().map_err(error)?;
    let target = scope
        .map(|id| {
            snapshot.query_row(
                &format!("SELECT {ENTRY_COLUMNS} FROM entries WHERE scan_id=?1 AND id=?2"),
                params![scan, id],
                store::entry,
            )
        })
        .transpose()
        .map_err(error)?;
    let prefix = target
        .as_ref()
        .filter(|e| e.directory)
        .map(|e| {
            format!(
                "{}{}",
                e.path.trim_end_matches(['\\', '/']),
                std::path::MAIN_SEPARATOR
            )
        })
        .unwrap_or_default();
    let mut buffer = vec![0; 256 * 1024];
    let needle = if let Some(file) = target.as_ref().filter(|e| !e.directory) {
        Some((
            file.logical_bytes,
            digest(file, &cancelled, &mut buffer)
                .ok_or("Не удалось прочитать исходный файл. Проверь доступ и обнови отчёт.")?
                .0,
        ))
    } else {
        None
    };
    // SQLite orders only IDs and sizes. Release per-size hash tables as we advance.
    let mut query=snapshot.prepare(&format!("WITH sizes AS MATERIALIZED
        (SELECT id,logical_bytes FROM entries NOT INDEXED WHERE scan_id=?1 AND directory=0 AND shared=0
        AND logical_bytes>=?2 AND (?3 IS NULL OR logical_bytes=?3)
        AND rule NOT IN ('windows','system-file','recycle','cloud')
        AND (?4='' OR substr(path,1,length(?4))=?4)),
        repeated AS (SELECT logical_bytes FROM sizes GROUP BY logical_bytes HAVING count(*)>1)
        SELECT {ENTRY_COLUMNS} FROM entries WHERE id IN (SELECT id FROM sizes JOIN repeated USING(logical_bytes))
        ORDER BY logical_bytes DESC,id")).map_err(error)?;
    let mut rows = query
        .query(params![
            scan,
            minimum.max(1),
            needle.map(|pair| pair.0),
            prefix
        ])
        .map_err(error)?;
    let mut result = Matches::default();
    let mut previous = 0;
    let mut seen: HashMap<blake3::Hash, (i64, Option<usize>)> = HashMap::new();
    let mut get_first = snapshot
        .prepare(&format!(
            "SELECT {ENTRY_COLUMNS} FROM entries WHERE id=?1 AND scan_id=?2"
        ))
        .map_err(error)?;
    let mut returned = 0;
    let mut tick = Instant::now();
    while let Some(row) = rows.next().map_err(error)? {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let item = store::entry(row).map_err(error)?;
        if previous != item.logical_bytes {
            seen.clear();
            previous = item.logical_bytes;
        }
        if tick.elapsed().as_millis() >= 120 {
            if !progress(result.checked + result.skipped) {
                cancelled.store(true, Ordering::Relaxed);
                break;
            }
            tick = Instant::now();
        }
        let Some((hash, _)) = digest(&item, &cancelled, &mut buffer) else {
            result.skipped += 1;
            continue;
        };
        result.checked += 1;
        if needle.is_some_and(|(_, h)| h != hash) {
            continue;
        }
        if let Some((first, index)) = seen.get_mut(&hash) {
            let position = match *index {
                Some(index) => index,
                None => {
                    let original = get_first
                        .query_row(params![*first, scan], store::entry)
                        .map_err(error)?;
                    let pos = result.groups.len();
                    *index = Some(pos);
                    result.groups.push(Group {
                        hash: hash.to_hex().to_string(),
                        files: vec![original],
                    });
                    returned += 1;
                    pos
                }
            };
            result.groups[position].files.push(item);
            returned += 1;
            if returned >= 2000 {
                result.truncated = true;
                break;
            }
        } else {
            seen.insert(hash, (item.id, None));
        }
    }
    result
        .groups
        .sort_by_key(|g| std::cmp::Reverse(g.files.iter().skip(1).map(|e| e.bytes).sum::<u64>()));
    Ok(result)
}

#[cfg(any(windows, test))]
pub struct Guard {
    pub keeper: Entry,
    pub candidate: Entry,
    pub hash: String,
}

#[cfg(any(windows, test))]
impl Guard {
    pub fn verify(&self) -> Result<File, String> {
        let mut buffer = vec![0; 256 * 1024];
        let flag = AtomicBool::new(false);
        let failure = "Копия изменилась или недоступна. Повтори поиск дубликатов.";
        let (expected, handle) = digest(&self.keeper, &flag, &mut buffer).ok_or(failure)?;
        if self.keeper.path.eq_ignore_ascii_case(&self.candidate.path)
            || expected.to_hex().as_str() != self.hash
            || digest(&self.candidate, &flag, &mut buffer).is_none_or(|(hash, _)| hash != expected)
        {
            return Err(failure.into());
        }
        Ok(handle)
    }
}

pub fn preview(database: &Path, scan: i64, id: i64) -> Result<Vec<u8>, String> {
    let file = store::report_file(database, scan, id).map_err(error)?;
    const MAX: u64 = 12 * 1024 * 1024;
    if file.logical_bytes > MAX {
        return Err("Предпросмотр доступен до 12 МиБ.".into());
    }
    let mut bytes = Vec::new();
    open_local(&file)
        .ok_or("Изображение недоступно.")?
        .take(MAX + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 == file.logical_bytes
        && (bytes.starts_with(b"\x89PNG\r\n\x1a\n")
            || bytes.starts_with(b"\xff\xd8\xff")
            || bytes.starts_with(b"GIF8")
            || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP")))
    {
        Ok(bytes)
    } else {
        Err("Этот формат изображения не поддерживается.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{scan, store::SearchFilters};
    #[test]
    fn guarded_duplicates_and_filtered_cleanup() {
        let base = std::env::temp_dir().join(format!("di-review-{}", std::process::id()));
        let root = base.join("files");
        let db = base.join("index.sqlite3");
        let cleanup = base.join("cleanup.sqlite3");
        let temp = root.join("tmp");
        fs::create_dir_all(&temp).unwrap();
        let data = [42; 8192];
        fs::write(root.join("a.bin"), data).unwrap();
        fs::write(root.join("same-size.bin"), [23; 8192]).unwrap();
        fs::write(temp.join("other.txt"), data).unwrap();
        fs::write(root.join("setup.exe"), [7; 4096]).unwrap();
        fs::write(root.join("hard.bin"), data).unwrap();
        fs::hard_link(root.join("hard.bin"), root.join("link.bin")).unwrap();
        store::initialize(&db).unwrap();
        cleanup_state::initialize(&cleanup).unwrap();
        let run = || {
            scan::run(&db, &root, &crate::scan::Control::new(false), false, |_| {})
                .unwrap()
                .unwrap()
        };
        let report = run();
        assert!(run().reused);
        let id = report.id;
        let dupe = |scope| duplicates(&db, id, scope, 1, Arc::default(), |_| true).unwrap();
        let result = dupe(None);
        assert_eq!(result.groups.len(), 1);
        let group = &result.groups[0];
        assert_eq!(group.files.len(), 2);
        let candidate = group
            .files
            .iter()
            .find(|f| f.name == "a.bin")
            .unwrap()
            .clone();
        let keeper = group
            .files
            .iter()
            .find(|f| f.name == "other.txt")
            .unwrap()
            .clone();
        assert_eq!(dupe(Some(candidate.id)).groups.len(), 1);
        assert!(dupe(keeper.parent_id).groups.is_empty());
        let search = |f: SearchFilters| {
            let mut rows = Vec::new();
            store::stream_search(&db, "", &f, 301, Arc::default(), |hits| {
                rows.extend(hits);
                true
            })
            .unwrap();
            rows
        };
        let filtered = search(SearchFilters {
            extension: ".TXT".into(),
            min_bytes: Some(1024),
            from_ms: Some(1),
            ..Default::default()
        });
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].entry.name, "other.txt");
        assert!(search(SearchFilters {
            until_ms: Some(1),
            ..Default::default()
        })
        .is_empty());
        assert!(search(SearchFilters {
            drive: "Z-not-a-drive".into(),
            ..Default::default()
        })
        .is_empty());
        let review = || recommendations(&db, &cleanup, id, Default::default()).unwrap();
        assert_eq!(review().temporary.count, 1);
        assert_eq!(review().installers.count, 0);
        store::connect(&db)
            .unwrap()
            .execute(
                "UPDATE entries SET modified_ms=1 WHERE name='setup.exe'",
                [],
            )
            .unwrap();
        assert_eq!(review().installers.count, 1);
        cleanup_state::set_protected(&cleanup, temp.to_str().unwrap(), true).unwrap();
        assert_eq!(review().temporary.count, 0);
        #[cfg(windows)]
        {
            use crate::cleanup::{Cleanup, Selection};
            let queue = Cleanup::new(cleanup.clone());
            assert!(queue
                .stage_selection(
                    &db,
                    id,
                    vec![
                        Selection {
                            id: candidate.id,
                            keep: Some(keeper.id),
                            hash: Some(group.hash.clone())
                        },
                        Selection {
                            id: keeper.id,
                            keep: None,
                            hash: None
                        }
                    ]
                )
                .is_err());
            let staged = queue
                .stage_selection(
                    &db,
                    id,
                    vec![Selection {
                        id: candidate.id,
                        keep: Some(keeper.id),
                        hash: Some(group.hash.clone()),
                    }],
                )
                .unwrap();
            assert_eq!(staged.files.len(), 1);
            cleanup_state::set_protected(&cleanup, temp.to_str().unwrap(), false).unwrap();
            assert_eq!(queue.stage(id, vec![keeper.clone()]).unwrap().skipped, 1);
            assert!(queue.prepare(&keeper).is_err());
        }
        let guard = Guard {
            candidate,
            keeper,
            hash: group.hash.clone(),
        };
        assert!(guard.verify().is_ok());
        fs::write(&guard.keeper.path, [9; 8192]).unwrap();
        assert!(guard.verify().is_err());
        fs::remove_file(&guard.keeper.path).unwrap();
        assert!(guard.verify().is_err());
        fs::remove_dir_all(base).unwrap();
    }
}

#[cfg(all(test, windows))]
#[test]
#[ignore = "moves one temporary duplicate to Windows Recycle Bin"]
fn recycle_only_verified_duplicate() {
    use crate::{
        cleanup::{Cleanup, Selection},
        scan,
    };
    let base = std::path::PathBuf::from(std::env::var_os("DISK_INSPECTOR_LOCK_TEST_ROOT").unwrap());
    let root = base.join("copy-fixture");
    fs::create_dir(&root).unwrap();
    let db = base.join("duplicate.sqlite3");
    let rules = base.join("rules.sqlite3");
    store::initialize(&db).unwrap();
    cleanup_state::initialize(&rules).unwrap();
    let keep = root.join("keep.bin");
    let copy = root.join("DiskInspector-QA-copy.bin");
    fs::write(&keep, [1; 8192]).unwrap();
    fs::copy(&keep, &copy).unwrap();
    let report = scan::run(&db, &root, &crate::scan::Control::new(false), false, |_| {})
        .unwrap()
        .unwrap();
    let result = duplicates(&db, report.id, None, 1, Arc::default(), |_| true).unwrap();
    let group = &result.groups[0];
    let item = |name: &str| group.files.iter().find(|f| f.name == name).unwrap();
    let queue = Cleanup::new(rules);
    let staged = queue
        .stage_selection(
            &db,
            report.id,
            vec![Selection {
                id: item("DiskInspector-QA-copy.bin").id,
                keep: Some(item("keep.bin").id),
                hash: Some(group.hash.clone()),
            }],
        )
        .unwrap();
    let recycle = || {
        queue
            .recycle_queue(vec![staged.files[0].token.clone()], |_| {})
            .unwrap()
    };
    fs::write(&keep, [2; 8192]).unwrap();
    recycle();
    assert!(copy.exists());
    fs::write(&keep, [1; 8192]).unwrap();
    recycle();
    assert!(!copy.exists());
    assert_eq!(fs::read(&keep).unwrap(), [1; 8192]);
}
