use super::Game;
use crate::{
    model::{Entry, IndexedFolder},
    store,
};
use rusqlite::{params, Connection};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

fn library(path: &str) -> Option<&'static str> {
    let p = path.replace('\\', "/").to_lowercase();
    let p = p.trim_end_matches('/');
    Some(if p.ends_with("/steamapps/common") {
        "steam"
    } else if p.ends_with("/epic games") {
        "epic"
    } else if p.ends_with("/gog games") || p.ends_with("/gog galaxy/games") {
        "gog"
    } else if p.ends_with("/ea games") || p.ends_with("/origin games") {
        "ea"
    } else if p.ends_with("/ubisoft game launcher/games") || p.ends_with("/ubisoft/games") {
        "ubisoft"
    } else if p.ends_with("/xboxgames") {
        "xbox"
    } else if p.ends_with("/rockstar games") {
        "rockstar"
    } else if p.ends_with("/curseforge/minecraft/instances") || p.ends_with("/modrinthapp/profiles")
    {
        "minecraft"
    } else {
        return None;
    })
}

// Only examine the newest report per scan root. Require signs of a game inside
// library folders, and keep unregistered installations distinct from manifests.
pub fn extend(db: &Connection, games: &mut Vec<Game>) -> rusqlite::Result<()> {
    let mut known: HashSet<_> = games.iter().map(|g| g.path.to_lowercase()).collect();
    let mut libraries=db.prepare("SELECT e.scan_id,e.id,e.path
        FROM scans s CROSS JOIN entries e NOT INDEXED
        WHERE s.id IN (SELECT max(id) FROM scans GROUP BY root)
        AND e.id>=s.root_id AND e.id<s.root_id+s.files+s.folders AND e.scan_id=s.id
        AND e.directory=1 AND e.bytes>0 AND e.name_key IN
        ('common','epic games','games','gog games','origin games','ea games','xboxgames','rockstar games','instances','profiles')
        ORDER BY scan_id DESC")?;
    let mut children = db.prepare(&format!(
        "SELECT {} FROM entries WHERE scan_id=?1 AND parent_id=?2 AND directory=1 AND bytes>0",
        store::ENTRY_COLUMNS
    ))?;
    let mut markers=db.prepare("SELECT EXISTS(SELECT 1 FROM entries WHERE scan_id=?1 AND parent_id=?2 AND
        ((directory=0 AND (name_key GLOB '*.exe' OR name_key GLOB 'goggame-*.info' OR name_key='minecraftinstance.json'))
        OR (directory=1 AND name_key IN ('__installer','content','.egstore','binaries','bin','mods','saves','versions'))))")?;
    let mut roots = libraries.query([])?;
    while let Some(row) = roots.next()? {
        let path: String = row.get(2)?;
        let Some(launcher) = library(&path) else {
            continue;
        };
        let scan: i64 = row.get(0)?;
        let folder: i64 = row.get(1)?;
        let mut items = children.query(params![scan, folder])?;
        while let Some(row) = items.next()? {
            let item = store::entry(row)?;
            let key = item.path.to_lowercase();
            if known.contains(&key)
                || matches!(
                    item.name.to_lowercase().as_str(),
                    "launcher" | "social club" | "directxredist" | "launcherpatch"
                )
            {
                continue;
            }
            if !markers.query_row(params![scan, item.id], |r| r.get::<_, bool>(0))? {
                continue;
            }
            if !Path::new(&item.path).is_dir() {
                continue;
            }
            known.insert(key);
            games.push(Game {
                id: format!("index:{}", item.path),
                name: item.name,
                launcher,
                path: item.path,
                reported_bytes: None,
                report: Some(IndexedFolder {
                    scan_id: scan,
                    folder_id: item.id,
                    bytes: item.bytes,
                    estimated: item.estimated,
                }),
            });
        }
    }
    Ok(())
}

#[derive(Serialize)]
pub struct Part {
    kind: &'static str,
    entry: Entry,
}

fn group(name: &str) -> Option<&'static str> {
    Some(match name {
        "saves" | "savegames" | "savegame" | "minecraftworlds" | "save data" | "gamesaves" => {
            "saves"
        }
        "mods" | "modpacks" | "plugins" | "workshop" | "behavior_packs" => "mods",
        "resourcepacks" | "resource_packs" | "shaderpacks" | "texturepacks" | "assets" => "packs",
        "versions" | "libraries" | "runtime" => "runtime",
        "shadercache" | "cache" | "caches" | "gpucache" | "webcache" | "deriveddatacache" => {
            "cache"
        }
        "screenshots" | "captures" | "replays" => "captures",
        "logs" | "crash-reports" | "crashes" => "logs",
        _ => return None,
    })
}

