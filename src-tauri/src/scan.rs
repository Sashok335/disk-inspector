use crate::{
    classify::{classify, Rule, CLOUD, OTHER},
    model::{Entry, Progress, Scan, ScanTimings},
    platform::{self, display_path},
    store,
};
use rusqlite::{params, TransactionBehavior};
use std::{
    collections::{BTreeMap, HashSet},
    ffi::OsString,
    fs::{self, Metadata, ReadDir},
    io,
    path::{Path, PathBuf},
    sync::atomic::Ordering,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub mod issues;
mod control;
pub use control::Control;
mod pipeline;
use pipeline::Sink;
mod snapshot;
use snapshot::{Record, Size, Writer};
#[cfg(windows)]
mod incremental;

enum Walk {
    Finished(Option<Scan>),
    #[cfg(windows)]
    RetryFull,
}

struct Folder {
    prefix: String,
    id: i64,
    path: PathBuf,
    children: Children,
    rule: Rule,
    size: Size,
    old_size: Option<Size>,
    #[cfg(windows)]
    checkpoint: Option<incremental::Directory>,
}

enum Children {
    Ordinary(ReadDir),
    #[cfg(windows)]
    Ntfs(platform::NtfsDirectory),
}

enum Child {
    Ordinary(fs::DirEntry),
    #[cfg(windows)]
    Ntfs(platform::NativeEntry),
}

enum ChildInfo {
    Skip(&'static str),
    Directory,
    File { modified_ms: Option<i64>, logical: u64, offline: bool, usage: platform::Usage },
}

impl Children {
    fn open(path: &Path, volume: Option<u32>) -> io::Result<Self> {
        #[cfg(windows)]
        if let Some(entries) = volume.and_then(|serial| platform::read_ntfs_directory(path, serial)) {
            return Ok(Self::Ntfs(entries));
        }
        #[cfg(not(windows))]
        let _ = volume;
        fs::read_dir(path).map(Self::Ordinary)
    }

    fn next(&mut self) -> Option<io::Result<Child>> {
        match self {
            Self::Ordinary(children) => children.next().map(|entry| entry.map(Child::Ordinary)),
            #[cfg(windows)]
            Self::Ntfs(children) => children.next().map(|entry| entry.map(Child::Ntfs)),
        }
    }

    #[cfg(windows)]
    fn reference(&self) -> Option<u64> {
        match self {
            Self::Ntfs(entries) => entries.reference(),
            Self::Ordinary(_) => None,
        }
    }
}

impl Child {
    #[cfg(windows)]
    fn reference(&self) -> Option<u64> {
        match self {
            Self::Ntfs(entry) => (entry.reference != 0 && !entry.needs_metadata).then_some(entry.reference),
            Self::Ordinary(_) => None,
        }
    }

    fn name(&mut self) -> OsString {
        match self {
            Self::Ordinary(entry) => entry.file_name(),
            #[cfg(windows)]
            Self::Ntfs(entry) => std::mem::take(&mut entry.name),
        }
    }

    fn info(self, path: &Path, root: &Metadata) -> ChildInfo {
        let metadata = match self {
            Self::Ordinary(entry) => entry.metadata(),
            #[cfg(windows)]
            Self::Ntfs(entry) if entry.needs_metadata => path.symlink_metadata(),
            #[cfg(windows)]
            Self::Ntfs(entry) => {
                if entry.directory { return ChildInfo::Directory; }
                return ChildInfo::File { modified_ms: Some(entry.modified_ms), logical: entry.logical, offline: entry.offline,
                    usage: entry.usage.unwrap_or_else(offline_usage) };
            }
        };
        let metadata = match metadata {
            Ok(metadata) => metadata,
            Err(error) => return ChildInfo::Skip(issues::reason(&error)),
        };
        if platform::boundary(root, &metadata) { return ChildInfo::Skip("boundary"); }
        if metadata.is_dir() { return ChildInfo::Directory; }
        if !metadata.is_file() { return ChildInfo::Skip("special"); }
        let offline = platform::offline(&metadata);
        let usage = if offline { offline_usage() } else { platform::usage(path, &metadata) };
        let modified_ms = metadata.modified().ok().and_then(|v| v.duration_since(UNIX_EPOCH).ok()).map(|v| v.as_millis() as i64);
        ChildInfo::File { modified_ms, logical: metadata.len(), offline, usage }
    }
}

fn offline_usage() -> platform::Usage {
    platform::Usage { bytes: 0, identity: None, estimated: true }
}

pub fn run(
    database: &Path,
    root: &Path,
    control: &Control,
    use_usn: bool,
    on_progress: impl Fn(Progress) + Sync,
) -> Result<Option<Scan>, Box<dyn std::error::Error>> {
    let _priority = platform::ScanPriority::enter(control.gentle);
    let started = Instant::now();
    let attempt = |allow_reuse| match walk(database, root, control, use_usn, allow_reuse, &on_progress, started) {
        Err(error)
            if control.cancelled().load(Ordering::Acquire)
                && error.downcast_ref::<rusqlite::Error>().and_then(|e| e.sqlite_error_code())
                    == Some(rusqlite::ErrorCode::OperationInterrupted) =>
        {
            Ok(Walk::Finished(None))
        }
        result => result,
    };
    let result = attempt(true)?;
    match result {
        Walk::Finished(report) => Ok(report),
        #[cfg(windows)]
        Walk::RetryFull => match attempt(false)? {
            Walk::Finished(report) => Ok(report),
            Walk::RetryFull => unreachable!("a full walk does not reuse subtrees"),
        },
    }
}

fn folder_prefix(path: &str) -> String {
    let mut prefix = path.to_owned();
    if !prefix.ends_with(std::path::MAIN_SEPARATOR) {
        prefix.push(std::path::MAIN_SEPARATOR);
    }
    prefix
}

fn comparison_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    { PathBuf::from(display_path(path).to_lowercase()) }
    #[cfg(not(windows))]
    { path.to_owned() }
}

fn walk(
    database: &Path,
    root: &Path,
    control: &Control,
    use_usn: bool,
    allow_reuse: bool,
    on_progress: &(impl Fn(Progress) + Sync),
    started: Instant,
) -> Result<Walk, Box<dyn std::error::Error>> {
    let cancelled = control.cancelled();
    if !control.ready() {
        return Ok(Walk::Finished(None));
    }
    let source = std::path::absolute(root)?;
    let root = source.canonicalize().map_err(|error| format!("Не удалось открыть выбранную папку: {error}"))?;
    let mut excluded = HashSet::new();
    if !control.exclusions.is_empty() {
        let base = comparison_path(&root);
        for item in control.exclusions.iter() {
            let path = Path::new(item);
            if !path.is_absolute() { return Err("Для исключения нужен полный путь к папке.".into()); }
            let key = comparison_path(&path.canonicalize().unwrap_or_else(|_| path.to_owned()));
            if base.starts_with(&key) {
                return Err("Папка исключена из сканирования. Проверь исключения в настройках.".into());
            }
            if key.starts_with(&base) { excluded.insert(key); }
        }
    }
    let root_metadata = root.metadata()?;
    if !root_metadata.is_dir() {
        return Err("Для сканирования выбери диск или папку. Отдельный файл можно найти через поиск в отчёте.".into());
    }
    #[cfg(windows)]
    let original_id = platform::root_id(&root);
    #[cfg(windows)]
    let volume = platform::ntfs_volume(&root);
    #[cfg(not(windows))]
    let volume = None;
    let index = database.canonicalize()?;
    let index_path = display_path(&index);
    let cleanup_path = display_path(&index.with_file_name("cleanup.sqlite3"));
    let root_text = display_path(&root);
    let source_text = display_path(&source);
    let root_name =
        root.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| root_text.clone());
    let root_rule = classify(&root, &root_name.to_lowercase(), true, OTHER);
    let created_at = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i64;
    let mut connection = store::connect(database)?;
    // A per-scan page cache in KiB. Read-only UI connections retain their defaults.
    connection.pragma_update(None, "cache_size", if control.gentle { -4096 } else { -16384 })?;
    // A changed file near the end of a large scan can trigger a long
    // INSERT ... SELECT or cascading prune. Keep the controls responsive
    // inside these SQLite statements too, without polling from a timer.
    let gate = control.clone();
    connection.progress_handler(16_384, Some(move || !gate.ready()));
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let previous = store::previous_scan(&transaction, &root_text, &source_text)?;
    #[cfg(windows)]
    let mut incremental = if use_usn && excluded.is_empty() {
        volume.and_then(|serial| {
            incremental::Incremental::open(&transaction, &root, serial, previous.as_ref(), allow_reuse, cancelled)
        })
    } else {
        None
    };
    #[cfg(not(windows))]
    let _ = (use_usn, allow_reuse);
    if cancelled.load(Ordering::Relaxed) {
        return Ok(Walk::Finished(None));
    }
    let indexing = control.elapsed_ms(started);
    let children = Children::open(&root, volume).map_err(|error| format!("Не удалось прочитать папку: {error}"))?;
    // The rowid range streams the old tree in scan order without sorting its entries.
    let mut previous_entries = transaction.prepare(
        "SELECT id, parent_id, name, name_key, path,
        directory, bytes, logical_bytes, rule, category, estimated, shared, modified_ms
        FROM entries NOT INDEXED WHERE id >= ?1 AND id < ?1 + ?2 AND scan_id = ?3 ORDER BY id",
    )?;
    let existing = if let Some(scan) = &previous {
        Some(previous_entries.query(params![scan.root_id, scan.files + scan.folders, scan.id])?)
    } else {
        None
    };
    let mut snapshot = Writer::new(&transaction, previous.as_ref(), existing, &root_text, &source_text, created_at);
    let input = TreeInput {
        root: root.clone(),
        root_metadata,
        volume,
        children,
        root_name,
        root_text: &root_text,
        root_rule,
        index_path,
        cleanup_path,
        excluded,
    };
    #[cfg(windows)]
    let use_pipeline = !control.gentle && incremental.is_none();
    #[cfg(not(windows))]
    let use_pipeline = !control.gentle;
    // USN checkpoint validation reads from this same SQLite transaction,
    // so it stays inline. The ordinary full scan overlaps enumeration and writes.
    let tree = if use_pipeline {
        pipeline::run(&mut snapshot, control, move |sink| {
            enumerate(
                input,
                sink,
                control,
                started,
                on_progress,
                #[cfg(windows)]
                None,
            )
        })
    } else {
        enumerate(
            input,
            &mut Sink::Inline(&mut snapshot),
            control,
            started,
            on_progress,
            #[cfg(windows)]
            incremental.as_mut(),
        )
    };
    let Some(TreeResult { mut progress, logical_bytes, estimated_files, category_totals, issues }) = tree? else {
        return Ok(Walk::Finished(None));
    };
    #[cfg(windows)]
    if incremental.as_ref().is_some_and(|index| !index.still_valid(cancelled)) {
        return Ok(if cancelled.load(Ordering::Relaxed) { Walk::Finished(None) } else { Walk::RetryFull });
    }
    if !control.saving() {
        return Ok(Walk::Finished(None));
    }
    // A disconnected or replaced root must not replace the last complete report.
    #[cfg(windows)]
    let replaced = original_id.is_some() && platform::root_id(&root) != original_id;
    #[cfg(not(windows))]
    let replaced = false;
    if replaced || source.canonicalize().ok().as_ref() != Some(&root) || !root.is_dir() {
        return Err("Диск отключён или папка изменилась. Подключи диск и повтори сканирование. Предыдущий отчёт сохранён.".into());
    }
    progress.elapsed_ms = control.elapsed_ms(started);
    progress.saving = true;
    on_progress(progress.clone());
    let capacity = platform::capacity(Path::new(&root_text));
    let free_bytes = capacity.map(|(_, free)| free);
    let used = Path::new(&root_text)
        .parent()
        .is_none()
        .then(|| capacity.map(|(total, free)| total.saturating_sub(free)))
        .flatten();
    crate::insights::record(&transaction, &root_text, created_at, progress.bytes, used)?;
    let index_ms = control.elapsed_ms(started).saturating_sub(indexing);
    let paused_ms = control.paused_time().as_millis() as u64;
    let commit = Instant::now();
    #[cfg(windows)]
    let reused_folders = incremental.as_ref().map_or(0, |index| index.reused_folders);
    #[cfg(not(windows))]
    let reused_folders = 0;
    #[cfg(windows)]
    let usn_available = use_usn.then_some(incremental.is_some());
    #[cfg(not(windows))]
    let usn_available = use_usn.then_some(false);
    if let Some(mut reused) = snapshot.reused(progress.skipped)? {
        drop(snapshot);
        drop(previous_entries);
        #[cfg(windows)]
        if let Some(index) = incremental {
            index.save(&transaction, reused.id)?;
        }
        issues.save(&transaction, reused.id)?;
        if cancelled.load(Ordering::Relaxed) {
            return Ok(Walk::Finished(None));
        }
        transaction.commit()?;
        reused.duration_ms = control.elapsed_ms(started);
        reused.timings = Some(ScanTimings {
            parallel: use_pipeline,
            paused_ms,
            index_ms,
            commit_ms: commit.elapsed().as_millis() as u64,
            reused_folders,
            usn_available,
        });
        on_progress(progress);
        return Ok(Walk::Finished(Some(reused)));
    }
    let (scan_id, root_id) = snapshot.ids()?;
    drop(snapshot);
    drop(previous_entries);
    for (category, bytes) in category_totals {
        transaction.execute("INSERT INTO totals VALUES (?1, ?2, ?3)", params![scan_id, category, bytes])?;
    }
    let duration_ms = control.elapsed_ms(started);
    transaction.execute(
        "UPDATE scans SET root_id = ?1, files = ?2, folders = ?3, bytes = ?4, logical_bytes = ?5,
         skipped = ?6, estimated_files = ?7, duration_ms = ?8, free_bytes = ?9 WHERE id = ?10",
        params![
            root_id,
            progress.files,
            progress.folders,
            progress.bytes,
            logical_bytes,
            progress.skipped,
            estimated_files,
            duration_ms,
            free_bytes,
            scan_id
        ],
    )?;
    issues.save(&transaction, scan_id)?;
    let pruned = crate::insights::prune(&transaction)?;
    #[cfg(windows)]
    if let Some(index) = incremental {
        index.save(&transaction, scan_id)?;
    }
    if cancelled.load(Ordering::Relaxed) {
        return Ok(Walk::Finished(None));
    }
    transaction.commit()?;
    if pruned > 0 {
        let _ = connection.execute_batch("PRAGMA incremental_vacuum;");
    }
    on_progress(progress.clone());
    Ok(Walk::Finished(Some(Scan {
        id: scan_id,
        root_id,
        root: root_text,
        source: Some(source_text),
        created_at,
        files: progress.files,
        folders: progress.folders,
        bytes: progress.bytes,
        logical_bytes,
        skipped: progress.skipped,
        estimated_files,
        duration_ms: control.elapsed_ms(started),
        free_bytes,
        pinned: false,
        reused: false,
        timings: Some(ScanTimings {
            parallel: use_pipeline,
            paused_ms,
            index_ms,
            commit_ms: commit.elapsed().as_millis() as u64,
            reused_folders,
            usn_available,
        }),
    })))
}

