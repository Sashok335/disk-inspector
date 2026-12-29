use serde::Serialize;

#[derive(Serialize)]
#[cfg_attr(windows, derive(serde::Deserialize))]
#[serde(rename_all = "camelCase")]
pub struct DiskHealth {
    number: u32,
    model: Option<String>,
    bus: String,
    bytes: Option<u64>,
    volumes: Vec<String>,
    status: String,
    counter_access_denied: bool,
    temperature: Option<u8>,
    wear: Option<u8>,
    power_on_hours: Option<u64>,
    read_errors: Option<u64>,
    write_errors: Option<u64>,
}

#[cfg(windows)]
pub fn read() -> Result<Vec<DiskHealth>, String> {
    crate::platform::read_powershell_json(
        include_str!("disk_health.ps1"),
        std::time::Duration::from_secs(20),
        "Windows не смогла прочитать сведения о накопителях.",
        "Windows долго не отвечает. Попробуй обновить сведения.",
    )
}

#[cfg(not(windows))]
pub fn read() -> Result<Vec<DiskHealth>, String> {
    Err("Состояние накопителей доступно в Windows.".into())
}
