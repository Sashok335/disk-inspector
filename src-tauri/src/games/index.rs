use super::Game;
use crate::{
    model::{Entry, IndexedFolder},
    store,
};
use rusqlite::{params, Connection, OptionalExtension};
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
    } else if [
        "/curseforge/minecraft/instances",
        "/prismlauncher/instances",
        "/multimc/instances",
        "/atlauncher/instances",
    ]
    .iter()
    .any(|suffix| p.ends_with(suffix))
        || p.ends_with("/modrinthapp/profiles")
    {
        "minecraft"
    } else {
        return None;
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShaderCache {
    scan_id: i64,
    kind: &'static str,
    entry: Entry,
}

fn shader(path: &str) -> Option<&'static str> {
    let p = path.replace('\\', "/").to_lowercase();
    let (parent, name) = p.rsplit_once('/')?;
    match (parent.rsplit('/').next()?, name) {
        ("nvidia", "dxcache" | "glcache" | "computecache") | ("nvidia corporation", "nv_cache") => {
            Some("NVIDIA")
        }
        ("amd", "dxcache" | "dxccache" | "glcache" | "vkcache" | "dxc_cache") => Some("AMD"),
        ("local", "d3dscache") if parent.ends_with("/appdata/local") => Some("DirectX"),
        _ => None,
    }
}

