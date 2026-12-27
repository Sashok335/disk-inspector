use crate::{
    classify::{classify, Rule, CLOUD, OTHER},
    model::{Progress, Scan},
    platform::{self, display_path},
    store,
};
use rusqlite::params;
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, ReadDir},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

struct Folder {
    id: i64,
    path: PathBuf,
    children: ReadDir,
    rule: Rule,
    bytes: u64,
    logical_bytes: u64,
    estimated: bool,
}

const INSERT_ENTRY: &str = "INSERT INTO entries
    (scan_id, parent_id, name, name_key, path, directory, bytes, logical_bytes,
     rule, category, estimated, shared) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)";
const UPDATE_FOLDER: &str =
    "UPDATE entries SET bytes = ?1, logical_bytes = ?2, estimated = ?3 WHERE id = ?4";

pub fn run(
    database: &Path,
    root: &Path,
    cancelled: &AtomicBool,
    on_progress: impl Fn(Progress),
) -> Result<Option<Scan>, Box<dyn std::error::Error>> {
    let started = Instant::now();
    let source = std::path::absolute(root)?;
    let root = source
        .canonicalize()
        .map_err(|error| format!("Не удалось открыть выбранную папку: {error}"))?;
    let children =
        fs::read_dir(&root).map_err(|error| format!("Не удалось прочитать папку: {error}"))?;
    let root_metadata = root.metadata()?;
    let index = database.canonicalize()?;
    let index_path = display_path(&index);
    let cleanup_path = display_path(&index.with_file_name("cleanup.sqlite3"));
    let root_text = display_path(&root);
    let source_text = display_path(&source);
    let root_name = root
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| root_text.clone());
    let root_rule = classify(&root, &root_name.to_lowercase(), true, OTHER);
    let created_at = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i64;
    let mut connection = store::connect(database)?;
    let transaction = connection.transaction()?;
    transaction.execute(
        "INSERT INTO scans (root, created_at, source) VALUES (?1, ?2, ?3)",
        params![root_text, created_at, source_text],
    )?;
    let scan_id = transaction.last_insert_rowid();
    let mut insert = transaction.prepare(INSERT_ENTRY)?;
    let mut update_folder = transaction.prepare(UPDATE_FOLDER)?;
    let root_id = insert.insert(params![
        scan_id,
        None::<i64>,
        root_name,
        root_name.to_lowercase(),
        root_text,
        true,
        0,
        0,
        root_rule.id,
        root_rule.category,
        false,
        false
    ])?;
    let mut roots = vec![Folder {
        id: root_id,
        path: root,
        children,
        rule: root_rule,
        bytes: 0,
        logical_bytes: 0,
        estimated: false,
    }];
    let mut progress = Progress {
        folders: 1,
        current_path: root_text.clone(),
        ..Progress::default()
    };
    on_progress(progress.clone());
    let mut last_update = Instant::now();
    let mut category_totals = BTreeMap::<&str, u64>::new();
    let mut seen_links = HashSet::new();
    let mut logical_bytes = 0u64;
    let mut estimated_files = 0u64;

    while let Some(folder) = roots.last_mut() {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        if last_update.elapsed() >= Duration::from_millis(120) {
            progress.current_path = display_path(&folder.path);
            on_progress(progress.clone());
            last_update = Instant::now();
        }
        let Some(next) = folder.children.next() else {
            let finished = roots.pop().expect("active folder exists");
            update_folder.execute(params![
                finished.bytes,
                finished.logical_bytes,
                finished.estimated,
                finished.id
            ])?;
            if let Some(parent) = roots.last_mut() {
                parent.bytes += finished.bytes;
                parent.logical_bytes += finished.logical_bytes;
                parent.estimated |= finished.estimated;
            }
            continue;
        };
        let Ok(next) = next else {
            progress.skipped += 1;
            continue;
        };
        let Ok(metadata) = next.metadata() else {
            progress.skipped += 1;
            continue;
        };
        if platform::boundary(&root_metadata, &metadata) {
            progress.skipped += 1;
            continue;
        }
        let path = next.path();
        let name = next.file_name();
        let name = name.to_string_lossy();
        if matches!(
            name.as_ref(),
            "index.sqlite3" | "index.sqlite3-wal" | "index.sqlite3-shm" | "cleanup.sqlite3" | "cleanup.sqlite3-wal" | "cleanup.sqlite3-shm"
        ) {
            let text = display_path(&path);
            let base = text.strip_suffix("-wal").or_else(|| text.strip_suffix("-shm")).unwrap_or(&text);
            if base == index_path || base == cleanup_path {
                continue;
            }
        }
        let key = name.to_lowercase();
        let directory = metadata.is_dir();
        let rule = classify(&path, &key, directory, folder.rule);
        let parent_id = folder.id;
        if directory {
            let Ok(children) = fs::read_dir(&path) else {
                progress.skipped += 1;
                continue;
            };
            let id = insert.insert(params![
                scan_id,
                parent_id,
                name,
                key,
                display_path(&path),
                true,
                0,
                0,
                rule.id,
                rule.category,
                false,
                false
            ])?;
            roots.push(Folder {
                id,
                path,
                children,
                rule,
                bytes: 0,
                logical_bytes: 0,
                estimated: false,
            });
            progress.folders += 1;
            continue;
        }
        if !metadata.is_file() {
            progress.skipped += 1;
            continue;
        }
        let offline = platform::offline(&metadata);
        let rule = if offline { CLOUD } else { rule };
        let usage = if offline {
            platform::Usage {
                bytes: 0,
                identity: None,
                estimated: true,
            }
        } else {
            platform::usage(&path, &metadata)
        };
        let shared = usage
            .identity
            .is_some_and(|identity| !seen_links.insert(identity));
        let bytes = if shared { 0 } else { usage.bytes };
        let logical = metadata.len();
        insert.execute(params![
            scan_id,
            parent_id,
            name,
            key,
            display_path(&path),
            false,
            bytes,
            logical,
            rule.id,
            rule.category,
            usage.estimated,
            shared
        ])?;
        folder.bytes += bytes;
        folder.logical_bytes += logical;
        folder.estimated |= usage.estimated;
        progress.files += 1;
        progress.bytes += bytes;
        logical_bytes += logical;
        estimated_files += u64::from(usage.estimated);
        *category_totals.entry(rule.category).or_default() += bytes;
    }
    drop(insert);
    drop(update_folder);
    if cancelled.load(Ordering::Relaxed) {
        return Ok(None);
    }
    for (category, bytes) in category_totals {
        transaction.execute(
            "INSERT INTO totals VALUES (?1, ?2, ?3)",
            params![scan_id, category, bytes],
        )?;
    }
    let duration_ms = started.elapsed().as_millis() as u64;
    let free_bytes = platform::free_space(Path::new(&root_text));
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
    let pruned = transaction.execute(
        "DELETE FROM scans WHERE id IN (SELECT id FROM scans ORDER BY id DESC LIMIT -1 OFFSET ?1)",
        [store::HISTORY_LIMIT],
    )?;
    transaction.commit()?;
    if pruned > 0 {
        let _ = connection.execute_batch("PRAGMA incremental_vacuum;");
    }
    on_progress(progress.clone());
    Ok(Some(Scan {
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
        duration_ms,
        free_bytes,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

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
        let aborted = run(&database, &root, &AtomicBool::new(true), |_| {}).unwrap();
        assert!(aborted.is_none());
        assert!(store::history(&database).unwrap().is_empty());

        let scan = run(&database, &root, &AtomicBool::new(false), |_| {})
            .unwrap()
            .unwrap();
        assert_eq!((scan.files, scan.folders), (3, 2));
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
            run(&database, root, &AtomicBool::new(false), |_| {})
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
