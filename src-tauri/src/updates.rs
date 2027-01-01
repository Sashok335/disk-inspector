use serde::Serialize;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::Updater;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    current: String,
    latest: String,
    available: bool,
    download_available: bool,
    ready: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgress {
    received: u64,
    total: u64,
}

#[derive(Serialize)]
pub struct ExeNameRepair {
    current: String,
    expected: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallError {
    message: String,
    needs_download: bool,
}

impl From<String> for InstallError {
    fn from(message: String) -> Self {
        Self {
            message,
            needs_download: false,
        }
    }
}

impl From<&str> for InstallError {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

#[cfg(any(windows, test))]
mod release {
    use super::UpdateStatus;
    use semver::Version;
    use serde::Deserialize;
    use sha2::{Digest, Sha256};
    use std::{fmt::Write, fs::File, io::Read, path::Path};

    #[derive(Deserialize)]
    pub(super) struct Release {
        pub(super) tag: String,
        pub(super) assets: Vec<ReleaseFile>,
    }

    #[derive(Deserialize)]
    pub(super) struct ReleaseFile {
        pub(super) name: String,
        pub(super) size: u64,
        pub(super) digest: Option<String>,
    }

    pub(super) struct Asset {
        name: String,
        pub(super) url: String,
        pub(super) size: u64,
        pub(super) sha256: String,
    }

    impl Asset {
        pub(super) fn renamed_exe(&self, current_name: &str) -> Option<&str> {
            rename_versioned_exe(current_name, &self.name).then_some(&self.name)
        }
    }

    pub(super) fn versioned_exe(version: &str) -> String {
        format!("Disk-Inspector-{version}-Windows-x64.exe")
    }

    pub(super) fn rename_versioned_exe(current: &str, expected: &str) -> bool {
        if expected.eq_ignore_ascii_case(current) {
            return false;
        }
        current
            .to_ascii_lowercase()
            .strip_prefix("disk-inspector-")
            .and_then(|name| name.strip_suffix("-windows-x64.exe"))
            .is_some_and(|version| Version::parse(version).is_ok())
    }

    pub(super) fn status(
        current: &str,
        release: Release,
    ) -> Result<(UpdateStatus, Option<Asset>), String> {
        let installed =
            Version::parse(current).map_err(|_| "Не удалось определить версию приложения.")?;
        let latest = Version::parse(release.tag.strip_prefix('v').unwrap_or(&release.tag))
            .ok()
            .filter(|version| version.pre.is_empty())
            .ok_or("GitHub вернул некорректный номер стабильной версии.")?;
        let available = latest.cmp_precedence(&installed).is_gt();
        let name = versioned_exe(&latest.to_string());
        let asset = available
            .then(|| {
                let item = release
                    .assets
                    .iter()
                    .find(|item| item.name == name && item.size > 0)?;
                let digest = item.digest.as_deref()?.strip_prefix("sha256:")?;
                if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                    return None;
                }
                Some(Asset {
                    url: format!(
                        "https://github.com/Sashok335/disk-inspector/releases/download/{}/{name}",
                        release.tag
                    ),
                    size: item.size,
                    sha256: digest.to_ascii_lowercase(),
                    name,
                })
            })
            .flatten();

        Ok((
            UpdateStatus {
                current: installed.to_string(),
                latest: latest.to_string(),
                available,
                download_available: asset.is_some(),
                ready: false,
            },
            asset,
        ))
    }

    pub(super) fn verify(path: &Path, asset: &Asset) -> bool {
        let Ok(file) = File::open(path) else {
            return false;
        };
        if file.metadata().map_or(true, |metadata| {
            !metadata.is_file() || metadata.len() != asset.size
        }) {
            return false;
        }
        let mut reader = file.take(asset.size.saturating_add(1));
        let mut digest = Sha256::new();
        let mut buffer = [0; 64 * 1024];
        let mut total = 0;
        loop {
            let Ok(size) = reader.read(&mut buffer) else {
                return false;
            };
            if size == 0 {
                break;
            }
            total += size as u64;
            digest.update(&buffer[..size]);
        }
        let mut hex = String::with_capacity(64);
        for byte in digest.finalize() {
            let _ = write!(hex, "{byte:02x}");
        }
        total == asset.size && hex == asset.sha256
    }
}

#[cfg(not(windows))]
pub struct Updater;

#[cfg(not(windows))]
impl Updater {
    pub fn new(_: std::path::PathBuf) -> Self {
        Self
    }

