use super::add_category;
use crate::{model::Scan, platform::{display_path, usn}};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
    sync::atomic::AtomicBool,
};

const FORMAT: u32 = 1;
const MAX_DIRECTORIES: usize = 200_000;
const MAX_CHECKPOINT_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(super) struct Summary {
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
    pub logical: u64,
    pub categories: BTreeMap<String, u64>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(super) struct Directory {
    pub first: i64,
    pub end: i64,
    pub parent: Option<i64>,
    pub reference: Option<u64>,
    pub safe: bool,
    pub summary: Summary,
}

impl Directory {
    pub fn new(first: i64, parent: Option<i64>, reference: Option<u64>) -> Self {
        Self { first, end: first, parent, reference, safe: reference.is_some(),
            summary: Summary { folders: 1, ..Summary::default() } }
    }

    pub fn file(&mut self, category: &str, bytes: u64, safe: bool) {
        self.summary.files += 1;
        self.safe &= safe;
        add_category(&mut self.summary.categories, category, bytes);
    }

    pub fn child(&mut self, summary: &Summary, safe: bool) {
        self.summary.files += summary.files;
        self.summary.folders += summary.folders;
        self.safe &= safe;
        for (category, bytes) in &summary.categories {
            add_category(&mut self.summary.categories, category, *bytes);
        }
    }
}

#[derive(Deserialize, Serialize)]
struct Checkpoint {
    format: u32,
    volume: String,
    root: u64,
    session: String,
    journal_id: u64,
    cursor: i64,
    directories: Vec<Directory>,
}

struct Plan {
    directories: BTreeMap<i64, Directory>,
    references: HashMap<u64, i64>,
    dirty: Dirty,
}

#[derive(Default)]
struct Dirty {
    folders: HashSet<i64>,
    branches: HashSet<i64>,
}

impl Plan {
    fn new(checkpoint: Checkpoint, entries: i64, root: u64) -> Option<Self> {
        let mut directories = BTreeMap::new();
        let mut references = HashMap::new();
        for folder in checkpoint.directories {
            if folder.first < 0 || folder.first >= folder.end || folder.end > entries
                || folder.summary.files.checked_add(folder.summary.folders)? != (folder.end - folder.first) as u64
                || folder.safe && folder.reference.is_none() {
                return None;
            }
            if let Some(reference) = folder.reference {
                if references.insert(reference, folder.first).is_some() { return None; }
            }
            if directories.insert(folder.first, folder).is_some() { return None; }
        }
        let base = directories.get(&0)?;
        if base.parent.is_some() || base.end != entries || base.reference != Some(root) { return None; }
        for folder in directories.values().filter(|folder| folder.first != 0) {
            let parent = directories.get(&folder.parent?)?;
            if parent.first >= folder.first || parent.end < folder.end { return None; }
        }
        Some(Self { directories, references, dirty: Dirty::default() })
    }

    fn changes(&self, journal: &usn::Journal, from: i64, to: usn::Cursor, cancelled: &AtomicBool) -> Option<Dirty> {
        let mut dirty = Dirty::default();
        journal.changes(from, to, cancelled, |change| {
            self.mark_change(&mut dirty, journal.root, &journal.ancestors, change.file, change.parent, change.reason)
        })?;
        Some(dirty)
    }

    fn mark_change(&self, dirty: &mut Dirty, root: u64, ancestors: &HashSet<u64>,
        file: u64, parent: u64, reason: u32) -> bool {
        if reason == usn::CLOSE { return true; }
        let tree_change = reason & usn::DIRECTORY_TREE_CHANGE != 0;
        if reason & usn::HARD_LINK_CHANGE != 0 || tree_change && (file == root || ancestors.contains(&file)) {
            return false;
        }
        if let Some(&folder) = self.references.get(&file) {
            if tree_change { dirty.branches.insert(folder); }
            self.mark_parents(dirty, folder);
        }
        if let Some(&folder) = self.references.get(&parent) {
            self.mark_parents(dirty, folder);
        }
        true
    }

    fn mark_parents(&self, dirty: &mut Dirty, mut folder: i64) {
        while dirty.folders.insert(folder) {
            let Some(parent) = self.directories[&folder].parent else { break; };
            folder = parent;
        }
    }

    fn allows(&self, dirty: &Dirty, mut folder: i64) -> bool {
        if dirty.folders.contains(&folder) { return false; }
        loop {
            if dirty.branches.contains(&folder) || self.directories[&folder].reference.is_none() { return false; }
            let Some(parent) = self.directories[&folder].parent else { return true; };
            folder = parent;
        }
    }
}

pub(super) struct Incremental {
    journal: usn::Journal,
    start: usn::Cursor,
    plan: Option<Plan>,
    directories: Vec<Directory>,
    copied: Vec<i64>,
    pub reused_folders: u64,
    record: bool,
}

impl Incremental {
    pub fn open(db: &Connection, root: &Path, serial: u32, previous: Option<&Scan>,
        allow_reuse: bool, cancelled: &AtomicBool) -> Option<Self> {
        let journal = usn::Journal::open(root, serial)?;
        let start = journal.cursor()?;
        let plan = previous.filter(|_| allow_reuse).and_then(|report| {
            let payload: Vec<u8> = db.query_row(
                "SELECT payload FROM scan_usn WHERE scan_id = ?1 AND length(payload) <= ?2",
                params![report.id, MAX_CHECKPOINT_BYTES], |row| row.get(0),
            ).ok()?;
            let checkpoint: Checkpoint = serde_json::from_slice(&payload).ok()?;
            if checkpoint.format != FORMAT || checkpoint.root != journal.root || checkpoint.volume != journal.volume
                || checkpoint.session != journal.session || checkpoint.journal_id != start.journal_id
                || checkpoint.directories.len() > MAX_DIRECTORIES {
                return None;
            }
            let from = checkpoint.cursor;
            let entries = i64::try_from(report.files.checked_add(report.folders)?).ok()?;
            let mut plan = Plan::new(checkpoint, entries, journal.root)?;
            plan.dirty = plan.changes(&journal, from, start, cancelled)?;
            Some(plan)
        });
        Some(Self { journal, start, plan, directories: Vec::new(), copied: Vec::new(),
            reused_folders: 0, record: true })
    }

    pub fn reference(&self, path: &Path) -> Option<u64> {
        usn::directory_ref(path, self.journal.serial)
    }

    pub fn probe(&self, path: &Path, usage: &crate::platform::Usage, verify: bool) -> Option<(u64, crate::platform::Usage, bool)> {
        usn::probe_file(path, self.journal.serial, usage, self.record && verify)
    }

    pub fn candidate(&self, db: &Connection, previous: &Scan, path: &Path, reference: Option<u64>) -> Option<Directory> {
        let plan = self.plan.as_ref()?;
        let reference = reference?;
        let first = *plan.references.get(&reference)?;
        let folder = plan.directories.get(&first)?;
        if first == 0 || !folder.safe || !plan.allows(&plan.dirty, first) { return None; }
        let indexed: String = db.prepare_cached("SELECT path FROM entries WHERE id = ?1 AND scan_id = ?2 AND directory = 1")
            .ok()?.query_row(params![previous.root_id + first, previous.id], |row| row.get(0)).ok()?;
        if indexed != display_path(path) || self.reference(path) != Some(reference) { return None; }
        Some(folder.clone())
    }

    pub fn copied(&mut self, folder: &Directory, first: i64, parent: i64) {
        self.copied.push(folder.first);
        self.reused_folders += folder.summary.folders;
        if !self.record { return; }
        let Some(plan) = &self.plan else { return; };
        let shift = first - folder.first;
        for (_, child) in plan.directories.range(folder.first..folder.end) {
            let mut child = child.clone();
            child.first += shift;
            child.end += shift;
            child.parent = if child.first == first { Some(parent) } else { child.parent.map(|value| value + shift) };
            self.directories.push(child);
            if self.directories.len() > MAX_DIRECTORIES {
                self.directories.clear();
                self.record = false;
                break;
            }
        }
    }

    pub fn finish_folder(&mut self, folder: Directory) {
        if !self.record { return; }
        self.directories.push(folder);
        if self.directories.len() > MAX_DIRECTORIES {
            self.directories.clear();
            self.record = false;
        }
    }

    pub fn still_valid(&self, cancelled: &AtomicBool) -> bool {
        if self.copied.is_empty() { return true; }
        let (Some(plan), Some(end)) = (&self.plan, self.journal.cursor()) else { return false; };
        if end.journal_id != self.start.journal_id { return false; }
        let Some(dirty) = plan.changes(&self.journal, self.start.next, end, cancelled) else { return false; };
        self.copied.iter().all(|&folder| plan.allows(&dirty, folder))
    }

    pub fn save(self, db: &Connection, scan_id: i64) -> rusqlite::Result<()> {
        if !self.record { return Ok(()); }
        let checkpoint = Checkpoint {
            format: FORMAT, volume: self.journal.volume, root: self.journal.root, session: self.journal.session,
            journal_id: self.start.journal_id, cursor: self.start.next, directories: self.directories,
        };
        if let Ok(payload) = serde_json::to_vec(&checkpoint) {
            if payload.len() <= MAX_CHECKPOINT_BYTES {
                db.execute("INSERT OR REPLACE INTO scan_usn (scan_id, payload) VALUES (?1, ?2)",
                    params![scan_id, payload])?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_invalidate_only_affected_subtrees_and_hardlinks_fall_back() {
        let dirs = [(0, None, 10, 10), (1, Some(0), 11, 6), (2, Some(1), 12, 4), (6, Some(0), 13, 10)]
            .into_iter().map(|(index, parent, reference, end)| {
                let mut dir = Directory::new(index, parent, Some(reference));
                dir.end = end;
                dir.summary.files = (end - index - 1) as u64;
                dir
            }).collect();
        let checkpoint = Checkpoint {
            format: FORMAT, volume: String::new(), root: 10, session: String::new(), journal_id: 1, cursor: 0,
            directories: dirs,
        };
        let plan = Plan::new(checkpoint, 10, 10).unwrap();
        let ancestors = HashSet::from([9]);
        let mut dirty = Dirty::default();
        assert!(plan.mark_change(&mut dirty, 10, &ancestors, 40, 12, 1));
        assert!(!plan.allows(&dirty, 1) && !plan.allows(&dirty, 2));
        assert!(plan.allows(&dirty, 6));
        let mut moved = Dirty::default();
        assert!(plan.mark_change(&mut moved, 10, &ancestors, 11, 10, 0x2000));
        assert!(!plan.allows(&moved, 2) && plan.allows(&moved, 6));
        assert!(!plan.mark_change(&mut dirty, 10, &ancestors, 40, 99, usn::HARD_LINK_CHANGE));
        assert!(!plan.mark_change(&mut dirty, 10, &ancestors, 9, 8, 0x800));
    }
}
