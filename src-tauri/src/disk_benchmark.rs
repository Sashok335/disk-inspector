use rusqlite::{params, TransactionBehavior};
use serde::Serialize;
use std::path::Path;

const HISTORY_LIMIT: i64 = 3;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{run, volume_key};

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
    phase: Option<Phase>,
    completed_bytes: u64,
    total_bytes: u64,
}

impl Progress {
    pub fn preparing() -> Self {
        Self { phase: None, completed_bytes: 0, total_bytes: 0 }
    }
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
) -> Result<Option<(String, Benchmark)>, String> {
    Err("Тест скорости доступен в Windows.".into())
}

#[cfg(not(windows))]
pub fn volume_key(_: &str) -> Result<String, String> {
    Err("История замеров доступна в Windows.".into())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BenchmarkRun {
    #[serde(flatten)]
    pub measurement: Benchmark,
    pub history_saved: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BenchmarkRecord {
    id: i64,
    measured_at: i64,
    #[serde(flatten)]
    measurement: Benchmark,
}

pub fn save(path: &Path, volume: &str, measurement: &Benchmark) -> rusqlite::Result<()> {
    use std::time::{SystemTime, UNIX_EPOCH};

    let measured_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64;
    let mut db = crate::store::connect(path)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute(
        "INSERT INTO disk_benchmarks (volume, measured_at, bytes, read_mb_per_second, write_mb_per_second)
        VALUES (?1, ?2, ?3, ?4, ?5)",
        params![volume, measured_at, measurement.bytes, measurement.read_mb_per_second, measurement.write_mb_per_second],
    )?;
    tx.execute(
        "DELETE FROM disk_benchmarks WHERE volume = ?1 AND id IN (
            SELECT id FROM disk_benchmarks WHERE volume = ?1 ORDER BY id DESC LIMIT -1 OFFSET ?2
        )",
        params![volume, HISTORY_LIMIT],
    )?;
    tx.commit()
}

pub fn history(path: &Path, volume: &str) -> rusqlite::Result<Vec<BenchmarkRecord>> {
    let db = crate::store::connect(path)?;
    let mut query = db.prepare(
        "SELECT id, measured_at, bytes, read_mb_per_second, write_mb_per_second
        FROM disk_benchmarks WHERE volume = ?1 ORDER BY id DESC LIMIT ?2",
    )?;
    let rows = query.query_map(params![volume, HISTORY_LIMIT], |row| {
        Ok(BenchmarkRecord {
            id: row.get(0)?,
            measured_at: row.get(1)?,
            measurement: Benchmark {
                bytes: row.get(2)?,
                read_mb_per_second: row.get(3)?,
                write_mb_per_second: row.get(4)?,
            },
        })
    })?;
    rows.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_three_results_per_volume_across_reopen_and_scan_history_cleanup() {
        let directory = std::env::temp_dir().join(format!(
            "disk-inspector-benchmark-history-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let db = directory.join("index.sqlite3");
        crate::store::initialize(&db).unwrap();
        for speed in [1.0, 2.0, 3.0, 4.0] {
            let measurement = Benchmark {
                bytes: 536_870_912,
                read_mb_per_second: speed,
                write_mb_per_second: speed,
            };
            save(&db, "volume-a", &measurement).unwrap();
            save(&db, "volume-b", &measurement).unwrap();
        }
        crate::store::clear_history(&db).unwrap();
        crate::store::initialize(&db).unwrap();
        for volume in ["volume-a", "volume-b"] {
            let rows = history(&db, volume).unwrap();
            let speeds: Vec<_> = rows
                .iter()
                .map(|record| record.measurement.read_mb_per_second)
                .collect();
            assert_eq!(speeds, [4.0, 3.0, 2.0]);
        }
        assert!(history(&db, "volume-c").unwrap().is_empty());
        std::fs::remove_dir_all(directory).unwrap();
    }
}
