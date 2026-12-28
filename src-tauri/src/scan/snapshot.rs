use crate::{classify::Rule, model::Scan};
use rusqlite::{params, Connection, Rows, Statement};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Size {
    pub bytes: u64,
    pub logical: u64,
    pub estimated: bool,
}

pub(super) struct Record<'a> {
    pub parent: Option<i64>,
    pub name: &'a str,
    pub key: &'a str,
    pub path: &'a str,
    pub directory: bool,
    pub rule: Rule,
    pub size: Size,
    pub shared: bool,
}

struct Destination<'db> {
    scan_id: i64,
    root_id: i64,
    insert: Statement<'db>,
    update: Statement<'db>,
}

pub(super) struct Writer<'db, 'rows> {
    db: &'db Connection,
    previous: Option<&'db Scan>,
    existing: Option<Rows<'rows>>,
    destination: Option<Destination<'db>>,
    root: &'db str,
    source: &'db str,
    created_at: i64,
    count: i64,
}

impl<'db, 'rows> Writer<'db, 'rows> {
    pub fn new(db: &'db Connection, previous: Option<&'db Scan>, existing: Option<Rows<'rows>>,
        root: &'db str, source: &'db str, created_at: i64) -> Self {
        Self { db, previous, existing, destination: None, root, source, created_at, count: 0 }
    }

    pub fn entry(&mut self, entry: Record<'_>) -> rusqlite::Result<(i64, Option<Size>)> {
        let index = self.count;
        if let (Some(previous), Some(existing)) = (self.previous, self.existing.as_mut()) {
            if let Some(row) = existing.next()? {
                let size = Size { bytes: row.get(6)?, logical: row.get(7)?, estimated: row.get(10)? };
                if row.get::<_, i64>(0)? == previous.root_id + index
                    && row.get::<_, Option<i64>>(1)? == entry.parent.map(|id| previous.root_id + id)
                    && row.get_ref(2)?.as_str().ok() == Some(entry.name)
                    && row.get_ref(3)?.as_str().ok() == Some(entry.key)
                    && row.get_ref(4)?.as_str().ok() == Some(entry.path)
                    && row.get::<_, bool>(5)? == entry.directory
                    && row.get_ref(8)?.as_str().ok() == Some(entry.rule.id)
                    && row.get_ref(9)?.as_str().ok() == Some(entry.rule.category)
                    && row.get::<_, bool>(11)? == entry.shared
                    && (entry.directory || size == entry.size)
                {
                    self.count += 1;
                    return Ok((index, entry.directory.then_some(size)));
                }
            }
        }
        let output = self.destination()?;
        output.insert.execute(params![
            output.root_id + index, output.scan_id, entry.parent.map(|id| output.root_id + id),
            entry.name, entry.key, entry.path, entry.directory, entry.size.bytes, entry.size.logical,
            entry.rule.id, entry.rule.category, entry.size.estimated, entry.shared,
        ])?;
        self.count += 1;
        Ok((index, None))
    }

    pub fn close_folder(&mut self, index: i64, old_size: Option<Size>, size: Size) -> rusqlite::Result<()> {
        if self.destination.is_none() && old_size == Some(size) {
            return Ok(());
        }
        let output = self.destination()?;
        output.update.execute(params![size.bytes, size.logical, size.estimated, output.root_id + index])?;
        Ok(())
    }

    pub fn reused(&mut self, skipped: u64) -> rusqlite::Result<Option<Scan>> {
        if let (Some(previous), Some(existing)) = (self.previous, self.existing.as_mut()) {
            if previous.skipped == skipped && self.count as u64 == previous.files + previous.folders && existing.next()?.is_none() {
                let mut scan = previous.clone();
                scan.reused = true;
                return Ok(Some(scan));
            }
        }
        Ok(None)
    }

    pub fn ids(&mut self) -> rusqlite::Result<(i64, i64)> {
        let output = self.destination()?;
        Ok((output.scan_id, output.root_id))
    }

    fn destination(&mut self) -> rusqlite::Result<&mut Destination<'db>> {
        if self.destination.is_none() {
            self.existing = None;
            let scan_id = self.db.prepare("INSERT INTO scans (root, created_at, source) VALUES (?1, ?2, ?3)")?
                .insert(params![self.root, self.created_at, self.source])?;
            let root_id: i64 = self.db.query_row("SELECT coalesce(max(id), 0) + 1 FROM entries", [], |row| row.get(0))?;
            // The entries already read matched the old report exactly. Copy them in one statement
            // and keep their tree positions so that open folders can still receive updated totals.
            if let Some(previous) = self.previous.filter(|_| self.count > 0) {
                let offset = root_id - previous.root_id;
                self.db.execute("INSERT INTO entries
                    (id, scan_id, parent_id, name, name_key, path, directory, bytes, logical_bytes, rule, category, estimated, shared)
                    SELECT id + ?1, ?2, parent_id + ?1, name, name_key, path, directory, bytes, logical_bytes, rule, category, estimated, shared
                    FROM entries NOT INDEXED WHERE id >= ?3 AND id < ?4 AND scan_id = ?5 ORDER BY id",
                    params![offset, scan_id, previous.root_id, previous.root_id + self.count, previous.id])?;
            }
            self.destination = Some(Destination {
                scan_id, root_id,
                insert: self.db.prepare("INSERT INTO entries
                    (id, scan_id, parent_id, name, name_key, path, directory, bytes, logical_bytes, rule, category, estimated, shared)
                    VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)")?,
                update: self.db.prepare("UPDATE entries SET bytes = ?1, logical_bytes = ?2, estimated = ?3 WHERE id = ?4")?,
            });
        }
        Ok(self.destination.as_mut().expect("destination initialized"))
    }
}