// Ordinary NTFS entries all carry 64-bit file IDs for a single volume.
// Keep just those IDs in the hot set, preserving full identity for outliers.
#[derive(Default)]
struct SeenLinks {
    volume: Option<u64>,
    primary: HashSet<u64>,
    other: HashSet<(u64, u128)>,
}

impl SeenLinks {
    fn insert(&mut self, (volume, file): (u64, u128)) -> bool {
        if *self.volume.get_or_insert(volume) == volume {
            if let Ok(id) = u64::try_from(file) {
                return self.primary.insert(id);
            }
        }
        self.other.insert((volume, file))
    }
}

struct TreeInput<'a> {
    root: PathBuf,
    root_metadata: Metadata,
    volume: Option<u32>,
    children: Children,
    root_name: String,
    root_text: &'a str,
    root_rule: Rule,
    index_path: String,
    cleanup_path: String,
    excluded: HashSet<PathBuf>,
}

struct TreeResult {
    progress: Progress,
    logical_bytes: u64,
    estimated_files: u64,
    category_totals: BTreeMap<String, u64>,
    issues: issues::Issues,
}

fn enumerate(
    input: TreeInput<'_>,
    snapshot: &mut Sink<'_, '_, '_>,
    control: &Control,
    started: Instant,
    on_progress: &impl Fn(Progress),
    #[cfg(windows)] mut incremental: Option<&mut incremental::Incremental>,
) -> rusqlite::Result<Option<TreeResult>> {
    let TreeInput {
        root,
        root_metadata,
        volume,
        children,
        root_name,
        root_text,
        root_rule,
        index_path,
        cleanup_path,
        excluded,
    } = input;
    let (root_id, old_size) = snapshot.entry(Record {
        parent: None,
        name: &root_name,
        key: &root_name.to_lowercase(),
        path: root_text,
        directory: true,
        rule: root_rule,
        size: Size::default(),
        shared: false,
        modified_ms: None,
    })?;
    let mut roots = vec![Folder {
        prefix: folder_prefix(root_text),
        id: root_id,
        path: root,
        #[cfg(windows)]
        checkpoint: incremental.as_ref().map(|_| incremental::Directory::new(root_id, None, children.reference())),
        children,
        rule: root_rule,
        size: Size::default(),
        old_size,
    }];
    let mut progress = Progress {
        folders: 1,
        parallel: matches!(snapshot, Sink::Queued(_)),
        current_path: root_text.to_owned(),
        ..Progress::default()
    };
    on_progress(progress.clone());
    let mut live = LiveMap::default();
    let mut issues = issues::Issues::default();
    let mut last_update = Instant::now();
    let mut category_totals = BTreeMap::<String, u64>::new();
    let mut seen_links = SeenLinks::default();
    let mut logical_bytes = 0u64;
    let mut estimated_files = 0u64;

    let mut display = String::new();
    while let Some(folder) = roots.last_mut() {
        if !control.ready() {
            return Ok(None);
        }
        if last_update.elapsed() >= Duration::from_millis(120) {
            progress.elapsed_ms = control.elapsed_ms(started);
            progress.current_path = display_path(&folder.path);
            live.update(&mut progress);
            on_progress(progress.clone());
            last_update = Instant::now();
        }
        let Some(next) = folder.children.next() else {
            let finished = roots.pop().expect("active folder exists");
            snapshot.close_folder(finished.id, finished.old_size, finished.size)?;
            if roots.len() == 1 {
                live.finish(finished.size.bytes);
            }
            if let Some(parent) = roots.last_mut() {
                parent.size.bytes += finished.size.bytes;
                parent.size.logical += finished.size.logical;
                parent.size.estimated |= finished.size.estimated;
            }
            #[cfg(windows)]
            if let (Some(mut directory), Some(index)) = (finished.checkpoint, incremental.as_mut()) {
                directory.end = snapshot.position();
                directory.summary.bytes = finished.size.bytes;
                directory.summary.logical = finished.size.logical;
                if let Some(parent) = roots.last_mut().and_then(|parent| parent.checkpoint.as_mut()) {
                    parent.child(&directory.summary, directory.safe);
                }
                index.finish_folder(directory);
            }
            continue;
        };
        let mut next = match next {
            Ok(next) => next,
            Err(error) => {
                issues.record(issues::reason(&error), &folder.path);
                progress.skipped += 1;
                #[cfg(windows)]
                if let Some(directory) = folder.checkpoint.as_mut() {
                    directory.safe = false;
                }
                continue;
            }
        };
        #[cfg(windows)]
        let reference = next.reference();
        let filename = next.name();
        let path = folder.path.join(&filename);
        let name = filename.to_string_lossy();
        if matches!(
            name.as_ref(),
            "index.sqlite3"
                | "index.sqlite3-wal"
                | "index.sqlite3-shm"
                | "cleanup.sqlite3"
                | "cleanup.sqlite3-wal"
                | "cleanup.sqlite3-shm"
        ) {
            let text = display_path(&path);
            let base = text.strip_suffix("-wal").or_else(|| text.strip_suffix("-shm")).unwrap_or(&text);
            if base == index_path || base == cleanup_path {
                continue;
            }
        }
        let key = name.to_lowercase();
        let info = next.info(&path, &root_metadata);
        if let ChildInfo::Skip(reason) = info {
            issues.record(reason, &path);
            progress.skipped += 1;
            #[cfg(windows)]
            if let Some(directory) = folder.checkpoint.as_mut() {
                directory.safe = false;
            }
            continue;
        }
        let directory = matches!(info, ChildInfo::Directory);
        if directory && !excluded.is_empty() && excluded.contains(&comparison_path(&path)) {
            issues.record("excluded", &path);
            progress.skipped += 1;
            continue;
        }
        // Convert only the basename on the hot NTFS path. The parent prefix
        // is already decoded and the display buffer is reused across siblings.
        display.clear();
        display.push_str(&folder.prefix);
        display.push_str(&name);
        let rule = classify(&path, &key, directory, folder.rule);
        let parent_id = folder.id;
        if directory {
            #[cfg(windows)]
            if let (Some(index), Sink::Inline(writer)) = (incremental.as_mut(), &mut *snapshot) {
                if let Some(cached) = writer.candidate(index, &path, reference) {
                    let first = writer.position();
                    let recorded_parent = cached.parent.expect("the root itself is never copied");
                    if !writer.copy_subtree(cached.first, cached.end, recorded_parent, parent_id, control)? {
                        return Ok(None);
                    }
                    let totals = &cached.summary;
                    folder.size.bytes += totals.bytes;
                    folder.size.logical += totals.logical;
                    progress.folders += totals.folders;
                    progress.files += totals.files;
                    if parent_id == 0 {
                        live.start(first, &name, &path, rule, true, progress.bytes);
                        live.finish(totals.bytes);
                    }
                    progress.bytes += totals.bytes;
                    logical_bytes += totals.logical;
                    for (category, bytes) in &totals.categories {
                        add_category(&mut category_totals, category, *bytes);
                    }
                    if let Some(parent) = folder.checkpoint.as_mut() {
                        parent.child(totals, true);
                    }
                    index.copied(&cached, first, parent_id);
                    continue;
                }
            }
            let children = match Children::open(&path, volume) {
                Ok(children) => children,
                Err(error) => {
                    issues.record(issues::reason(&error), &path);
                    progress.skipped += 1;
                    #[cfg(windows)]
                    if let Some(directory) = folder.checkpoint.as_mut() {
                        directory.safe = false;
                    }
                    continue;
                }
            };
            let (id, old_size) = snapshot.entry(Record {
                parent: Some(parent_id),
                name: &name,
                key: &key,
                path: &display,
                directory: true,
                rule,
                size: Size::default(),
                shared: false,
                modified_ms: None,
            })?;
            if parent_id == 0 {
                live.start(id, &name, &path, rule, true, progress.bytes);
            }
            roots.push(Folder {
                prefix: folder_prefix(&display),
                id,
                path,
                #[cfg(windows)]
                checkpoint: incremental
                    .as_ref()
                    .map(|_| incremental::Directory::new(id, Some(parent_id), children.reference())),
                children,
                rule,
                size: Size::default(),
                old_size,
            });
            progress.folders += 1;
            continue;
        }
        let ChildInfo::File { modified_ms, logical, offline, usage } = info else {
            continue;
        };
        #[cfg(windows)]
        let (logical, usage, verified) = if offline {
            (logical, usage, false)
        } else {
            let verify = folder.id != 0 && folder.checkpoint.as_ref().is_some_and(|directory| directory.safe);
            incremental
                .as_ref()
                .and_then(|index| index.probe(&path, &usage, verify))
                .unwrap_or((logical, usage, false))
        };
        let rule = if offline { CLOUD } else { rule };
        let shared = usage.identity.is_some_and(|identity| !seen_links.insert(identity));
        let bytes = if shared { 0 } else { usage.bytes };
        let (file_id, _) = snapshot.entry(Record {
            parent: Some(parent_id),
            name: &name,
            key: &key,
            path: &display,
            directory: false,
            rule,
            size: Size { bytes, logical, estimated: usage.estimated },
            shared,
            modified_ms,
        })?;
        if parent_id == 0 && live.qualifies(bytes) {
            live.start(file_id, &name, &path, rule, false, progress.bytes);
            live.finish(bytes);
        }
        folder.size.bytes += bytes;
        folder.size.logical += logical;
        folder.size.estimated |= usage.estimated;
        progress.files += 1;
        progress.bytes += bytes;
        logical_bytes += logical;
        estimated_files += u64::from(usage.estimated);
        add_category(&mut category_totals, rule.category, bytes);
        #[cfg(windows)]
        if let Some(checkpoint) = folder.checkpoint.as_mut() {
            checkpoint.file(rule.category, bytes, verified && !shared);
        }
    }
    if !control.ready() {
        return Ok(None);
    }
    live.update(&mut progress);
    Ok(Some(TreeResult { progress, logical_bytes, estimated_files, category_totals, issues }))
}

