use super::{Catalog, InstalledApp, Location, RemovalResult};
use crate::platform::{self, powershell, system_directory};
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    ffi::{OsStr, OsString},
    io,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Component, Path, PathBuf, Prefix},
    ptr,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, GetLastError, LocalFree, ERROR_CANCELLED, ERROR_ELEVATION_REQUIRED},
    System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE},
    UI::Shell::{
        CommandLineToArgvW, ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC,
        SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    },
};
use winreg::{enums::*, RegKey};

const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";

#[derive(Clone, Debug)]
pub(super) enum Removal {
    Desktop {
        executable: PathBuf,
        args: Vec<OsString>,
    },
    Packaged(String),
}

fn expand(text: &str) -> String {
    let mut expanded = String::new();
    let mut parts = text.split('%').peekable();
    while let Some(literal) = parts.next() {
        expanded.push_str(literal);
        if let Some(variable) = parts.next() {
            if parts.peek().is_none() {
                expanded.push('%');
                expanded.push_str(variable);
            } else if let Some(value) = std::env::var_os(variable) {
                expanded.push_str(&value.to_string_lossy());
            } else {
                expanded.push('%');
                expanded.push_str(variable);
                expanded.push('%');
            }
        }
    }
    expanded
}

fn key(path: &Path) -> String {
    platform::display_path(path)
        .trim_end_matches(['\\', '/'])
        .replace('/', "\\")
        .to_lowercase()
}

