use crate::model::Drive;
use std::{fs::Metadata, path::Path};

#[cfg(windows)]
mod ntfs;
#[cfg(windows)]
pub use ntfs::{root_id, read_directory as read_ntfs_directory, volume as ntfs_volume, Directory as NtfsDirectory, NativeEntry};
#[cfg(windows)]
pub mod usn;

pub struct Usage {
    pub bytes: u64,
    pub identity: Option<(u64, u128)>,
    pub estimated: bool,
}

pub fn display_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    #[cfg(windows)]
    {
        if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{unc}");
        }
        if let Some(drive) = text.strip_prefix(r"\\?\") {
            return drive.to_owned();
        }
    }
    text.into_owned()
}

#[cfg(not(windows))]
fn drive(path: String, label: String) -> Option<Drive> {
    let total = fs2::total_space(&path).ok()?;
    let free = fs2::available_space(&path).ok()?;
    Some(Drive {
        path,
        label,
        total: Some(total),
        free: Some(free),
    })
}

#[cfg(windows)]
pub fn drives() -> Vec<Drive> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    let mask = unsafe { GetLogicalDrives() };
    (0..26)
        .filter(|&bit| mask & (1 << bit) != 0)
        .filter_map(|bit| {
            let letter = b'A' + bit;
            let root = [letter as u16, b':' as u16, b'\\' as u16, 0];
            // DRIVE_REMOVABLE and DRIVE_FIXED. Do not query remote or optical drives.
            if !matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3) {
                return None;
            }
            let path = format!("{}:\\", letter as char);
            let space = windows_space(Path::new(&path));
            Some(Drive {
                path,
                label: format!("Локальный диск {}", letter as char),
                total: space.map(|(total, _)| total),
                free: space.map(|(_, free)| free),
            })
        })
        .collect()
}

#[cfg(windows)]
fn windows_space(path: &Path) -> Option<(u64, u64)> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let (mut free, mut total) = (0, 0);
    (unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) } != 0)
        .then_some((total, free))
}

pub fn capacity(path: &Path) -> Option<(u64,u64)> {
    #[cfg(windows)]
    return windows_space(path);
    #[cfg(not(windows))]
    Some((fs2::total_space(path).ok()?, fs2::available_space(path).ok()?))
}

pub fn free_space(path: &Path) -> Option<u64> {
    #[cfg(windows)]
    return windows_space(path).map(|(_, free)| free);
    #[cfg(not(windows))]
    return fs2::available_space(path).ok();
}

#[cfg(not(windows))]
pub fn drives() -> Vec<Drive> {
    let mut result = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        if let Some(item) = drive(home.to_string_lossy().into_owned(), "Домашняя папка".into())
        {
            result.push(item);
        }
    }
    if let Some(item) = drive("/".into(), "Системный том".into()) {
        result.push(item);
    }
    result
}

#[cfg(unix)]
pub fn boundary(root: &Metadata, entry: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    entry.file_type().is_symlink() || entry.dev() != root.dev()
}

