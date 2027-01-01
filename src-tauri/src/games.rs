use crate::{model::IndexedFolder, platform};
use serde::Serialize;
use std::path::Path;

pub mod index;
#[cfg(windows)]
mod local;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Game {
    pub id: String,
    pub name: String,
    pub launcher: &'static str,
    pub path: String,
    pub reported_bytes: Option<u64>,
    pub report: Option<IndexedFolder>,
}

#[derive(Serialize,Default)]
pub struct Library {
    pub games: Vec<Game>,
    pub caches: Vec<index::ShaderCache>,
}

pub fn discover(database: &Path) -> Result<Library, String> {
    #[cfg(windows)]
    {
        use crate::store;
        let mut games = windows::discover();
        let db = store::connect(database).map_err(|error| error.to_string())?;
        let scan_ids = store::recent_scan_ids(&db).map_err(|error| error.to_string())?;
        let mut lookup = db.prepare("SELECT scan_id, id, bytes, estimated FROM entries
            WHERE scan_id = ?1 AND path = ?2 COLLATE NOCASE AND directory = 1 LIMIT 1")
            .map_err(|error| error.to_string())?;
        for game in &mut games {
            for id in &scan_ids {
                game.report = store::indexed_folder(&mut lookup, *id, &game.path).map_err(|error| error.to_string())?;
                if game.report.is_some() { break; }
            }
        }
        let caches=index::extend(&db,&mut games).map_err(|e|e.to_string())?;
        games.sort_by_cached_key(|game| (game.name.to_lowercase(), game.id.clone()));
        Ok(Library { games,caches })
    }
    #[cfg(not(windows))]
    {
        let _ = database;
        Ok(Library::default())
    }
}

pub fn storage(game:&Game)->Result<(),String>{
    #[cfg(windows)]
    if game.launcher=="steam" {
        if let Some(app)=game.id.strip_prefix("steam:").and_then(|s|s.split(':').next()).and_then(|s|s.parse::<u32>().ok()) {
            if platform::shell_open(&format!("steam://gameproperties/{app}")) {return Ok(());}
            return windows::open_launcher("steam");
        }
    }
    let _=game;
    Err("Для этой игры управление через Steam недоступно.".into())
}

pub fn open(game: &Game, launcher: bool) -> Result<(), String> {
    if !launcher { return platform::reveal(Path::new(&game.path)); }
    #[cfg(windows)]
    return windows::open_launcher(game.launcher);
    #[cfg(not(windows))]
    Err("Игровые библиотеки доступны в версии для Windows.".into())
}

#[cfg(windows)]
mod windows {
    use super::*;
    use serde::Deserialize;
    use std::{collections::HashSet, fs, io::Read, path::{Component, PathBuf, Prefix}};
    use winreg::{enums::*, RegKey};

    const MAX_MANIFEST: u64 = 4 * 1024 * 1024;

    pub(super) fn read(path: &Path) -> Option<String> {
        let mut text = String::new();
        fs::File::open(path).ok()?.take(MAX_MANIFEST + 1).read_to_string(&mut text).ok()?;
        (text.len() as u64 <= MAX_MANIFEST).then_some(text)
    }

    fn records<'a>(path: &Path, extension: &'a str) -> impl Iterator<Item = PathBuf> + 'a {
        fs::read_dir(path).into_iter().flatten().filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
            .filter(move |entry| entry.path().extension().is_some_and(|ext| ext.eq_ignore_ascii_case(extension)))
            .map(|entry| entry.path())
    }

    pub(super) fn local_path(path: &Path) -> bool {
        path.is_absolute() && matches!(path.components().next(), Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
    }

    fn fields(text: &str) -> Vec<(String, String)> {
        let mut chars = text.chars().peekable();
        let mut key = None;
        let mut result = Vec::new();
        while let Some(ch) = chars.next() {
            match ch {
                '{' | '}' => key = None,
                '/' if chars.peek() == Some(&'/') => {
                    for ch in chars.by_ref() { if ch == '\n' { break; } }
                }
                '"' => {
                    let mut field = String::new();
                    while let Some(ch) = chars.next() {
                        if ch == '"' { break; }
                        if ch == '\\' && matches!(chars.peek().copied(), Some('\\' | '"')) {
                            field.push(chars.next().unwrap());
                        } else { field.push(ch); }
                    }
                    if let Some(key) = key.take() { result.push((key, field)); }
                    else { key = Some(field); }
                }
                _ => {}
            }
        }
        result
    }

    fn steam_roots() -> Vec<PathBuf> {
        let mut roots = Vec::new();
        for (hive, key, field, flags) in [
            (HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath", 0),
            (HKEY_LOCAL_MACHINE, r"Software\Valve\Steam", "InstallPath", KEY_WOW64_32KEY),
            (HKEY_LOCAL_MACHINE, r"Software\Valve\Steam", "InstallPath", KEY_WOW64_64KEY),
        ] {
            if let Ok(path) = RegKey::predef(hive).open_subkey_with_flags(key, KEY_READ | flags)
                .and_then(|key| key.get_value::<String, _>(field))
            {
                roots.push(PathBuf::from(path));
            }
        }
        if let Some(programs) = std::env::var_os("ProgramFiles(x86)") {
            roots.push(PathBuf::from(programs).join("Steam"));
        }
        roots
    }

    fn steam_manifest(path: &Path, library: &Path) -> Option<Game> {
        let manifest = fields(&read(path)?);
        let field = |key| manifest.iter().find(|(name, _)| name.eq_ignore_ascii_case(key)).map(|(_, value)| value.as_str());
        let id = field("appid")?.parse::<u32>().ok()?;
        let name = field("name")?.trim();
        let directory = Path::new(field("installdir")?);
        if name.is_empty() || !matches!(directory.components().collect::<Vec<_>>().as_slice(), [Component::Normal(_)]) { return None; }
        candidate(format!("steam:{id}"), name, "steam", &library.join("common").join(directory),
            field("SizeOnDisk").and_then(|bytes| bytes.parse().ok()))
    }

    pub(super) fn candidate(id: String, name: &str, launcher: &'static str, path: &Path, bytes: Option<u64>) -> Option<Game> {
        if !local_path(path) || name.trim().is_empty() { return None; }
        let path = path.canonicalize().ok()?;
        if !local_path(&path) || !path.is_dir() { return None; }
        Some(Game { id, name: name.into(), launcher, path: platform::display_path(&path),
            reported_bytes: bytes.filter(|bytes| *bytes != 0), report: None })
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct EpicItem {
        app_name: String,
        display_name: String,
        install_location: String,
        install_size: Option<u64>,
        main_game_app_name: Option<String>,
        #[serde(rename = "bIsIncompleteInstall", default)]
        incomplete: bool,
    }

    fn epic_manifest(path: &Path) -> Option<Game> {
        let content = read(path)?;
        let item: EpicItem = serde_json::from_str(content.trim_start_matches('\u{feff}')).ok()?;
        if item.incomplete || item.app_name.is_empty() || item.main_game_app_name.as_ref()
            .is_some_and(|name| !name.is_empty() && *name != item.app_name) { return None; }
        candidate(format!("epic:{}", item.app_name), &item.display_name, "epic", Path::new(&item.install_location), item.install_size)
    }

    pub(super) fn discover() -> Vec<Game> {
        let mut libraries = HashSet::new();
        for root in steam_roots().into_iter().filter(|root| local_path(root)) {
            let apps = root.join("steamapps");
            if let Some(text) = read(&apps.join("libraryfolders.vdf")) {
                for (key, value) in fields(&text) {
                    let location = PathBuf::from(value);
                    if (key.eq_ignore_ascii_case("path") || key.parse::<u32>().is_ok()) && local_path(&location) {
                        libraries.insert(location.join("steamapps"));
                    }
                }
            }
            libraries.insert(apps);
        }
        let mut games = libraries.iter().flat_map(|library| records(library, "acf")
            .filter(|file| file.file_name().is_some_and(|name| name.to_string_lossy().starts_with("appmanifest_")))
            .filter_map(|file| steam_manifest(&file, library))).collect::<Vec<_>>();
        if let Some(program_data) = std::env::var_os("ProgramData") {
            let manifests = PathBuf::from(program_data).join(r"Epic\EpicGamesLauncher\Data\Manifests");
            games.extend(records(&manifests, "item").filter_map(|file| epic_manifest(&file)));
        }
        let manifest_paths: HashSet<_> = games.iter().map(|game| game.path.to_lowercase()).collect();
        games.extend(super::local::discover().into_iter()
            .filter(|game| !manifest_paths.contains(&game.path.to_lowercase())));
        // Keep separate installations of the same game, while coalescing aliases of one folder.
        let mut seen = HashSet::new();
        games.retain(|game| seen.insert((game.id.clone(), game.path.to_lowercase())));
        for game in &mut games { game.id = format!("{}:{}", game.id, game.path); }
        games
    }

    pub(super) fn open_launcher(launcher: &str) -> Result<(), String> {
        let uri = match launcher {
            "steam" => "steam://open/games",
            "epic" => "com.epicgames.launcher://",
            _ => return Err("Этот лаунчер недоступен.".into()),
        };
        if crate::platform::shell_open(uri) { Ok(()) }
        else { Err("Windows не смогла открыть игровой лаунчер.".into()) }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn reads_escaped_steam_library_paths_and_manifest_fields() {
            let vdf = r#""libraryfolders" { "0" { "path" "D:\\Games" } "1" "E:\\SteamLibrary" }"#;
            let values = fields(vdf);
            assert!(values.iter().any(|(key, value)| key == "path" && value == r"D:\Games"));
            assert!(values.iter().any(|(key, value)| key == "1" && value == r"E:\SteamLibrary"));
            assert_eq!(fields(r#""AppState" { "name" "A \"Game\"" }"#)[0].1, "A \"Game\"");
        }
    }
}
