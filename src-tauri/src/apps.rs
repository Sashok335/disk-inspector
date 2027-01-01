use crate::platform;
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

#[cfg(windows)]
pub mod icons;
#[cfg(windows)]
mod windows;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Location {
    pub path: String,
    pub role: &'static str,
    pub evidence: &'static str,
    pub shared: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledApp {
    pub id: String,
    pub name: String,
    pub publisher: String,
    pub version: String,
    pub source: &'static str,
    pub reported_bytes: Option<u64>,
    pub locations: Vec<Location>,
    pub action: &'static str,
    #[cfg(windows)]
    #[serde(skip)]
    removal: Option<windows::Removal>,
    #[cfg(windows)]
    #[serde(skip)]
    icon: String,
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    pub apps: Vec<InstalledApp>,
    pub warning: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocationSize {
    pub path: String,
    pub bytes: Option<u64>,
    pub partial: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSize {
    pub id: String,
    pub bytes: Option<u64>,
    pub partial: bool,
    pub locations: Vec<LocationSize>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeasureUpdate {
    pub current: String,
    pub completed: usize,
    pub total: usize,
    pub result: Option<AppSize>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovalResult {
    pub status: &'static str,
    pub message: String,
}

pub fn discover() -> Catalog {
    #[cfg(windows)]
    {
        let mut catalog = windows::discover();
        mark_shared(&mut catalog.apps);
        catalog
    }
    #[cfg(not(windows))]
    {
        Catalog {
            apps: Vec::new(),
            warning: Some("Список установленных программ доступен в версии для Windows.".into()),
        }
    }
}

fn key(path: &str) -> String {
    #[cfg(windows)]
    {
        return path
            .trim_end_matches(['\\', '/'])
            .replace('/', "\\")
            .to_lowercase();
    }
    #[cfg(not(windows))]
    path.trim_end_matches('/').to_owned()
}

#[cfg(any(windows, test))]
fn mark_shared(apps: &mut [InstalledApp]) {
    let mut claims: HashMap<String, HashSet<String>> = HashMap::new();
    for app in apps.iter() {
        for location in &app.locations {
            claims
                .entry(key(&location.path))
                .or_default()
                .insert(app.id.clone());
        }
    }
    for app in apps {
        for location in &mut app.locations {
            location.shared = claims
                .get(&key(&location.path))
                .is_some_and(|ids| ids.len() > 1);
        }
    }
}

fn measure_location(
    path: &str,
    all_roots: &HashSet<String>,
    links: &mut HashMap<(u64, u128), String>,
    owner: &str,
    cancelled: &AtomicBool,
) -> LocationSize {
    let mut result = LocationSize {
        path: path.into(),
        bytes: None,
        partial: false,
    };
    let root = Path::new(path);
    let Ok(root_meta) = fs::symlink_metadata(root) else {
        result.partial = true;
        return result;
    };
    if !root_meta.is_dir() || platform::boundary(&root_meta, &root_meta) {
        result.partial = true;
        return result;
    }
    let Ok(children) = fs::read_dir(root) else {
        result.partial = true;
        return result;
    };

    let mut stack = vec![children];
    let mut bytes = 0u64;
    while let Some(directory) = stack.last_mut() {
        if cancelled.load(Ordering::Relaxed) {
            return result;
        }
        let Some(next) = directory.next() else {
            stack.pop();
            continue;
        };
        let Ok(next) = next else {
            result.partial = true;
            continue;
        };
        let Ok(metadata) = next.metadata() else {
            result.partial = true;
            continue;
        };
        if platform::boundary(&root_meta, &metadata) {
            continue;
        }
        let path = next.path();
        if metadata.is_dir() {
            if all_roots.contains(&key(&platform::display_path(&path))) {
                continue;
            }
            match fs::read_dir(path) {
                Ok(children) => stack.push(children),
                Err(_) => result.partial = true,
            }
        } else if metadata.is_file() {
            if platform::offline(&metadata) {
                result.partial = true;
                continue;
            }
            let usage = platform::usage(&path, &metadata);
            result.partial |= usage.estimated;
            if let Some(identity) = usage.identity {
                match links.entry(identity) {
                    std::collections::hash_map::Entry::Vacant(slot) => {
                        slot.insert(owner.into());
                    }
                    std::collections::hash_map::Entry::Occupied(slot) => {
                        // A shared file is counted once across the measured locations.
                        result.partial |= slot.get() != owner;
                        continue;
                    }
                }
            }
            bytes = bytes.saturating_add(usage.bytes);
        }
    }
    result.bytes = Some(bytes);
    result
}

pub fn measure(
    apps: &[InstalledApp],
    selected_id: Option<&str>,
    cancelled: &AtomicBool,
    send: impl Fn(MeasureUpdate),
) -> Vec<AppSize> {
    let all_roots: HashSet<_> = apps
        .iter()
        .flat_map(|app| &app.locations)
        .map(|location| key(&location.path))
        .collect();
    let selected: Vec<_> = apps
        .iter()
        .filter(|app| selected_id.is_none_or(|id| id == app.id))
        .filter(|app| app.locations.iter().any(|location| !location.shared))
        .collect();
    let total = selected.len();
    let mut results = Vec::with_capacity(total);
    let mut links = HashMap::new();
    for app in selected {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        send(MeasureUpdate {
            current: app.name.clone(),
            completed: results.len(),
            total,
            result: None,
        });
        let locations: Vec<_> = app
            .locations
            .iter()
            .map(|location| {
                if location.shared {
                    LocationSize {
                        path: location.path.clone(),
                        bytes: None,
                        partial: true,
                    }
                } else {
                    measure_location(&location.path, &all_roots, &mut links, &app.id, cancelled)
                }
            })
            .collect();
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let bytes = locations
            .iter()
            .filter_map(|location| location.bytes)
            .reduce(u64::saturating_add);
        let partial = locations.iter().any(|location| location.partial);
        let result = AppSize {
            id: app.id.clone(),
            bytes,
            partial,
            locations,
        };
        results.push(result.clone());
        send(MeasureUpdate {
            current: app.name.clone(),
            completed: results.len(),
            total,
            result: Some(result),
        });
    }
    results
}

pub fn uninstall(id: &str) -> Result<RemovalResult, String> {
    #[cfg(windows)]
    {
        windows::uninstall(id)
    }
    #[cfg(not(windows))]
    {
        let _ = id;
        Err("Удаление приложений доступно в версии для Windows.".into())
    }
}

pub fn open_settings() -> Result<(), String> {
    #[cfg(windows)]
    {
        windows::open_settings()
    }
    #[cfg(not(windows))]
    Err("Параметры приложений доступны в Windows.".into())
}

pub fn path_for(apps: &[InstalledApp], app_id: &str, location: usize) -> Result<PathBuf, String> {
    apps.iter()
        .find(|app| app.id == app_id)
        .and_then(|app| app.locations.get(location))
        .map(|location| PathBuf::from(&location.path))
        .ok_or_else(|| "Папка приложения больше не найдена. Обнови список.".into())
}

#[derive(Serialize)]
pub struct Remaining {
    pub folders: Vec<Location>,
    pub skipped: usize,
}

pub fn remaining(app: &InstalledApp, catalog: &Catalog) -> Result<Remaining, String> {
    if catalog.warning.is_some() {
        return Err("Не удалось проверить все программы. Обнови список и попробуй снова.".into());
    }
    if catalog.apps.iter().any(|a| a.id == app.id) {
        return Err(
            "Windows всё ещё показывает эту программу. Повтори проверку после завершения удаления."
                .into(),
        );
    }
    let claims: Vec<_> = catalog
        .apps
        .iter()
        .flat_map(|a| &a.locations)
        .map(|loc| PathBuf::from(key(&loc.path)))
        .collect();
    let mut result = Remaining {
        folders: Vec::new(),
        skipped: 0,
    };
    for loc in &app.locations {
        let path = Path::new(&loc.path);
        let normalized = PathBuf::from(key(&loc.path));
        if loc.shared
            || claims
                .iter()
                .any(|other| other.starts_with(&normalized) || normalized.starts_with(other))
        {
            result.skipped += 1;
            continue;
        }
        let canonical = match path.canonicalize() {
            Ok(p) if key(&platform::display_path(&p)) == key(&loc.path) => p,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            _ => {
                result.skipped += 1;
                continue;
            }
        };
        match fs::read_dir(canonical).and_then(|mut items| items.next().transpose()) {
            Ok(Some(_)) => result.folders.push(loc.clone()),
            Ok(None) => {}
            Err(_) => result.skipped += 1,
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, path: &Path) -> InstalledApp {
        InstalledApp {
            id: id.into(),
            name: id.into(),
            publisher: String::new(),
            version: String::new(),
            source: "desktop",
            reported_bytes: None,
            action: "settings",
            locations: vec![Location {
                path: platform::display_path(path),
                role: "install",
                evidence: "registry",
                shared: false,
            }],
            #[cfg(windows)]
            removal: None,
            #[cfg(windows)]
            icon: String::new(),
        }
    }

    #[test]
    fn after_removal_checks_nonempty_private_folders_only() {
        let dir = std::env::temp_dir().join(format!("di-remaining-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let mut old = app("removed", &dir);
        let mut catalog = Catalog::default();
        assert!(remaining(&old, &catalog).unwrap().folders.is_empty());
        fs::write(dir.join("save.dat"), [1]).unwrap();
        assert_eq!(remaining(&old, &catalog).unwrap().folders.len(), 1);
        old.locations[0].shared = true;
        assert_eq!(remaining(&old, &catalog).unwrap().skipped, 1);
        old.locations[0].shared = false;
        catalog.apps.push(app("other", &dir.join("child")));
        assert!(remaining(&old, &catalog).unwrap().folders.is_empty());
        catalog.apps.push(old.clone());
        assert!(remaining(&old, &catalog).is_err());
        assert!(dir.join("save.dat").is_file());
        fs::remove_dir_all(dir).unwrap();
        assert!(remaining(&old, &Catalog::default())
            .unwrap()
            .folders
            .is_empty());
    }
    #[test]
    fn growth_excludes_nested_installations_and_shared_roots() {
        let root = std::env::temp_dir().join(format!("di-app-growth-{}", std::process::id()));
        let db = root.join("test.sqlite");
        let parent = root.join("parent");
        let child = parent.join("child");
        fs::create_dir_all(&child).unwrap();
        crate::store::initialize(&db).unwrap();
        let scan = || {
            crate::scan::run(
                &db,
                &parent,
                &crate::scan::Control::new(false),
                false,
                |_| {},
            )
            .unwrap()
            .unwrap()
            .id
        };
        fs::write(child.join("data"), vec![1; 8192]).unwrap();
        let old = scan();
        fs::write(child.join("data"), vec![2; 32768]).unwrap();
        let id = scan();
        let mut catalog = Catalog {
            apps: vec![
                app("outer", &parent.canonicalize().unwrap()),
                app("inner", &child.canonicalize().unwrap()),
            ],
            warning: None,
        };
        let connection = crate::store::connect(&db).unwrap();
        let (growth, previous) = crate::analytics::growth(&connection, id, &catalog).unwrap();
        assert_eq!(previous, Some(old));
        assert_eq!(growth.len(), 1);
        assert_eq!(growth[0].name, "inner");
        catalog.apps[1].locations[0].shared = true;
        assert!(crate::analytics::growth(&connection, id, &catalog)
            .unwrap()
            .0
            .is_empty());
        drop(connection);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn nested_and_shared_app_paths_are_not_counted_twice() {
        let root =
            std::env::temp_dir().join(format!("disk-inspector-app-test-{}", std::process::id()));
        let child = root.join("child");
        fs::create_dir_all(&child).unwrap();
        fs::write(root.join("parent.bin"), vec![1; 8200]).unwrap();
        fs::write(child.join("child.bin"), vec![1; 9800]).unwrap();
        let two = vec![app("parent", &root), app("child", &child)];
        let results = measure(&two, None, &AtomicBool::new(false), |_| {});
        let own_bytes = |path: PathBuf| platform::usage(&path, &fs::metadata(&path).unwrap()).bytes;
        assert_eq!(results[0].bytes, Some(own_bytes(root.join("parent.bin"))));
        assert_eq!(results[1].bytes, Some(own_bytes(child.join("child.bin"))));
        let mut shared = vec![app("same-a", &child), app("same-b", &child)];
        mark_shared(&mut shared);
        assert!(shared.iter().all(|item| item.locations[0].shared));
        assert!(measure(&shared, None, &AtomicBool::new(false), |_| {}).is_empty());
        fs::remove_dir_all(root).unwrap();
    }
}

pub fn unclaimed_profiles(catalog: &Catalog) -> Vec<(String, String)> {
    #[cfg(windows)]
    {
        let mut result = Vec::new();
        for (title, alias) in [
            ("Discord", "discord"),
            ("Google Chrome", "chrome"),
            ("Mozilla Firefox", "firefox"),
            ("Visual Studio Code", "visual studio code"),
            ("Spotify", "spotify"),
            ("Steam", "steam"),
            ("Telegram Desktop", "telegram"),
            ("Docker Desktop", "docker"),
            ("Epic Games Launcher", "epic games"),
        ] {
            if catalog
                .apps
                .iter()
                .any(|app| app.name.to_lowercase().contains(alias))
            {
                continue;
            }
            for location in windows::known_locations(title) {
                let profile = key(&location.path);
                if location.role == "install"
                    || catalog.apps.iter().flat_map(|app| &app.locations).any(|l| {
                        let owner = key(&l.path);
                        profile == owner
                            || profile.starts_with(&(owner.clone() + "\\"))
                            || owner.starts_with(&(profile.clone() + "\\"))
                    })
                {
                    continue;
                }
                result.push((title.to_owned(), location.path));
            }
        }
        result
    }
    #[cfg(not(windows))]
    {
        let _ = catalog;
        Vec::new()
    }
}
