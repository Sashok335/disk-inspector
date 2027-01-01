use crate::model::Entry;
use serde::Serialize;
use std::path::PathBuf;

#[cfg(windows)]
use std::sync::Mutex;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::local_fixed;

#[derive(serde::Deserialize)]
#[serde(rename_all="camelCase")]
pub struct Selection {
    pub id: i64,
    pub keep: Option<i64>,
    pub hash: Option<String>,
}

#[cfg(windows)]
use crate::{cleanup_state, platform, store::{self, CLEANUP_LIMIT}};
#[cfg(windows)]
use std::collections::{HashMap, HashSet};

pub struct Cleanup {
    database: PathBuf,
    #[cfg(windows)]
    state: Mutex<WindowsCleanup>,
}

#[cfg(windows)]
#[derive(Default)]
struct WindowsCleanup {
    pending: Option<windows::Pending>,
    queue: HashMap<String, windows::Pending>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueuedFile {
    pub(crate) token: String,
    scan_id: i64,
    entry: Entry,
    keeper: Option<String>,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Staged {
    pub(crate) files: Vec<QueuedFile>,
    already_queued: usize,
    pub(crate) skipped: usize,
    first_error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchItem {
    token: String,
    recycled: bool,
    locked: bool,
    error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Prepared {
    pub token: String,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lockers: Option<Vec<Locker>>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Locker {
    key: String,
    pid: u32,
    name: String,
    can_stop: bool,
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum Outcome {
    #[cfg(windows)]
    Recycled,
    #[cfg(windows)]
    Locked { lockers: Vec<Locker> },
}

impl Cleanup {
    pub fn new(database: PathBuf) -> Self {
        Self { database, #[cfg(windows)] state: Mutex::default() }
    }

    pub fn restore(&self,id:i64)->Result<(),String>{
        #[cfg(windows)]
        {
            let _guard=self.state.lock().map_err(|e|e.to_string())?;
            windows::restore(&self.database,id)
        }
        #[cfg(not(windows))]
        {let _=id;Err("Восстановление доступно в Windows.".into())}
    }

    pub fn database(&self) -> &std::path::Path {
        &self.database
    }

    #[cfg(windows)]
    fn check_protection(file: &windows::Pending, rules: &[String]) -> Result<(), String> {
        let path = platform::display_path(file.path());
        if let Some(folder) = cleanup_state::protected_by(&path, rules) {
            return Err(format!("Папка защищена от очистки: {folder}"));
        }
        Ok(())
    }

    #[cfg(windows)]
    fn reserved(state: &WindowsCleanup, path: &str) -> bool {
        state.queue.values().filter_map(|file| file.guard.as_ref())
            .any(|guard| guard.keeper.path.to_lowercase() == path.to_lowercase())
    }

    #[cfg(windows)]
    fn recycle_logged(&self, file: &mut windows::Pending, locker: Option<&str>) -> Result<Outcome, String> {
        let mut db = store::connect(&self.database).map_err(|error| error.to_string())?;
        let path = platform::display_path(file.path());
        let id = cleanup_state::begin(&db, &path, file.reported_bytes).map_err(|error| error.to_string())?;
        // Serialize the final protection check with rule changes across app instances.
        let check = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|error| error.to_string())?;
        let rules = cleanup_state::effective(&check).map_err(|error| error.to_string())?;
        let protection = Self::check_protection(file, &rules);
        let blocked = protection.is_err();
        let result = protection.and_then(|_| file.recycle(locker));
        let (status, detail) = match &result {
            Ok(Outcome::Recycled) => ("recycled", None),
            Ok(Outcome::Locked { .. }) => ("locked", Some("Файл используется программой.")),
            Err(error) => (if blocked { "protected" } else { "failed" }, Some(error.as_str())),
        };
        if matches!(&result, Ok(Outcome::Recycled)) {
            let _=check.execute("INSERT INTO recycle_receipts(journal_id,identity) VALUES (?1,?2)",rusqlite::params![id,file.receipt()]);
        }
        // If recording fails after a move, the durable pending row reports an unknown result.
        let _ = cleanup_state::finish(&check, id, status, detail).and_then(|_| check.commit());
        result
    }

    pub fn prepare(&self, entry: &Entry) -> Result<Prepared, String> {
        #[cfg(windows)]
        {
            let mut state = self.state.lock().map_err(|error| error.to_string())?;
            let (pending, prepared) = windows::Pending::from_report(entry)?;
            let db = store::connect(&self.database).map_err(|error| error.to_string())?;
            Self::check_protection(&pending, &cleanup_state::effective(&db).map_err(|error| error.to_string())?)?;
            if Self::reserved(&state, &prepared.path) {
                return Err("Эта копия нужна для проверки дубликатов в очереди.".into());
            }
            if state.queue.values().any(|file| file.path() == pending.path()) {
                return Err("Этот файл уже в очереди. Проверь его в разделе «Очистка».".into());
            }
            state.pending = Some(pending);
            Ok(prepared)
        }
        #[cfg(not(windows))]
        {
            let _ = entry;
            Err("Перемещение в Корзину доступно в версии для Windows.".into())
        }
    }

    pub fn recycle(&self, token: &str, locker: Option<&str>) -> Result<Outcome, String> {
        #[cfg(windows)]
        {
            let mut state = self.state.lock().map_err(|error| error.to_string())?;
            if let Some(file) = state.queue.get_mut(token) {
                let result = self.recycle_logged(file, locker)?;
                if matches!(result, Outcome::Recycled) {
                    state.queue.remove(token);
                }
                return Ok(result);
            }
            if state.pending.as_ref().is_some_and(|p| Self::reserved(&state, &platform::display_path(p.path()))) {
                return Err("Эта копия нужна для проверки дубликатов в очереди.".into());
            }
            let pending = state.pending
                .as_mut()
                .filter(|item| item.token == token)
                .ok_or("Подтверждение устарело. Открой карточку файла снова.")?;
            let result = self.recycle_logged(pending, locker)?;
            if matches!(result, Outcome::Recycled) {
                state.pending = None;
            }
            Ok(result)
        }
        #[cfg(not(windows))]
        {
            let _ = (token, locker);
            Err("Перемещение в Корзину доступно в версии для Windows.".into())
        }
    }

    pub fn inspect_queued(&self, token: &str) -> Result<Prepared, String> {
        #[cfg(windows)]
        {
            let mut state = self.state.lock().map_err(|error| error.to_string())?;
            let file = state.queue.get_mut(token).ok_or("Файл уже отсутствует в очереди.")?;
            let db = store::connect(&self.database).map_err(|error| error.to_string())?;
            Self::check_protection(file, &cleanup_state::effective(&db).map_err(|error| error.to_string())?)?;
            file.inspect()
        }
        #[cfg(not(windows))]
        {
            let _ = token;
            Err("Очистка доступна в версии для Windows.".into())
        }
    }

    #[cfg(windows)]
    pub fn stage(&self, scan_id: i64, entries: Vec<Entry>) -> Result<Staged, String> {
        self.stage_with_guards(scan_id, entries, HashMap::new())
    }

    #[cfg(windows)]
    pub fn stage_selection(
        &self,
        database: &std::path::Path,
        scan_id: i64,
        selection: Vec<Selection>,
    ) -> Result<Staged, String> {
        if selection.is_empty() || selection.len() > CLEANUP_LIMIT {
            return Err("Выбери от 1 до 1000 объектов.".into());
        }
        let db = store::connect(database).map_err(|e| e.to_string())?;
        let snapshot = db.unchecked_transaction().map_err(|e| e.to_string())?;
        let mut guards = HashMap::new();
        let mut entries = Vec::new();
        let mut seen = HashSet::new();
        let mut keepers = HashSet::new();
        for selected in selection {
            if let (Some(keep), Some(hash)) = (selected.keep, selected.hash) {
                if hash.len() != 64 || keep == selected.id {
                    return Err("Проверь выбор копий.".into());
                }
                let candidate = store::report_file_in(&snapshot, scan_id, selected.id).map_err(|e| e.to_string())?;
                let keeper = store::report_file_in(&snapshot, scan_id, keep).map_err(|e| e.to_string())?;
                keepers.insert(keep);
                guards.insert(
                    selected.id,
                    crate::review::Guard {
                        candidate: candidate.clone(),
                        keeper,
                        hash,
                    },
                );
                if seen.insert(candidate.id) {
                    entries.push(candidate);
                }
            } else {
                if selected.keep.is_some() {
                    return Err("Повтори поиск дубликатов.".into());
                }
                for item in store::cleanup_files_in(&snapshot, scan_id, selected.id)? {
                    if seen.insert(item.id) {
                        entries.push(item);
                    }
                    if entries.len() > CLEANUP_LIMIT {
                        break;
                    }
                }
            }
            if entries.len() > CLEANUP_LIMIT {
                return Err("Выбери не более 1000 файлов за один раз.".into());
            }
        }
        if !seen.is_disjoint(&keepers) {
            return Err("Оставь хотя бы одну копию вне очереди.".into());
        }
        if entries.is_empty() {
            return Err("Нет подходящих файлов в выбранных объектах.".into());
        }
        drop(snapshot);
        self.stage_with_guards(scan_id, entries, guards)
    }

    #[cfg(windows)]
    fn stage_with_guards(
        &self,
        scan_id: i64,
        entries: Vec<Entry>,
        mut guards: HashMap<i64, crate::review::Guard>,
    ) -> Result<Staged, String> {
        let mut state = self.state.lock().map_err(|error| error.to_string())?;
        let mut sources: HashSet<_> = state
            .queue
            .values()
            .map(|pending| platform::display_path(pending.path()).to_lowercase())
            .collect();
        let mut reserved: HashSet<_> = state
            .queue
            .values()
            .filter_map(|pending| pending.guard.as_ref().map(|g| g.keeper.path.to_lowercase()))
            .collect();
        let db = store::connect(&self.database).map_err(|error| error.to_string())?;
        let rules = cleanup_state::effective(&db).map_err(|error| error.to_string())?;
        let mut staged = Staged::default();
        for entry in entries {
            let result = windows::Pending::from_report(&entry).and_then(|(mut file, prepared)| {
                if reserved.contains(&prepared.path.to_lowercase()) {
                    return Err("Эта копия нужна для проверки дубликатов в очереди.".into());
                }
                if let Some(guard) = guards.remove(&entry.id) {
                    if sources.contains(&guard.keeper.path.to_lowercase()) {
                        return Err("Сначала убери сохраняемую копию из очереди.".into());
                    }
                    file.guard = Some(guard);
                }
                Self::check_protection(&file, &rules)?;
                Ok((file, prepared))
            });
            match result {
                Ok((_, prepared)) if sources.contains(&prepared.path.to_lowercase()) => staged.already_queued += 1,
                Ok((file, prepared)) if state.queue.len() < CLEANUP_LIMIT => {
                    sources.insert(prepared.path.to_lowercase());
                    if let Some(guard) = &file.guard {
                        reserved.insert(guard.keeper.path.to_lowercase());
                    }
                    if state.pending.as_ref().is_some_and(|p| p.path() == file.path()) {
                        state.pending = None;
                    }
                    let keeper = file.guard.as_ref().map(|guard| guard.keeper.path.clone());
                    state.queue.insert(prepared.token.clone(), file);
                    staged.files.push(QueuedFile {
                        token: prepared.token,
                        scan_id,
                        entry,
                        keeper,
                    });
                }
                Ok(_) => {
                    staged.skipped += 1;
                    staged
                        .first_error
                        .get_or_insert_with(|| format!("В очередь помещается до {CLEANUP_LIMIT} файлов."));
                }
                Err(error) => {
                    staged.skipped += 1;
                    staged
                        .first_error
                        .get_or_insert_with(|| format!("{} · {error}", entry.name));
                }
            }
        }
        Ok(staged)
    }

    #[cfg(windows)]
    pub fn remove(&self, tokens: &[String]) -> Result<(), String> {
        let mut state = self.state.lock().map_err(|error| error.to_string())?;
        for token in tokens {
            state.queue.remove(token);
        }
        Ok(())
    }

    #[cfg(windows)]
    pub fn recycle_queue(
        &self,
        tokens: Vec<String>,
        progress: impl Fn(&BatchItem),
    ) -> Result<Vec<BatchItem>, String> {
        let mut state = self.state.lock().map_err(|error| error.to_string())?;
        let mut items = Vec::new();
        let mut seen = HashSet::new();
        for token in tokens.into_iter().filter(|token| seen.insert(token.clone())) {
            let mut item = BatchItem { token, recycled: false, locked: false, error: None };
            if let Some(file) = state.queue.get_mut(&item.token) {
                match self.recycle_logged(file, None) {
                    Ok(Outcome::Recycled) => {
                        state.queue.remove(&item.token);
                        item.recycled = true;
                    }
                    Ok(Outcome::Locked { .. }) => {
                        item.locked = true;
                        item.error = Some("Файл используется программой.".into());
                    }
                    Err(error) => item.error = Some(error),
                }
            } else {
                item.error = Some("Подтверждение устарело. Добавь файл снова.".into());
            }
            progress(&item);
            items.push(item);
        }
        Ok(items)
    }
}
