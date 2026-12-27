import { ArrowUpRight, File, Folder, ScanLine, Search } from "lucide-react";
import { useEffect, useState } from "react";
import { api, count, demoSearch, desktop, driveLabel, reportSource, scanDate, size, type Entry, type Scan, type SearchHit } from "./data";

const pageSize = 100;

export function GlobalSearch({ history, loadingReports, onOpen, onBrowse }: {
  history: Scan[];
  loadingReports: boolean;
  onOpen: (scan: Scan, entry: Entry, opener: HTMLElement) => void;
  onBrowse: () => void;
}) {
  const [query, setQuery] = useState("");
  const [limit, setLimit] = useState(pageSize);
  const [result, setResult] = useState<{ key: string; hits: SearchHit[]; error?: string } | null>(null);
  const search = query.trim();
  const key = JSON.stringify([search, limit, history.map(({ id }) => id)]);
  const current = result?.key === key ? result : null;
  const canSearch = history.length > 0 && [...search].length >= 2;

  useEffect(() => {
    if (!canSearch) return;
    let active = true;
    const timer = window.setTimeout(() => {
      const request = desktop ? api.search(search, limit) : Promise.resolve(demoSearch(search, limit));
      void request.then((hits) => { if (active) setResult({ key, hits }); })
        .catch((error: unknown) => { if (active) setResult({ key, hits: [], error: String(error) }); });
    }, 220);
    return () => { active = false; window.clearTimeout(timer); };
  }, [canSearch, key, search, limit]);

  return (
    <main className="main tools-main">
      <div className="page-heading"><div><h1 tabIndex={-1}>Поиск по дискам</h1><p>Файлы и папки из последних отчётов</p></div></div>
      <section className="panel" aria-busy={loadingReports || canSearch && !current}>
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
        {canSearch && !current && <p className="tool-empty quiet" role="status">Ищу по отчётам…</p>}
        {current?.error && <p className="tool-empty error-text" role="alert">{current.error}</p>}
        {current && !current.error && (current.hits.length ? <ul className="tool-list">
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
        </ul> : <p className="tool-empty quiet">Ничего не найдено</p>)}
        {current && current.hits.length > limit && <div className="table-footer">
          <span>Показаны крупнейшие совпадения</span>
          {limit < 300 && <button type="button" className="text-button" onClick={() => setLimit(Math.min(limit + pageSize, 300))}>Показать ещё</button>}
        </div>}
      </section>
    </main>
  );
}
