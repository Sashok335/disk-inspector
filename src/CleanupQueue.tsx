import { ArrowDown, Clock3, FolderOpen, ListPlus, LockKeyhole, ScanLine, Trash2, X } from "lucide-react";
import { useRef, useState, type ReactNode } from "react";
import { api, classification, count, demoSearch, demoStage, desktop, pathKey, size, type BatchItem, type Entry, type JournalEntry, type QueuedFile, type Selection, type Staged } from "./data";
import type { Notice } from "./useApplications";

const pageSize = 100;
type QueueEntry = QueuedFile & { source: string };
type CleanupResult = { moved: number; bytes: number; remaining: number; sources: string[]; demo: boolean };

export function useCleanupQueue(notify: (notice: Notice) => void, onRecycled: (files: QueuedFile[]) => void,
  protectedBy: (path: string) => string | undefined, logDemo: (entries: Omit<JournalEntry, "id">[]) => void) {
  const [files, setFiles] = useState<QueueEntry[]>([]);
  const [failures, setFailures] = useState<Record<string, BatchItem>>({});
  const [result, setResult] = useState<CleanupResult | null>(null);
  const [busy, setBusy] = useState(false);
  const [progress, setProgress] = useState<{ done: number; total: number } | null>(null);
  const [profile,setProfile]=useState("all");
  const [custom,setCustom]=useState<string[]>(()=>{
    try {
      const value=JSON.parse(localStorage.getItem("disk-inspector.cleanup-profile") || '["cache"]');
      if(Array.isArray(value)) return value.filter(v=>typeof v==="string");
    } catch { /* defaults */ }
    return ["cache"];
  });
  const [omit,setOmit]=useState(new Set<string>());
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

  function stage(scanId: number, entry: Entry, source: string) {
    return stageMany(scanId, [{ entry }], source);
  }

  function stageMany(scanId: number, items: Selection[], source: string) {
    return run(async () => {
      const staged: Staged = scanId <= 0
        ? { files: [], alreadyQueued: 0, skipped: 0, firstError: null }
        : await api.stageSelection(scanId, items);
      if (scanId <= 0) {
        for (const { entry, keep } of items) {
          const subset = demoStage(entry, scanId, files.concat(staged.files.map(file => ({ ...file, source }))));
          const keeper=keep==null?undefined:demoSearch("",100).find(hit=>hit.entry.id===keep)?.entry.path;
          staged.files.push(...subset.files.map(file=>({...file,keeper})));
          staged.alreadyQueued += subset.alreadyQueued;
        }
      }
      if (scanId <= 0) {
        const allowed = staged.files.filter(({ entry: file }) => !protectedBy(file.path));
        if (allowed.length < staged.files.length) {
          staged.firstError = "Защищённые файлы пропущены.";
          staged.skipped += staged.files.length - allowed.length;
          staged.files = allowed;
        }
      }
      setFiles((previous) => [...previous, ...staged.files.map((file) => ({ ...file, source }))]);
      const summary = [
        staged.files.length ? `Добавлено файлов: ${count(staged.files.length)}.` : "",
        staged.alreadyQueued ? `Уже в списке: ${count(staged.alreadyQueued)}.` : "",
        staged.skipped ? `Пропущено: ${count(staged.skipped)}.` : "",
        staged.firstError ?? "",
      ].filter(Boolean).join(" ");
      notify({ text: summary || "Подходящих файлов нет.", error: !!staged.firstError && !staged.files.length,
        action: staged.files.length > 0 || staged.alreadyQueued > 0 ? { kind: "queue" } : undefined });
    });
  }

  function forget(tokens: Set<string>) {
    setOmit(previous=>new Set([...previous].filter(token=>!tokens.has(token))));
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

  function recycle(selection: QueueEntry[]) {
    return run(async () => {
      setResult(null);
      const tokens = selection.map(({ token }) => token);
      const demo = selection.every(({ scanId }) => scanId <= 0);
      const total = tokens.length;
      setProgress({ done: 0, total });
      const result = demo ? selection.map(({ token, entry }) => {
        const folder = protectedBy(entry.path);
        return { token, recycled: !folder, locked: false, error: folder ? `Папка защищена от очистки: ${folder}` : null };
      })
        : await api.recycleQueue(tokens, (done) => setProgress({ done, total }));
      if (demo) logDemo(result.map((item, index) => ({ createdAt: Date.now(), path: selection[index].entry.path,
        bytes: selection[index].entry.bytes, status: item.recycled ? "recycled" : "protected", detail: item.error })));
      const moved = new Set(result.filter((item) => item.recycled).map(({ token }) => token));
      forget(moved);
      const movedFiles = selection.filter(({ token }) => moved.has(token));
      onRecycled(movedFiles);
      const failed = result.filter((item) => !item.recycled);
      setFailures(previous=>({...previous,...Object.fromEntries(failed.map(item=>[item.token,item]))}));
      setResult({ moved: movedFiles.length, bytes: movedFiles.reduce((sum, { entry }) => sum + entry.bytes, 0),
        remaining: files.length - movedFiles.length, demo,
        sources: [...new Map(movedFiles.map(({ source }) => [pathKey(source), source])).values()] });
    });
  }

  return { profile,setProfile,custom,setCustom,omit,setOmit, files, failures, result, busy, progress, stage, stageMany, unstage, recycle };
}

export function CleanupQueue({ queue, notice, identify, protectedBy, onBrowse, onResolve, onJournal, scanBusy, onRescan }: {
  queue: ReturnType<typeof useCleanupQueue>;
  notice: ReactNode;
  identify: (path: string) => string | undefined;
  protectedBy: (path: string) => string | undefined;
  onBrowse: () => void;
  onResolve: (file: QueuedFile) => void;
  onJournal: () => void;
  scanBusy: boolean;
  onRescan: (path: string) => void;
}) {
  const { files, busy, progress, failures, result } = queue;
  const [limit, setLimit] = useState(pageSize);
  const [rescanPath, setRescanPath] = useState("");
  const confirm = useRef<HTMLDialogElement>(null);
  const firstFailure = useRef<HTMLLIElement>(null);
  const {profile,setProfile,custom,setCustom,omit,setOmit}=queue;
  const options = [["cache","Кэш"],["installer","Установщики"],["copies","Дубликаты"],["other","Прочее"]];
  const kind=(file:QueueEntry)=>file.keeper?"copies":["cache","installer"].includes(file.entry.rule)?file.entry.rule:"other";
  const allowed=(file:QueueEntry)=>!protectedBy(file.entry.path) && (profile==="all" || (profile==="custom"?custom.includes(kind(file)):profile===kind(file)));
  const selection=files.filter(file=>allowed(file) && !omit.has(file.token));
  const split=options.map(([id,label])=>{
    const group=selection.filter(file=>kind(file)===id);
    return {id,label,files:group.length,bytes:group.reduce((n,f)=>n+f.entry.bytes,0)};
  }).filter(part=>part.files);
  const bytes = selection.reduce((total, { entry }) => total + entry.bytes, 0);
  const failed = files.filter(({ token }) => failures[token]);
  const orderedFiles = failed.length ? [...failed, ...files.filter(({ token }) => !failures[token])] : files;
  const rescanSource = result?.sources.includes(rescanPath) ? rescanPath : result?.sources[0];
  return (
    <main className="main tools-main" aria-busy={busy}>
      <div className="page-heading app-page-heading"><div><h1>Очередь очистки</h1><p>Проверь файлы перед перемещением в Корзину Windows</p></div>
        <button type="button" className="button secondary" onClick={onJournal}><Clock3 size={16} /> Журнал</button></div>
      {notice}
      {progress && <div className="scan-progress" role="status"><span className="scan-spinner" aria-hidden="true" />
        <span>Проверено {count(progress.done)} из {count(progress.total)}</span></div>}
      {result && <section className="panel cleanup-result" aria-labelledby="cleanup-result-heading">
        <div className="panel-heading"><h2 id="cleanup-result-heading">{result.demo ? "Итог демо-очистки" : "Итог очистки"}</h2></div>
        <div className="cleanup-result-content" role="status">
          <dl><div><dt>{result.demo ? "Отмечено в демо" : "Перемещено в Корзину"}</dt><dd>{count(result.moved)}</dd></div>
            <div><dt>Объём по отчётам</dt><dd>{size(result.bytes)}</dd></div>
            <div><dt>Осталось после прохода</dt><dd>{count(result.remaining)}</dd></div></dl>
          {result.moved > 0 && !result.demo && <p>Место освободится после очистки Корзины Windows. Пересканируй исходный путь, чтобы обновить отчёт.</p>}
        </div>
        <div className="cleanup-result-actions">
          {failed.length > 0 && <button type="button" className="button secondary" onClick={() => firstFailure.current?.focus()}>
            <ArrowDown size={16} /> К оставшимся файлам
          </button>}
          {!result.demo && result.sources.length > 1 && <label className="sort-select">
            <span className="sr-only">Путь для повторного сканирования</span>
            <select value={rescanSource} onChange={(event) => setRescanPath(event.target.value)}>
              {result.sources.map((path) => <option key={path} value={path}>{path}</option>)}
            </select>
          </label>}
          {rescanSource && !result.demo && <button type="button" className="button secondary" title={rescanSource}
            disabled={scanBusy} onClick={() => onRescan(rescanSource)}><ScanLine size={16} /> Пересканировать</button>}
          <button type="button" className="button secondary" onClick={onJournal}><Clock3 size={16} /> Открыть журнал</button>
        </div>
      </section>}
      {!files.length ? <div className="panel tool-empty"><p>Список пока пуст</p>
        <p>Выбери файл или папку в отчёте, чтобы добавить файлы в очередь.</p>
        <button type="button" className="button secondary" onClick={onBrowse}><FolderOpen size={16} /> К отчёту</button>
      </div> : <>
        <section className="panel cleanup-plan">
          <div className="panel-heading"><h2>Предпросмотр очистки</h2>
            <label className="sort-select"><select aria-label="Профиль очистки" value={profile} disabled={busy}
              onChange={event=>{setProfile(event.target.value);}}>
              <option value="all">Вся очередь</option>
              {options.slice(0,3).map(([id,label])=><option key={id} value={id}>{label}</option>)}
              <option value="custom">Мой профиль</option>
            </select></label>
          </div>
          {profile==="custom" && <div className="profile-options">{options.map(([id,label])=><label key={id}>
            <input type="checkbox" disabled={busy} checked={custom.includes(id)} onChange={()=>{
              const next=custom.includes(id)?custom.filter(v=>v!==id):[...custom,id];
              setCustom(next);
              try {localStorage.setItem("disk-inspector.cleanup-profile",JSON.stringify(next));} catch { /* Session only */ }
            }}/>{label}</label>)}</div>}
          <div className="plan-meter">{split.map(p=><i key={p.id} data-kind={p.id} style={{flex:p.bytes||1}}/>)}</div>
          <div className="plan-legend">{split.map(p=><span key={p.id}><i data-kind={p.id}/>{p.label} · {p.files} · {size(p.bytes)}</span>)}</div>
          <p>Останется в очереди · {files.length-selection.length}. Место на диске освободится после очистки Корзины Windows.</p>
        </section>
        <div className="panel queue-summary">
          <div><strong>{size(bytes)}</strong><small>Выбрано {count(selection.length)} из {count(files.length)}</small></div>
          <div className="queue-actions">
            <button type="button" className="button secondary" disabled={busy} onClick={() => void queue.unstage(files)}>Очистить список</button>
            <button type="button" className="button danger-quiet" disabled={busy || !selection.length} onClick={() => confirm.current?.showModal()}>
              <Trash2 size={16} /> Переместить в Корзину
            </button>
          </div>
        </div>
        <section className="panel queue-list" aria-label="Файлы в очереди">
          <div className="panel-heading"><h2>Файлы на проверку</h2></div>
          <ul>
            {orderedFiles.slice(0, limit).map((file) => {
              const { entry, token } = file;
              const failure = failures[token];
              const rule = classification(entry.rule);
              const owner = identify(entry.path);
              const protectedFolder = protectedBy(entry.path);
              const isFirstFailure = token === failed[0]?.token;
              return <li key={token} className="queue-row" ref={isFirstFailure ? firstFailure : undefined}
                tabIndex={isFirstFailure ? -1 : undefined}>
                <input type="checkbox" aria-label={"Включить "+entry.name} disabled={busy || !allowed(file)}
                  checked={allowed(file) && !omit.has(token)} onChange={()=>setOmit(prev=>{
                    const next=new Set(prev); if(next.has(token)) next.delete(token); else next.add(token); return next;
                  })}/>
                <div className="queue-file">
                  <strong>{entry.name}</strong><code>{entry.path}</code>
                  <small title={rule.detail}>{[owner, rule.label, rule.detail].filter(Boolean).join(" · ")}</small>
                  {file.keeper && <small>Останется копия · {file.keeper}</small>}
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
        <p>Выбрано {count(selection.length)} из {count(files.length)} · {size(bytes)} по отчётам.</p>
        {desktop && <p>Проверь выбранные файлы и защищённые папки. Пропущенные файлы останутся в очереди.</p>}
        <p>Файлы можно восстановить из Корзины Windows. Место освободится после её очистки.</p>
        <div className="dialog-actions">
          <button type="button" className="button secondary" autoFocus onClick={() => confirm.current?.close()}>Отмена</button>
          <button type="button" className="button danger" disabled={busy || !selection.length}
            onClick={() => { confirm.current?.close(); void queue.recycle(selection); }}><Trash2 size={16} /> В Корзину</button>
        </div>
      </dialog>
    </main>
  );
}