// Read only the latest snapshot per root. Match data folders and executables
// together so that an empty library or an arbitrary "_Data" isn't a game.
pub fn extend(db: &Connection, games: &mut Vec<Game>) -> rusqlite::Result<Vec<ShaderCache>> {
    let mut known: HashSet<_> = games.iter().map(|g| g.path.to_lowercase()).collect();
    let reports = db
        .prepare("SELECT id,root FROM scans ORDER BY id DESC")?
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                std::path::PathBuf::from(row.get::<_, String>(1)?.to_lowercase()),
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let latest = |path: &str| {
        let path = path.to_lowercase();
        reports
            .iter()
            .find(|(_, root)| Path::new(&path).starts_with(root))
            .map(|(id, _)| *id)
    };
    let mut by_path=db.prepare(&format!("SELECT {} FROM entries WHERE scan_id=?1 AND path=?2 COLLATE NOCASE AND directory=1 AND bytes>0 LIMIT 1",store::ENTRY_COLUMNS))?;
    let mut caches = Vec::new();
    let mut seen = HashSet::new();
    let mut libraries=db.prepare("SELECT e.scan_id,e.id,e.path,e.name_key,e.parent_id
        FROM scans s CROSS JOIN entries e NOT INDEXED
        WHERE s.id IN (SELECT max(id) FROM scans GROUP BY root)
        AND e.id>=s.root_id AND e.id<s.root_id+s.files+s.folders AND e.scan_id=s.id
        AND e.directory=1 AND e.bytes>0 AND e.name_key IN
        ('common','epic games','games','gog games','origin games','ea games','xboxgames','rockstar games','instances','profiles',
        'dxcache','dxccache','dxc_cache','glcache','computecache','nv_cache','vkcache','d3dscache',
        'genshinimpact_data','yuanshen_data','starrail_data','zenlesszonezero_data','hearthstone_data','.egstore')
        ORDER BY e.scan_id DESC,e.id")?;
    let mut children = db.prepare(&format!(
        "SELECT {} FROM entries WHERE scan_id=?1 AND parent_id=?2 AND directory=1 AND bytes>0",
        store::ENTRY_COLUMNS
    ))?;
    let mut lookup = db.prepare(&format!(
        "SELECT {} FROM entries WHERE scan_id=?1 AND id=?2 AND directory=1",
        store::ENTRY_COLUMNS
    ))?;
    let mut executable=db.prepare("SELECT EXISTS(SELECT 1 FROM entries WHERE scan_id=?1 AND parent_id=?2 AND directory=0 AND name_key=?3)")?;
    let mut markers=db.prepare("SELECT EXISTS(SELECT 1 FROM entries WHERE scan_id=?1 AND parent_id=?2 AND
        ((directory=0 AND (name_key GLOB '*.exe' OR name_key GLOB 'goggame-*.info' OR name_key IN ('minecraftinstance.json','instance.cfg','mmc-pack.json')))
        OR (directory=1 AND name_key IN ('__installer','content','.egstore','binaries','bin','mods','saves','versions','.minecraft'))))")?;
    let mut roots = libraries.query([])?;
    while let Some(row) = roots.next()? {
        let path: String = row.get(2)?;
        let scan: i64 = row.get(0)?;
        let folder: i64 = row.get(1)?;
        if let Some(kind) = shader(&path) {
            if latest(&path) == Some(scan)
                && seen.insert(path.to_lowercase())
                && Path::new(&path).is_dir()
            {
                caches.push(ShaderCache {
                    scan_id: scan,
                    kind,
                    entry: lookup.query_row(params![scan, folder], store::entry)?,
                });
            }
            continue;
        }
        let name: String = row.get(3)?;
        let (launcher, items) = if let Some(source) = library(&path) {
            (
                source,
                children
                    .query_map(params![scan, folder], store::entry)?
                    .collect::<rusqlite::Result<Vec<_>>>()?,
            )
        } else {
            let Some(parent) = row.get::<_, Option<i64>>(4)? else {
                continue;
            };
            let source = match name.as_str() {
                ".egstore" => "epic",
                "hearthstone_data" => "battle-net",
                "genshinimpact_data"
                | "yuanshen_data"
                | "starrail_data"
                | "zenlesszonezero_data" => "hoyo",
                _ => continue,
            };
            if let Some(base) = name.strip_suffix("_data") {
                if !executable.query_row(params![scan, parent, format!("{base}.exe")], |r| {
                    r.get::<_, bool>(0)
                })? {
                    continue;
                }
            }
            (
                source,
                vec![lookup.query_row(params![scan, parent], store::entry)?],
            )
        };
        for item in items {
            let key = item.path.to_lowercase();
            // The library identifies the folder; a later scan of just that
            // folder is authoritative for its contents, even if it is empty.
            let current = latest(&item.path).unwrap_or(scan);
            let item = if current > scan {
                let Some(entry) = by_path
                    .query_row(params![current, item.path], store::entry)
                    .optional()?
                else {
                    continue;
                };
                entry
            } else {
                item
            };
            let scan = current;
            if known.contains(&key)
                || matches!(
                    item.name.to_lowercase().as_str(),
                    "launcher"
                        | "social club"
                        | "directxredist"
                        | "launcherpatch"
                        | "steamworks shared"
                )
                || known.iter().any(|other| {
                    Path::new(other).starts_with(&key) || Path::new(&key).starts_with(other)
                })
                || !markers.query_row(params![scan, item.id], |r| r.get::<_, bool>(0))?
                || !Path::new(&item.path).is_dir()
            {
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
    caches.sort_by_key(|cache| std::cmp::Reverse(cache.entry.bytes));
    Ok(caches)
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
        "dlc" | "dlcs" | "expansions" | "downloadablecontent" => "dlc",
        "mods" | "modpacks" | "plugins" | "workshop" | "behavior_packs" => "mods",
        "resourcepacks" | "resource_packs" | "shaderpacks" | "texturepacks" | "assets"
        | "textures" | "resources" | "paks" | "streamingassets" => "packs",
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
    fn relocated_game_and_shader_caches_use_latest_snapshot() {
        use std::fs;
        let base = std::env::temp_dir().join(format!("di-shaders-{}", std::process::id()));
        let root = base.join("Drive");
        for name in [
            "AppData/Local/NVIDIA/DXCache",
            "AMD/VkCache",
            "AppData/Local/D3DSCache",
            "other/DXCache",
            "loose/StarRail_Data",
            "relocated/StarRail_Data",
            "relocated/DLC/mods",
            "relocated/Textures",
        ] {
            fs::create_dir_all(root.join(name)).unwrap();
            fs::write(root.join(name).join("a.dat"), [1; 8192]).unwrap();
        }
        fs::write(root.join("relocated/StarRail.exe"), [2; 8192]).unwrap();
        let db = base.join("index.sqlite3");
        store::initialize(&db).unwrap();
        for path in [&root, &root.join("AppData")] {
            crate::scan::run(&db, path, &crate::scan::Control::new(false), false, |_| {}).unwrap();
        }
        let mut games = Vec::new();
        let caches = extend(&store::connect(&db).unwrap(), &mut games).unwrap();
        assert_eq!(caches.len(), 3);
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].launcher, "hoyo");
        let parts = parts(&db, games[0].report.as_ref().unwrap()).unwrap();
        assert_eq!(parts.len(), 2);
        assert!(parts.iter().any(|p| p.kind == "dlc"));
        assert!(parts.iter().any(|p| p.kind == "packs"));
        extend(&store::connect(&db).unwrap(), &mut games).unwrap();
        assert_eq!(games.len(), 1);
        fs::remove_dir_all(base).unwrap();
    }
    #[test]
    fn rescan_of_game_alone_updates_its_size_and_removes_empty_candidates() {
        use std::fs;
        let base = std::env::temp_dir().join(format!("di-rescan-game-{}", std::process::id()));
        let root = base.join("Drive");
        let game = root.join("SteamApps/common/Example");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join("test.exe"), [7; 8192]).unwrap();
        let db = base.join("index.sqlite3");
        store::initialize(&db).unwrap();
        let scan = |path: &Path| {
            crate::scan::run(&db, path, &crate::scan::Control::new(false), false, |_| {}).unwrap()
        };
        scan(&root);
        fs::write(game.join("resources.bin"), [1; 16384]).unwrap();
        scan(&game);
        let mut games = Vec::new();
        let conn = store::connect(&db).unwrap();
        extend(&conn, &mut games).unwrap();
        assert_eq!(games.len(), 1);
        assert_eq!(
            games[0].report.as_ref().unwrap().scan_id,
            store::recent_scan_ids(&conn).unwrap()[0]
        );
        fs::remove_file(game.join("test.exe")).unwrap();
        scan(&game);
        games.clear();
        extend(&conn, &mut games).unwrap();
        assert!(games.is_empty());
        drop(conn);
        fs::remove_dir_all(base).unwrap();
    }
    #[test]
    fn catalog_and_worlds_do_not_double_count() {
        use std::fs;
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
        crate::scan::run(&db, &root, &crate::scan::Control::new(false), false, |_| {}).unwrap();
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
