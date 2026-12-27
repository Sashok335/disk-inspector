import { ArrowLeft, GitCompareArrows, RefreshCw } from "lucide-react";
import { useEffect, useState } from "react";
import { api, desktop, size, type JournalEntry } from "./data";

const pageSize = 100;
const labels = { recycled: "В Корзине", protected: "Защищён", failed: "Не перемещён", locked: "Файл занят", pending: "Результат не подтверждён" };
const date = new Intl.DateTimeFormat("ru-RU", { dateStyle: "medium", timeStyle: "short" }).format;

export function CleanupJournal({ onBack, onCompare, demoEntries, revision }: {
  onBack: () => void;
  onCompare: () => void;
  demoEntries: JournalEntry[];
  revision: boolean;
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

  const visible = desktop ? items : demoEntries;
  return <main className="main tools-main" aria-busy={busy}>
    <div className="page-heading"><div><h1>Журнал очистки</h1><p>Результаты попыток переместить файлы в Корзину Windows</p></div></div>
    <div className="tool-toolbar journal-actions">
      <button type="button" className="button secondary" onClick={onBack}><ArrowLeft size={16} /> Очередь</button>
      <button type="button" className="button secondary" onClick={onCompare}><GitCompareArrows size={16} /> Сравнить сканы</button>
      {desktop && <button type="button" className="icon-button" aria-label="Обновить журнал" disabled={busy}
        onClick={() => setReload((value) => value + 1)}><RefreshCw size={17} /></button>}
    </div>
    {error && <p className="notice error" role="alert">{error}</p>}
    <section className="panel">
      {!visible.length && <p className="tool-empty quiet" role="status">{busy ? "Читаю журнал…" : "Записей пока нет"}</p>}
      <ul className="tool-list">
        {visible.map((item) => <li className="tool-row" key={item.id}>
          <div className="tool-row-object"><span><strong>{item.path.split(/[\\/]/).at(-1)}</strong><code>{item.path}</code>
            {item.detail && <small>{item.detail}</small>}</span></div>
          <span className="tool-field"><strong>{labels[item.status]}</strong><small>{date(item.createdAt)}</small></span>
          <span className="queue-bytes" title="Размер из отчёта">{size(item.bytes)}</span>
        </li>)}
      </ul>
      {hasMore && <div className="table-footer"><button type="button" className="text-button" disabled={busy} onClick={() => void more()}>Показать ещё</button></div>}
    </section>
  </main>;
}
