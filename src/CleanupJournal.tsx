import { ArrowLeft, GitCompareArrows, RefreshCw } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { api, desktop, size, type JournalEntry } from "./data";

const pageSize = 100;
const labels = { restored:"Восстановлен", recycled: "Отправлен в Корзину", protected: "Защищён", failed: "Не перемещён", locked: "Файл занят", pending: "Результат не подтверждён" };
const date = new Intl.DateTimeFormat("ru-RU", { dateStyle: "medium", timeStyle: "short" }).format;

export function CleanupJournal({ onBack, onCompare, demoEntries, revision, restored }: {
  onBack: () => void;
  onCompare: () => void;
  demoEntries: JournalEntry[];
  revision: boolean;
  restored:(path:string)=>void;
}) {
  const [items, setItems] = useState<JournalEntry[]>([]);
  const [hasMore, setHasMore] = useState(false);
  const [busy, setBusy] = useState(desktop);
  const [error, setError] = useState<string | null>(null);
  const [reload, setReload] = useState(0);

  useEffect(() => {
    if (!desktop) return;
    let active = true;
    setBusy(true);
    setError(null);
    void api.journal(null).then((entries) => {
      if (active) { setItems(entries.slice(0, pageSize)); setHasMore(entries.length > pageSize); }
    }).catch((failure: unknown) => { if (active) setError(String(failure)); })
      .finally(() => { if (active) setBusy(false); });
    return () => { active = false; };
  }, [reload, revision]);

  async function more() {
    const before = items.at(-1)?.id;
    if (busy || before === undefined) return;
    setBusy(true);
    setError(null);
    try {
      const entries = await api.journal(before);
      setItems((previous) => previous.at(-1)?.id === before ? [...previous, ...entries.slice(0, pageSize)] : previous);
      setHasMore(entries.length > pageSize);
    } catch (failure) { setError(String(failure)); }
    finally { setBusy(false); }
  }

  const [query,setQuery]=useState("");
  const [filter,setFilter]=useState("");
  const [target,setTarget]=useState<JournalEntry>();
  const [message,setMessage]=useState("");
  const confirmation=useRef<HTMLDialogElement>(null);
  const loaded=desktop?items:demoEntries;
  const visible=loaded.filter(row=>(!filter || row.status===filter) && row.path.toLowerCase().includes(query.trim().toLowerCase()));
  async function restore(){
    if(!target||busy) return;
    setBusy(true);setError(null);setMessage("");
    try {
      await api.restore(target.id);
      restored(target.path);
      setMessage("Файл восстановлен · "+target.path);
      setReload(v=>v+1);
    } catch(e){setError(String(e));}
    finally{setBusy(false);setTarget(undefined);}
  }
  return <main className="main tools-main" aria-busy={busy}>
    <div className="page-heading"><div><h1>Журнал очистки</h1><p>Перемещение в Корзину Windows и восстановление</p></div></div>
    <div className="tool-toolbar journal-actions">
      <button type="button" className="button secondary" onClick={onBack}><ArrowLeft size={16} /> Очередь</button>
      <button type="button" className="button secondary" onClick={onCompare}><GitCompareArrows size={16} /> Сравнить сканы</button>
      {desktop && <button type="button" className="icon-button" aria-label="Обновить журнал" disabled={busy}
        onClick={() => setReload((value) => value + 1)}><RefreshCw size={17} /></button>}
    </div>
    <div className="tool-toolbar journal-actions">
      <label className="search"><input type="search" placeholder="Поиск по загруженным путям" aria-label="Поиск по журналу" value={query} onChange={e=>setQuery(e.target.value)}/></label>
      <label className="sort-select"><select aria-label="Результат действия" value={filter} onChange={e=>setFilter(e.target.value)}>
        <option value="">Все действия</option>
        {Object.entries(labels).map(([id,label])=><option key={id} value={id}>{label}</option>)}
      </select></label>
      <span className="quiet">{visible.length} из {loaded.length}</span>
    </div>
    {message && <p className="notice" role="status">{message}</p>}
    <dialog className="uninstall-dialog" ref={confirmation}>
      <h2>Восстановить файл?</h2>
      <p className="restore-path">{target?.path}</p>
      <p>Если имя уже занято или файл в Корзине изменился, восстановление будет отменено.</p>
      <div className="dialog-actions">
        <button className="button secondary" autoFocus onClick={()=>confirmation.current?.close()}>Отмена</button>
        <button className="button primary" disabled={busy} onClick={()=>{confirmation.current?.close();void restore();}}>Вернуть файл</button>
      </div>
    </dialog>
    {error && <p className="notice error" role="alert">{error}</p>}
    <section className="panel">
      {!visible.length && <p className="tool-empty quiet" role="status">{busy ? "Читаю журнал…" : loaded.length?"Нет совпадений":"Записей пока нет"}</p>}
      <ul className="tool-list">
        {visible.map((item) => <li className="tool-row" key={item.id}>
          <div className="tool-row-object"><span><strong>{item.path.split(/[\\/]/).at(-1)}</strong><code>{item.path}</code>
            {item.detail && <small>{item.detail}</small>}</span></div>
          <span className="tool-field"><strong>{labels[item.status]}</strong><small>{date(item.createdAt)}</small></span>
          {item.canRestore && <button className="button secondary" disabled={busy || revision} onClick={()=>{setTarget(item);confirmation.current?.showModal();}}>Восстановить</button>}
          <span className="queue-bytes" title="Размер из отчёта">{size(item.bytes)}</span>
        </li>)}
      </ul>
      {hasMore && <div className="table-footer"><button type="button" className="text-button" disabled={busy} onClick={() => void more()}>Показать ещё</button></div>}
    </section>
  </main>;
}
