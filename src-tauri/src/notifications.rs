use crate::model::Scan;
use std::{
    mem::size_of,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use tauri::{AppHandle, Manager};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::{
        Shell::{Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_TIP, NIIF_INFO, NIIF_RESPECT_QUIET_TIME,
            NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW},
        WindowsAndMessaging::{GetClassLongPtrW, LoadIconW, GCLP_HICONSM, IDI_APPLICATION},
    },
};

static GENERATION: AtomicU64 = AtomicU64::new(0);
const SCAN_ICON_ID: u32 = 1;

fn should_notify(fullscreen: bool, maximized: bool, minimized: bool, focused: bool) -> bool {
    minimized || !focused || !(fullscreen || maximized)
}

fn icon_data(handle: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: handle, uID: SCAN_ICON_ID,
        ..NOTIFYICONDATAW::default() }
}

fn copy_text(target: &mut [u16], text: &str) {
    let mut offset = 0;
    for character in text.chars() {
        let mut buffer = [0; 2];
        let encoded = character.encode_utf16(&mut buffer);
        if offset + encoded.len() >= target.len() { break; }
        target[offset..offset + encoded.len()].copy_from_slice(encoded);
        offset += encoded.len();
    }
}

pub fn scan_finished(app: &AppHandle, report: &Scan) {
    let Some(window) = app.get_webview_window("main") else { return; };
    let path = report.source.as_deref().unwrap_or(&report.root);
    let body = if report.reused { format!("Отчёт совпал с предыдущим\n{path}") }
        else { format!("Файлов: {}\n{path}", report.files) };
    let owner = window.clone();
    let _ = window.run_on_main_thread(move || {
        if !should_notify(owner.is_fullscreen().unwrap_or(false), owner.is_maximized().unwrap_or(false),
            owner.is_minimized().unwrap_or(false), owner.is_focused().unwrap_or(true))
        {
            return;
        }
        let Ok(handle) = owner.hwnd() else { return; };
        let mut data = icon_data(handle.0);
        data.uFlags = NIF_INFO | NIF_ICON | NIF_TIP;
        data.hIcon = unsafe { GetClassLongPtrW(handle.0, GCLP_HICONSM) } as _;
        if data.hIcon.is_null() {
            data.hIcon = unsafe { LoadIconW(std::ptr::null_mut(), IDI_APPLICATION) };
        }
        data.dwInfoFlags = NIIF_INFO | NIIF_RESPECT_QUIET_TIME;
        copy_text(&mut data.szTip, "Disk Inspector");
        copy_text(&mut data.szInfoTitle, "Disk Inspector · Сканирование завершено");
        copy_text(&mut data.szInfo, &body);
        // A notification-area message works with the portable executable without registration.
        if unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) == 0 && Shell_NotifyIconW(NIM_ADD, &data) == 0 } {
            return;
        }
        let generation = GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_secs(18)).await;
            let cleanup = owner.clone();
            let _ = owner.run_on_main_thread(move || {
                if GENERATION.load(Ordering::Relaxed) == generation {
                    if let Ok(handle) = cleanup.hwnd() {
                        unsafe { Shell_NotifyIconW(NIM_DELETE, &icon_data(handle.0)) };
                    }
                }
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completion_notification_respects_window_visibility() {
        assert!(should_notify(false, false, false, true));
        assert!(should_notify(false, true, true, false));
        assert!(should_notify(false, true, false, false));
        assert!(!should_notify(true, false, false, true));
        assert!(!should_notify(false, true, false, true));
    }
}
