import { Clock3, FolderOpen, ListPlus, LockKeyhole, Trash2, X } from "lucide-react";
import { useRef, useState, type ReactNode } from "react";
import { api, classification, count, demoStage, desktop, size, type BatchItem, type Entry, type JournalEntry, type QueuedFile } from "./data";
import type { Notice } from "./useApplications";

const pageSize = 100;

export function useCleanupQueue(notify: (notice: Notice) => void, onRecycled: (files: QueuedFile[]) => void,
  protectedBy: (path: string) => string | undefined, logDemo: (entries: Omit<JournalEntry, "id">[]) => void) {
  const [files, setFiles] = useState<QueuedFile[]>([]);
  const [failures, setFailures] = useState<Record<string, BatchItem>>({});
  const [busy, setBusy] = useState(false);
  const [progress, setProgress] = useState<{ done: number; total: number } | null>(null);
  const pending = useRef(false);

  async function run(action: () => Promise<void>) {
    if (pending.current) return;
    pending.current = true;
    setBusy(true);
    notify(null);
    try { await action(); }
    catch (error) { notify({ text: String(error), error: true }); }
    finally { pending.current = false; setBusy(false); setProgress(null); }
  }

  function stage(scanId: number, entry: Entry) {
    return run(async () => {
      const staged = scanId <= 0 ? demoStage(entry, scanId, files) : await api.stage(scanId, entry.id);
      if (scanId <= 0) {
        const allowed = staged.files.filter(({ entry: file }) => !protectedBy(file.path));
        if (allowed.length < staged.files.length) {
          staged.firstError = "Защищённые файлы пропущены.";
          staged.skipped += staged.files.length - allowed.length;
          staged.files = allowed;
        }
      }
      setFiles((previous) => [...previous, ...staged.files]);
      const summary = [
        staged.files.length ? `Добавлено файлов: ${count(staged.files.length)}.` : "",
        staged.alreadyQueued ? `Уже в списке: ${count(staged.alreadyQueued)}.` : "",
        staged.skipped ? `Пропущено: ${count(staged.skipped)}.` : "",
        staged.firstError ?? "",
      ].filter(Boolean).join(" ");
      notify({ text: summary || "Подходящих файлов нет.", error: !!staged.firstError && !staged.files.length });
    });
  }

  function forget(tokens: Set<string>) {
    setFiles((previous) => previous.filter(({ token }) => !tokens.has(token)));
    setFailures((previous) => Object.fromEntries(Object.entries(previous).filter(([token]) => !tokens.has(token))));
  }

  function unstage(items: QueuedFile[]) {
    return run(async () => {
      const tokens = items.filter(({ scanId }) => scanId > 0).map(({ token }) => token);
      if (desktop && tokens.length) await api.unstage(tokens);
      forget(new Set(items.map(({ token }) => token)));
    });
  }

  function recycle() {
    return run(async () => {
      const tokens = files.map(({ token }) => token);
      const demo = files.every(({ scanId }) => scanId <= 0);
      const total = tokens.length;
      setProgress({ done: 0, total });
      const result = demo ? files.map(({ token, entry }) => {
        const folder = protectedBy(entry.path);
        return { token, recycled: !folder, locked: false, error: folder ? `Папка защищена от очистки: ${folder}` : null };
      })
        : await api.recycleQueue(tokens, (done) => setProgress({ done, total }));
      if (demo) logDemo(result.map((item, index) => ({ createdAt: Date.now(), path: files[index].entry.path,
        bytes: files[index].entry.bytes, status: item.recycled ? "recycled" : "protected", detail: item.error })));
      const moved = new Set(result.filter((item) => item.recycled).map(({ token }) => token));
      forget(moved);
      onRecycled(files.filter(({ token }) => moved.has(token)));
      const failed = result.filter((item) => !item.recycled);
      setFailures(Object.fromEntries(failed.map((item) => [item.token, item])));
      notify({ text: demo ? `Демо очистки. Отмечено файлов: ${count(moved.size)}.`
        : `В Корзину Windows перемещено: ${count(moved.size)}.${failed.length ? ` Осталось в списке: ${count(failed.length)}.` : ""}`,
        error: failed.length > 0 && moved.size === 0 });
    });
  }

  return { files, failures, busy, progress, stage, unstage, recycle };
}

