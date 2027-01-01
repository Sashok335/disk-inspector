use super::{windows::{candidate, local_path, read}, Game};
use serde_json::Value;
use std::{collections::HashSet, fs, path::{Path, PathBuf}};
use winreg::{enums::*, RegKey};

struct KnownGame {
    id: &'static str,
    title: &'static str,
    source: &'static str,
    folders: &'static [&'static str],
    executables: &'static [&'static str],
}

const KNOWN: &[KnownGame] = &[
    KnownGame { id: "genshin", title: "Genshin Impact", source: "hoyo",
        folders: &["Genshin Impact", "Genshin Impact Game", r"Genshin Impact\Genshin Impact Game"], executables: &["GenshinImpact.exe", "YuanShen.exe"] },
    KnownGame { id: "star-rail", title: "Honkai: Star Rail", source: "hoyo",
        folders: &["Honkai Star Rail", "Honkai Star Rail Game", r"Honkai Star Rail\Honkai Star Rail Game", "Star Rail", r"Honkai\Star Rail"], executables: &["StarRail.exe"] },
    KnownGame { id: "zenless", title: "Zenless Zone Zero", source: "hoyo",
        folders: &["Zenless Zone Zero", "ZenlessZoneZero Game", r"Zenless Zone Zero\ZenlessZoneZero Game"], executables: &["ZenlessZoneZero.exe"] },
    KnownGame { id: "honkai-3", title: "Honkai Impact 3rd", source: "hoyo",
        folders: &["Honkai Impact 3rd", "Honkai Impact 3", "Honkai Impact 3rd Game"], executables: &["BH3.exe"] },
    KnownGame { id: "valorant", title: "VALORANT", source: "riot",
        folders: &["VALORANT", r"VALORANT\live"], executables: &["VALORANT.exe", r"live\VALORANT.exe"] },
    KnownGame { id: "league", title: "League of Legends", source: "riot",
        folders: &["League of Legends"], executables: &["LeagueClient.exe"] },
    KnownGame { id: "warcraft", title: "World of Warcraft", source: "battle-net",
        folders: &["World of Warcraft"], executables: &[r"_retail_\Wow.exe", r"_classic_\WowClassic.exe", r"_classic_era_\WowClassic.exe"] },
    KnownGame { id: "overwatch", title: "Overwatch", source: "battle-net",
        folders: &["Overwatch"], executables: &[r"_retail_\Overwatch.exe", "Overwatch.exe"] },
    KnownGame { id: "hearthstone", title: "Hearthstone", source: "battle-net",
        folders: &["Hearthstone"], executables: &["Hearthstone.exe"] },
    KnownGame { id: "starcraft-2", title: "StarCraft II", source: "battle-net",
        folders: &["StarCraft II"], executables: &["StarCraft II.exe"] },
    KnownGame { id: "diablo-3", title: "Diablo III", source: "battle-net",
        folders: &["Diablo III"], executables: &["Diablo III.exe", r"x64\Diablo III64.exe"] },
    KnownGame { id: "wuwa", title: "Wuthering Waves", source: "kuro",
        folders: &["Wuthering Waves", "Wuthering Waves Game", r"Wuthering Waves\Wuthering Waves Game"], executables: &["Wuthering Waves.exe"] },
    KnownGame { id: "diablo-4", title: "Diablo IV", source: "battle-net",
        folders: &["Diablo IV"], executables: &["Diablo IV.exe"] },
];

fn environment(key: &str) -> Option<PathBuf> {
    let result = PathBuf::from(std::env::var_os(key)?);
    local_path(&result).then_some(result)
}

fn json(path: &Path) -> Option<Value> {
    serde_json::from_str(read(path)?.trim_start_matches('\u{feff}')).ok()
}

fn existing_game(game: &KnownGame, folder: &Path) -> Option<Game> {
    if !local_path(folder) || folder.parent().is_none()
        || !game.executables.iter().any(|exe| folder.join(exe).is_file()) { return None; }
    let folder = if game.id == "valorant" && folder.file_name().is_some_and(|name| name.eq_ignore_ascii_case("live"))
        && folder.parent()?.file_name().is_some_and(|name| name.eq_ignore_ascii_case("VALORANT")) {
        folder.parent()?
    } else { folder };
    candidate(format!("{}:{}", game.source, game.id), game.title, game.source, folder, None)
}

fn config_path(text: &str, key: &str, separator: char) -> Option<PathBuf> {
    text.trim_start_matches('\u{feff}').lines().filter_map(|line| line.split_once(separator))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case(key))
        .map(|(_, path)| PathBuf::from(path.trim().trim_matches('"')))
        .filter(|path| local_path(path))
}

