use crate::{
    model::{Entry, Scan},
    store,
};
use rusqlite::{params, Connection, TransactionBehavior};
use serde::Serialize;
use std::{collections::HashSet, path::Path};

const DAY: i64 = 86_400_000;

#[derive(Serialize)]
pub struct Sample {
    stamp: i64,
    bytes: u64,
    used: Option<u64>,
}

pub fn record(
    db: &Connection,
    root: &str,
    stamp: i64,
    bytes: u64,
    used: Option<u64>,
) -> rusqlite::Result<()> {
    db.execute(
        "INSERT OR REPLACE INTO usage_samples VALUES (?1,?2,?3,?4)",
        params![root, stamp, bytes, used],
    )?;
    db.execute(
        "DELETE FROM usage_samples WHERE stamp < ?1",
        [stamp - 366 * DAY],
    )?;
    Ok(())
}

pub fn prune(db: &Connection) -> rusqlite::Result<usize> {
    db.execute("DELETE FROM scans WHERE id IN (SELECT id FROM scans WHERE pinned=0 ORDER BY id DESC LIMIT -1 OFFSET ?1)",[store::HISTORY_LIMIT])
}

fn error(e: rusqlite::Error) -> String {
    e.to_string()
}

pub fn pin(database: &Path, id: i64, pinned: bool) -> Result<Vec<Scan>, String> {
    let mut db = store::connect(database).map_err(error)?;
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(error)?;
    if tx
        .execute(
            "UPDATE scans SET pinned=?1 WHERE id=?2",
            params![pinned, id],
        )
        .map_err(error)?
        != 1
    {
        return Err("Отчёт больше не доступен.".into());
    }
    let count: i64 = tx
        .query_row("SELECT count(*) FROM scans WHERE pinned=1", [], |row| {
            row.get(0)
        })
        .map_err(error)?;
    if count > 3 {
        return Err("Можно закрепить три отчёта. Открепи один из них.".into());
    }
    // Keep an open report usable after unpinning. Enforce retention when
    // the next distinct snapshot is committed, never during navigation.
    tx.commit().map_err(error)?;
    store::history(database).map_err(error)
}

pub fn samples(database: &Path, id: i64) -> Result<Vec<Sample>, String> {
    let db = store::connect(database).map_err(error)?;
    let mut q=db.prepare("SELECT stamp,bytes,used FROM usage_samples WHERE root=(SELECT root FROM scans WHERE id=?1) ORDER BY stamp").map_err(error)?;
    let rows = q
        .query_map([id], |row| {
            Ok(Sample {
                stamp: row.get(0)?,
                bytes: row.get(1)?,
                used: row.get(2)?,
            })
        })
        .map_err(error)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(error)
}

#[derive(Serialize)]
pub struct Project {
    entry: Entry,
    kind: &'static str,
}

fn classify(path: &str, name: &str, project: bool, cargo: bool) -> Option<&'static str> {
    let lower = path.replace('\\', "/").to_lowercase();
    let at = |suffix: &str| lower.ends_with(suffix);
    Some(match name {
        "bin" | "obj" if project => "dotnet",
        ".vs" => "visual",
        "packages" if at("/.nuget/packages") => "nuget",
        "node_modules" => "node",
        "npm-cache" | "_cacache" | ".pnpm-store" => "npm",
        "cache" if at("/yarn/cache") || at("/.yarn/cache") || at("/npm/cache") => "npm",
        "store" if at("/pnpm/store") => "npm",
        ".venv" => "venv",
        "__pycache__" => "python",
        "target" if cargo => "rust",
        "registry" | "git" if lower.contains("/.cargo/") => "cargo",
        ".gradle" => "gradle",
        "sdk" if at("/android/sdk") => "android",
        "avd" if at("/.android/avd") => "emulator",
        n if n.ends_with(".vhdx") && lower.contains("/docker/") => "docker",
        "ext4.vhdx"
            if lower.contains("/wsl/")
                || lower.contains("/packages/")
                || lower.contains("/lxss/") =>
        {
            "wsl"
        }
        _ => return None,
    })
}

