//! Local report analysis. The UI supplies a report ID, never a path to inspect.
use crate::{apps, cleanup_state, model::Entry, platform, review, store};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::Write,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{SystemTime, UNIX_EPOCH},
};

const DAY: i64 = 86_400_000;
fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Growth {
    pub(crate) name: String,
    before: u64,
    after: u64,
    entry: Entry,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OldFile {
    entry: Entry,
    last_seen: i64,
}
#[derive(Serialize)]
pub struct Upgrade {
    entry: Entry,
    newer: Entry,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Analysis {
    growth: Vec<Growth>,
    previous: Option<i64>,
    inactive: Vec<OldFile>,
    installers: Vec<Upgrade>,
    limited: bool,
    review: review::Review,
}

pub(crate) fn growth(
    db: &Connection,
    scan: i64,
    catalog: &apps::Catalog,
) -> rusqlite::Result<(Vec<Growth>, Option<i64>)> {
    let previous: Option<i64> = db
        .query_row(
            "SELECT id FROM scans WHERE id<?1 AND root=(SELECT root FROM scans WHERE id=?1)
        ORDER BY id DESC LIMIT 1",
            [scan],
            |row| row.get(0),
        )
        .optional()?;
    let Some(prior) = previous else {
        return Ok((vec![], None));
    };
    let mut lookup = db.prepare(&format!(
        "SELECT {} FROM entries WHERE scan_id=?1 AND directory=1 AND path=?2 COLLATE NOCASE",
        store::ENTRY_COLUMNS
    ))?;
    // Split each location from its closest indexed ancestor before aggregating
    // by owner. Nested installations and shared directories must count once.
    let mut roots = HashMap::new();
    for app in &catalog.apps {
        for location in &app.locations {
            let path = &location.path;
            let mut at = |id: i64| lookup.query_row(params![id, path], store::entry).optional();
            let (before, after) = (at(prior)?, at(scan)?);
            let Some(entry) = after.as_ref().or(before.as_ref()) else {
                continue;
            };
            let key = Path::new(&entry.path).to_owned();
            let owner = (!location.shared).then_some(app);
            roots
                .entry(key)
                .and_modify(
                    |(claim, _, _): &mut (
                        Option<&apps::InstalledApp>,
                        Option<Entry>,
                        Option<Entry>,
                    )| {
                        if location.shared || claim.is_some_and(|other| other.id != app.id) {
                            *claim = None;
                        }
                    },
                )
                .or_insert((owner, before, after));
        }
    }
    let mut nested = HashMap::new();
    for (path, (_, before, after)) in &roots {
        if let Some(parent) = path.ancestors().skip(1).find(|p| roots.contains_key(*p)) {
            let (a, b) = nested.entry(parent).or_insert((0u64, 0u64));
            *a += before.as_ref().map_or(0, |e| e.bytes);
            *b += after.as_ref().map_or(0, |e| e.bytes);
        }
    }
    let mut owners = HashMap::new();
    for (path, (owner, before, after)) in &roots {
        let (Some(app), Some(a), Some(b)) = (owner, before, after) else {
            continue;
        };
        let (sub_a, sub_b) = nested.get(path.as_path()).copied().unwrap_or_default();
        let item = owners.entry(&app.id).or_insert_with(|| Growth {
            name: app.name.clone(),
            before: 0,
            after: 0,
            entry: b.clone(),
        });
        item.before += a.bytes.saturating_sub(sub_a);
        item.after += b.bytes.saturating_sub(sub_b);
        if item.entry.bytes < b.bytes {
            item.entry = b.clone();
        }
    }
    let mut totals: Vec<_> = owners
        .into_values()
        .filter(|v| v.after > v.before)
        .collect();
    totals.sort_by_key(|g| std::cmp::Reverse(g.after - g.before));
    Ok((totals, previous))
}

// Compare only dotted numeric versions with the same product, platform,
// distribution channel, extension and parent. "10.0" must outrank "9.12".
fn version(name: &str) -> Option<(String, Vec<u32>)> {
    let lower = name.to_lowercase();
    let (stem, ext) = lower.rsplit_once('.')?;
    if !matches!(
        ext,
        "msi" | "msix" | "exe" | "msixbundle" | "appx" | "pkg" | "dmg"
    ) {
        return None;
    }
    let mut start = None;
    for (i, c) in stem.char_indices().chain([(stem.len(), ' ')]) {
        if c.is_ascii_digit() {
            start.get_or_insert(i);
            continue;
        }
        if c == '.' && start.is_some() {
            continue;
        }
        if let Some(pos) = start.take() {
            let v = &stem[pos..i];
            if !v.contains('.') || !stem[..pos].chars().any(|c| c.is_alphabetic()) {
                continue;
            }
            let mut nums = v
                .split('.')
                .map(|s| s.parse::<u32>().ok())
                .collect::<Option<Vec<_>>>()?;
            if nums.len() > 4 {
                return None;
            }
            nums.resize(4, 0);
            return Some((format!("{}#{}.{ext}", &stem[..pos], &stem[i..]), nums));
        }
    }
    None
}

fn allowed(e: &Entry, protected: &[String]) -> bool {
    !e.shared
        && !e.estimated
        && !review::excluded(&e.path)
        && !matches!(
            e.rule.as_str(),
            "cloud" | "windows" | "recycle" | "system-file" | "program-files"
        )
        && cleanup_state::protected_by(&e.path, protected).is_none()
}

fn protection(cleanup: &Path) -> Result<Vec<String>, String> {
    cleanup_state::effective(&store::connect(cleanup).map_err(err)?).map_err(err)
}

pub fn analyze(
    database: &Path,
    cleanup: &Path,
    scan: i64,
    catalog: apps::Catalog,
    days: i64,
) -> Result<Analysis, String> {
    if ![90, 180, 365].contains(&days) {
        return Err("Выбери срок из списка.".into());
    }
    let protected = protection(cleanup)?;
    let db = store::connect(database).map_err(err)?;
    let tx = db.unchecked_transaction().map_err(err)?;
    let (growth, previous) = growth(&tx, scan, &catalog).map_err(err)?;
    let mut versions = HashMap::<_, Vec<_>>::new();
    let mut limited = false;
    let mut q=tx.prepare(&format!("SELECT {} FROM entries NOT INDEXED WHERE scan_id=?1
        AND id>(SELECT root_id FROM scans WHERE id=?1) AND id<(SELECT root_id+files+folders FROM scans WHERE id=?1)
        AND directory=0 AND shared=0 AND bytes>0 AND (rule='installer' OR (name_key GLOB '*.exe'
        AND (lower(path) LIKE '%\\downloads\\%' OR lower(path) LIKE '%/downloads/%'))) LIMIT 10001", store::ENTRY_COLUMNS)).map_err(err)?;
    for (i, item) in q.query_map([scan], store::entry).map_err(err)?.enumerate() {
        if i == 10000 {
            limited = true;
            break;
        }
        let entry = item.map_err(err)?;
        if !allowed(&entry, &protected) {
            continue;
        }
        if let Some((product, number)) = version(&entry.name) {
            versions
                .entry((entry.parent_id, product))
                .or_default()
                .push((number, entry));
        }
    }
    let mut installers = Vec::new();
    for mut group in versions.into_values() {
        group.sort_by(|a, b| a.0.cmp(&b.0));
        if let Some((latest, newer)) = group.pop() {
            for (number, entry) in group {
                if number < latest {
                    installers.push(Upgrade {
                        entry,
                        newer: newer.clone(),
                    });
                }
            }
        }
    }
    installers.sort_by_key(|u| std::cmp::Reverse(u.entry.bytes));
    limited |= installers.len() > 200;
    installers.truncate(200);
    let cutoff = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
        - days * DAY;
    let mut q=tx.prepare(&format!("SELECT {},modified_ms FROM entries NOT INDEXED WHERE scan_id=?1
        AND id>(SELECT root_id FROM scans WHERE id=?1) AND id<(SELECT root_id+files+folders FROM scans WHERE id=?1)
        AND directory=0 AND shared=0 AND estimated=0 AND bytes>=1048576 AND modified_ms BETWEEN 1 AND ?2
        AND category IN ('archives','media','documents','other') ORDER BY bytes DESC,id LIMIT 257",store::ENTRY_COLUMNS)).map_err(err)?;
    let mut rows = q.query(params![scan, cutoff]).map_err(err)?;
    let mut inactive = Vec::new();
    let mut checked = 0;
    while let Some(row) = rows.next().map_err(err)? {
        checked += 1;
        if checked > 256 {
            limited = true;
            break;
        }
        let entry = store::entry(row).map_err(err)?;
        if !allowed(&entry, &protected) {
            continue;
        }
        #[cfg(windows)]
        if !crate::cleanup::local_fixed(&entry.path) {
            continue;
        }
        let path = Path::new(&entry.path);
        let Ok(meta) = path.symlink_metadata() else {
            continue;
        };
        if !meta.is_file() || meta.len() != entry.logical_bytes || platform::offline(&meta) {
            continue;
        }
        let stamp = |t: std::io::Result<SystemTime>| {
            t.ok()?
                .duration_since(UNIX_EPOCH)
                .ok()
                .map(|d| d.as_millis() as i64)
        };
        if let (Some(access), Some(modified)) = (stamp(meta.accessed()), stamp(meta.modified())) {
            let last_seen = access.max(modified);
            if access > 0
                && last_seen <= cutoff
                && modified == row.get::<_, i64>(10).map_err(err)?
            {
                inactive.push(OldFile { entry, last_seen });
            }
        }
    }
    let review = review::recommendations(database, cleanup, scan, catalog)?;
    Ok(Analysis {
        growth,
        previous,
        inactive,
        installers,
        limited,
        review,
    })
}

#[derive(Serialize)]
pub struct Photos {
    items: Vec<Entry>,
    limited: bool,
}
pub fn photos(database: &Path, cleanup: &Path, scan: i64) -> Result<Photos, String> {
    let protected = protection(cleanup)?;
    let db = store::connect(database).map_err(err)?;
    let mut stmt=db.prepare(&format!("SELECT {} FROM entries NOT INDEXED WHERE scan_id=?1
        AND id>(SELECT root_id FROM scans WHERE id=?1) AND id<(SELECT root_id+files+folders FROM scans WHERE id=?1)
        AND directory=0 AND shared=0 AND logical_bytes BETWEEN 1 AND 12582912
        AND (name_key GLOB '*.png' OR name_key GLOB '*.jpg' OR name_key GLOB '*.jpeg' OR name_key GLOB '*.webp')
        AND category NOT IN ('system','cache','development','apps','games') ORDER BY bytes DESC,id LIMIT 1501",store::ENTRY_COLUMNS)).map_err(err)?;
    let mut items = Vec::new();
    let mut limited = false;
    for (i, item) in stmt
        .query_map([scan], store::entry)
        .map_err(err)?
        .enumerate()
    {
        let entry = item.map_err(err)?;
        if i == 1500 || items.len() == 400 {
            limited = true;
            break;
        }
        if allowed(&entry, &protected) {
            items.push(entry);
        }
    }
    Ok(Photos { items, limited })
}

#[derive(Serialize, Default)]
pub struct Copies {
    groups: Vec<Vec<Entry>>,
    checked: usize,
    skipped: usize,
    limited: bool,
}

struct Verifier<'a> {
    db: &'a Connection,
    scan: i64,
    protected: &'a [String],
    stop: &'a AtomicBool,
    buffer: Vec<u8>,
    bytes_left: u64,
    objects_left: usize,
}

impl Verifier<'_> {
    // Match current children to the snapshot before hashing. An excluded or
    // newly added file must not turn a partial subtree into an exact match.
    fn folder(&mut self, entry: &Entry, depth: usize) -> Option<blake3::Hash> {
        if depth > 64 || !allowed(entry, self.protected) || self.stop.load(Ordering::Relaxed) {
            return None;
        }
        let path = Path::new(&entry.path);
        #[cfg(windows)]
        if !crate::cleanup::local_fixed(&entry.path) {
            return None;
        }
        let meta = path.symlink_metadata().ok()?;
        if !meta.is_dir()
            || platform::offline(&meta)
            || platform::display_path(&path.canonicalize().ok()?) != entry.path
        {
            return None;
        }
        let mut actual = HashSet::new();
        for child in fs::read_dir(path).ok()? {
            if self.stop.load(Ordering::Relaxed) || actual.len() >= self.objects_left {
                return None;
            }
            actual.insert(child.ok()?.file_name().into_string().ok()?);
        }
        let mut stmt = self
            .db
            .prepare_cached(&format!(
                "SELECT {} FROM entries WHERE scan_id=?1 AND parent_id=?2 ORDER BY name",
                store::ENTRY_COLUMNS
            ))
            .ok()?;
        let mut rows = stmt.query(params![self.scan, entry.id]).ok()?;
        let mut hash = blake3::Hasher::new();
        while let Some(row) = rows.next().ok()? {
            let child = store::entry(row).ok()?;
            if !actual.remove(&child.name)
                || self.objects_left == 0
                || !allowed(&child, self.protected)
                || self.stop.load(Ordering::Relaxed)
            {
                return None;
            }
            self.objects_left -= 1;
            hash.update(&[child.directory as u8]);
            hash.update(&(child.name.len() as u64).to_le_bytes());
            hash.update(child.name.as_bytes());
            if child.directory {
                hash.update(self.folder(&child, depth + 1)?.as_bytes());
            } else {
                self.bytes_left = self.bytes_left.checked_sub(child.logical_bytes)?;
                let (digest, _) = review::digest(&child, self.stop, &mut self.buffer)?;
                hash.update(digest.as_bytes());
            }
        }
        actual.is_empty().then(|| hash.finalize())
    }
}

pub fn folders(
    database: &Path,
    cleanup: &Path,
    scan: i64,
    stop: Arc<AtomicBool>,
    progress: impl Fn(usize),
) -> Result<Copies, String> {
    let protected = protection(cleanup)?;
    let db = store::connect(database).map_err(err)?;
    let flag = stop.clone();
    db.progress_handler(16_384, Some(move || flag.load(Ordering::Relaxed)));
    let tx = db.unchecked_transaction().map_err(err)?;
    let mut stmt=tx.prepare(&format!("WITH sizes AS (
        SELECT logical_bytes FROM entries NOT INDEXED WHERE scan_id=?1 AND directory=1 AND parent_id IS NOT NULL
        AND id>(SELECT root_id FROM scans WHERE id=?1) AND id<(SELECT root_id+files+folders FROM scans WHERE id=?1)
        AND estimated=0 AND bytes>0 GROUP BY logical_bytes HAVING count(*)>=2)
        SELECT {} FROM entries NOT INDEXED WHERE scan_id=?1 AND directory=1 AND parent_id IS NOT NULL
        AND id>(SELECT root_id FROM scans WHERE id=?1) AND id<(SELECT root_id+files+folders FROM scans WHERE id=?1)
        AND estimated=0 AND bytes>0 AND logical_bytes IN sizes ORDER BY logical_bytes DESC,id LIMIT 257",store::ENTRY_COLUMNS)).map_err(err)?;
    let mut candidates = BTreeMap::new();
    let mut result = Copies::default();
    for (i, row) in stmt
        .query_map([scan], store::entry)
        .map_err(err)?
        .enumerate()
    {
        if i == 256 {
            result.limited = true;
            break;
        }
        let dir = row.map_err(err)?;
        if allowed(&dir, &protected) {
            candidates
                .entry(dir.logical_bytes)
                .or_insert_with(Vec::new)
                .push(dir);
        }
    }
    let mut verifier = Verifier {
        db: &tx,
        scan,
        protected: &protected,
        stop: &stop,
        buffer: vec![0; 256 * 1024],
        bytes_left: 4 * 1024 * 1024 * 1024,
        objects_left: 50000,
    };
    let mut matched = Vec::<String>::new();
    for (size, dirs) in candidates.into_iter().rev() {
        if dirs.len() < 2 {
            continue;
        }
        if size > verifier.bytes_left / 2 || verifier.objects_left == 0 {
            result.limited = true;
            continue;
        }
        let mut groups = BTreeMap::new();
        for dir in dirs {
            if stop.load(Ordering::Relaxed) {
                return Ok(result);
            }
            if matched
                .iter()
                .any(|root| Path::new(&dir.path).starts_with(root))
            {
                continue;
            }
            if size > verifier.bytes_left {
                result.limited = true;
                break;
            }
            if let Some(digest) = verifier.folder(&dir, 0) {
                groups
                    .entry(*digest.as_bytes())
                    .or_insert_with(Vec::new)
                    .push(dir);
            } else {
                result.skipped += 1;
            }
            result.checked += 1;
            progress(result.checked);
        }
        for group in groups.into_values().filter(|g| g.len() > 1) {
            matched.extend(group.iter().map(|e| e.path.clone()));
            result.groups.push(group);
        }
    }
    Ok(result)
}

pub fn export(
    app: tauri::AppHandle,
    format: String,
    data: String,
) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    if !matches!(format.as_str(), "csv" | "json" | "html") || data.len() > 32 * 1024 * 1024 {
        return Err("Проверь формат и размер отчёта (до 32 МиБ).".into());
    }
    let Some(file) = app
        .dialog()
        .file()
        .set_title("Сохранить аналитику")
        .add_filter(format.to_uppercase(), &[&format])
        .set_file_name(format!("Disk-Inspector.{format}"))
        .blocking_save_file()
    else {
        return Ok(None);
    };
    let mut path = file.into_path().map_err(|e| e.to_string())?;
    if path.extension().is_none() {
        path.set_extension(&format);
    }
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(&format))
    {
        return Err("Расширение файла должно соответствовать выбранному формату.".into());
    }
    save(&path, &data)?;
    Ok(Some(platform::display_path(&path)))
}

pub(crate) fn save(path: &Path, data: &str) -> Result<(), String> {
    let mut output = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                "Файл уже существует. Выбери другое имя.".to_string()
            } else {
                e.to_string()
            }
        })?;
    if let Err(e) = output
        .write_all(data.as_bytes())
        .and_then(|_| output.sync_all())
    {
        drop(output);
        let _ = fs::remove_file(path);
        return Err(e.to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{path::PathBuf, time::Duration};
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn numeric_versions_keep_architecture_and_extension() {
        let v = |name| version(name).unwrap();
        assert!(v("Setup-10.0.exe").1 > v("Setup-9.12.exe").1);
        assert_eq!(v("Setup-1.0.exe").1, v("Setup-1.0.0.exe").1);
        assert_ne!(v("Setup-1.0-x86.exe").0, v("Setup-1.0-x64.exe").0);
        assert_ne!(v("Setup-1.0.exe").0, v("Setup-1.0.msi").0);
        assert!(version("Photo-1.2.jpg").is_none());
        assert!(version("Setup2025.exe").is_none());
    }
    #[test]
    fn reports_respect_protection_versions_and_changed_files() {
        let tmp = Temp(std::env::temp_dir().join(format!("di-analytics-{}", std::process::id())));
        let tree = tmp.0.join("tree");
        let db = tmp.0.join("db.sqlite");
        let cleanup = tmp.0.join("cleanup.sqlite");
        for (dir, byte) in [("one", 1), ("two", 1), ("other", 2), ("protected", 1)] {
            fs::create_dir_all(tree.join(dir)).unwrap();
            fs::write(tree.join(dir).join("test.png"), vec![byte; 8192]).unwrap();
        }
        for name in [
            "AppSetup-2.0.exe",
            "AppSetup-10.1.exe",
            "AppSetup-2.0-arm.exe",
        ] {
            fs::write(tree.join(name), vec![42; 8192]).unwrap();
        }
        let old = tree.join("old.zip");
        fs::write(&old, vec![42; 2 * 1024 * 1024]).unwrap();
        let past = SystemTime::now() - Duration::from_secs(200 * 86400);
        fs::File::options()
            .write(true)
            .open(&old)
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(past).set_accessed(past))
            .unwrap();
        store::initialize(&db).unwrap();
        cleanup_state::initialize(&cleanup).unwrap();
        cleanup_state::set_protected(&cleanup, tree.join("protected").to_str().unwrap(), true)
            .unwrap();
        let id = crate::scan::run(&db, &tree, &crate::scan::Control::new(false), false, |_| {})
            .unwrap()
            .unwrap()
            .id;
        let analysis = analyze(&db, &cleanup, id, apps::Catalog::default(), 180).unwrap();
        assert_eq!(analysis.installers.len(), 1);
        assert_eq!(analysis.installers[0].newer.name, "AppSetup-10.1.exe");
        assert_eq!(analysis.inactive.len(), 1);
        assert!(analyze(&db, &cleanup, id, apps::Catalog::default(), 365)
            .unwrap()
            .inactive
            .is_empty());
        assert_eq!(photos(&db, &cleanup, id).unwrap().items.len(), 3);
        let compare =
            || folders(&db, &cleanup, id, Arc::new(AtomicBool::new(false)), |_| {}).unwrap();
        let copies = compare();
        assert_eq!(copies.groups.len(), 1);
        assert_eq!(copies.groups[0].len(), 2);
        fs::write(tree.join("two/extra.txt"), "after snapshot").unwrap();
        assert!(compare().groups.is_empty());
        let target = tmp.0.join("report.csv");
        save(&target, "first").unwrap();
        assert!(save(&target, "second").is_err());
        assert_eq!(fs::read_to_string(target).unwrap(), "first");
    }
}