fn registered_roots() -> HashSet<PathBuf> {
    let mut roots = HashSet::new();
    for (hive, view) in [(HKEY_CURRENT_USER, 0), (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY), (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY)] {
        let Ok(uninstall) = RegKey::predef(hive).open_subkey_with_flags(
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall", KEY_READ | view,
        ) else { continue; };
        for key in uninstall.enum_keys().filter_map(Result::ok) {
            let Ok(key) = uninstall.open_subkey_with_flags(key, KEY_READ | view) else { continue; };
            let name = key.get_value::<String, _>("DisplayName").unwrap_or_default().to_lowercase();
            if !["hoyoplay", "mihoyo", "riot client", "battle.net"].iter().any(|title| name.contains(title))
                && !KNOWN.iter().any(|game| game.folders.iter().any(|folder| name == folder.to_lowercase())) { continue; }
            if let Ok(path) = key.get_value::<String, _>("InstallLocation") {
                let path = PathBuf::from(path.trim().trim_matches('"'));
                if local_path(&path) { roots.insert(path); }
            }
        }
    }
    roots
}

fn game_roots() -> HashSet<PathBuf> {
    let mut roots = registered_roots();
    for root in crate::platform::drives().into_iter().map(|drive| PathBuf::from(drive.path))
        .chain(["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"].into_iter().filter_map(environment))
    {
        roots.insert(root.clone());
        for path in [r"Games", r"HoYoPlay", r"HoYoPlay\games", r"HoYoPlay\resources\games",
            r"HoYo Games", r"Riot Games", r"Battle.net\Games", r"KuroGames", r"KRLauncher\games"] { roots.insert(root.join(path)); }
    }
    if let Some(program_data) = environment("ProgramData") {
        let riot = program_data.join("Riot Games");
        if let Some(config) = json(&riot.join("RiotClientInstalls.json")) {
            if let Some(installs) = config["associated_client"].as_object() {
                roots.extend(installs.keys().map(Path::new).filter(|path| local_path(path))
                    .filter_map(|path| path.parent().map(Path::to_owned)));
            }
        }
        for game in ["valorant.live", "league_of_legends.live"] {
            let file = riot.join("Metadata").join(game).join(format!("{game}.product_settings.yaml"));
            if let Some(path) = read(&file).and_then(|text| config_path(&text, "product_install_full_path", ':')) { roots.insert(path); }
        }
    }
    roots.retain(|root| root.is_dir());
    roots
}

fn known_installations() -> Vec<Game> {
    let roots = game_roots();
    let mut inspected = HashSet::new();
    let mut games = Vec::new();
    for root in roots {
        for game in KNOWN {
            for folder in std::iter::once(root.clone()).chain(game.folders.iter().map(|name| root.join(name))) {
                if inspected.insert((game.id, folder.clone())) {
                    if let Some(found) = existing_game(game, &folder) { games.push(found); }
                }
                if game.source != "hoyo" { continue; }
                let Some(path) = read(&folder.join("config.ini"))
                    .and_then(|text| config_path(&text, "game_install_path", '=')) else { continue; };
                if inspected.insert((game.id, path.clone())) {
                    if let Some(found) = existing_game(game, &path) { games.push(found); }
                }
            }
        }
    }
    games
}

fn minecraft_java(folder: &Path, title: &str) -> Option<Game> {
    if !local_path(folder) || !["versions", "assets", "saves", "mods"].iter().any(|name| folder.join(name).is_dir())
        && !["options.txt", "launcher_profiles.json"].iter().any(|name| folder.join(name).is_file()) { return None; }
    candidate("minecraft:java".into(), title, "minecraft", folder, None)
}

fn minecraft() -> Vec<Game> {
    let mut games = Vec::new();
    if let Some(roaming) = environment("APPDATA") {
        let base = roaming.join(".minecraft");
        games.extend(minecraft_java(&base, "Minecraft: Java Edition"));
        for config in ["launcher_profiles.json", "launcher_profiles_microsoft_store.json"] {
            if let Some(profiles) = json(&base.join(config)) {
                if let Some(profiles) = profiles["profiles"].as_object() {
                    for profile in profiles.values().take(128) {
                        if let Some(path) = profile["gameDir"].as_str() {
                            games.extend(minecraft_java(Path::new(path), "Minecraft: Java Edition · профиль"));
                        }
                    }
                }
            }
        }
        let prism = roaming.join(r"PrismLauncher\instances");
        let instances = fs::read_dir(prism).into_iter().flatten().filter_map(Result::ok)
            .map(|entry| entry.path()).filter(|path| path.join("instance.cfg").is_file()).take(128);
        for instance in instances {
            let name = instance.file_name().unwrap_or_default().to_string_lossy();
            games.extend(minecraft_java(&instance.join(".minecraft"), &format!("Minecraft · {name}")));
        }
        for (folder, title) in [("Minecraft Bedrock", "Minecraft for Windows"), ("Minecraft Bedrock Preview", "Minecraft Preview")] {
            let data = roaming.join(folder);
            if data.join(r"users\shared\games\com.mojang").is_dir() || data.join("users").is_dir() {
                games.extend(candidate(format!("minecraft:{folder}"), title, "minecraft", &data, None));
            }
        }
    }
    if let Some(local) = environment("LOCALAPPDATA") {
        let data = local.join(r"Packages\Microsoft.MinecraftUWP_8wekyb3d8bbwe\LocalState\games\com.mojang");
        games.extend(candidate("minecraft:bedrock-uwp".into(), "Minecraft for Windows · данные UWP", "minecraft", &data, None));
    }
    games
}

