#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod classify;
mod model;
mod platform;
mod scan;
mod store;

use model::{CategoryTotal, Drive, FolderView, Progress, Scan};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};
use tauri::{ipc::Channel, Manager, State};

struct Engine {
    database: PathBuf,
    current: Mutex<Option<Arc<AtomicBool>>>,
}

async fn background<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn list_drives() -> Result<Vec<Drive>, String> {
    background(|| Ok(platform::drives())).await
}

#[tauri::command]
async fn scan_history(engine: State<'_, Engine>) -> Result<Vec<Scan>, String> {
    let database = engine.database.clone();
    background(move || store::history(&database).map_err(|error| error.to_string())).await
}

#[tauri::command]
async fn scan_folder(
    engine: State<'_, Engine>,
    path: String,
    progress: Channel<Progress>,
) -> Result<Option<Scan>, String> {
    if path.trim().is_empty() {
        return Err("Выбери папку для сканирования.".into());
    }
    let cancelled = Arc::new(AtomicBool::new(false));
    {
        let mut current = engine.current.lock().map_err(|error| error.to_string())?;
        if current.is_some() {
            return Err("Сканирование уже запущено.".into());
        }
        *current = Some(Arc::clone(&cancelled));
    }
    let database = engine.database.clone();
    let result = background(move || {
        scan::run(&database, Path::new(&path), &cancelled, |update| {
            let _ = progress.send(update);
        })
        .map_err(|error| error.to_string())
    })
    .await;
    *engine.current.lock().map_err(|error| error.to_string())? = None;
    result
}

#[tauri::command]
fn cancel_scan(engine: State<'_, Engine>) -> Result<(), String> {
    let current = engine.current.lock().map_err(|error| error.to_string())?;
    if let Some(flag) = current.as_ref() {
        flag.store(true, Ordering::Relaxed);
    }
    Ok(())
}

#[tauri::command]
async fn scan_categories(
    engine: State<'_, Engine>,
    scan_id: i64,
) -> Result<Vec<CategoryTotal>, String> {
    let database = engine.database.clone();
    background(move || store::categories(&database, scan_id).map_err(|error| error.to_string()))
        .await
}

#[tauri::command]
async fn folder_view(
    engine: State<'_, Engine>,
    scan_id: i64,
    folder_id: i64,
    search: String,
    category: Option<String>,
    limit: u32,
) -> Result<FolderView, String> {
    let database = engine.database.clone();
    background(move || {
        store::folder_view(
            &database,
            scan_id,
            folder_id,
            &search,
            category.as_deref(),
            limit,
        )
        .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
async fn reveal_entry(
    engine: State<'_, Engine>,
    scan_id: i64,
    entry_id: i64,
) -> Result<(), String> {
    let database = engine.database.clone();
    background(move || {
        let path =
            store::entry_path(&database, scan_id, entry_id).map_err(|error| error.to_string())?;
        platform::reveal(Path::new(&path))
    })
    .await
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let directory = app.path().app_local_data_dir()?;
            std::fs::create_dir_all(&directory)?;
            let database = directory.join("index.sqlite3");
            store::initialize(&database)?;
            app.manage(Engine {
                database,
                current: Mutex::new(None),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_drives,
            scan_history,
            scan_folder,
            cancel_scan,
            scan_categories,
            folder_view,
            reveal_entry,
        ])
        .run(tauri::generate_context!())
        .expect("Disk Inspector could not start");
}
