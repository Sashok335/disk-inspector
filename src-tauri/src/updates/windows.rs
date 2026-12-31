use super::{
    release::{rename_versioned_exe, status, verify, versioned_exe, Asset, Release},
    ExeNameRepair, InstallError, UpdateProgress, UpdateStatus,
};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{self, Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

const MANIFEST: &str = r#"
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$release = Invoke-RestMethod -Uri 'https://api.github.com/repos/Sashok335/disk-inspector/releases/latest' -TimeoutSec 10 -MaximumRedirection 0 -UserAgent 'Disk-Inspector' -Headers @{ Accept = 'application/vnd.github+json' }
if ($release.draft -or $release.prerelease -or -not $release.tag_name) { throw 'No stable release' }
ConvertTo-Json -InputObject ([pscustomobject]@{
    tag = [string]$release.tag_name
    assets = @($release.assets | Select-Object name,size,digest)
}) -Depth 3 -Compress
"#;

pub struct Updater {
    directory: PathBuf,
    asset: Mutex<Option<Asset>>,
}

impl Updater {
    pub fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            asset: Mutex::new(None),
        }
    }

    fn cached(&self) -> PathBuf {
        self.directory.join("pending.exe")
    }

    fn error_file(&self) -> PathBuf {
        self.directory.join("install-error.txt")
    }

    pub fn exe_name_repair(&self) -> Option<ExeNameRepair> {
        let target = std::env::current_exe().ok()?;
        exe_name_repair(&target)
    }

    pub fn repair_exe_name(&self) -> Result<(), InstallError> {
        let target =
            std::env::current_exe().map_err(|_| "Не удалось определить путь приложения.")?;
        let repair =
            exe_name_repair(&target).ok_or("Имя файла уже соответствует версии приложения.")?;
        let destination = target.with_file_name(repair.expected);
        ensure_destination_available(&destination)?;
        fs::create_dir_all(&self.directory)
            .map_err(|_| "Не удалось подготовить папку данных Disk Inspector.")?;
        let _ = fs::remove_file(self.error_file());
        crate::platform::powershell(include_str!("rename.ps1"))
            .env("DISK_INSPECTOR_UPDATE_PID", process::id().to_string())
            .env("DISK_INSPECTOR_UPDATE_TARGET", target)
            .env("DISK_INSPECTOR_UPDATE_DESTINATION", destination)
            .env("DISK_INSPECTOR_UPDATE_ERROR", self.error_file())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "Не удалось запустить переименование приложения.")?;
        Ok(())
    }

    pub fn check(&self) -> Result<UpdateStatus, String> {
        let mut selected = self
            .asset
            .try_lock()
            .map_err(|_| "Подожди завершения обновления.")?;
        let response: Release = crate::platform::read_powershell_json(
            MANIFEST,
            Duration::from_secs(15),
            "Не удалось проверить обновления. Проверь подключение к GitHub и повтори.",
            "GitHub долго не отвечает. Попробуй проверить обновления позже.",
        )?;
        let (mut result, asset) = status(env!("CARGO_PKG_VERSION"), response)?;
        result.ready = asset
            .as_ref()
            .is_some_and(|asset| verify(&self.cached(), asset));
        if !result.available {
            let _ = fs::remove_file(self.cached());
        }
        *selected = asset;
        Ok(result)
    }

    pub fn download(&self, mut progress: impl FnMut(UpdateProgress) -> bool) -> Result<(), String> {
        let selected = self
            .asset
            .try_lock()
            .map_err(|_| "Подожди завершения текущего обновления.")?;
        let asset = selected
            .as_ref()
            .ok_or("Сначала проверь наличие обновления.")?;
        if verify(&self.cached(), asset) {
            return Ok(());
        }

        fs::create_dir_all(&self.directory)
            .map_err(|_| "Не удалось создать папку для обновления.")?;
        let staging = staging_directory(&self.directory)
            .map_err(|_| "Не удалось подготовить папку обновления.")?;
        let incoming = staging.join("download.exe");
        let result = (|| {
            let file = OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&incoming)
                .map_err(|_| "Не удалось создать файл загрузки.")?;
            stream_asset(asset, file, &mut progress)?;
            if !verify(&incoming, asset) {
                return Err("Контрольная сумма обновления не совпала.".into());
            }
            fs::rename(&incoming, self.cached())
                .map_err(|_| "Не удалось сохранить проверенное обновление.".into())
        })();
        let _ = fs::remove_dir_all(staging);
        result
    }

    pub fn install(&self) -> Result<(), InstallError> {
        let selected = self
            .asset
            .try_lock()
            .map_err(|_| "Подожди завершения загрузки.")?;
        let asset = selected
            .as_ref()
            .ok_or("Сначала проверь наличие обновления.")?;
        if !verify(&self.cached(), asset) {
            return Err(InstallError {
                message: "Файл обновления отсутствует или не прошёл проверку. Скачай его заново."
                    .into(),
                needs_download: true,
            });
        }

        let target =
            std::env::current_exe().map_err(|_| "Не удалось определить путь приложения.")?;
        let parent = target
            .parent()
            .ok_or("Не удалось определить папку приложения.")?;
        let destination = target
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| asset.renamed_exe(name))
            .map(|name| parent.join(name))
            .unwrap_or_else(|| target.clone());
        if destination != target {
            ensure_destination_available(&destination)?;
        }
        // ReplaceFile requires the original, replacement and backup to reside on the same volume.
        let staging = staging_directory(parent).map_err(|error| {
            if error.kind() == std::io::ErrorKind::PermissionDenied {
                format!(
                    "Для установки нужен доступ на запись в папку {}.",
                    parent.display()
                )
            } else {
                format!(
                    "Не удалось подготовить обновление в папке {}. {error}",
                    parent.display()
                )
            }
        })?;
        let incoming = staging.join("replacement.exe");
        let result = (|| -> Result<(), InstallError> {
            fs::copy(self.cached(), &incoming)
                .map_err(|_| "Не удалось подготовить файл к установке.")?;
            if !verify(&incoming, asset) {
                return Err("Не удалось проверить подготовленный файл.".into());
            }
            let _ = fs::remove_file(self.error_file());
            crate::platform::powershell(include_str!("install.ps1"))
                .env("DISK_INSPECTOR_UPDATE_PID", process::id().to_string())
                .env("DISK_INSPECTOR_UPDATE_TARGET", target)
                .env("DISK_INSPECTOR_UPDATE_DESTINATION", destination)
                .env("DISK_INSPECTOR_UPDATE_STAGE", &staging)
                .env("DISK_INSPECTOR_UPDATE_SHA256", &asset.sha256)
                .env("DISK_INSPECTOR_UPDATE_ERROR", self.error_file())
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|_| "Не удалось запустить установку обновления.")?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_dir_all(staging);
        }
        result
    }

    pub fn take_install_error(&self) -> Option<String> {
        let path = self.error_file();
        let mut message = String::new();
        File::open(&path)
            .ok()?
            .take(4096)
            .read_to_string(&mut message)
            .ok()?;
        let _ = fs::remove_file(path);
        Some(message)
    }
}