export function CleanupQueue({ queue, notice, identify, protectedBy, onBrowse, onResolve, onJournal }: {
  queue: ReturnType<typeof useCleanupQueue>;
  notice: ReactNode;
  identify: (path: string) => string | undefined;
  protectedBy: (path: string) => string | undefined;
  onBrowse: () => void;
  onResolve: (file: QueuedFile) => void;
  onJournal: () => void;
}) {
  const { files, busy, progress, failures } = queue;
  const [limit, setLimit] = useState(pageSize);
  const confirm = useRef<HTMLDialogElement>(null);
  const bytes = files.reduce((total, { entry }) => total + entry.bytes, 0);
  return (
    <main className="main tools-main" aria-busy={busy}>
      <div className="page-heading app-page-heading"><div><h1>Очередь очистки</h1><p>Проверь файлы перед перемещением в Корзину Windows</p></div>
        <button type="button" className="button secondary" onClick={onJournal}><Clock3 size={16} /> Журнал</button></div>
      {notice}
      {progress && <div className="scan-progress" role="status"><span className="scan-spinner" aria-hidden="true" />
        <span>Проверено {count(progress.done)} из {count(progress.total)}</span></div>}
      {!files.length ? <div className="panel tool-empty"><p>Список пока пуст</p>
        <p>Открой файл или папку в отчёте и нажми «В очередь очистки».</p>
        <button type="button" className="button secondary" onClick={onBrowse}><FolderOpen size={16} /> К отчёту</button>
      </div> : <>
        <div className="panel queue-summary">
          <div><strong>{size(bytes)}</strong><small>По отчётам · файлов {count(files.length)}</small></div>
          <div className="queue-actions">
            <button type="button" className="button secondary" disabled={busy} onClick={() => void queue.unstage(files)}>Очистить список</button>
            <button type="button" className="button danger-quiet" disabled={busy} onClick={() => confirm.current?.showModal()}>
              <Trash2 size={16} /> Переместить в Корзину
            </button>
          </div>
        </div>
        <section className="panel queue-list" aria-label="Файлы в очереди">
          <div className="panel-heading"><h2>Файлы на проверку</h2></div>
          <ul>
            {files.slice(0, limit).map((file) => {
              const { entry, token } = file;
              const failure = failures[token];
              const rule = classification(entry.rule);
              const owner = identify(entry.path);
              const protectedFolder = protectedBy(entry.path);
              return <li key={token} className="queue-row">
                <div className="queue-file">
                  <strong>{entry.name}</strong><code>{entry.path}</code>
                  <small title={rule.detail}>{[owner, rule.label, rule.detail].filter(Boolean).join(" · ")}</small>
                  {(protectedFolder || failure?.error) && <small className="error-text" role="status">
                    {protectedFolder ? `Защищено · ${protectedFolder}` : failure?.error}</small>}
                </div>
                <span className="queue-bytes">{size(entry.bytes)}</span>
                {failure?.locked && !protectedFolder && <button type="button" className="icon-button" disabled={busy} onClick={() => onResolve(file)}
                  title="Разобрать занятый файл" aria-label={`Разобрать занятый файл ${entry.name}`}><LockKeyhole size={16} /></button>}
                <button type="button" className="icon-button" disabled={busy} onClick={() => void queue.unstage([file])}
                  title="Убрать из списка" aria-label={`Убрать из списка ${entry.name}`}><X size={16} /></button>
              </li>;
            })}
          </ul>
          {files.length > limit && <div className="table-footer"><span>Показано {count(limit)} из {count(files.length)}</span>
            <button type="button" className="text-button" onClick={() => setLimit(limit + pageSize)}>Показать ещё</button></div>}
        </section>
      </>}
      <dialog ref={confirm} className="uninstall-dialog" aria-labelledby="batch-confirm-heading">
        <div className="dialog-header"><div className="dialog-icon"><ListPlus size={20} /></div></div>
        <h2 id="batch-confirm-heading">Переместить файлы в Корзину?</h2>
        <p>Файлов в списке: {count(files.length)}. Объём по отчётам: {size(bytes)}.</p>
        <p>Файлы можно восстановить из Корзины Windows. Место освободится после её очистки.</p>
        <div className="dialog-actions">
          <button type="button" className="button secondary" autoFocus onClick={() => confirm.current?.close()}>Отмена</button>
          <button type="button" className="button danger" disabled={busy || !files.length}
            onClick={() => { confirm.current?.close(); void queue.recycle(); }}><Trash2 size={16} /> В Корзину</button>
        </div>
      </dialog>
    </main>
  );
}