// Only retain the largest completed root children and the active branch.
#[derive(Default)]
struct LiveMap {
    top: Vec<Entry>,
    current: Option<(Entry, u64)>,
}

impl LiveMap {
    fn qualifies(&self, bytes: u64) -> bool {
        bytes > 0 && (self.top.len() < 14 || bytes > self.top[13].bytes)
    }

    fn start(&mut self, id:i64, name:&str, path:&Path, rule:Rule, directory:bool, baseline:u64) {
        self.current = Some((Entry {
            id, name:name.to_owned(), path:display_path(path), rule:rule.id.into(), directory,
            parent_id:Some(0), bytes:0, logical_bytes:0, estimated:true, shared:false,
        },baseline));
    }

    fn finish(&mut self, bytes:u64) {
        if let Some((mut item,_)) = self.current.take() {
            if self.qualifies(bytes) {
                item.bytes = bytes;
                self.top.push(item);
                self.top.sort_by_key(|e| std::cmp::Reverse(e.bytes));
                self.top.truncate(14);
            }
        }
    }

    fn update(&self, progress:&mut Progress) {
        progress.largest.clone_from(&self.top);
        if let Some((item,start)) = &self.current {
            let bytes=progress.bytes.saturating_sub(*start);
            if bytes > 0 {
                let mut next = item.clone();
                next.bytes = bytes;
                progress.largest.push(next);
                progress.largest.sort_by_key(|e| std::cmp::Reverse(e.bytes));
            }
        }
    }
}

