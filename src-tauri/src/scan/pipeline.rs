//! The reader emits the same DFS sequence that the single-threaded scanner writes.
//! The sole SQLite writer owns all rowids and the transaction. No parallel branch
//! may commit a partial scan or change which hard link owns the allocated bytes.
use super::{Control, Record, Rule, Size, Writer};
use rusqlite::{Error, Result};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};

const MAX_EVENTS: usize = 256;
const MAX_TEXT: usize = 128 * 1024;
const QUEUE_DEPTH: usize = 3;

enum Event {
    Entry {
        parent: Option<i64>,
        name_end: usize,
        key_end: usize,
        path_end: usize,
        directory: bool,
        rule: Rule,
        size: Size,
        shared: bool,
        modified_ms: Option<i64>,
    },
    Close(i64, Size),
}

#[derive(Default)]
struct Batch {
    // Strings are packed into a single buffer instead of allocating three
    // extra strings for every file. Offsets always follow UTF-8 boundaries.
    text: String,
    events: Vec<Event>,
}

pub(super) struct Producer {
    pending: Batch,
    send: SyncSender<Batch>,
    count: i64,
}

impl Producer {
    fn flush(&mut self) -> Result<()> {
        if self.pending.events.is_empty() {
            return Ok(());
        }
        self.send
            .send(std::mem::take(&mut self.pending))
            .map_err(|_| Error::InvalidQuery)
    }

    fn emit(&mut self, event: Event) -> Result<()> {
        self.pending.events.push(event);
        if self.pending.events.len() >= MAX_EVENTS || self.pending.text.len() >= MAX_TEXT {
            self.flush()?;
        }
        Ok(())
    }
}

pub(super) enum Sink<'a, 'db, 'rows> {
    Inline(&'a mut Writer<'db, 'rows>),
    Queued(Producer),
}

impl Sink<'_, '_, '_> {
    pub(super) fn entry(&mut self, entry: Record<'_>) -> Result<(i64, Option<Size>)> {
        let queue = match self {
            Self::Inline(writer) => return writer.entry(entry),
            Self::Queued(queue) => queue,
        };
        let index = queue.count;
        queue.count += 1;
        let text = &mut queue.pending.text;
        text.push_str(entry.name);
        let name_end = text.len();
        text.push_str(entry.key);
        let key_end = text.len();
        text.push_str(entry.path);
        let path_end = text.len();
        queue.emit(Event::Entry {
            parent: entry.parent,
            name_end,
            key_end,
            path_end,
            directory: entry.directory,
            rule: entry.rule,
            size: entry.size,
            shared: entry.shared,
            modified_ms: entry.modified_ms,
        })?;
        Ok((index, None))
    }

    pub(super) fn close_folder(&mut self, id: i64, old: Option<Size>, size: Size) -> Result<()> {
        match self {
            Self::Inline(w) => w.close_folder(id, old, size),
            Self::Queued(queue) => queue.emit(Event::Close(id, size)),
        }
    }

    #[cfg(windows)]
    pub(super) fn position(&self) -> i64 {
        match self {
            Self::Inline(w) => w.position(),
            Self::Queued(queue) => queue.count,
        }
    }
}

fn consume(writer: &mut Writer<'_, '_>, rx: Receiver<Batch>, control: &Control) -> Result<()> {
    // A folder may open and close in different batches. Its previous size
    // belongs to the writer, never to the speculative reader.
    let mut stack = Vec::new();
    for Batch { text, events } in rx {
        if !control.ready() {
            return Ok(());
        }
        let mut start = 0;
        for event in events {
            match event {
                Event::Entry {
                    parent,
                    name_end,
                    key_end,
                    path_end,
                    directory,
                    rule,
                    size,
                    shared,
                    modified_ms,
                } => {
                    let result = writer.entry(Record {
                        parent,
                        name: &text[start..name_end],
                        key: &text[name_end..key_end],
                        path: &text[key_end..path_end],
                        directory,
                        rule,
                        size,
                        shared,
                        modified_ms,
                    })?;
                    if directory {
                        stack.push(result);
                    }
                    start = path_end;
                }
                Event::Close(id, size) => {
                    let (open, old) = stack.pop().ok_or(Error::InvalidQuery)?;
                    if open != id {
                        return Err(Error::InvalidQuery);
                    }
                    writer.close_folder(id, old, size)?;
                }
            }
        }
    }
    if !stack.is_empty() && control.ready() {
        return Err(Error::InvalidQuery);
    }
    Ok(())
}

pub(super) fn run<T: Send>(
    writer: &mut Writer<'_, '_>,
    control: &Control,
    read: impl FnOnce(&mut Sink<'_, '_, '_>) -> Result<Option<T>> + Send,
) -> Result<Option<T>> {
    std::thread::scope(|scope| {
        let (send, receive) = sync_channel(QUEUE_DEPTH);
        let reader = scope.spawn(move || {
            let mut sink = Sink::Queued(Producer {
                pending: Batch::default(),
                send,
                count: 0,
            });
            let result = read(&mut sink)?;
            if result.is_some() {
                if let Sink::Queued(queue) = &mut sink {
                    queue.flush()?;
                }
            }
            Ok(result)
        });
        // Drop the receiver before joining, even on a write failure. Wake a
        // paused reader so that a full queue or a disk error cannot deadlock.
        let written = consume(writer, receive, control);
        if written.is_err() {
            control.cancel();
        }
        let read = reader.join().expect("directory reader panicked");
        written?;
        if !control.ready() {
            return Ok(None);
        }
        read
    })
}