#[cfg(windows)]
pub fn boundary(_: &Metadata, entry: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
    entry.file_type().is_symlink()
        || (entry.is_dir() && entry.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
}

#[cfg(windows)]
pub fn offline(entry: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    offline_attributes(entry.file_attributes())
}

#[cfg(windows)]
fn offline_attributes(attributes: u32) -> bool {
    // OFFLINE, RECALL_ON_OPEN or RECALL_ON_DATA_ACCESS.
    attributes & (0x0000_1000 | 0x0004_0000 | 0x0040_0000) != 0
}

#[cfg(not(windows))]
pub fn offline(_: &Metadata) -> bool {
    false
}

#[cfg(unix)]
pub fn usage(_: &Path, meta: &Metadata) -> Usage {
    use std::os::unix::fs::MetadataExt;
    Usage {
        bytes: meta.blocks().saturating_mul(512),
        identity: (meta.nlink() > 1).then_some((meta.dev(), meta.ino() as u128)),
        estimated: false,
    }
}

#[cfg(windows)]
pub fn usage(path: &Path, meta: &Metadata) -> Usage {
    use std::{
        fs::OpenOptions,
        mem::{size_of, zeroed},
        os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FileStandardInfo, GetFileInformationByHandle, GetFileInformationByHandleEx,
        BY_HANDLE_FILE_INFORMATION, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_STANDARD_INFO,
    };

    let fallback = Usage {
        bytes: meta.len(),
        identity: None,
        estimated: true,
    };
    let Ok(handle) = OpenOptions::new()
        .access_mode(0)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
    else {
        return fallback;
    };
    let raw = handle.as_raw_handle();
    let mut standard: FILE_STANDARD_INFO = unsafe { zeroed() };
    let success = unsafe {
        GetFileInformationByHandleEx(
            raw,
            FileStandardInfo,
            (&mut standard as *mut FILE_STANDARD_INFO).cast(),
            size_of::<FILE_STANDARD_INFO>() as u32,
        )
    };
    if success == 0 || standard.AllocationSize < 0 {
        return fallback;
    }
    let mut identity = None;
    if standard.NumberOfLinks > 1 {
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { zeroed() };
        if unsafe { GetFileInformationByHandle(raw, &mut info) } != 0 {
            identity = Some((
                info.dwVolumeSerialNumber as u64,
                ((info.nFileIndexHigh as u128) << 32) | info.nFileIndexLow as u128,
            ));
        }
    }
    Usage {
        bytes: standard.AllocationSize as u64,
        identity,
        estimated: standard.NumberOfLinks > 1 && identity.is_none(),
    }
}

#[cfg(windows)]
pub(crate) fn system_directory() -> std::path::PathBuf {
    use std::path::PathBuf;

    std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("System32")
}

#[cfg(windows)]
pub(crate) fn powershell(script: &str) -> std::process::Command {
    use std::{os::windows::process::CommandExt, process::Command};
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

    let mut command =
        Command::new(system_directory().join(r"WindowsPowerShell\v1.0\powershell.exe"));
    command.creation_flags(CREATE_NO_WINDOW).args([
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        script,
    ]);
    command
}

#[cfg(windows)]
pub(crate) fn read_powershell_json<T: serde::de::DeserializeOwned>(
    script: &str, timeout: std::time::Duration, failed: &str, timed_out: &str,
) -> Result<T, String> {
    use std::{
        io::Read,
        process::Stdio,
        thread,
        time::{Duration, Instant},
    };

    const MAX_RESPONSE: u64 = 1024 * 1024;

    // Keep draining stdout while PowerShell runs so a full pipe cannot stall it.
    let mut child = powershell(script)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| failed)?;
    let stdout = child.stdout.take().expect("piped PowerShell stdout");
    let reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.take(MAX_RESPONSE + 1).read_to_end(&mut bytes)?;
        Ok::<_, std::io::Error>(bytes)
    });
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return Err(failed.into()),
            Ok(None) if started.elapsed() < timeout => thread::sleep(Duration::from_millis(50)),
            result => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(match result {
                    Ok(None) => timed_out,
                    _ => failed,
                }
                .into());
            }
        }
    }

    let bytes = reader.join().map_err(|_| failed)?.map_err(|_| failed)?;
    if bytes.len() as u64 > MAX_RESPONSE {
        return Err(failed.into());
    }
    serde_json::from_slice(&bytes).map_err(|_| failed.into())
}

#[cfg(windows)]
pub(crate) fn shell_open(uri: &str) -> bool {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let verb: Vec<_> = "open".encode_utf16().chain([0]).collect();
    let uri: Vec<_> = uri.encode_utf16().chain([0]).collect();
    let result = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), uri.as_ptr(),
        std::ptr::null(), std::ptr::null(), 1) };
    result as isize > 32
}

pub fn reveal(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err("Объект больше не существует.".into());
    }
    #[cfg(windows)]
    let result = {
        use std::{os::windows::process::CommandExt, process::Command};
        let explorer = std::env::var_os("SystemRoot")
            .map(|dir| std::path::PathBuf::from(dir).join("explorer.exe"))
            .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows\explorer.exe"));
        let mut command = Command::new(explorer);
        if path.is_dir() {
            command.arg(path);
        } else {
            // Windows file names cannot contain the quoting delimiter.
            command.raw_arg(format!("/select,\"{}\"", path.display()));
        }
        command.spawn()
    };
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("/usr/bin/open")
        .arg("-R")
        .arg(path)
        .spawn();
    #[cfg(not(any(windows, target_os = "macos")))]
    let result = std::process::Command::new("xdg-open")
        .arg(if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        })
        .spawn();
    result.map(|_| ()).map_err(|error| error.to_string())
}
pub struct ScanPriority {
    #[cfg(windows)]
    background: bool,
}

impl ScanPriority {
    pub fn enter(gentle: bool) -> Self {
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};
            Self { background: gentle && unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) } != 0 }
        }
        #[cfg(not(windows))]
        {
            let _ = gentle;
            Self {}
        }
    }
}

#[cfg(windows)]
impl Drop for ScanPriority {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_END};
        if self.background {
            unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_END) };
        }
    }
}