fn exe_name_repair(target: &Path) -> Option<ExeNameRepair> {
    let current = target.file_name()?.to_str()?;
    let expected = versioned_exe(env!("CARGO_PKG_VERSION"));
    rename_versioned_exe(current, &expected).then(|| ExeNameRepair {
        current: current.to_owned(),
        expected,
    })
}

fn ensure_destination_available(destination: &Path) -> Result<(), InstallError> {
    match fs::symlink_metadata(destination) {
        Ok(_) => Err(format!(
            "В папке уже есть файл или папка с именем {}.",
            destination.display()
        )
        .into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(format!("Не удалось проверить новый путь {}.", destination.display()).into()),
    }
}

fn staging_directory(parent: &Path) -> std::io::Result<PathBuf> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let path = parent.join(format!(".disk-inspector-update-{}-{now}", process::id()));
    fs::create_dir(&path)?;
    Ok(path)
}

fn stream_asset(
    asset: &Asset,
    mut file: File,
    progress: &mut impl FnMut(UpdateProgress) -> bool,
) -> Result<(), String> {
    const FAILED: &str = "Не удалось скачать обновление. Попробуй ещё раз.";
    let mut child = Command::new(crate::platform::system_directory().join("curl.exe"))
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "--disable",
            "--silent",
            "--fail",
            "--location",
            "--max-redirs",
            "4",
            "--connect-timeout",
            "10",
            "--max-time",
            "180",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--url",
            &asset.url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| FAILED)?;

    let result = (|| {
        let mut stdout = child.stdout.take().ok_or(FAILED)?;
        let mut buffer = [0; 64 * 1024];
        let mut received = 0;
        let mut last_update = Instant::now();
        if !progress(UpdateProgress {
            received,
            total: asset.size,
        }) {
            return Err("Загрузка остановлена.");
        }
        loop {
            let count = stdout.read(&mut buffer).map_err(|_| FAILED)?;
            if count == 0 {
                break;
            }
            received += count as u64;
            if received > asset.size {
                return Err("Размер обновления не совпал.");
            }
            file.write_all(&buffer[..count])
                .map_err(|_| "Не удалось записать файл обновления.")?;
            if last_update.elapsed() >= Duration::from_millis(100) {
                if !progress(UpdateProgress {
                    received,
                    total: asset.size,
                }) {
                    return Err("Загрузка остановлена.");
                }
                last_update = Instant::now();
            }
        }
        if received != asset.size {
            return Err(FAILED);
        }
        file.sync_all()
            .map_err(|_| "Не удалось сохранить файл обновления.")?;
        if !child.wait().map_err(|_| FAILED)?.success() {
            return Err(FAILED);
        }
        let _ = progress(UpdateProgress {
            received,
            total: asset.size,
        });
        Ok(())
    })();
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result.map_err(str::to_owned)
}
