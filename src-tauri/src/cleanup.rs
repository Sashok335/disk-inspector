use serde::Serialize;
use std::{path::Path, sync::Mutex};

#[cfg(windows)]
mod windows;

#[derive(Default)]
pub struct Cleanup {
    #[cfg(windows)]
    pending: Mutex<Option<windows::Pending>>,
    #[cfg(not(windows))]
    _unused: Mutex<()>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Prepared {
    pub token: String,
    pub path: String,
}

#[cfg(windows)]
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
    pub fn prepare(&self, path: &Path) -> Result<Prepared, String> {
        #[cfg(windows)]
        {
            let mut slot = self.pending.lock().map_err(|error| error.to_string())?;
            let (pending, prepared) = windows::Pending::prepare(path)?;
            *slot = Some(pending);
            Ok(prepared)
        }
        #[cfg(not(windows))]
        {
            let _ = path;
            Err("Перемещение в Корзину доступно в версии для Windows.".into())
        }
    }

    pub fn recycle(&self, token: &str, locker: Option<&str>) -> Result<Outcome, String> {
        #[cfg(windows)]
        {
            let mut slot = self.pending.lock().map_err(|error| error.to_string())?;
            let pending = slot
                .as_mut()
                .filter(|item| item.token == token)
                .ok_or("Подтверждение устарело. Открой карточку файла снова.")?;
            let result = pending.recycle(locker)?;
            if matches!(result, Outcome::Recycled) {
                *slot = None;
            }
            Ok(result)
        }
        #[cfg(not(windows))]
        {
            let _ = (token, locker);
            Err("Перемещение в Корзину доступно в версии для Windows.".into())
        }
    }
}
