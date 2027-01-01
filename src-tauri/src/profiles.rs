use crate::{cleanup_state, store};
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
use tauri_plugin_dialog::DialogExt;

const ARCHIVE: &str = "from-1.5.sqlite3";
const FLAG: &str = "use-imported-history";
const MAX: u64 = 1024 * 1024;
fn err(e: impl ToString) -> String {
    e.to_string()
}

pub fn database(dir: &Path) -> PathBuf {
    if dir.join(FLAG).is_file() && dir.join(ARCHIVE).is_file() {
        dir.join(ARCHIVE)
    } else {
        dir.join("index.sqlite3")
    }
}

pub fn backup(app: tauri::AppHandle, data: Option<String>) -> Result<Option<String>, String> {
    let picker = app.dialog().file().add_filter("Disk Inspector", &["json"]);
    if let Some(data) = data {
        if data.len() > MAX as usize {
            return Err("Слишком большой файл настроек.".into());
        }
        let Some(file) = picker
            .set_title("Сохранить настройки")
            .set_file_name("Disk-Inspector-settings.json")
            .blocking_save_file()
        else {
            return Ok(None);
        };
        let mut path = file.into_path().map_err(err)?;
        if path.extension().is_none() {
            path.set_extension("json");
        }
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        {
            return Err("Выбери расширение .json.".into());
        }
        crate::analytics::save(&path, &data)?;
        Ok(Some(crate::platform::display_path(&path)))
    } else {
        let Some(file) = picker
            .set_title("Выбрать резервную копию настроек")
            .blocking_pick_file()
        else {
            return Ok(None);
        };
        use std::io::Read;
        let mut data = String::new();
        fs::File::open(file.into_path().map_err(err)?)
            .map_err(err)?
            .take(MAX + 1)
            .read_to_string(&mut data)
            .map_err(err)?;
        if data.len() > MAX as usize {
            return Err("Размер файла превышает 1 МиБ.".into());
        }
        Ok(Some(data))
    }
}

fn readonly(path: &Path) -> Result<Connection, String> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(err)?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")
        .map_err(err)?;
    Ok(db)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    stable: bool,
    available: bool,
    imported: bool,
    active: bool,
    next: bool,
    scans: i64,
    folders: Vec<String>,
    settings: Option<String>,
    warning: Option<String>,
}

// Snapshot the closed 1.5 profile using SQLite, including committed WAL pages.
// No version of this code opens the stable index for writing.
fn snapshot(dir: &Path, source: &Path) -> Result<(), String> {
    let src = readonly(&source.join("index.sqlite3"))?;
    let target = dir.join(ARCHIVE);
    if target.exists() {
        return Err("История уже скопирована.".into());
    }
    let pages: u64 = src
        .query_row("PRAGMA page_count", [], |row| row.get(0))
        .map_err(err)?;
    let page_size: u64 = src
        .query_row("PRAGMA page_size", [], |row| row.get(0))
        .map_err(err)?;
    let required = pages.saturating_mul(page_size);
    if crate::platform::free_space(dir)
        .is_some_and(|available| available < required.saturating_add(32 * MAX))
    {
        return Err(format!(
            "Для копии нужно не менее {} МиБ свободного места.",
            required.div_ceil(MAX) + 32
        ));
    }
    // A previous interrupted import must not block a retry or supply stale WAL pages.
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let scratch = dir.join(format!("snapshot-{}-{stamp}", std::process::id()));
    fs::create_dir(&scratch).map_err(err)?;
    let partial = scratch.join("index.sqlite3");
    let result = (|| {
        src.backup("main", &partial, None).map_err(err)?;
        store::initialize(&partial).map_err(err)?;
        let db = store::connect(&partial).map_err(err)?;
        let check: String = db
            .query_row("PRAGMA quick_check", [], |row| row.get(0))
            .map_err(err)?;
        if check != "ok" {
            return Err("Проверка копии базы не пройдена.".into());
        }
        db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .map_err(err)?;
        drop(db);
        // Hard links are create-only, including during simultaneous imports.
        fs::hard_link(&partial, &target).map_err(err)
    })();
    let _ = fs::remove_dir_all(&scratch);
    result
}

