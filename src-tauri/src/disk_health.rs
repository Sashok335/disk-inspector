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
    use std::{
        io::Read,
        process::Stdio,
        thread,
        time::{Duration, Instant},
    };

    const MAX_RESPONSE: u64 = 1024 * 1024;
    const TIMEOUT: Duration = Duration::from_secs(20);
    const FAILED: &str = "Windows не смогла прочитать сведения о накопителях.";

    // Keep draining stdout while PowerShell runs so a full pipe cannot stall it.
    let mut child = crate::platform::powershell(include_str!("disk_health.ps1"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| FAILED)?;
    let stdout = child.stdout.take().expect("piped disk health stdout");
    let reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.take(MAX_RESPONSE + 1).read_to_end(&mut bytes)?;
        Ok::<_, std::io::Error>(bytes)
    });
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return Err(FAILED.into()),
            Ok(None) if started.elapsed() < TIMEOUT => thread::sleep(Duration::from_millis(50)),
            result => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(match result {
                    Ok(None) => "Windows долго не отвечает. Попробуй обновить сведения.",
                    _ => FAILED,
                }
                .into());
            }
        }
    }

    let bytes = reader.join().map_err(|_| FAILED)?.map_err(|_| FAILED)?;
    if bytes.len() as u64 > MAX_RESPONSE {
        return Err(FAILED.into());
    }
    serde_json::from_slice(&bytes).map_err(|_| FAILED.into())
}

#[cfg(not(windows))]
pub fn read() -> Result<Vec<DiskHealth>, String> {
    Err("Состояние накопителей доступно в Windows.".into())
}
