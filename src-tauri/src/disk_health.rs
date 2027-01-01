use serde::Serialize;

#[derive(Serialize)]
#[cfg_attr(windows, derive(serde::Deserialize))]
#[serde(rename_all = "camelCase")]
pub struct DiskHealth {
    #[serde(skip_serializing)]
    identifier: Option<String>,
    #[serde(default, skip_deserializing)]
    history: Vec<Point>,
    #[serde(default, skip_deserializing)]
    history_error: bool,
    max_temperature: Option<i32>,
    corrected_reads: Option<u64>,
    corrected_writes: Option<u64>,
    max_read_latency: Option<u64>,
    max_write_latency: Option<u64>,
    cycles: Option<u64>,
    number: u32,
    model: Option<String>,
    bus: String,
    bytes: Option<u64>,
    volumes: Vec<String>,
    status: String,
    counter_access_denied: bool,
    temperature: Option<i32>,
    wear: Option<u32>,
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

#[derive(Serialize)]
struct Point {
    stamp: i64,
    temperature: Option<i32>,
    wear: Option<u32>,
    status: String,
}

fn sample(db: &mut rusqlite::Connection, key: &str, point: &Point) -> rusqlite::Result<Vec<Point>> {
    let tx = db.transaction()?;
    tx.execute("INSERT OR REPLACE INTO drive_health(device,stamp,temperature,wear,status) VALUES (?1,?2,?3,?4,?5)",
        rusqlite::params![key,point.stamp,point.temperature,point.wear,point.status])?;
    tx.execute(
        "DELETE FROM drive_health WHERE device=?1 AND stamp IN
        (SELECT stamp FROM drive_health WHERE device=?1 ORDER BY stamp DESC LIMIT -1 OFFSET 120)",
        [key],
    )?;
    tx.commit()?;
    let mut q = db.prepare(
        "SELECT stamp,temperature,wear,status FROM drive_health WHERE device=?1 ORDER BY stamp",
    )?;
    let rows = q.query_map([key], |r| {
        Ok(Point {
            stamp: r.get(0)?,
            temperature: r.get(1)?,
            wear: r.get(2)?,
            status: r.get(3)?,
        })
    })?;
    rows.collect()
}

pub fn snapshot(path: &std::path::Path) -> Result<Vec<DiskHealth>, String> {
    let mut disks = read()?;
    let mut db = crate::store::connect(path).ok();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64;
    let mut ids = std::collections::HashMap::new();
    for d in &disks {
        if let Some(id) = &d.identifier {
            *ids.entry(id.to_owned()).or_insert(0) += 1;
        }
    }
    for disk in &mut disks {
        disk.temperature = disk.temperature.filter(|v| (-50..=150).contains(v));
        disk.max_temperature = disk.max_temperature.filter(|v| (-50..=150).contains(v));
        disk.wear = disk.wear.filter(|v| *v <= 100);
        let id = disk
            .identifier
            .as_ref()
            .filter(|id| !id.trim().is_empty() && ids.get(*id) == Some(&1));
        let key = id.map(|v| blake3::hash(v.as_bytes()).to_hex().to_string());
        let point = Point {
            stamp,
            temperature: disk.temperature,
            wear: disk.wear,
            status: disk.status.clone(),
        };
        if let Some(history) = db
            .as_mut()
            .zip(key)
            .and_then(|(db, key)| sample(db, &key, &point).ok())
        {
            disk.history = history;
        } else {
            disk.history_error = true;
        }
    }
    Ok(disks)
}

#[test]
fn separates_disks_and_keeps_latest_samples() {
    let root = std::env::temp_dir().join(format!("di-wear-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("index.sqlite3");
    crate::store::initialize(&path).unwrap();
    let mut db = crate::store::connect(&path).unwrap();
    let mut point = Point {
        stamp: 0,
        temperature: None,
        wear: None,
        status: "unknown".into(),
    };
    sample(&mut db, "other", &point).unwrap();
    point.temperature = Some(34);
    for i in 1..=121 {
        point.stamp = i;
        sample(&mut db, "first", &point).unwrap();
    }
    let history = sample(&mut db, "first", &point).unwrap();
    assert_eq!(history.len(), 120);
    assert_eq!(history[0].stamp, 2);
    assert_eq!(
        sample(&mut db, "other", &point).unwrap()[0].temperature,
        None
    );
    drop(db);
    std::fs::remove_dir_all(root).unwrap();
}