fn legacy_settings(app: &tauri::AppHandle, source: &Path, dir: &Path) -> Result<String, String> {
    if std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").is_some() {
        return Err(
            "WebView2 запущен с переопределённым профилем. Перенос внешнего вида пропущен.".into(),
        );
    }
    let relative = Path::new("EBWebView/Default/Local Storage/leveldb");
    let original = source.join(relative);
    if !original.is_dir() {
        return Err("Локальные настройки WebView2 версии 1.5 не найдены.".into());
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let scratch = dir.join(format!("import-webview-{}-{stamp}", std::process::id()));
    fs::create_dir(&scratch).map_err(err)?;
    let result = (|| {
        let target = scratch.join(relative);
        fs::create_dir_all(&target).map_err(err)?;
        let mut bytes = 0;
        for entry in fs::read_dir(original).map_err(err)? {
            let entry = entry.map_err(err)?;
            if !entry.file_type().map_err(err)?.is_file() || entry.file_name() == "LOCK" {
                continue;
            }
            bytes += entry.metadata().map_err(err)?.len();
            if bytes > 32 * MAX {
                return Err("Хранилище настроек больше 32 МиБ.".into());
            }
            fs::copy(entry.path(), target.join(entry.file_name())).map_err(err)?;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let view = tauri::WebviewWindowBuilder::new(
            app,
            "import-settings",
            tauri::WebviewUrl::App("transfer.html".into()),
        )
        .visible(false)
        .skip_taskbar(true)
        .data_directory(scratch.clone())
        .on_document_title_changed(move |_, title| {
            if let Some(value) = title.strip_prefix("DI-PREFS:") {
                let _ = tx.send(value.to_string());
            }
        })
        .build()
        .map_err(err)?;
        let prefs = rx.recv_timeout(Duration::from_secs(12));
        let _ = view.destroy();
        prefs.map_err(|_| "Не удалось прочитать оформление 1.5.0.".to_string())
    })();
    for _ in 0..15 {
        if fs::remove_dir_all(&scratch).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    result
}

// Publish the copy before the final (transactional) protection merge. On failure
// remove only the files created by this import, leaving both old profiles intact.
fn import(dir: &Path, source: &Path, paths: Vec<String>) -> Result<(), String> {
    let flag = dir.join(FLAG);
    if flag.try_exists().map_err(err)? {
        return Err("Проверь выбранную историю перед повторным переносом.".into());
    }
    snapshot(dir, source)?;
    let result = fs::File::create_new(&flag).map_err(err).and_then(|file| {
        drop(file);
        let merged = cleanup_state::merge(&dir.join("cleanup.sqlite3"), paths);
        if merged.is_err() {
            fs::remove_file(&flag).map_err(err)?;
        }
        merged
    });
    if result.is_err() {
        fs::remove_file(dir.join(ARCHIVE)).map_err(err)?;
    }
    result
}

pub fn profile(app: tauri::AppHandle, db: &Path, action: &str, paths: Vec<String>) -> Result<Profile, String> {
    let dir = db.parent().ok_or("Профиль недоступен.")?;
    let source = dir.with_file_name("local.diskinspector.desktop");
    let stable = source == dir;
    if stable && action != "status" {
        return Err("Выбери отдельную папку тестового профиля.".into());
    }
    let available = !stable && source.join("index.sqlite3").is_file();
    let mut warning = None;
    let mut settings = None;
    let mut folders = Vec::new();
    let mut scans = 0;
    match action {
        "inspect" if available => {
            scans = readonly(&source.join("index.sqlite3"))?
                .query_row("SELECT count(*) FROM scans", [], |r| r.get(0))
                .map_err(err)?;
            if source.join("cleanup.sqlite3").is_file() {
                folders = cleanup_state::protected(&readonly(&source.join("cleanup.sqlite3"))?)
                    .map_err(err)?;
            }
            match legacy_settings(&app, &source, dir) {
                Ok(s) => settings = Some(s),
                Err(e) => warning = Some(e),
            }
        }
        "copy" if available => import(dir, &source, paths)?,
        "imported" if dir.join(ARCHIVE).is_file() => {
            fs::write(dir.join(FLAG), b"1").map_err(err)?
        }
        "original" => {
            if dir.join(FLAG).exists() {
                fs::remove_file(dir.join(FLAG)).map_err(err)?;
            }
        }
        "status" => {}
        _ => return Err("Профиль не найден. Закрой 1.5.0 и проверь расположение данных.".into()),
    }
    Ok(Profile {
        stable,
        available,
        imported: dir.join(ARCHIVE).is_file(),
        active: db == dir.join(ARCHIVE),
        next: database(dir) == dir.join(ARCHIVE),
        scans,
        folders,
        settings,
        warning,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_import_rolls_back_protection_and_allows_retry() {
        let dir = std::env::temp_dir().join(format!("di-profile-retry-{}", std::process::id()));
        let src = dir.join("stable");
        fs::create_dir_all(&src).unwrap();
        store::initialize(&database(&src)).unwrap();
        let cleanup = dir.join("cleanup.sqlite3");
        cleanup_state::initialize(&cleanup).unwrap();
        let prior = dir.join("prior").to_string_lossy().to_string();
        let new = dir.join("new").to_string_lossy().to_string();
        cleanup_state::merge(&cleanup, vec![prior.clone()]).unwrap();
        assert!(import(&dir, &src, vec![new.clone(), "relative".into()]).is_err());
        assert!(!dir.join(FLAG).exists() && !dir.join(ARCHIVE).exists());
        assert_eq!(cleanup_state::protected(&store::connect(&cleanup).unwrap()).unwrap(), vec![prior]);
        import(&dir, &src, vec![new]).unwrap();
        assert_eq!(database(&dir), dir.join(ARCHIVE));
        assert_eq!(cleanup_state::protected(&store::connect(&cleanup).unwrap()).unwrap().len(), 2);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn imports_snapshot_without_overwriting_either_history() {
        let dir = std::env::temp_dir().join(format!("di-profiles-{}", std::process::id()));
        let stable = dir.join("stable");
        fs::create_dir_all(&stable).unwrap();
        let src = database(&stable);
        store::initialize(&src).unwrap();
        store::initialize(&database(&dir)).unwrap();
        let conn = store::connect(&src).unwrap();
        conn.execute(
            "INSERT INTO scans(id,root,created_at) VALUES (9,'demo',1)",
            [],
        )
        .unwrap();
        let interrupted = dir.join("import-in-progress.sqlite3");
        fs::write(&interrupted, b"leave unrelated bytes alone").unwrap();
        snapshot(&dir, &stable).unwrap();
        assert_eq!(
            fs::read(&interrupted).unwrap(),
            b"leave unrelated bytes alone"
        );
        assert!(snapshot(&dir, &stable).is_err());
        assert!(store::history(&database(&dir)).unwrap().is_empty());
        fs::write(dir.join(FLAG), "1").unwrap();
        assert_eq!(store::history(&database(&dir)).unwrap()[0].id, 9);
        store::clear_history(&database(&dir)).unwrap();
        assert_eq!(store::history(&src).unwrap().len(), 1);
        drop(conn);
        fs::remove_dir_all(dir).unwrap();
    }
}
