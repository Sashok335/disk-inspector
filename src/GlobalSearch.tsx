import { ArrowUpRight, File, Folder, ScanLine, Search } from "lucide-react";
import { useEffect, useState } from "react";
import { api, count, demoSearch, desktop, driveLabel, reportSource, scanDate, size, type Entry, type Scan, type SearchHit } from "./data";

const pageSize = 100;
const maxVisible = 300;
let nextRequest = 0;

export function GlobalSearch({ history, loadingReports, visible, onOpen, onBrowse }: {
  history: Scan[];
  loadingReports: boolean;
  visible: boolean;
  onOpen: (scan: Scan, entry: Entry, opener: HTMLElement) => void;
  onBrowse: () => void;
}) {
  const [query, setQuery] = useState("");
  const [limit, setLimit] = useState(pageSize);
  const [result, setResult] = useState<{ key: string; hits: SearchHit[]; done: boolean; error?: string } | null>(null);
  const search = query.trim();
  const key = JSON.stringify([search, history.map(({ id }) => id)]);
  const current = result?.key === key ? result : null;
  const canSearch = history.length > 0 && [...search].length >= 2;
  const complete = current?.done === true;

  useEffect(() => {
    if (!visible || !canSearch || complete) return;
    let active = true;
    let started = false;
    const requestId = `${Date.now()}-${++nextRequest}`;
    const cancel = () => { void api.cancelSearch(requestId).catch(() => undefined); };
    const timer = window.setTimeout(() => {
      if (!desktop) {
        setResult({ key, hits: demoSearch(search, maxVisible), done: true });
        return;
      }
      started = true;
      setResult({ key, hits: [], done: false });
      void api.search(requestId, search, (hits) => {
        if (!active) {
          if (!hits.length) cancel();
          return;
        }
        if (hits.length) setResult((previous) => previous?.key === key
          ? { ...previous, hits: [...previous.hits, ...hits] } : previous);
      }).then(() => {
        started = false;
        if (active) setResult((previous) => previous?.key === key ? { ...previous, done: true } : previous);
      }).catch((error: unknown) => {
        started = false;
        if (active) setResult((previous) => previous?.key === key
          ? { ...previous, error: String(error), done: true } : previous);
      });
    }, 180);
    return () => { active = false; window.clearTimeout(timer); if (started) cancel(); };
  }, [visible, canSearch, complete, key, search]);

  return (
    <main className="main tools-main">
      <div className="page-heading"><div><h1 tabIndex={-1}>Поиск по дискам</h1><p>Файлы и папки из последних отчётов</p></div></div>
      <section className="panel" aria-busy={loadingReports || canSearch && !current?.done}>
        <div className="tool-toolbar">
          <label className="search tool-search"><Search size={16} aria-hidden="true" />
            <input type="search" aria-label="Искать по всем дискам" placeholder="Имя файла, папки или .iso"
              disabled={!history.length} value={query} onChange={(event) => { setQuery(event.target.value); setLimit(pageSize); }} />
          </label>
          {current && !current.error && <span className="quiet">{current.hits.length > limit ? `${count(limit)}+` : count(current.hits.length)} результатов</span>}
        </div>
        {loadingReports ? <p className="tool-empty quiet" role="status">Загружаю отчёты…</p> : !history.length ? (
          <div className="tool-empty"><p>Для поиска нужен первый отчёт</p>
            <p>Просканируй диск или папку, чтобы добавить файлы в поиск.</p>
            <button type="button" className="button primary" onClick={onBrowse}><ScanLine size={16} /> К сканированию</button>
          </div>
        ) : !canSearch && <p className="tool-empty quiet">Введи как минимум два символа.</p>}
        {canSearch && !current?.done && <p className={current?.hits.length ? "search-stream-status quiet" : "tool-empty quiet"} role="status">Ищу по отчётам…</p>}
        {current?.error && <p className="tool-empty error-text" role="alert">{current.error}</p>}
        {current && (current.hits.length ? <ul className="tool-list">
          {current.hits.slice(0, limit).map(({ scanId, entry }) => {
            const scan = history.find(({ id }) => id === scanId);
            if (!scan) return null;
            const Icon = entry.directory ? Folder : File;
            return <li key={`${scanId}:${entry.id}`} className="tool-row">
              <button type="button" className="tool-row-object" onClick={(event) => onOpen(scan, entry, event.currentTarget)} title={entry.path}>
                <Icon size={16} aria-hidden="true" /><span><strong>{entry.name}</strong><code>{entry.path}</code></span>
              </button>
              <span className="tool-field" title={reportSource(scan)}><strong>{driveLabel(reportSource(scan))}</strong><small>{scanDate(scan.createdAt)}</small></span>
              <span className="queue-bytes">{size(entry.bytes)}</span>
              <button type="button" className="icon-button" aria-label={`Открыть в отчёте ${entry.name}`}
                onClick={(event) => onOpen(scan, entry, event.currentTarget)}><ArrowUpRight size={16} /></button>
            </li>;
          })}
        </ul> : current.done && !current.error && <p className="tool-empty quiet">Ничего не найдено</p>)}
        {current && current.hits.length > limit && <div className="table-footer">
          <span>Показаны первые {count(limit)} совпадений</span>
          {limit < maxVisible && <button type="button" className="text-button" onClick={() => setLimit(Math.min(limit + pageSize, maxVisible))}>Показать ещё</button>}
        </div>}
      </section>
    </main>
  );
}