pub(super) fn local_path(path: &Path) -> bool {
    path.is_absolute()
        && matches!(path.components().next(), Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
        && !path
            .components()
            .any(|item| matches!(item, Component::ParentDir))
}

fn system_path(path: &Path) -> bool {
    let system = system_directory();
    let root = system.parent().unwrap_or(&system);
    let candidate = key(path);
    let root = key(root);
    candidate == root || candidate.starts_with(&format!("{root}\\"))
}

fn dedicated_folder(path: &Path) -> bool {
    if !local_path(path) || path.components().count() < 3 || system_path(path) {
        return false;
    }
    let candidate = key(path);
    let broad = [
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "ProgramData",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramW6432",
        "PUBLIC",
    ];
    if broad
        .iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .any(|root| key(&root) == candidate)
    {
        return false;
    }
    !matches!(
        path.file_name()
            .and_then(OsStr::to_str)
            .unwrap_or_default()
            .to_lowercase()
            .as_str(),
        "users"
            | "program files"
            | "program files (x86)"
            | "windowsapps"
            | "programdata"
            | "common files"
            | "packages"
            | "programs"
            | "appdata"
    )
}

fn location(
    path: PathBuf,
    role: &'static str,
    evidence: &'static str,
    require_existing: bool,
) -> Option<Location> {
    if !dedicated_folder(&path) || (require_existing && !path.is_dir()) {
        return None;
    }
    let path = path.canonicalize().unwrap_or(path);
    dedicated_folder(&path).then(|| Location {
        path: platform::display_path(&path),
        role,
        evidence,
        shared: false,
    })
}

pub(super) fn known_locations(title: &str) -> Vec<Location> {
    let title = title.trim().to_lowercase();
    let rules: &[(&str, &str, &str)] = match title.as_str() {
        "discord" => &[
            ("APPDATA", "discord", "data"),
            ("LOCALAPPDATA", "Discord", "install"),
        ],
        "google chrome" => &[("LOCALAPPDATA", r"Google\Chrome\User Data", "data")],
        "microsoft edge" => &[("LOCALAPPDATA", r"Microsoft\Edge\User Data", "data")],
        "mozilla firefox" | "mozilla firefox (x64 en-us)" | "mozilla firefox (x64 ru)" => &[
            ("APPDATA", r"Mozilla\Firefox", "data"),
            ("LOCALAPPDATA", r"Mozilla\Firefox", "cache"),
        ],
        "microsoft visual studio code"
        | "microsoft visual studio code (user)"
        | "visual studio code" => &[
            ("APPDATA", "Code", "data"),
            ("USERPROFILE", r".vscode\extensions", "data"),
        ],
        "spotify" => &[
            ("APPDATA", "Spotify", "data"),
            ("LOCALAPPDATA", "Spotify", "cache"),
        ],
        "steam" => &[
            ("ProgramFiles(x86)", "Steam", "install"),
            ("LOCALAPPDATA", "Steam", "data"),
        ],
        "brave" | "brave browser" => &[("LOCALAPPDATA", r"BraveSoftware\Brave-Browser\User Data", "data")],
        "opera stable" => &[("APPDATA",r"Opera Software\Opera Stable","data"),("LOCALAPPDATA",r"Opera Software\Opera Stable","cache")],
        "obs studio" => &[("APPDATA", "obs-studio", "data")],
        "slack" => &[("APPDATA", "Slack", "data")],
        "vlc media player" => &[("APPDATA", "vlc", "data")],
        "jetbrains toolbox" => &[("LOCALAPPDATA", r"JetBrains\Toolbox", "data")],
        "gog galaxy" => &[("LOCALAPPDATA", r"GOG.com\Galaxy", "data")],
        "prism launcher" => &[("APPDATA", "PrismLauncher", "data")],
        "battle.net" => &[("APPDATA", "Battle.net", "data"),("LOCALAPPDATA","Battle.net","cache")],
        "telegram desktop" => &[("APPDATA", "Telegram Desktop", "data")],
        "docker desktop" => &[
            ("LOCALAPPDATA", "Docker", "data"),
            ("APPDATA", "Docker", "data"),
        ],
        "epic games launcher" => &[("LOCALAPPDATA", r"EpicGamesLauncher\Saved", "data")],
        _ => &[],
    };
    rules
        .iter()
        .filter_map(|(variable, suffix, role)| {
            let base = PathBuf::from(std::env::var_os(variable)?);
            location(base.join(suffix), role, "profile", true)
        })
        .collect()
}

fn guid(value: &str) -> bool {
    let value = value.as_bytes();
    value.len() == 38
        && value[0] == b'{'
        && value[37] == b'}'
        && (1..37).all(|index| {
            if matches!(index, 9 | 14 | 19 | 24) {
                value[index] == b'-'
            } else {
                value[index].is_ascii_hexdigit()
            }
        })
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

fn arguments(command: &str) -> Option<Vec<OsString>> {
    if command.trim().is_empty() {
        return None;
    }
    let text = wide(OsStr::new(command));
    let mut count = 0;
    let argv = unsafe { CommandLineToArgvW(text.as_ptr(), &mut count) };
    if argv.is_null() || count <= 0 {
        return None;
    }
    let result = (0..count as usize)
        .map(|index| unsafe {
            let element = *argv.add(index);
            let mut length = 0;
            while *element.add(length) != 0 {
                length += 1;
            }
            OsString::from_wide(std::slice::from_raw_parts(element, length))
        })
        .collect();
    unsafe {
        LocalFree(argv.cast());
    }
    Some(result)
}

fn desktop_removal(registry: &RegKey, subkey: &str) -> Option<Removal> {
    let raw = expand(&registry.get_value::<String, _>("UninstallString").ok()?)
        .trim()
        .to_owned();
    let parsed = arguments(&raw)?;
    let primary = Path::new(parsed.first()?);
    let stem = primary.file_stem()?.to_string_lossy().to_lowercase();
    if (stem == "msiexec"
        || registry
            .get_value::<u32, _>("WindowsInstaller")
            .unwrap_or(0)
            == 1)
        && guid(subkey)
    {
        return Some(Removal::Desktop {
            executable: system_directory().join("msiexec.exe"),
            args: vec!["/x".into(), subkey.into(), "/norestart".into()],
        });
    }

    let parsed = if raw.starts_with('"') {
        parsed
    } else {
        // Repair unquoted installer paths only when there is a single existing executable prefix.
        let lowercase = raw.to_ascii_lowercase();
        let mut candidates = lowercase.match_indices(".exe").filter_map(|(start, _)| {
            let end = start + 4;
            if !raw[end..].starts_with(char::is_whitespace) && end != raw.len() {
                return None;
            }
            let path = Path::new(&raw[..end]);
            (local_path(path) && path.is_file()).then_some(end)
        });
        let end = candidates.next()?;
        if candidates.next().is_some() {
            return None;
        }
        arguments(&format!("\"{}\"{}", &raw[..end], &raw[end..]))?
    };
    let executable = PathBuf::from(&parsed[0]);
    let stem = executable.file_stem()?.to_string_lossy().to_lowercase();
    if !local_path(&executable)
        || !executable
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        || !executable.is_file()
        || system_path(&executable)
        || matches!(
            stem.as_str(),
            "cmd" | "powershell" | "pwsh" | "wscript" | "cscript" | "rundll32" | "mshta"
        )
    {
        return None;
    }
    Some(Removal::Desktop {
        executable,
        args: parsed.into_iter().skip(1).collect(),
    })
}

fn desktop_apps() -> Vec<InstalledApp> {
    let mut apps = Vec::new();
    let mut unique = HashSet::new();
    for (scope, hive, flags) in [
        ("machine64", HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
        ("machine32", HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
        ("user", HKEY_CURRENT_USER, 0),
    ] {
        let Ok(uninstall) =
            RegKey::predef(hive).open_subkey_with_flags(UNINSTALL_KEY, KEY_READ | flags)
        else {
            continue;
        };
        for subkey in uninstall.enum_keys().flatten() {
            let Ok(key_handle) = uninstall.open_subkey_with_flags(&subkey, KEY_READ | flags) else {
                continue;
            };
            let text = |field: &str| {
                key_handle
                    .get_value::<String, _>(field)
                    .unwrap_or_default()
                    .trim()
                    .to_owned()
            };
            let name = text("DisplayName");
            let release = text("ReleaseType").to_lowercase();
            if name.is_empty()
                || key_handle
                    .get_value::<u32, _>("SystemComponent")
                    .unwrap_or(0)
                    != 0
                || !text("ParentKeyName").is_empty()
                || matches!(release.as_str(), "update" | "hotfix" | "security update")
            {
                continue;
            }
            let version = text("DisplayVersion");
            let install = expand(&text("InstallLocation"));
            if !unique.insert((
                name.to_lowercase(),
                version.clone(),
                install.to_lowercase(),
                text("UninstallString"),
            )) {
                continue;
            }
            let icon_text = expand(&text("DisplayIcon"));
            let no_remove = key_handle.get_value::<u32, _>("NoRemove").unwrap_or(0) != 0;
            let removal = (!no_remove)
                .then(|| desktop_removal(&key_handle, &subkey))
                .flatten();
            let mut locations = Vec::new();
            if let Some(item) = location(
                PathBuf::from(install.trim_matches('"')),
                "install",
                "registry",
                false,
            ) {
                locations.push(item);
            } else if let Some(Removal::Desktop { executable, .. }) = &removal {
                // Use the executable fallback only if the icon and the uninstaller agree.
                let icon = icon_text
                    .rsplit_once(',')
                    .filter(|(_, suffix)| suffix.trim().parse::<i32>().is_ok())
                    .map(|(path, _)| path)
                    .unwrap_or(&icon_text)
                    .trim_matches('"');
                if let Some(parent) = executable.parent() {
                    if Path::new(icon)
                        .parent()
                        .is_some_and(|icon_parent| key(icon_parent) == key(parent))
                    {
                        if let Some(item) =
                            location(parent.to_path_buf(), "install", "installer-path", true)
                        {
                            locations.push(item);
                        }
                    }
                }
            }
            let known = known_locations(&name)
                .into_iter()
                .filter(|item| {
                    item.role != "install"
                        || locations.is_empty()
                        || locations.iter().any(|registered| {
                            let known_path = key(Path::new(&item.path));
                            let registered_path = key(Path::new(&registered.path));
                            registered_path == known_path
                                || registered_path.starts_with(&format!("{known_path}\\"))
                        })
                })
                .collect();
            append_locations(&mut locations, known);
            let reported_bytes = key_handle
                .get_value::<u32, _>("EstimatedSize")
                .ok()
                .filter(|value| *value > 0)
                .map(|value| u64::from(value) * 1024);
            apps.push(InstalledApp {
                id: format!("registry:{scope}:{subkey}"),
                name,
                publisher: text("Publisher"),
                version,
                source: "desktop",
                icon: icon_text,
                reported_bytes,
                locations,
                action: if no_remove {
                    "protected"
                } else if removal.is_some() {
                    "uninstall"
                } else {
                    "settings"
                },
                removal,
            });
        }
    }
    apps
}

fn append_locations(to: &mut Vec<Location>, from: Vec<Location>) {
    for location in from {
        if !to
            .iter()
            .any(|item| item.path.eq_ignore_ascii_case(&location.path))
        {
            to.push(location);
        }
    }
}

const LIST_PACKAGES: &str = r#"
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)
$ErrorActionPreference = 'Stop'
$labels = @{}
try {
    Get-StartApps | ForEach-Object {
        if ($_.AppID -like '*!*') {
            $family = ($_.AppID -split '!', 2)[0]
            if (-not $labels.ContainsKey($family)) { $labels[$family] = $_ }
        }
    }
} catch { }
$apps = @(Get-AppxPackage -PackageTypeFilter Main | ForEach-Object {
    [pscustomobject]@{
        appId = [string]$labels[$_.PackageFamilyName].AppID
        fullName = $_.PackageFullName; family = $_.PackageFamilyName
        name = $(if ($labels[$_.PackageFamilyName]) { $labels[$_.PackageFamilyName].Name } else { $_.Name })
        publisher = ([string]$_.Publisher -replace '^CN=','' -split ', O=|, C=')[0]
        version = [string]$_.Version; location = [string]$_.InstallLocation
        protected = ([bool]$_.NonRemovable -or [string]$_.SignatureKind -eq 'System')
    }
})
ConvertTo-Json -InputObject $apps -Compress
"#;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Package {
    app_id: String,
    full_name: String,
    family: String,
    name: String,
    publisher: String,
    version: String,
    location: String,
    protected: bool,
}

pub(super) fn package_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 255
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
}

fn packaged_apps() -> Result<Vec<InstalledApp>, String> {
    let output = powershell(LIST_PACKAGES)
        .output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    let text = String::from_utf8(output.stdout).map_err(|error| error.to_string())?;
    let raw: Vec<Package> = serde_json::from_str(text.trim_start_matches('\u{feff}').trim())
        .map_err(|error| error.to_string())?;
    let mut packages = HashMap::new();
    for package in raw {
        if !package_identifier(&package.full_name) || !package_identifier(&package.family) {
            continue;
        }
        let mut locations = Vec::new();
        if let Some(item) = location(PathBuf::from(package.location), "install", "package", false) {
            locations.push(item);
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            if let Some(item) = location(
                PathBuf::from(local).join("Packages").join(&package.family),
                "data",
                "package",
                true,
            ) {
                locations.push(item);
            }
        }
        let id = format!("package:{}", package.family);
        packages.entry(id.clone()).or_insert_with(|| InstalledApp {
            id,
            name: package.name,
            publisher: package.publisher,
            version: package.version,
            source: "store",
            icon: package.app_id,
            reported_bytes: None,
            locations,
            action: if package.protected {
                "protected"
            } else {
                "uninstall"
            },
            removal: (!package.protected).then_some(Removal::Packaged(package.full_name)),
        });
    }
    Ok(packages.into_values().collect())
}

pub(super) fn discover() -> Catalog {
    let mut apps = desktop_apps();
    let warning = match packaged_apps() {
        Ok(store) => { apps.extend(store); None }
        Err(_) => Some("Windows не вернула список приложений Microsoft Store. Классические программы доступны.".into()),
    };
    apps.sort_by_cached_key(|app| (app.name.to_lowercase(), app.id.clone()));
    Catalog { apps, warning }
}

fn quote_args(args: &[OsString]) -> Vec<u16> {
    let mut parameters = Vec::new();
    for (index, arg) in args.iter().enumerate() {
        if index != 0 {
            parameters.push(b' ' as u16);
        }
        parameters.push(b'"' as u16);
        let mut slashes = 0;
        for unit in arg.encode_wide() {
            if unit == b'\\' as u16 {
                slashes += 1;
            } else {
                parameters.extend(std::iter::repeat_n(
                    b'\\' as u16,
                    if unit == b'"' as u16 {
                        slashes * 2 + 1
                    } else {
                        slashes
                    },
                ));
                slashes = 0;
                parameters.push(unit);
            }
        }
        parameters.extend(std::iter::repeat_n(b'\\' as u16, slashes * 2));
        parameters.push(b'"' as u16);
    }
    parameters.push(0);
    parameters
}

fn launch(file: &OsStr, args: &[OsString], elevate: bool) -> io::Result<Option<u32>> {
    let application = wide(file);
    let parameters = quote_args(args);
    let verb = wide(OsStr::new(if elevate { "runas" } else { "open" }));
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;
    info.lpFile = application.as_ptr();
    info.lpVerb = verb.as_ptr();
    info.lpParameters = if args.is_empty() {
        ptr::null()
    } else {
        parameters.as_ptr()
    };
    info.nShow = 1;
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        return Err(io::Error::from_raw_os_error(
            unsafe { GetLastError() } as i32
        ));
    }
    if info.hProcess.is_null() {
        return Ok(None);
    }
    let mut exit = 0;
    let status = unsafe {
        let waited = WaitForSingleObject(info.hProcess, INFINITE);
        let success = waited == 0 && GetExitCodeProcess(info.hProcess, &mut exit) != 0;
        CloseHandle(info.hProcess);
        success
    };
    if status {
        Ok(Some(exit))
    } else {
        Err(io::Error::last_os_error())
    }
}