pub fn projects(database: &Path, scan: i64) -> Result<Vec<Project>, String> {
    let db = store::connect(database).map_err(error)?;
    let tx = db.unchecked_transaction().map_err(error)?;
    let mut q=tx.prepare(&format!("SELECT {},name_key FROM entries NOT INDEXED
        WHERE scan_id=?1 AND id > (SELECT root_id FROM scans WHERE id=?1)
        AND id < (SELECT root_id+files+folders FROM scans WHERE id=?1)
        AND bytes>0 AND parent_id IS NOT NULL AND rule NOT IN ('cloud','recycle','windows','system-file')
        AND ((directory=1 AND name_key IN ('bin','obj','.vs','packages','node_modules','npm-cache','_cacache','.pnpm-store',
        'cache','store','.venv','__pycache__','target','registry','git','.gradle','sdk','avd'))
        OR (directory=0 AND name_key LIKE '%.vhdx')) ORDER BY id",store::ENTRY_COLUMNS)).map_err(error)?;
    let mut markers=tx.prepare("SELECT EXISTS(SELECT 1 FROM entries WHERE scan_id=?1 AND parent_id=?2 AND directory=0 AND
        (name_key GLOB '*.csproj' OR name_key GLOB '*.fsproj' OR name_key GLOB '*.vbproj' OR name_key GLOB '*.vcxproj')),
        EXISTS(SELECT 1 FROM entries WHERE scan_id=?1 AND parent_id=?2 AND name_key='cargo.toml' AND directory=0)").map_err(error)?;
    let mut rows = q.query([scan]).map_err(error)?;
    let mut roots = HashSet::new();
    let mut output = Vec::new();
    while let Some(row) = rows.next().map_err(error)? {
        let entry = store::entry(row).map_err(error)?;
        if Path::new(&entry.path)
            .ancestors()
            .skip(1)
            .any(|p| roots.contains(p))
        {
            continue;
        }
        let key: String = row.get(10).map_err(error)?;
        let (dotnet, cargo) = if matches!(key.as_str(), "bin" | "obj" | "target") {
            markers
                .query_row(params![scan, entry.parent_id], |row| {
                    Ok((row.get(0)?, row.get(1)?))
                })
                .map_err(error)?
        } else {
            (false, false)
        };
        if let Some(kind) = classify(&entry.path, &key, dotnet, cargo) {
            if entry.directory {
                roots.insert(std::path::PathBuf::from(&entry.path));
            }
            output.push(Project { entry, kind });
        }
    }
    output.sort_by_key(|item| std::cmp::Reverse(item.entry.bytes));
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, sync::atomic::AtomicBool};
    #[test]
    fn sample_retention_pins_and_project_boundaries() {
        let base = std::env::temp_dir().join(format!("di-insights-{}", std::process::id()));
        let root = base.join("project");
        let db = base.join("index.sqlite3");
        fs::create_dir_all(root.join("node_modules/inner/node_modules")).unwrap();
        fs::create_dir_all(root.join("bin")).unwrap();
        fs::create_dir_all(root.join("tools/bin")).unwrap();
        fs::write(root.join("node_modules/inner/node_modules/a"), [5; 8192]).unwrap();
        fs::write(root.join("bin/project.dll"), [2; 8192]).unwrap();
        fs::write(root.join("tools/bin/tool.exe"), [2; 8192]).unwrap();
        fs::write(root.join("test.csproj"), []).unwrap();
        store::initialize(&db).unwrap();
        let run = || {
            crate::scan::run(&db, &root, &AtomicBool::new(false), false, |_| {})
                .unwrap()
                .unwrap()
        };
        let first = run();
        assert_eq!(projects(&db, first.id).unwrap().len(), 2);
        pin(&db, first.id, true).unwrap();
        for index in 1..=10 {
            fs::write(root.join(format!("extra{index}")), []).unwrap();
            run();
        }
        let all = store::history(&db).unwrap();
        assert_eq!(all.len(), 9);
        assert!(all.last().unwrap().pinned);
        assert!(samples(&db, first.id).unwrap().len() > 8);
        assert_eq!(pin(&db, first.id, false).unwrap().len(), 9);
        fs::write(root.join("extra11"), []).unwrap();
        let latest = run();
        assert_eq!(store::history(&db).unwrap().len(), 8);
        let before = samples(&db, latest.id).unwrap().len();
        std::thread::sleep(std::time::Duration::from_millis(16));
        assert!(run().reused);
        assert!(samples(&db, latest.id).unwrap().len() > before);
        assert_eq!(store::history(&db).unwrap().len(), 8);
        store::clear_history(&db).unwrap();
        assert_eq!(
            store::connect(&db)
                .unwrap()
                .query_row("SELECT count(*) FROM usage_samples", [], |r| r
                    .get::<_, usize>(0))
                .unwrap(),
            0
        );
        fs::remove_dir_all(base).unwrap();
    }
}
