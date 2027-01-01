//! Reasons for incomplete scans. Counts are exact; file names are sampled
//! separately for each reason to keep memory independent of tree size.
use crate::{platform, store};
use rusqlite::{params, Connection, Result};
use serde::Serialize;
use std::{collections::BTreeMap, io, path::Path};

const EXAMPLES: usize = 20;
const SAMPLE_BYTES: usize = 64 * 1024;

#[derive(Default)]
pub(super) struct Issues(BTreeMap<&'static str, Group>);

#[derive(Default)]
struct Group {
    total: u64,
    paths: Vec<String>,
    path_bytes: usize,
}

pub(super) fn reason(error: &io::Error) -> &'static str {
    match error.kind() {
        io::ErrorKind::PermissionDenied => "permission",
        io::ErrorKind::NotFound => "missing",
        _ => "io",
    }
}

impl Issues {
    pub(super) fn record(&mut self, reason: &'static str, path: &Path) {
        let group = self.0.entry(reason).or_default();
        group.total += 1;
        if group.paths.len() < EXAMPLES && group.path_bytes < SAMPLE_BYTES {
            let text = platform::display_path(path);
            if group.path_bytes + text.len() <= SAMPLE_BYTES && !group.paths.contains(&text) {
                group.path_bytes += text.len();
                group.paths.push(text);
            }
        }
    }

    pub(super) fn save(&self, db: &Connection, scan: i64) -> Result<()> {
        db.execute("DELETE FROM scan_issues WHERE scan_id=?1", [scan])?;
        for (reason, group) in &self.0 {
            db.execute(
                "INSERT INTO scan_issues(scan_id,reason,total) VALUES(?1,?2,?3)",
                params![scan, reason, group.total],
            )?;
            let mut insert = db.prepare_cached(
                "INSERT INTO scan_issue_paths(scan_id,reason,path) VALUES (?1,?2,?3)",
            )?;
            for path in &group.paths {
                insert.execute(params![scan, reason, path])?;
            }
        }
        Ok(())
    }
}

#[derive(Serialize)]
pub struct IssueDetail {
    reason: String,
    total: u64,
    paths: Vec<String>,
}

pub fn load(database: &Path, scan: i64) -> Result<Vec<IssueDetail>> {
    let db = store::connect(database)?;
    let tx = db.unchecked_transaction()?;
    let mut groups = tx.prepare(
        "SELECT reason,total FROM scan_issues WHERE scan_id=?1 ORDER BY total DESC,reason",
    )?;
    let mut paths = tx.prepare("SELECT path FROM scan_issue_paths WHERE scan_id=?1 AND reason=?2 ORDER BY path COLLATE NOCASE")?;
    let rows = groups.query_map([scan], |row| {
        let reason: String = row.get(0)?;
        let paths = paths
            .query_map(params![scan, reason], |r| r.get(0))?
            .collect::<Result<_>>()?;
        Ok(IssueDetail {
            reason,
            total: row.get(1)?,
            paths,
        })
    })?;
    rows.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_examples_are_replaced_and_cleared_with_history() {
        let folder = std::env::temp_dir().join(format!("di-issues-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        let db_path = folder.join("index.sqlite3");
        store::initialize(&db_path).unwrap();
        let db = store::connect(&db_path).unwrap();
        db.execute(
            "INSERT INTO scans (id,root,created_at) VALUES (9, 'example', 10)",
            [],
        )
        .unwrap();
        let mut issues = Issues::default();
        for n in 0..100 {
            issues.record("permission", &folder.join(n.to_string()));
        }
        issues.record("missing", &folder);
        issues.save(&db, 9).unwrap();
        let loaded = load(&db_path, 9).unwrap();
        assert_eq!((loaded[0].total, loaded[0].paths.len()), (100, EXAMPLES));
        assert_eq!(loaded[1].reason, "missing");
        let mut repeated = Issues::default();
        repeated.record("boundary", &folder);
        repeated.save(&db, 9).unwrap();
        assert_eq!(load(&db_path, 9).unwrap().len(), 1);
        store::clear_history(&db_path).unwrap();
        assert!(load(&db_path, 9).unwrap().is_empty());
        assert_eq!(
            db.query_row("SELECT count(*) FROM scan_issue_paths", [], |row| row
                .get::<_, usize>(0))
                .unwrap(),
            0
        );
        drop(db);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