pub(super) fn open_settings() -> Result<(), String> {
    // Settings is a separate, long-lived application. Do not wait for it to close.
    let file = wide(OsStr::new("ms-settings:appsfeatures"));
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.lpFile = file.as_ptr();
    info.nShow = 1;
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        Err(io::Error::last_os_error().to_string())
    } else {
        Ok(())
    }
}

pub(super) fn uninstall(id: &str) -> Result<RemovalResult, String> {
    let current = || {
        if id.starts_with("package:") {
            packaged_apps()
        } else {
            Ok(desktop_apps())
        }
    };
    let Some(app) = current()?.into_iter().find(|app| app.id == id) else {
        return Ok(RemovalResult {
            status: "removed",
            message: "Программы уже нет в списке Windows.".into(),
        });
    };
    let Some(removal) = app.removal else {
        return Err("Для этой программы недоступен штатный деинсталлятор.".into());
    };
    let code = match removal {
        Removal::Desktop { executable, args } => {
            let started = launch(executable.as_os_str(), &args, false);
            let result = if started.as_ref().err().and_then(io::Error::raw_os_error)
                == Some(ERROR_ELEVATION_REQUIRED as i32)
            {
                launch(executable.as_os_str(), &args, true)
            } else {
                started
            };
            match result {
                Err(error) if error.raw_os_error() == Some(ERROR_CANCELLED as i32) => Some(1602),
                Err(error) => return Err(format!("Windows не запустила деинсталлятор: {error}")),
                Ok(code) => code,
            }
        }
        Removal::Packaged(fullname) => {
            let output = powershell("$ErrorActionPreference = 'Stop'; Remove-AppxPackage -Package $env:DISK_INSPECTOR_PACKAGE")
                .env("DISK_INSPECTOR_PACKAGE", fullname).output().map_err(|error| error.to_string())?;
            if !output.status.success() {
                return Err("Windows не разрешила удалить этот пакет.".into());
            }
            Some(0)
        }
    };
    match code {
        Some(1602 | 1223) => {
            return Ok(RemovalResult {
                status: "cancelled",
                message: "Удаление отменено.".into(),
            })
        }
        Some(1641 | 3010) => {
            return Ok(RemovalResult {
                status: "restart",
                message: "Для завершения удаления Windows просит перезагрузку.".into(),
            })
        }
        Some(code) if code != 0 => return Err(format!("Деинсталлятор завершился с кодом {code}.")),
        _ => {}
    }
    match current() {
        Ok(apps) if apps.iter().all(|entry| entry.id != id) => Ok(RemovalResult {
            status: "removed",
            message: format!("Программа «{}» удалена.", app.name),
        }),
        _ => Ok(RemovalResult {
            status: "pending",
            message: "Мастер завершился. Windows пока показывает программу в списке.".into(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting_round_trips_windows_arguments() {
        let original: Vec<OsString> = ["", "with spaces", r#"a\"b"#, r"C:\end\"]
            .into_iter()
            .map(Into::into)
            .collect();
        let quoted = quote_args(&original);
        let text = String::from_utf16(&quoted[..quoted.len() - 1]).unwrap();
        assert_eq!(
            &arguments(&format!("helper.exe {text}")).unwrap()[1..],
            &original
        );
        assert!(guid("{12345678-9abc-4def-8123-456789abcdef}"));
        assert!(!guid("{12345678-9abc-4def-8123-456789abcdeg}"));
    }
}
