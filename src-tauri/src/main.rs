#![cfg_attr(all(not(debug_assertions), not(test)), windows_subsystem = "windows")]

mod analytics;
mod apps;
mod classify;
mod cleanup;
mod cleanup_state;
mod disk_benchmark;
mod disk_health;
mod games;
mod insights;
mod model;
mod preview;
mod profiles;
#[cfg(windows)]
mod notifications;
mod platform;
mod review;
mod scan;
mod store;
mod updates;

use model::{CategoryTotal, Comparison, Drive, FolderView, Progress, Scan};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};
use tauri::{ipc::Channel, Manager, State};

enum DiskOperation {
    Scan(Option<u32>, scan::Control),
    Benchmark(Arc<AtomicBool>),
    Duplicates(Arc<AtomicBool>),
    ClearHistory,
    InstallUpdate,
}

struct Engine {
    database: PathBuf,
    updater: Arc<updates::Updater>,
    current: Mutex<Option<DiskOperation>>,
    searches: Mutex<HashMap<String, Arc<AtomicBool>>>,
    catalog: Mutex<apps::Catalog>,
    removed_app: Mutex<Option<apps::InstalledApp>>,
    games: Mutex<Vec<games::Game>>,
    measuring: Mutex<Option<Arc<AtomicBool>>>,
    uninstalling: AtomicBool,
    cleanup: Arc<cleanup::Cleanup>,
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
async fn disk_health(engine:State<'_,Engine>) -> Result<Vec<disk_health::DiskHealth>, String> {
    let path=engine.database.clone();
    background(move||disk_health::snapshot(&path)).await
}

#[tauri::command]
async fn run_disk_benchmark(
    engine: State<'_, Engine>,
    drive: String,
    folder: Option<String>,
    options: Option<disk_benchmark::Options>,
    progress: Channel<disk_benchmark::Progress>,
) -> Result<Option<disk_benchmark::BenchmarkRun>, String> {
    let options=options.unwrap_or_default().validate()?;
    let cancelled = Arc::new(AtomicBool::new(false));
    {
        let mut current = engine.current.lock().map_err(|error| error.to_string())?;
        if current.is_some() {
            return Err("Дождись завершения текущей операции с диском.".into());
        }
        let measuring = engine.measuring.lock().map_err(|error| error.to_string())?;
        if measuring.is_some() {
            return Err("Дождись завершения замера приложений.".into());
        }
        *current = Some(DiskOperation::Benchmark(Arc::clone(&cancelled)));
    }
    let _ = progress.send(disk_benchmark::Progress::preparing());
    let database = engine.database.clone();
    let result = background(move || {
        let app_data = database.parent().ok_or("Не найдена папка данных Disk Inspector.")?;
        let result = disk_benchmark::run(&drive, folder.as_deref().map(Path::new), app_data, options, &cancelled,
            |update| progress.send(update).is_ok());
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        Ok(result?.map(|(volume, measurement)| {
            let history_saved = disk_benchmark::save(&database, &volume, &measurement).is_ok();
            disk_benchmark::BenchmarkRun { measurement, history_saved }
        }))
    }).await;
    *engine.current.lock().map_err(|error| error.to_string())? = None;
    result
}

#[tauri::command]
async fn disk_benchmark_history(
    engine: State<'_, Engine>,
    drive: String,
) -> Result<Vec<disk_benchmark::BenchmarkRecord>, String> {
    let database = engine.database.clone();
    background(move || {
        let volume = disk_benchmark::volume_key(&drive)?;
        disk_benchmark::history(&database, &volume)
            .map_err(|_| "Не удалось открыть историю замеров.".into())
    }).await
}

#[tauri::command]
async fn check_for_updates(engine: State<'_, Engine>) -> Result<updates::UpdateStatus, String> {
    let updater = Arc::clone(&engine.updater);
    background(move || updater.check()).await
}

#[tauri::command]
async fn download_update(
    engine: State<'_, Engine>,
    progress: Channel<updates::UpdateProgress>,
) -> Result<(), String> {
    let updater = Arc::clone(&engine.updater);
    background(move || updater.download(|update| progress.send(update).is_ok())).await
}

#[tauri::command]
async fn install_update(
    app: tauri::AppHandle,
    engine: State<'_, Engine>,
) -> Result<(), updates::InstallError> {
    let updater = Arc::clone(&engine.updater);
    restart_after_update(app, &engine, move || updater.install()).await
}

#[tauri::command]
fn update_exe_name_repair(engine: State<'_, Engine>) -> Option<updates::ExeNameRepair> {
    engine.updater.exe_name_repair()
}

#[tauri::command]
async fn repair_update_exe_name(
    app: tauri::AppHandle,
    engine: State<'_, Engine>,
) -> Result<(), updates::InstallError> {
    let updater = Arc::clone(&engine.updater);
    restart_after_update(app, &engine, move || updater.repair_exe_name()).await
}

async fn restart_after_update(
    app: tauri::AppHandle,
    engine: &Engine,
    work: impl FnOnce() -> Result<(), updates::InstallError> + Send + 'static,
) -> Result<(), updates::InstallError> {
    {
        let mut current = engine.current.lock().map_err(|error| error.to_string())?;
        let measuring = engine.measuring.lock().map_err(|error| error.to_string())?;
        if current.is_some() || measuring.is_some() || engine.uninstalling.load(Ordering::Acquire) {
            return Err("Дождись завершения текущей операции перед перезапуском.".into());
        }
        *current = Some(DiskOperation::InstallUpdate);
    }
    let result = tauri::async_runtime::spawn_blocking(work)
        .await
        .unwrap_or_else(|error| Err(error.to_string().into()));
    if result.is_ok() {
        app.exit(0);
    } else {
        *engine.current.lock().map_err(|error| error.to_string())? = None;
    }
    result
}

#[tauri::command]
async fn update_install_error(engine: State<'_, Engine>) -> Result<Option<String>, String> {
    let updater = Arc::clone(&engine.updater);
    background(move || Ok(updater.take_install_error())).await
}

#[tauri::command]
async fn open_update_download() -> Result<(), String> {
    background(updates::open_download).await
}

#[tauri::command]
fn cancel_disk_benchmark(engine: State<'_, Engine>) -> Result<(), String> {
    let current = engine.current.lock().map_err(|error| error.to_string())?;
    if let Some(DiskOperation::Benchmark(flag)) = current.as_ref() {
        flag.store(true, Ordering::Relaxed);
    }
    Ok(())
}

#[tauri::command]
async fn scan_history(engine: State<'_, Engine>) -> Result<Vec<Scan>, String> {
    let database = engine.database.clone();
    background(move || store::history(&database).map_err(|error| error.to_string())).await
}

#[tauri::command]
async fn search_reports(engine: State<'_, Engine>, search: String, limit: u32) -> Result<Vec<model::SearchHit>, String> {
    let database = engine.database.clone();
    background(move || store::search_reports(&database, &search, limit).map_err(|error| error.to_string())).await
}

#[tauri::command]
async fn stream_search_reports(engine: State<'_, Engine>, request_id: String, search: String,
    filters: Option<store::SearchFilters>, results: Channel<Vec<model::SearchHit>>) -> Result<(), String> {
    let cancelled = Arc::new(AtomicBool::new(false));
    {
        let mut active = engine.searches.lock().map_err(|error| error.to_string())?;
        if active.contains_key(&request_id) { return Err("Поиск уже запущен.".into()); }
        active.insert(request_id.clone(), cancelled.clone());
    }
    let database = engine.database.clone();
    let worker_flag = cancelled.clone();
    let result = background(move || {
        if results.send(Vec::new()).is_err() { return Ok(()); }
        store::stream_search(&database, &search, &filters.unwrap_or_default(), 301, worker_flag, |hits| results.send(hits).is_ok())
            .map_err(|error| error.to_string())
    }).await;
    engine.searches.lock().map_err(|error| error.to_string())?.remove(&request_id);
    if cancelled.load(Ordering::Relaxed) { Ok(()) } else { result }
}

#[tauri::command]
fn cancel_report_search(engine: State<'_, Engine>, request_id: String) {
    if let Ok(searches) = engine.searches.lock() {
        if let Some(flag) = searches.get(&request_id) { flag.store(true, Ordering::Relaxed); }
    }
}

#[tauri::command]
async fn clear_scan_history(engine: State<'_, Engine>) -> Result<usize, String> {
    {
        let mut current = engine.current.lock().map_err(|error| error.to_string())?;
        if current.is_some() { return Err("Дождись завершения текущей операции с диском.".into()); }
        *current = Some(DiskOperation::ClearHistory);
    }
    let database = engine.database.clone();
    let result = background(move || store::clear_history(&database).map_err(|error| error.to_string())).await;
    *engine.current.lock().map_err(|error| error.to_string())? = None;
    result
}

#[tauri::command]
async fn map_branches(engine: State<'_, Engine>, scan_id: i64, folder_id: i64) -> Result<Vec<model::MapBranch>, String> {
    let database = engine.database.clone();
    background(move || store::map_branches(&database, scan_id, folder_id).map_err(|error| error.to_string())).await
}

#[tauri::command]
async fn protected_folders(engine: State<'_, Engine>) -> Result<Vec<String>, String> {
    let database = engine.cleanup.database().to_owned();
    background(move || {
        let db = store::connect(&database).map_err(|error| error.to_string())?;
        cleanup_state::protected(&db).map_err(|error| error.to_string())
    }).await
}

#[tauri::command]
async fn set_protected_folder(engine: State<'_, Engine>, path: String, enabled: bool) -> Result<Vec<String>, String> {
    let database = engine.cleanup.database().to_owned();
    background(move || cleanup_state::set_protected(&database, &path, enabled)).await
}

#[tauri::command]
fn builtin_protection()->Vec<String>{cleanup_state::builtins()}

#[tauri::command]
async fn restore_file(engine: State<'_,Engine>,id:i64)->Result<(),String>{
    let cleanup=Arc::clone(&engine.cleanup);
    background(move ||cleanup.restore(id)).await
}

#[tauri::command]
async fn cleanup_journal(engine: State<'_, Engine>, before: Option<i64>) -> Result<Vec<cleanup_state::JournalEntry>, String> {
    let database = engine.cleanup.database().to_owned();
    background(move || cleanup_state::journal(&database, before).map_err(|error| error.to_string())).await
}

#[tauri::command]
async fn game_library(engine: State<'_, Engine>) -> Result<games::Library, String> {
    let database = engine.database.clone();
    let library = background(move || games::discover(&database)).await?;
    *engine.games.lock().map_err(|error| error.to_string())? = library.games.clone();
    Ok(library)
}

#[tauri::command]
async fn open_library_game(engine: State<'_, Engine>, id: String, launcher: bool) -> Result<(), String> {
    let game = engine.games.lock().map_err(|error| error.to_string())?.iter()
        .find(|game| game.id == id).cloned().ok_or("Обнови список игр и выбери игру снова.")?;
    background(move || games::open(&game, launcher)).await
}

#[tauri::command]
async fn game_details(engine:State<'_,Engine>,id:String)->Result<Vec<games::index::Part>,String>{
    let game=engine.games.lock().map_err(|e|e.to_string())?.iter().find(|g|g.id==id).cloned().ok_or("Обнови список игр.")?;
    let db=engine.database.clone();
    background(move ||games::index::parts(&db,&game.report.ok_or("Просканируй папку игры.")?).map_err(|e|e.to_string())).await
}

#[tauri::command]
async fn game_storage(engine:State<'_,Engine>,id:String)->Result<(),String>{
    let game=engine.games.lock().map_err(|e|e.to_string())?.iter().find(|g|g.id==id).cloned().ok_or("Обнови список игр.")?;
    background(move ||games::storage(&game)).await
}

#[tauri::command]
async fn scan_folder(
    app: tauri::AppHandle,
    engine: State<'_, Engine>,
    path: String,
    progress: Channel<Progress>,
    request_id: Option<u32>,
    gentle: Option<bool>,
    incremental: Option<bool>,
    adaptive: Option<bool>,
    excluded: Option<Vec<String>>,
) -> Result<Option<Scan>, String> {
    if path.trim().is_empty() {
        return Err("Выбери папку для сканирования.".into());
    }
    let control = scan::Control::new(gentle.unwrap_or(false));
    {
        let mut current = engine.current.lock().map_err(|error| error.to_string())?;
        if current.is_some() {
            return Err("Дождись завершения текущей операции с диском.".into());
        }
        *current = Some(DiskOperation::Scan(request_id, control.clone()));
    }
    let database = engine.database.clone();
    #[cfg(windows)]
    let owner = app.get_webview_window("main").and_then(|w| w.hwnd().ok()).map(|h| h.0 as usize);
    let result = background(move || {
        #[cfg(windows)]
        let last_sent = std::sync::atomic::AtomicU64::new(0);
        let control = control.configure(excluded.unwrap_or_default(), adaptive.unwrap_or(false), Path::new(&path));
        scan::run(&database, Path::new(&path), &control, incremental.unwrap_or(false), |update| {
            #[cfg(windows)]
            {
                use windows_sys::Win32::UI::WindowsAndMessaging::IsIconic;
                let elapsed = update.elapsed_ms;
                // Preserve startup and completion events. A minimized WebView
                // only needs an occasional snapshot, even during a long scan.
                if elapsed != 0 && !update.saving
                    && elapsed.saturating_sub(last_sent.load(Ordering::Relaxed)) < 1000
                    && owner.is_some_and(|handle| unsafe { IsIconic(handle as _) } != 0)
                {
                    return;
                }
                last_sent.store(elapsed, Ordering::Relaxed);
            }
            let _ = progress.send(update);
        })
        .map_err(|error| error.to_string())
    })
    .await;
    *engine.current.lock().map_err(|error| error.to_string())? = None;
    #[cfg(windows)]
    if let Ok(Some(report)) = &result {
        notifications::scan_finished(&app, report);
    }
    #[cfg(not(windows))]
    let _ = app;
    result
}

#[tauri::command]
fn pause_scan(engine: State<'_, Engine>, request_id: Option<u32>, paused: bool) -> Result<bool, String> {
    let current = engine.current.lock().map_err(|error| error.to_string())?;
    Ok(matches!(current.as_ref(), Some(DiskOperation::Scan(id, control)) if *id == request_id && control.pause(paused)))
}

#[tauri::command]
fn cancel_scan(engine: State<'_, Engine>, request_id: Option<u32>) -> Result<(), String> {
    let current = engine.current.lock().map_err(|error| error.to_string())?;
    if let Some(DiskOperation::Scan(id, control)) = current.as_ref() {
        if request_id.is_none() || *id == request_id { control.cancel(); }
    }
    Ok(())
}

#[tauri::command]
async fn scan_issues(engine: State<'_, Engine>, scan_id: i64) -> Result<Vec<scan::issues::IssueDetail>, String> {
    let database = engine.database.clone();
    background(move || scan::issues::load(&database, scan_id).map_err(|error| error.to_string())).await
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
async fn compare_scans(
    engine: State<'_, Engine>,
    before_id: i64,
    after_id: i64,
    folder_path: Option<String>,
    limit: u32,
) -> Result<Comparison, String> {
    let database = engine.database.clone();
    background(move || store::compare(&database, before_id, after_id, folder_path.as_deref(), limit)).await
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

#[tauri::command]
async fn reveal_folder(path: String) -> Result<(), String> {
    background(move || {
        let path = Path::new(&path);
        if !path.is_absolute() || !path.is_dir() {
            return Err("Папка недоступна или больше не существует.".into());
        }
        platform::reveal(path)
    }).await
}

#[tauri::command]
async fn prepare_file_cleanup(
    engine: State<'_, Engine>,
    scan_id: i64,
    entry_id: i64,
) -> Result<cleanup::Prepared, String> {
    let database = engine.database.clone();
    let cleanup = Arc::clone(&engine.cleanup);
    background(move || {
        let entry = store::report_file(&database, scan_id, entry_id).map_err(|error| match error {
            rusqlite::Error::QueryReturnedNoRows => "Этот файл недоступен для очистки из отчёта.".into(),
            _ => error.to_string(),
        })?;
        cleanup.prepare(&entry)
    })
    .await
}

#[tauri::command]
async fn recycle_report_file(
    engine: State<'_, Engine>,
    token: String,
    locker: Option<String>,
) -> Result<cleanup::Outcome, String> {
    let cleanup = Arc::clone(&engine.cleanup);
    background(move || cleanup.recycle(&token, locker.as_deref())).await
}

#[tauri::command]
async fn inspect_cleanup_item(
    engine: State<'_, Engine>,
    token: String,
) -> Result<cleanup::Prepared, String> {
    let cleanup = Arc::clone(&engine.cleanup);
    background(move || cleanup.inspect_queued(&token)).await
}

#[tauri::command]
async fn stage_cleanup(
    engine: State<'_, Engine>,
    scan_id: i64,
    entry_id: i64,
) -> Result<cleanup::Staged, String> {
    #[cfg(windows)]
    {
        let database = engine.database.clone();
        let cleanup = Arc::clone(&engine.cleanup);
        background(move || cleanup.stage(scan_id, store::cleanup_files(&database, scan_id, entry_id)?)).await
    }
    #[cfg(not(windows))]
    {
        let _ = (engine, scan_id, entry_id);
        Err("Очистка доступна в версии для Windows.".into())
    }
}

#[tauri::command]
async fn unstage_cleanup(engine: State<'_, Engine>, tokens: Vec<String>) -> Result<(), String> {
    #[cfg(windows)]
    {
        let cleanup = Arc::clone(&engine.cleanup);
        background(move || cleanup.remove(&tokens)).await
    }
    #[cfg(not(windows))]
    {
        let _ = (engine, tokens);
        Err("Очистка доступна в версии для Windows.".into())
    }
}

#[tauri::command]
async fn recycle_cleanup(
    engine: State<'_, Engine>,
    tokens: Vec<String>,
    progress: Channel<usize>,
) -> Result<Vec<cleanup::BatchItem>, String> {
    #[cfg(windows)]
    {
        if tokens.is_empty() || tokens.len() > store::CLEANUP_LIMIT {
            return Err("Проверь список файлов перед очисткой.".into());
        }
        let cleanup = Arc::clone(&engine.cleanup);
        background(move || {
            let completed = std::cell::Cell::new(0);
            cleanup.recycle_queue(tokens, |_| {
                completed.set(completed.get() + 1);
                let _ = progress.send(completed.get());
            })
        }).await
    }
    #[cfg(not(windows))]
    {
        let _ = (engine, tokens, progress);
        Err("Очистка доступна в версии для Windows.".into())
    }
}

#[tauri::command]
async fn installed_apps(engine: State<'_, Engine>) -> Result<apps::Catalog, String> {
    let catalog = background(|| Ok(apps::discover())).await?;
    *engine.catalog.lock().map_err(|error| error.to_string())? = catalog.clone();
    Ok(catalog)
}

#[tauri::command]
async fn app_icon(engine: State<'_, Engine>, app_id:String) -> Result<tauri::ipc::Response,String> {
    let app=engine.catalog.lock().map_err(|e|e.to_string())?.apps.iter()
        .find(|app|app.id==app_id).cloned().ok_or("Обнови список приложений.")?;
    background(move || {
        #[cfg(windows)]
        let image=apps::icons::read(&app).unwrap_or_default();
        #[cfg(not(windows))]
        let image={let _=app; Vec::<u8>::new()};
        Ok(tauri::ipc::Response::new(image))
    }).await
}

#[tauri::command]
async fn remaining_folders(engine: State<'_, Engine>, app_id:String) -> Result<apps::Remaining,String> {
    let app=engine.removed_app.lock().map_err(|e|e.to_string())?.as_ref()
        .filter(|app|app.id==app_id).cloned().ok_or("Нет сведений о последнем удалении.")?;
    let catalog=engine.catalog.lock().map_err(|e|e.to_string())?.clone();
    background(move || apps::remaining(&app,&catalog)).await
}

#[tauri::command]
async fn measure_apps(
    engine: State<'_, Engine>,
    app_id: Option<String>,
    progress: Channel<apps::MeasureUpdate>,
) -> Result<Vec<apps::AppSize>, String> {
    let catalog = engine
        .catalog
        .lock()
        .map_err(|error| error.to_string())?
        .clone();
    let cancelled = Arc::new(AtomicBool::new(false));
    {
        let disk = engine.current.lock().map_err(|error| error.to_string())?;
        if matches!(disk.as_ref(), Some(DiskOperation::Benchmark(_) | DiskOperation::Duplicates(_) | DiskOperation::InstallUpdate)) {
            return Err("Дождись завершения теста скорости или обновления.".into());
        }
        let mut current = engine.measuring.lock().map_err(|error| error.to_string())?;
        if current.is_some() {
            return Err("Измерение размеров приложений уже запущено.".into());
        }
        *current = Some(Arc::clone(&cancelled));
    }
    let result = background(move || {
        Ok(apps::measure(
            &catalog.apps,
            app_id.as_deref(),
            &cancelled,
            |update| {
                let _ = progress.send(update);
            },
        ))
    })
    .await;
    *engine.measuring.lock().map_err(|error| error.to_string())? = None;
    result
}

#[tauri::command]
fn cancel_measurement(engine: State<'_, Engine>) -> Result<(), String> {
    let current = engine.measuring.lock().map_err(|error| error.to_string())?;
    if let Some(flag) = current.as_ref() {
        flag.store(true, Ordering::Relaxed);
    }
    Ok(())
}

#[tauri::command]
async fn uninstall_app(
    engine: State<'_, Engine>,
    app_id: String,
) -> Result<apps::RemovalResult, String> {
    let before = engine
        .catalog
        .lock()
        .map_err(|error| error.to_string())?
        .apps
        .iter()
        .find(|app| app.id == app_id && app.action == "uninstall").cloned()
        .ok_or("Удаление этого приложения через программу недоступно.")?;
    if engine.uninstalling.swap(true, Ordering::AcqRel) {
        return Err("Сначала заверши уже запущенное удаление.".into());
    }
    let result = background(move || apps::uninstall(&app_id)).await;
    if matches!(&result, Ok(r) if matches!(r.status, "removed" | "pending")) {
        *engine.removed_app.lock().unwrap_or_else(|e|e.into_inner())=Some(before);
    }
    engine.uninstalling.store(false, Ordering::Release);
    result
}

#[tauri::command]
async fn open_apps_settings() -> Result<(), String> {
    background(apps::open_settings).await
}

#[tauri::command]
async fn app_folder(
    engine: State<'_, Engine>,
    app_id: String,
    location: usize,
    scan_id: i64,
) -> Result<Option<i64>, String> {
    let path = apps::path_for(
        &engine
            .catalog
            .lock()
            .map_err(|error| error.to_string())?
            .apps,
        &app_id,
        location,
    )?;
    let database = engine.database.clone();
    background(move || {
        store::find_folder(&database, scan_id, &platform::display_path(&path))
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
async fn reveal_app_folder(
    engine: State<'_, Engine>,
    app_id: String,
    location: usize,
) -> Result<(), String> {
    let path = apps::path_for(
        &engine
            .catalog
            .lock()
            .map_err(|error| error.to_string())?
            .apps,
        &app_id,
        location,
    )?;
    background(move || platform::reveal(&path)).await
}

#[tauri::command]
async fn review_scan(engine: State<'_, Engine>, scan_id: i64) -> Result<review::Review, String> {
    let database = engine.database.clone();
    let rules = engine.cleanup.database().to_owned();
    let catalog = engine.catalog.lock().map_err(|e| e.to_string())?.clone();
    background(move || review::recommendations(&database, &rules, scan_id, catalog)).await
}

#[tauri::command]
async fn find_duplicates(
    engine: State<'_, Engine>,
    scan_id: i64,
    scope: Option<i64>,
    minimum: u64,
    progress: Channel<usize>,
) -> Result<Option<review::Matches>, String> {
    let flag = Arc::new(AtomicBool::new(false));
    {
        let mut current = engine.current.lock().map_err(|e| e.to_string())?;
        if current.is_some() || engine.measuring.lock().map_err(|e| e.to_string())?.is_some() {
            return Err("Дождись завершения текущей операции с диском.".into());
        }
        *current = Some(DiskOperation::Duplicates(flag.clone()));
    }
    let database = engine.database.clone();
    let worker = flag.clone();
    let result = background(move || {
        review::duplicates(&database, scan_id, scope, minimum, worker, |n| progress.send(n).is_ok())
    })
    .await;
    *engine.current.lock().map_err(|e| e.to_string())? = None;
    if flag.load(Ordering::Relaxed) {
        Ok(None)
    } else {
        result.map(Some)
    }
}

#[tauri::command]
fn cancel_duplicates(engine: State<'_, Engine>) -> Result<(), String> {
    if let Some(DiskOperation::Duplicates(flag)) = engine.current.lock().map_err(|e| e.to_string())?.as_ref() {
        flag.store(true, Ordering::Relaxed);
    }
    Ok(())
}

#[tauri::command]
async fn preview_duplicate(
    engine: State<'_, Engine>,
    scan_id: i64,
    entry_id: i64,
) -> Result<tauri::ipc::Response, String> {
    let database = engine.database.clone();
    background(move || review::preview(&database, scan_id, entry_id))
        .await
        .map(tauri::ipc::Response::new)
}

#[tauri::command]
async fn stage_selection(
    engine: State<'_, Engine>,
    scan_id: i64,
    selection: Vec<cleanup::Selection>,
) -> Result<cleanup::Staged, String> {
    #[cfg(windows)]
    {
        let database = engine.database.clone();
        let cleanup = engine.cleanup.clone();
        background(move || cleanup.stage_selection(&database, scan_id, selection)).await
    }
    #[cfg(not(windows))]
    {
        let _ = (engine, scan_id, selection);
        Err("Очистка доступна в версии для Windows.".into())
    }
}

#[tauri::command]
async fn entry_properties(engine: State<'_, Engine>, scan_id: i64, entry_id: i64) -> Result<(), String> {
    let db = engine.database.clone();
    background(move || {
        let path = store::entry_path(&db, scan_id, entry_id).map_err(|e| e.to_string())?;
        if !Path::new(&path).exists() {
            return Err("Объект больше не существует.".into());
        }
        #[cfg(windows)]
        {
            use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
            use windows_sys::Win32::UI::Shell::{SHObjectProperties, SHOP_FILEPATH};
            let name: Vec<u16> = path.encode_utf16().chain([0]).collect();
            unsafe {
                CoInitializeEx(None, COINIT_APARTMENTTHREADED)
                    .ok()
                    .map_err(|e| e.to_string())?;
                let ok = SHObjectProperties(
                    std::ptr::null_mut(),
                    SHOP_FILEPATH as u32,
                    name.as_ptr(),
                    std::ptr::null(),
                );
                CoUninitialize();
                if ok != 0 {
                    return Ok(());
                }
            }
        }
        Err("Не удалось открыть свойства в Windows.".into())
    })
    .await
}

#[tauri::command]
async fn pin_report(engine: State<'_, Engine>, scan_id: i64, pinned: bool) -> Result<Vec<Scan>,String> {
    {
        let mut current = engine.current.lock().map_err(|e|e.to_string())?;
        if current.is_some() {return Err("Дождись завершения текущей операции.".into());}
        *current = Some(DiskOperation::ClearHistory);
    }
    let db=engine.database.clone();
    let result=background(move || insights::pin(&db,scan_id,pinned)).await;
    *engine.current.lock().map_err(|e|e.to_string())?=None;
    result
}

#[tauri::command]
async fn analyze_report(engine: State<'_, Engine>, scan_id:i64, days:i64) -> Result<analytics::Analysis, String> {
    let db = engine.database.clone();
    let rules = engine.cleanup.database().to_owned();
    let catalog = engine.catalog.lock().map_err(|e| e.to_string())?.clone();
    background(move || analytics::analyze(&db, &rules, scan_id, catalog, days)).await
}

#[tauri::command]
async fn photo_candidates(engine: State<'_, Engine>, scan_id:i64) -> Result<analytics::Photos, String> {
    let db = engine.database.clone();
    let rules = engine.cleanup.database().to_owned();
    background(move || analytics::photos(&db, &rules, scan_id)).await
}

#[tauri::command]
async fn transfer_settings(app:tauri::AppHandle,data:Option<String>)->Result<Option<String>,String>{
    background(move||profiles::backup(app,data)).await
}

#[tauri::command]
async fn history_profile(app:tauri::AppHandle,engine:State<'_,Engine>,action:String,paths:Option<Vec<String>>)->Result<profiles::Profile,String>{
    let db=engine.database.clone();
    background(move||profiles::profile(app,&db,&action,paths.unwrap_or_default())).await
}

#[tauri::command]
async fn merge_protection(engine:State<'_,Engine>,paths:Vec<String>)->Result<(),String>{
    let db=engine.cleanup.database().to_owned();
    background(move||cleanup_state::merge(&db,paths)).await
}

#[tauri::command]
async fn save_analytics(app: tauri::AppHandle, format:String, data:String) -> Result<Option<String>, String> {
    background(move || analytics::export(app, format, data)).await
}

#[tauri::command]
async fn duplicate_folders(engine: State<'_, Engine>, scan_id:i64, progress:Channel<usize>) -> Result<Option<analytics::Copies>,String> {
    let flag = Arc::new(AtomicBool::new(false));
    {
        let mut current = engine.current.lock().map_err(|e| e.to_string())?;
        if current.is_some() || engine.measuring.lock().map_err(|e| e.to_string())?.is_some() {
            return Err("Дождись завершения текущей операции с диском.".into());
        }
        *current = Some(DiskOperation::Duplicates(flag.clone()));
    }
    let db = engine.database.clone();
    let rules = engine.cleanup.database().to_owned();
    let worker = flag.clone();
    let result = background(move || analytics::folders(&db, &rules, scan_id, worker, |n| {
        let _ = progress.send(n);
    })).await;
    *engine.current.lock().map_err(|e| e.to_string())? = None;
    if flag.load(Ordering::Relaxed) { Ok(None) } else { result.map(Some) }
}

#[tauri::command]
async fn usage_history(engine: State<'_, Engine>, scan_id:i64) -> Result<Vec<insights::Sample>,String> {
    let db=engine.database.clone();
    background(move || insights::samples(&db,scan_id)).await
}

#[tauri::command]
async fn developer_items(engine: State<'_, Engine>, scan_id:i64) -> Result<Vec<insights::Project>,String> {
    let db=engine.database.clone();
    background(move || insights::projects(&db,scan_id)).await
}

#[tauri::command]
async fn preview_text(engine: State<'_, Engine>, scan_id:i64, entry_id:i64) -> Result<preview::Snippet,String> {
    let db=engine.database.clone();
    background(move || preview::text(&db,scan_id,entry_id)).await
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .register_asynchronous_uri_scheme_protocol("inspector-video", |ctx,request,responder| {
            let engine=ctx.app_handle().try_state::<Engine>();
            let db=engine.filter(|_|ctx.webview_label()=="main").map(|state|state.database.clone());
            tauri::async_runtime::spawn_blocking(move || {
                let response=db.and_then(|path|preview::video(&path,&request)).unwrap_or_else(||
                    tauri::http::Response::builder().status(404).body(Vec::<u8>::new()).unwrap());
                responder.respond(response);
            });
        })
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::Destroyed) && window.label() == "main" {
                if let Some(engine) = window.try_state::<Engine>() {
                    let _ = cancel_scan(engine, None);
                }
            }
        })
        .setup(|app| {
            let directory = if let Some(path) = std::env::var_os("DISK_INSPECTOR_PROFILE_DIR") {
                let path = PathBuf::from(path);
                if !path.is_absolute() {
                    return Err("DISK_INSPECTOR_PROFILE_DIR must be an absolute path".into());
                }
                path
            } else {
                app.path().app_local_data_dir()?
            };
            std::fs::create_dir_all(&directory)?;
            let database = profiles::database(&directory);
            store::initialize(&database)?;
            let cleanup_database = directory.join("cleanup.sqlite3");
            cleanup_state::initialize(&cleanup_database)?;
            app.manage(Engine {
                database,
                updater: Arc::new(updates::Updater::new(directory.join("updates"))),
                current: Mutex::new(None),
                searches: Mutex::new(HashMap::new()),
                removed_app: Mutex::new(None),
                catalog: Mutex::new(apps::Catalog::default()),
                games: Mutex::new(Vec::new()),
                measuring: Mutex::new(None),
                uninstalling: AtomicBool::new(false),
                cleanup: Arc::new(cleanup::Cleanup::new(cleanup_database)),
            });
            // Keep WebView settings and SQLite together for both normal and isolated profiles.
            let window = app.config().app.windows.iter().find(|cfg|cfg.label=="main")
                .ok_or("Missing main window configuration")?;
            tauri::WebviewWindowBuilder::from_config(app,window)?
                .data_directory(directory)
                .build()?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            pin_report,
            usage_history,
            analyze_report,
            photo_candidates,
            duplicate_folders,
            save_analytics,
            history_profile,
            merge_protection,
            transfer_settings,
            developer_items,
            preview_text,
            review_scan,
            find_duplicates,
            cancel_duplicates,
            preview_duplicate,
            stage_selection,
            entry_properties,
            list_drives,
            disk_health,
            run_disk_benchmark,
            disk_benchmark_history,
            check_for_updates,
            download_update,
            install_update,
            update_exe_name_repair,
            repair_update_exe_name,
            update_install_error,
            open_update_download,
            cancel_disk_benchmark,
            scan_history,
            clear_scan_history,
            search_reports,
            stream_search_reports,
            cancel_report_search,
            map_branches,
            protected_folders,
            set_protected_folder,
            cleanup_journal,
            restore_file,
            builtin_protection,
            game_library,
            game_details,
            game_storage,
            open_library_game,
            scan_folder,
            cancel_scan,
            pause_scan,
            scan_categories,
            scan_issues,
            folder_view,
            compare_scans,
            reveal_entry,
            reveal_folder,
            prepare_file_cleanup,
            recycle_report_file,
            inspect_cleanup_item,
            stage_cleanup,
            unstage_cleanup,
            recycle_cleanup,
            installed_apps,
            app_icon,
            remaining_folders,
            measure_apps,
            cancel_measurement,
            uninstall_app,
            open_apps_settings,
            app_folder,
            reveal_app_folder,
        ])
        .run(tauri::generate_context!())
        .expect("Disk Inspector could not start");
}
