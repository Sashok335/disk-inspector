use serde::Serialize;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    pub path: String,
    pub label: String,
    pub total: Option<u64>,
    pub free: Option<u64>,
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
    pub skipped: u64,
    pub current_path: String,
    pub elapsed_ms: u64,
    pub parallel: bool,
    pub saving: bool,
    pub largest: Vec<Entry>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Scan {
    pub id: i64,
    pub root_id: i64,
    pub root: String,
    pub source: Option<String>,
    pub created_at: i64,
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
    pub logical_bytes: u64,
    pub skipped: u64,
    pub estimated_files: u64,
    pub duration_ms: u64,
    pub free_bytes: Option<u64>,
    pub pinned: bool,
    pub reused: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timings: Option<ScanTimings>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanTimings {
    pub parallel: bool,
    pub paused_ms: u64,
    pub index_ms: u64,
    pub commit_ms: u64,
    pub reused_folders: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usn_available: Option<bool>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub name: String,
    pub path: String,
    pub directory: bool,
    pub bytes: u64,
    pub logical_bytes: u64,
    pub rule: String,
    pub estimated: bool,
    pub shared: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryTotal {
    pub category: String,
    pub bytes: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderView {
    pub folder: Entry,
    pub breadcrumbs: Vec<Entry>,
    pub largest_folders: Vec<Entry>,
    pub items: Vec<Entry>,
    pub matching: usize,
}

#[derive(Serialize)]
pub struct MapBranch {
    pub entry: Entry,
    pub children: Vec<MapBranch>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryChange {
    pub before: Option<Entry>,
    pub after: Option<Entry>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    pub changes: Vec<EntryChange>,
    pub has_more: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub scan_id: i64,
    pub entry: Entry,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexedFolder {
    pub scan_id: i64,
    pub folder_id: i64,
    pub bytes: u64,
    pub estimated: bool,
}