pub fn parts(database: &Path, report: &IndexedFolder) -> rusqlite::Result<Vec<Part>> {
    let db = store::connect(database)?;
    let mut q=db.prepare(&format!("WITH RECURSIVE tree(id) AS (
        SELECT id FROM entries WHERE scan_id=?1 AND id=?2 AND directory=1
        UNION ALL SELECT e.id FROM entries e JOIN tree t ON t.id=e.parent_id WHERE e.scan_id=?1 AND e.directory=1 AND e.bytes>0
    ) SELECT {},name_key FROM entries WHERE id IN (SELECT id FROM tree) AND id!=?2 ORDER BY id",store::ENTRY_COLUMNS))?;
    let mut rows = q.query(params![report.scan_id, report.folder_id])?;
    let mut classified: HashMap<i64, &'static str> = HashMap::new();
    let mut output = Vec::new();
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let parent: i64 = row.get(1)?;
        if let Some(&kind) = classified.get(&parent) {
            if kind == "saves" {
                output.push(Part {
                    kind: "world",
                    entry: store::entry(row)?,
                });
            }
            classified.insert(id, "nested");
            continue;
        }
        let name: String = row.get(10)?;
        if let Some(kind) = group(&name) {
            classified.insert(id, kind);
            output.push(Part {
                kind,
                entry: store::entry(row)?,
            });
        }
    }
    output.sort_by_key(|part| std::cmp::Reverse(part.entry.bytes));
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_and_worlds_do_not_double_count() {
        use std::{fs, sync::atomic::AtomicBool};
        let base = std::env::temp_dir().join(format!("di-games-{}", std::process::id()));
        let root = base.join("Games");
        let game = root.join("XboxGames/Example/Content");
        fs::create_dir_all(game.join("saves/World/mods")).unwrap();
        fs::create_dir_all(game.join("mods/cache")).unwrap();
        fs::write(game.join("saves/World/mods/a.dat"), [7; 8192]).unwrap();
        fs::write(game.join("mods/cache/b.dat"), [8; 8192]).unwrap();
        fs::create_dir_all(root.join("XboxGames/empty")).unwrap();
        fs::write(root.join("XboxGames/empty/notes.txt"), [1; 8192]).unwrap();
        let db = base.join("index.sqlite3");
        store::initialize(&db).unwrap();
        crate::scan::run(&db, &root, &AtomicBool::new(false), false, |_| {}).unwrap();
        let mut games = Vec::new();
        extend(&store::connect(&db).unwrap(), &mut games).unwrap();
        assert_eq!(games.len(), 1);
        let report = games[0].report.as_ref().unwrap();
        let items = parts(&db, report).unwrap();
        assert_eq!(items.len(), 3);
        assert!(items
            .iter()
            .any(|e| e.kind == "world" && e.entry.name == "World"));
        assert_eq!(
            items
                .iter()
                .filter(|e| e.kind != "world")
                .map(|p| p.entry.bytes)
                .sum::<u64>(),
            report.bytes
        );
        fs::remove_dir_all(base).unwrap();
    }
}
