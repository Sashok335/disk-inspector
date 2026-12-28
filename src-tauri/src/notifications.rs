use crate::model::Scan;
use std::{
    mem::size_of,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use tauri::{AppHandle, Manager, UserAttentionType};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::{
        Shell::{Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_TIP, NIIF_INFO, NIIF_RESPECT_QUIET_TIME,
            NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NOTIFYICONDATAW, NOTIFYICON_VERSION_4},
        WindowsAndMessaging::{GetAncestor, GetClassLongPtrW, GetForegroundWindow, IsIconic, IsZoomed,
            LoadIconW, GA_ROOTOWNER, GCLP_HICONSM, IDI_APPLICATION},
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

fn show_balloon(handle: HWND, body: &str) -> bool {
    let mut message = icon_data(handle);
    message.uFlags = NIF_INFO;
    message.dwInfoFlags = NIIF_INFO | NIIF_RESPECT_QUIET_TIME;
    copy_text(&mut message.szInfoTitle, "Disk Inspector · Сканирование завершено");
    copy_text(&mut message.szInfo, body);
    if unsafe { Shell_NotifyIconW(NIM_MODIFY, &message) } != 0 {
        return true;
    }

    let mut icon = icon_data(handle);
    icon.uFlags = NIF_ICON | NIF_TIP;
    icon.hIcon = unsafe { GetClassLongPtrW(handle, GCLP_HICONSM) } as _;
    if icon.hIcon.is_null() {
        icon.hIcon = unsafe { LoadIconW(std::ptr::null_mut(), IDI_APPLICATION) };
    }
    copy_text(&mut icon.szTip, "Disk Inspector");
    if unsafe { Shell_NotifyIconW(NIM_ADD, &icon) } == 0 {
        return false;
    }
    icon.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    unsafe { Shell_NotifyIconW(NIM_SETVERSION, &icon) };
    if unsafe { Shell_NotifyIconW(NIM_MODIFY, &message) } == 0 {
        unsafe { Shell_NotifyIconW(NIM_DELETE, &icon_data(handle)) };
        return false;
    }
    true
}

pub fn scan_finished(app: &AppHandle, report: &Scan) {
    let Some(window) = app.get_webview_window("main") else { return; };
    let path = report.source.as_deref().unwrap_or(&report.root);
    let body = if report.reused { format!("Отчёт совпал с предыдущим\n{path}") }
        else { format!("Файлов: {}\n{path}", report.files) };
    let owner = window.clone();
    let _ = window.run_on_main_thread(move || {
        let Ok(handle) = owner.hwnd() else { return; };
        let foreground = unsafe { GetForegroundWindow() };
        let focused = foreground == handle.0
            || (!foreground.is_null() && unsafe { GetAncestor(foreground, GA_ROOTOWNER) } == handle.0);
        let minimized = unsafe { IsIconic(handle.0) } != 0;
        let maximized = unsafe { IsZoomed(handle.0) } != 0;
        if !should_notify(owner.is_fullscreen().unwrap_or(false), maximized, minimized, focused) {
            return;
        }
        if minimized || !focused {
            // The Shell may suppress the banner. Give the user a taskbar cue as well.
            let _ = owner.request_user_attention(Some(UserAttentionType::Informational));
        }
        if !show_balloon(handle.0, &body) {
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
        assert!(should_notify(true, true, false, false));
        assert!(!should_notify(true, false, false, true));
        assert!(!should_notify(false, true, false, true));
    }
}
