use serde::Serialize;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::run;

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Writing,
    Reading,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    phase: Phase,
    completed_bytes: u64,
    total_bytes: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Benchmark {
    bytes: u64,
    write_mb_per_second: f64,
    read_mb_per_second: f64,
}

#[cfg(not(windows))]
pub fn run(
    _: &str,
    _: Option<&std::path::Path>,
    _: &std::path::Path,
    _: &std::sync::atomic::AtomicBool,
    _: impl FnMut(Progress) -> bool,
) -> Result<Option<Benchmark>, String> {
    Err("Тест скорости доступен в Windows.".into())
}
