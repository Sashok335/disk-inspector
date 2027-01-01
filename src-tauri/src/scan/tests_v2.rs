use super::{run, Control};
use crate::store;
use std::{fs, path::PathBuf, sync::mpsc, thread, time::Duration};

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("di-v2-{}-{name}", std::process::id()));
        fs::create_dir(&path).unwrap();
        let data = Self(path);
        fs::create_dir(data.tree()).unwrap();
        store::initialize(&data.db()).unwrap();
        data
    }
    fn db(&self) -> PathBuf {
        self.0.join("index.sqlite3")
    }
    fn tree(&self) -> PathBuf {
        self.0.join("tree")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn missing_root_does_not_replace_complete_report() {
    let fixture = Fixture::new("disconnected");
    let root = fixture.tree();
    let db = fixture.db();
    fs::write(root.join("last.txt"), b"last").unwrap();
    let prior = run(&db, &root, &Control::new(false), false, |_| {}).unwrap().unwrap();
    let removed = fixture.0.join("disconnected");
    let result = run(&db, &root, &Control::new(false), false, |_| {
        if root.exists() {
            fs::rename(&root, &removed).unwrap();
        }
    });
    assert!(result.is_err());
    let saved = store::history(&db).unwrap();
    assert_eq!((saved.len(), saved[0].id, saved[0].files), (1, prior.id, 1));
    fs::rename(&removed, &root).unwrap();
    assert!(run(&db, &root, &Control::new(false), false, |_| {}).unwrap().unwrap().reused);
}

#[test]
fn compact_link_ids_preserve_volume_and_all_file_bits() {
    let mut ids = super::SeenLinks::default();
    let wide = (1_u128 << 70) + 99;
    for first in [true, false] {
        assert_eq!(ids.insert((1, 99)), first);
        assert_eq!(ids.insert((2, 99)), first);
        assert_eq!(ids.insert((1, wide)), first);
        assert_eq!(ids.insert((2, wide)), first);
    }
    assert_eq!((ids.primary.len(), ids.other.len()), (1, 3));
}

#[test]
fn parallel_and_gentle_preserve_exact_tree_order_and_sizes() {
    let fixture = Fixture::new("order");
    let root = fixture.tree();
    let db = fixture.db();
    let sub = root.join("Проект 🦀").join("node_modules");
    fs::create_dir_all(&sub).unwrap();
    // Several batches inside a single open directory, Unicode byte boundaries,
    // a hard link outside the directory, and a new snapshot made on either path.
    for n in 0..832 {
        fs::write(sub.join(format!("{n:04}-имя.js")), [n as u8; 64]).unwrap();
    }
    fs::write(sub.join("тест.bin"), [7; 8192]).unwrap();
    fs::hard_link(sub.join("тест.bin"), root.join("copy.bin")).unwrap();
    let scan = |gentle| {
        run(&db, &root, &Control::new(gentle), false, |_| {})
            .unwrap()
            .unwrap()
    };
    let first = scan(false);
    assert!(first.timings.unwrap().parallel);
    assert_eq!((first.files, first.folders), (834, 3));
    let repeat = scan(true);
    assert!(repeat.reused && !repeat.timings.unwrap().parallel);
    assert_eq!(
        (repeat.bytes, repeat.logical_bytes, repeat.id),
        (first.bytes, first.logical_bytes, first.id)
    );
    fs::write(sub.join("0830-имя.js"), [2; 16384]).unwrap();
    let revised = scan(true);
    assert!(!revised.reused);
    assert!(scan(false).reused);
    fs::rename(sub.join("0831-имя.js"), sub.join("новое-имя.js")).unwrap();
    let renamed = scan(false);
    assert!(!renamed.reused);
    assert!(scan(true).reused);
    assert_eq!(renamed.logical_bytes, revised.logical_bytes);
    assert_eq!(store::history(&db).unwrap().len(), 3);
}

#[test]
fn pause_resume_and_cancel_wake_the_reader_and_writer() {
    for gentle in [false, true] {
        let fixture = Fixture::new(if gentle { "serial" } else { "parallel" });
        let db = fixture.db();
        let root = fixture.tree();
        fs::write(root.join("file"), [1; 8192]).unwrap();
        for stop in [true, false] {
            let control = Control::new(gentle);
            let (paused, waiting) = mpsc::sync_channel(1);
            let (done, completion) = mpsc::sync_channel(1);
            thread::scope(|scope| {
                scope.spawn(|| {
                    let result = run(&db, &root, &control, false, |p| {
                        if p.saving {
                            assert!(!control.pause(true));
                        } else if p.files == 0 && p.elapsed_ms == 0 {
                            assert!(control.pause(true));
                            paused.send(()).unwrap();
                        }
                    })
                    .unwrap();
                    done.send(result).unwrap();
                });
                waiting.recv_timeout(Duration::from_secs(5)).unwrap();
                assert!(completion.recv_timeout(Duration::from_millis(45)).is_err());
                assert!(store::history(&db).unwrap().is_empty());
                if stop {
                    control.cancel();
                } else {
                    assert!(control.pause(false));
                }
                let result = completion.recv_timeout(Duration::from_secs(5)).unwrap();
                if stop {
                    assert!(result.is_none());
                    assert!(store::history(&db).unwrap().is_empty());
                } else {
                    assert!(result.unwrap().timings.unwrap().paused_ms >= 40);
                }
            });
        }
    }
}

#[test]
fn writer_failure_releases_blocked_reader_and_rolls_back() {
    let fixture = Fixture::new("failure");
    let db = fixture.db();
    let root = fixture.tree();
    for n in 0..1400 {
        fs::write(root.join(n.to_string()), []).unwrap();
    }
    let connection = store::connect(&db).unwrap();
    connection
        .execute_batch(
            "CREATE TRIGGER reject_batch BEFORE INSERT ON entries
        WHEN NEW.id=257 BEGIN SELECT RAISE(ABORT, 'fixture write failure'); END;",
        )
        .unwrap();
    let err = run(&db, &root, &Control::new(false), false, |_| {})
        .err()
        .unwrap();
    assert!(err.to_string().contains("fixture write failure"), "{err}");
    assert!(store::history(&db).unwrap().is_empty());
    assert_eq!(
        connection
            .query_row("SELECT count(*) FROM entries", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    connection
        .execute_batch("DROP TRIGGER reject_batch")
        .unwrap();
    assert_eq!(
        run(&db, &root, &Control::new(false), false, |_| {})
            .unwrap()
            .unwrap()
            .files,
        1400
    );
}

#[test]
fn cancelling_at_finalization_preserves_previous_snapshot_and_samples() {
    let fixture = Fixture::new("rollback");
    let db = fixture.db();
    let root = fixture.tree();
    fs::write(root.join("report.txt"), "old").unwrap();
    let first = run(&db, &root, &Control::new(false), false, |_| {})
        .unwrap()
        .unwrap();
    fs::write(root.join("report.txt"), "new text").unwrap();
    let control = Control::new(false);
    let stopped = run(&db, &root, &control, false, |p| {
        if p.saving {
            control.cancel();
        }
    })
    .unwrap();
    assert!(stopped.is_none());
    assert_eq!(store::history(&db).unwrap()[0].id, first.id);
    assert_eq!(crate::insights::samples(&db, first.id).unwrap().len(), 1);
}

#[test]
fn dropping_a_file_cannot_create_an_empty_report() {
    let fixture = Fixture::new("not-directory");
    let file = fixture.tree().join("notes.txt");
    fs::write(&file, "temporary").unwrap();
    let result = run(&fixture.db(), &file, &Control::new(false), false, |_| {});
    assert!(result.err().unwrap().to_string().contains("диск или папку"));
    assert!(store::history(&fixture.db()).unwrap().is_empty());
}

#[test]
fn exclusions_survive_rescans_and_do_not_match_sibling_prefixes() {
    let fixture = Fixture::new("exclusions");
    let root = fixture.tree();
    let sub = root.join("Кэш");
    for name in ["Кэш", "Кэш2"] {
        fs::create_dir_all(root.join(name).join("nested")).unwrap();
        fs::write(root.join(name).join("nested/file"), [1; 16]).unwrap();
    }
    let scan = |control: Control| {
        run(&fixture.db(), &root, &control, true, |_| {})
            .unwrap()
            .unwrap()
    };
    assert_eq!(scan(Control::new(false)).files, 2);
    for gentle in [true, false] {
        let control = Control::new(gentle).configure(vec![sub.display().to_string()], false, &root);
        let report = scan(control.clone());
        assert_eq!((report.files, report.folders, report.skipped), (1, 3, 1));
        assert_eq!(
            super::issues::load(&fixture.db(), report.id).unwrap().len(),
            1
        );
        assert!(run(&fixture.db(), &sub.join("nested"), &control, false, |_| {}).is_err());
    }
    assert_eq!(
        scan(Control::new(false).configure(vec![], true, &root)).files,
        2
    );
}

#[test]
#[ignore = "large temporary SQLite index, opt in with DI_STRESS=1"]
fn stress_two_million_records() {
    use super::{pipeline, Record, Size, Writer, OTHER};
    if std::env::var_os("DI_STRESS").is_none() {
        return;
    }
    let fixture = Fixture::new("scale");
    let mut db = store::connect(&fixture.db()).unwrap();
    let tx = db.transaction().unwrap();
    let mut writer = Writer::new(&tx, None, None, "/test", "/test", 1);
    let total = 2_000_000;
    let size = |bytes| Size {
        bytes,
        logical: bytes,
        estimated: false,
    };
    let done = pipeline::run(&mut writer, &Control::new(false), |sink| {
        let (root, old) = sink.entry(Record {
            parent: None,
            name: "test",
            key: "test",
            path: "/test",
            directory: true,
            rule: OTHER,
            size: size(0),
            shared: false,
            modified_ms: None,
        })?;
        for i in 0..total {
            let name = format!("{i}.bin");
            sink.entry(Record {
                parent: Some(root),
                name: &name,
                key: &name,
                path: &format!("/test/{name}"),
                directory: false,
                rule: OTHER,
                size: size(512),
                shared: false,
                modified_ms: Some(1),
            })?;
        }
        sink.close_folder(root, old, size(total * 512))?;
        Ok(Some(()))
    })
    .unwrap();
    assert!(done.is_some());
    drop(writer);
    tx.commit().unwrap();
    let stats: (u64, u64) = db
        .query_row(
            "SELECT COUNT(*), SUM(bytes) FROM entries WHERE directory=0",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(stats, (total, total * 512));
}
