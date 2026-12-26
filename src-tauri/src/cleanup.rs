use crate::model::Entry;
use serde::Serialize;
use std::sync::Mutex;

#[cfg(windows)]
mod windows;

#[cfg(windows)]
use crate::store::CLEANUP_LIMIT;
#[cfg(windows)]
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct Cleanup {
    #[cfg(windows)]
    state: Mutex<WindowsCleanup>,
    #[cfg(not(windows))]
    _unused: Mutex<()>,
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
    token: String,
    scan_id: i64,
    entry: Entry,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Staged {
    files: Vec<QueuedFile>,
    already_queued: usize,
    skipped: usize,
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
    pub fn prepare(&self, entry: &Entry) -> Result<Prepared, String> {
        #[cfg(windows)]
        {
            let mut state = self.state.lock().map_err(|error| error.to_string())?;
            let (pending, prepared) = windows::Pending::from_report(entry)?;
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
                let result = file.recycle(locker)?;
                if matches!(result, Outcome::Recycled) {
                    state.queue.remove(token);
                }
                return Ok(result);
            }
            let pending = state.pending
                .as_mut()
                .filter(|item| item.token == token)
                .ok_or("Подтверждение устарело. Открой карточку файла снова.")?;
            let result = pending.recycle(locker)?;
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
            state.queue.get_mut(token)
                .ok_or("Файл уже отсутствует в очереди.")?
                .inspect()
        }
        #[cfg(not(windows))]
        {
            let _ = token;
            Err("Очистка доступна в версии для Windows.".into())
        }
    }

    #[cfg(windows)]
    pub fn stage(&self, scan_id: i64, entries: Vec<Entry>) -> Result<Staged, String> {
        let mut state = self.state.lock().map_err(|error| error.to_string())?;
        let mut sources: HashSet<_> = state.queue.values().map(|pending| pending.path().to_owned()).collect();
        let mut staged = Staged::default();
        for entry in entries {
            let result = windows::Pending::from_report(&entry);
            match result {
                Ok((file, _)) if sources.contains(file.path()) => staged.already_queued += 1,
                Ok((file, prepared)) if state.queue.len() < CLEANUP_LIMIT => {
                    sources.insert(file.path().to_owned());
                    state.queue.insert(prepared.token.clone(), file);
                    staged.files.push(QueuedFile { token: prepared.token, scan_id, entry });
                }
                Ok(_) => {
                    staged.skipped += 1;
                    staged.first_error.get_or_insert_with(|| format!("В очередь помещается до {CLEANUP_LIMIT} файлов."));
                }
                Err(error) => {
                    staged.skipped += 1;
                    staged.first_error.get_or_insert_with(|| format!("{} · {error}", entry.name));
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
                match file.recycle(None) {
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