fn add_category(totals: &mut BTreeMap<String, u64>, category: &str, bytes: u64) {
    if let Some(total) = totals.get_mut(category) { *total += bytes; }
    else { totals.insert(category.to_owned(), bytes); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[cfg(windows)]
    #[test]
    fn ntfs_usn_reuses_clean_folders_and_rechecks_open_writers() {
        use std::{fs::OpenOptions, io::Write};

        struct Fixture(PathBuf);
        impl Drop for Fixture {
            fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
        }

        let fixture = Fixture(std::env::temp_dir().join(format!("disk-inspector-journal-{}", std::process::id())));
        let root = fixture.0.join("scope");
        let dirty = root.join("media").join("recent");
        let clean = root.join("media").join("older");
        let archive = root.join("archives");
        for folder in [&dirty, &clean, &archive] { fs::create_dir_all(folder).unwrap(); }
        let dirty_file = dirty.join("recent.bin");
        let archive_file = archive.join("archive.zip");
        fs::write(&dirty_file, vec![1; 8192]).unwrap();
        fs::write(clean.join("older.bin"), vec![2; 8192]).unwrap();
        fs::write(&archive_file, vec![3; 8192]).unwrap();
        let database = fixture.0.join("index.sqlite3");
        store::initialize(&database).unwrap();
        let scan = |use_usn| run(&database, &root, &Control::new(false), use_usn, |_| {}).unwrap().unwrap();
        let first = scan(true);
        let Some(true) = first.timings.as_ref().and_then(|timings| timings.usn_available) else {
            assert_eq!(first.logical_bytes, 24576);
            assert!(std::env::var_os("DISK_INSPECTOR_REQUIRE_USN").is_none(), "test volume journal must be readable");
            eprintln!("USN unavailable: verified the ordinary scan fallback");
            return;
        };
        let repeat = scan(true);
        assert!(repeat.reused && repeat.timings.unwrap().reused_folders >= 2);

        fs::write(&dirty_file, vec![4; 16384]).unwrap();
        let changed = scan(true);
        assert_eq!(changed.logical_bytes, 32768);
        assert!(changed.id > repeat.id && changed.timings.unwrap().reused_folders >= 2);
        let db = store::connect(&database).unwrap();
        let totals: u64 = db.query_row("SELECT sum(bytes) FROM totals WHERE scan_id=?1", [changed.id], |row| row.get(0)).unwrap();
        assert_eq!(totals, changed.bytes);
        let matches_full = scan(false);
        assert!(matches_full.reused && matches_full.id == changed.id);

        // DATA_EXTEND can be emitted only once while this handle stays open.
        let mut writer = OpenOptions::new().append(true).open(&archive_file).unwrap();
        writer.write_all(&[5; 8192]).unwrap();
        writer.flush().unwrap();
        let open = scan(true);
        assert_eq!(open.logical_bytes, 40960);
        writer.write_all(&[6; 8192]).unwrap();
        writer.flush().unwrap();
        let still_open = scan(true);
        assert_eq!(still_open.logical_bytes, 49152);
        assert!(still_open.id > open.id);
        assert!(still_open.timings.unwrap().reused_folders > 0);
        drop(writer);

        let moving = fixture.0.join("outside.bin");
        fs::write(&moving, vec![7; 8192]).unwrap();
        let writer = OpenOptions::new().append(true).open(&moving).unwrap();
        let outside = fixture.0.join("outside-renamed.bin");
        fs::rename(&moving, &outside).unwrap();
        fs::rename(&outside, clean.join("moved-in.bin")).unwrap();
        let moved = scan(true);
        assert_eq!(moved.logical_bytes, 57344);
        drop(writer);

        let edited = std::sync::atomic::AtomicBool::new(false);
        let raced = run(&database, &root, &Control::new(false), true, |_| {
            if !edited.swap(true, Ordering::Relaxed) {
                fs::write(clean.join("older.bin"), vec![8; 16384]).unwrap();
            }
        }).unwrap().unwrap();
        assert_eq!(raced.logical_bytes, 65536);

        db.execute("UPDATE scan_usn SET payload = ?1 WHERE scan_id = ?2", rusqlite::params![b"{}".as_slice(), raced.id]).unwrap();
        fs::rename(&dirty_file, dirty.join("same-size-rename.bin")).unwrap();
        let renamed = scan(true);
        assert_eq!(renamed.logical_bytes, 65536);
        assert!(renamed.id > raced.id && renamed.timings.as_ref().unwrap().reused_folders == 0);
        assert!(store::search_reports(&database, "same-size-rename", 10).unwrap().iter().any(|hit| hit.scan_id == renamed.id));
        fs::hard_link(&archive_file, dirty.join("archive-alias.zip")).unwrap();
        let linked = scan(true);
        let full = scan(false);
        assert_eq!((linked.bytes, linked.logical_bytes), (full.bytes, full.logical_bytes));
        assert!(full.reused);

        let stop = Control::new(false);
        stop.cancel();
        let aborted = run(&database, &root, &stop, true, |_| {}).unwrap();
        assert!(aborted.is_none());
        assert_eq!(store::history(&database).unwrap()[0].id, linked.id);
        eprintln!("Native USN verified: subtree reuse, live writer, invalid checkpoint, rename, hard link and cancellation");
    }

    #[test]
    fn streams_search_and_clears_reports_without_reusing_ids() {
        let base = std::env::temp_dir().join(format!("disk-inspector-history-{}", std::process::id()));
        let root = base.join("fixture");
        fs::create_dir_all(root.join("inside")).unwrap();
        fs::write(root.join("test-root.txt"), [1; 8192]).unwrap();
        fs::write(root.join("inside").join("test-nested.txt"), [2; 8192]).unwrap();
        let database = base.join("index.sqlite3");
        store::initialize(&database).unwrap();
        let scan = |root: &Path| run(&database, root, &Control::new(false), false, |_| {}).unwrap().unwrap();
        let first = scan(&root);
        let second = scan(&root.join("inside"));
        let tree = store::map_branches(&database, first.id, first.root_id).unwrap();
        assert!(tree.iter().any(|branch| branch.entry.name == "inside"
            && branch.children.iter().any(|child| child.entry.name == "test-nested.txt")));

        let mut batches = Vec::new();
        store::stream_search(&database, "TEST", &Default::default(), 301, std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            |hits| { batches.push(hits); true }).unwrap();
        assert_eq!(batches[0].len(), 1);
        assert_eq!(batches[0][0].scan_id, second.id);
        assert_eq!(batches.iter().map(Vec::len).sum::<usize>(), 2);
        assert_eq!(store::clear_history(&database).unwrap(), 2);
        assert!(store::history(&database).unwrap().is_empty());
        assert!(store::map_branches(&database, first.id, first.root_id).unwrap().is_empty());
        assert!(scan(&root).id > second.id);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn reuses_exact_report_and_saves_changes_even_when_the_total_stays_the_same() {
        let base = std::env::temp_dir().join(format!("disk-inspector-reuse-{}", std::process::id()));
        let root = base.join("fixture");
        let child = root.join("child");
        fs::create_dir_all(&child).unwrap();
        let database = base.join("index.sqlite3");
        store::initialize(&database).unwrap();
        fs::write(child.join("first.bin"), vec![3; 4096]).unwrap();
        fs::write(child.join("empty.bin"), []).unwrap();
        let scan = || run(&database, &root, &Control::new(false), false, |_| {}).unwrap().unwrap();

        let initial = scan();
        let unchanged = scan();
        assert!(unchanged.reused);
        assert_eq!((unchanged.id, unchanged.created_at), (initial.id, initial.created_at));
        assert_eq!(store::history(&database).unwrap().len(), 1);

        fs::rename(child.join("first.bin"), child.join("renamed.bin")).unwrap();
        let renamed = scan();
        assert!(!renamed.reused);
        assert_ne!(renamed.id, initial.id);
        assert_eq!(renamed.logical_bytes, initial.logical_bytes);
        let folder = store::folder_view(&database, renamed.id, renamed.root_id, "", None, 10).unwrap();
        let items = store::folder_view(&database, renamed.id, folder.items[0].id, "", None, 10).unwrap();
        assert!(items.items.iter().any(|entry| entry.name == "renamed.bin"));
        assert!(!items.items.iter().any(|entry| entry.name == "first.bin"));

        fs::remove_file(child.join("empty.bin")).unwrap();
        let removed = scan();
        assert!(!removed.reused);
        assert_eq!(removed.files, 1);
        assert!(scan().reused);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn scan_groups_files_and_rolls_back_cancelled_runs() {
        let base = std::env::temp_dir().join(format!("disk-inspector-test-{}", std::process::id()));
        let root = base.join("root");
        fs::create_dir_all(root.join("node_modules")).unwrap();
        fs::write(root.join("node_modules/dependency.txt"), vec![b'x'; 8200]).unwrap();
        fs::write(root.join("recording.mov"), vec![b'x'; 1700]).unwrap();
        fs::hard_link(root.join("recording.mov"), root.join("copy.mov")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&root, root.join("loop")).unwrap();
        let database = base.join("scan.sqlite3");
        store::initialize(&database).unwrap();
        let stop = Control::new(false);
        stop.cancel();
        let aborted = run(&database, &root, &stop, false, |_| {}).unwrap();
        assert!(aborted.is_none());
        assert!(store::history(&database).unwrap().is_empty());

        let scan = run(&database, &root, &Control::new(false), false, |_| {})
            .unwrap()
            .unwrap();
        assert_eq!((scan.files, scan.folders), (3, 2));
        #[cfg(unix)]
        assert_eq!(issues::load(&database, scan.id).unwrap().len(), 1);
        let totals = store::categories(&database, scan.id).unwrap();
        assert_eq!(
            totals.iter().map(|total| total.bytes).sum::<u64>(),
            scan.bytes
        );
        let movies =
            store::folder_view(&database, scan.id, scan.root_id, ".mov", None, 10).unwrap();
        assert_eq!(movies.matching, 2);
        assert_eq!(movies.items.iter().filter(|item| item.shared).count(), 1);
        let children = store::folder_view(&database, scan.id, scan.root_id, "", None, 10).unwrap();
        assert_eq!(
            children.items.iter().map(|item| item.bytes).sum::<u64>(),
            scan.bytes
        );
        drop(children);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn compares_two_reports_and_selects_only_files_from_the_requested_subtree() {
        let base = std::env::temp_dir().join(format!("disk-inspector-compare-{}", std::process::id()));
        let first = base.join("fixture/first");
        let second = base.join("fixture/second");
        fs::create_dir_all(&first).unwrap();
        fs::create_dir_all(&second).unwrap();
        let database = base.join("index.sqlite3");
        store::initialize(&database).unwrap();
        fs::write(first.join("grow.bin"), vec![3; 4096]).unwrap();
        fs::write(first.join("gone.bin"), vec![4; 8192]).unwrap();
        fs::write(second.join("stable.bin"), vec![5; 4096]).unwrap();
        let scan = |root: &Path| {
            run(&database, root, &Control::new(false), false, |_| {})
                .unwrap()
                .unwrap()
        };
        let fixture = base.join("fixture");
        let before = scan(&fixture);
        fs::write(first.join("grow.bin"), vec![3; 65536]).unwrap();
        fs::remove_file(first.join("gone.bin")).unwrap();
        fs::write(first.join("new.bin"), vec![6; 16384]).unwrap();
        let after = scan(&fixture);

        let root = store::compare(&database, before.id, after.id, None, 10).unwrap();
        assert_eq!(root.changes.len(), 1);
        let folder = root.changes[0].after.as_ref().unwrap();
        assert_eq!(folder.name, "first");
        let changes = store::compare(&database, before.id, after.id, Some(&folder.path), 2).unwrap();
        assert!(changes.has_more);
        assert_eq!(changes.changes[0].before.as_ref().unwrap().name, "grow.bin");
        assert_eq!(changes.changes[0].after.as_ref().unwrap().logical_bytes, 65536);
        let changes = store::compare(&database, before.id, after.id, Some(&folder.path), 10).unwrap();
        assert!(changes.changes.iter().any(|change| {
            change.after.is_none() && change.before.as_ref().unwrap().name == "gone.bin"
        }));
        assert!(changes.changes.iter().any(|change| {
            change.before.is_none() && change.after.as_ref().unwrap().name == "new.bin"
        }));
        let queued = store::cleanup_files(&database, after.id, folder.id).unwrap();
        let names = queued.iter().map(|file| file.name.as_str()).collect::<BTreeSet<_>>();
        assert_eq!(names, BTreeSet::from(["grow.bin", "new.bin"]));
        assert!(store::cleanup_files(&database, before.id, folder.id).is_err());
        assert!(store::cleanup_files(&database, after.id, after.root_id).is_err());
        let other = scan(&second);
        assert!(store::compare(&database, after.id, other.id, None, 10).is_err());
        let hits = store::search_reports(&database, ".BIN", 10).unwrap();
        assert_eq!(hits.len(), 3);
        assert!(hits.iter().any(|hit| hit.scan_id == other.id && hit.entry.name == "stable.bin"));
        assert!(hits.iter().any(|hit| hit.scan_id == after.id && hit.entry.name == "grow.bin"));
        assert!(!hits.iter().any(|hit| hit.entry.name == "gone.bin"));
        fs::remove_dir_all(base).unwrap();
    }
}

#[cfg(test)]
mod tests_v2;