    pub fn check(&self) -> Result<UpdateStatus, String> {
        Err("Проверка обновлений доступна в Windows.".into())
    }

    pub fn download(&self, _: impl FnMut(UpdateProgress) -> bool) -> Result<(), String> {
        Err("Загрузка обновлений доступна в Windows.".into())
    }

    pub fn install(&self) -> Result<(), InstallError> {
        Err("Установка обновлений доступна в Windows.".into())
    }

    pub fn exe_name_repair(&self) -> Option<ExeNameRepair> {
        None
    }

    pub fn repair_exe_name(&self) -> Result<(), InstallError> {
        Err("Переименование приложения доступно в Windows.".into())
    }

    pub fn take_install_error(&self) -> Option<String> {
        None
    }
}

pub fn open_download() -> Result<(), String> {
    #[cfg(windows)]
    if crate::platform::shell_open("https://github.com/Sashok335/disk-inspector/releases/latest") {
        return Ok(());
    }
    Err("Не удалось открыть страницу релиза.".into())
}

#[cfg(test)]
mod tests {
    use super::release::{status, verify, Release, ReleaseFile};
    fn release(tag: &str) -> Release {
        Release {
            tag: tag.into(),
            assets: Vec::new(),
        }
    }

    #[test]
    fn compares_releases_by_version_precedence() {
        let mut stable = release("v2.0.0");
        stable.assets.push(ReleaseFile {
            name: "Disk-Inspector-2.0.0-Windows-x64.exe".into(),
            size: 1024,
            digest: Some(format!("sha256:{}", "ab".repeat(32))),
        });
        let (update, asset) = status("1.5.0", stable).unwrap();
        assert!(update.available);
        assert_eq!(asset.unwrap().renamed_exe("Disk-Inspector-1.5.0-Windows-x64.exe"),
            Some("Disk-Inspector-2.0.0-Windows-x64.exe"));
        assert!(status("1.2.0", release("v1.10.0")).unwrap().0.available);
        assert!(status("1.2.0-rc.1", release("v1.2.0")).unwrap().0.available);
        assert!(
            !status("1.2.0", release("v1.2.0+build"))
                .unwrap()
                .0
                .available
        );
        assert!(!status("1.2.1", release("v1.2.0")).unwrap().0.available);
        assert!(status("1.2.0", release("v2.0.0-rc.1")).is_err());
    }

    #[test]
    fn validates_exact_asset_and_rejects_changed_bytes() {
        let mut offer = release("v1.3.0");
        offer.assets.push(ReleaseFile {
            name: "Disk-Inspector-1.3.0-Windows-x64.exe".into(),
            size: 3,
            digest: Some(
                "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(),
            ),
        });
        let (info, asset) = status("1.2.0", offer).unwrap();
        assert!(info.download_available);
        let asset = asset.unwrap();
        assert_eq!(
            asset.renamed_exe("Disk-Inspector-1.1.0-Windows-x64.exe"),
            Some("Disk-Inspector-1.3.0-Windows-x64.exe")
        );
        assert_eq!(asset.renamed_exe("Disk Inspector.exe"), None);
        assert_eq!(
            asset.renamed_exe("disk-inspector-1.3.0-windows-x64.EXE"),
            None
        );
        assert_eq!(
            asset.renamed_exe("Disk-Inspector-custom-Windows-x64.exe"),
            None
        );
        assert!(asset
            .url
            .ends_with("/v1.3.0/Disk-Inspector-1.3.0-Windows-x64.exe"));
        let path =
            std::env::temp_dir().join(format!("disk-inspector-update-test-{}", std::process::id()));
        std::fs::write(&path, "abc").unwrap();
        assert!(verify(&path, &asset));
        std::fs::write(&path, "xyz").unwrap();
        assert!(!verify(&path, &asset));
        std::fs::remove_file(path).unwrap();

        let mut bad = release("v1.3.0");
        bad.assets.push(ReleaseFile {
            name: "Disk-Inspector-1.3.0-Windows-x64.exe".into(),
            size: 3,
            digest: None,
        });
        assert!(!status("1.2.0", bad).unwrap().0.download_available);
    }
}