fn extra_installations() -> Vec<Game> {
    let mut result = Vec::new();
    let mut known = HashSet::new();
    let mut add = |source:&'static str, path:PathBuf, title:String| {
        if !local_path(&path) || path.parent().is_none() || !path.is_dir() {return;}
        let key = path.to_string_lossy().to_lowercase();
        if !known.insert(key) {return;}
        let valid = match source {
            "ea" => path.join("__Installer").is_dir() || path.join("Game").is_dir(),
            "xbox" => path.join("Content").is_dir(),
            "minecraft" => path.join("mods").is_dir() || path.join("saves").is_dir() || path.join("minecraftinstance.json").is_file(),
            _ => fs::read_dir(&path).into_iter().flatten().filter_map(Result::ok).take(1024).any(|e|{
                let name=e.file_name().to_string_lossy().to_lowercase();
                (name.starts_with("goggame-") && name.ends_with(".info")) ||
                (name.ends_with(".exe") && !name.starts_with("unins") && !name.contains("setup")) || name=="bin"
            }),
        };
        if !valid || matches!(title.to_lowercase().as_str(),"launcher"|"social club"|"redistributables"){return;}
        result.extend(candidate(format!("{}:local",source),&title,source,&path,None));
    };
    for view in [KEY_WOW64_32KEY, KEY_WOW64_64KEY] {
        for (root,source,field) in [(r"Software\GOG.com\Games","gog","path"),
            (r"Software\Ubisoft\Launcher\Installs","ubisoft","InstallDir"),
            (r"Software\Rockstar Games","rockstar","InstallFolder"),
            (r"Software\EA Games","ea","Install Dir")] {
            let Ok(keys)=RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(root, KEY_READ|view) else {continue;};
            for sub in keys.enum_keys().filter_map(Result::ok) {
                let Ok(key)=keys.open_subkey_with_flags(sub,KEY_READ|view) else {continue;};
                if let Ok(location)=key.get_value::<String,_>(field) {
                    let path=PathBuf::from(location.trim().trim_matches('"'));
                    let title=key.get_value::<String,_>("gameName").unwrap_or_else(|_| path.file_name().unwrap_or_default().to_string_lossy().into_owned());
                    add(source,path,title);
                }
            }
        }
    }
    let mut libraries=Vec::new();
    for root in crate::platform::drives().into_iter().map(|d|PathBuf::from(d.path))
        .chain(["ProgramFiles","ProgramFiles(x86)"].into_iter().filter_map(environment)){
        for (name,source) in [("GOG Games","gog"),(r"GOG Galaxy\Games","gog"),("XboxGames","xbox"),
            ("Rockstar Games","rockstar"),("EA Games","ea"),("Origin Games","ea"),(r"Ubisoft\Ubisoft Game Launcher\games","ubisoft")]{
            libraries.push((root.join(name),source));
        }
    }
    for (var,suffix) in [("USERPROFILE",r"curseforge\minecraft\Instances"),("APPDATA",r"ModrinthApp\profiles")] {
        if let Some(base)=environment(var) {libraries.push((base.join(suffix),"minecraft"));}
    }
    for (root,source) in libraries {
        for child in fs::read_dir(root).into_iter().flatten().filter_map(Result::ok).take(2048) {
            if !child.file_type().is_ok_and(|t|t.is_dir()){continue;}
            let name=child.file_name().to_string_lossy().into_owned();
            let title=if source=="minecraft" {format!("Minecraft · {name}")}else{name};
            add(source,child.path(),title);
        }
    }
    result
}

pub(super) fn discover() -> Vec<Game> {
    let mut games = minecraft();
    games.extend(known_installations());
    games.extend(extra_installations());
    let mut unique=HashSet::new();
    games.retain(|game|unique.insert(game.path.to_lowercase()));
    games
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_detection_requires_game_files_and_reads_relocated_paths() {
        let home = std::env::temp_dir().join(format!("disk-inspector-game-{}", std::process::id()));
        fs::create_dir_all(&home).unwrap();
        assert!(existing_game(&KNOWN[0], &home).is_none());
        fs::write(home.join("GenshinImpact.exe"), []).unwrap();
        assert_eq!(existing_game(&KNOWN[0], &home).unwrap().name, "Genshin Impact");
        let ini = format!("[launcher]\ngame_install_path={}\n", home.display());
        assert_eq!(config_path(&ini, "game_install_path", '=').as_deref(), Some(home.as_path()));
        assert!(config_path(r"game_install_path=\\server\share", "game_install_path", '=').is_none());
        assert!(minecraft_java(&home, "Minecraft").is_none());
        fs::create_dir(home.join("versions")).unwrap();
        assert!(minecraft_java(&home, "Minecraft").is_some());
        fs::remove_dir_all(&home).unwrap();
    }
}
