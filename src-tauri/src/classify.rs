use std::path::Path;

#[derive(Clone, Copy)]
pub struct Rule {
    pub id: &'static str,
    pub category: &'static str,
}

pub const OTHER: Rule = Rule {
    id: "other",
    category: "other",
};
pub const CLOUD: Rule = Rule {
    id: "cloud",
    category: "cloud",
};

pub fn classify(path: &Path, name: &str, directory: bool, parent: Rule) -> Rule {
    let rule = |id, category| Rule { id, category };
    if directory {
        let parent_name = path
            .parent()
            .and_then(Path::file_name)
            .and_then(|n| n.to_str());
        if name == "common" && parent_name.is_some_and(|n| n.eq_ignore_ascii_case("steamapps")) {
            return rule("steam", "games");
        }
        return match name {
            "node_modules" | ".venv" | "site-packages" => rule("dependencies", "development"),
            ".next" | ".dart_tool" | ".gradle" | "__pycache__" => rule("build", "development"),
            "cache" | "caches" | "code cache" | "gpucache" | "shadercache" | "temp" | "tmp" => {
                rule("cache", "cache")
            }
            "windows" if path.parent().is_some_and(|p| p.parent().is_none()) => {
                rule("windows", "system")
            }
            "program files" | "program files (x86)" | "windowsapps" => {
                rule("program-files", "apps")
            }
            "$recycle.bin" | ".trash" => rule("recycle", "cache"),
            "steamapps" => rule("steam-library", "apps"),
            "epic games" | "gog games" | "xboxgames" | "windows games" => {
                rule("game-library", "games")
            }
            "appdata" | "application support" => rule("app-data", "apps"),
            "documents" | "документы" if parent.id == "other" => {
                rule("documents", "documents")
            }
            _ => parent,
        };
    }

    if matches!(
        parent.category,
        "games" | "cache" | "development" | "system"
    ) {
        return parent;
    }
    let extension = name.rsplit_once('.').map(|(_, ext)| ext);
    match (name, extension) {
        ("hiberfil.sys" | "pagefile.sys" | "swapfile.sys", _) => rule("system-file", "system"),
        (_, Some("vhd" | "vhdx" | "vmdk" | "vdi" | "qcow2")) => rule("virtual-disk", "virtual"),
        (_, Some("msi" | "msix" | "msixbundle" | "appx" | "dmg" | "pkg")) => {
            rule("installer", "installers")
        }
        (_, Some("exe")) if name.contains("setup") || name.contains("installer") => {
            rule("installer", "installers")
        }
        (_, Some("mp4" | "mov" | "mkv" | "webm" | "avi" | "m4v")) => rule("video", "media"),
        (_, Some("jpg" | "jpeg" | "png" | "heic" | "raw" | "webp" | "mp3" | "flac" | "wav")) => {
            rule("media", "media")
        }
        (_, Some("zip" | "7z" | "rar" | "gz" | "xz" | "iso")) => rule("archive", "archives"),
        (_, Some("pdf" | "doc" | "docx" | "xlsx" | "pptx" | "odt" | "txt" | "md")) => {
            rule("documents", "documents")
        }
        _ => parent,
    }
}
