import { UsageChart } from "./Insights";
import { ArrowUpRight, ChevronRight, File, Folder, Info } from "lucide-react";
import { useEffect, useState } from "react";
import { api, demoCompare, desktop, reportSource, size, type Comparison, type Entry, type Scan } from "./data";

const pageSize = 120;
const reportDate = new Intl.DateTimeFormat("ru-RU", {
  day: "numeric", month: "short", year: "numeric", hour: "2-digit", minute: "2-digit", second: "2-digit",
}).format;

function deltaLabel(bytes: number) {
  return `${bytes > 0 ? "+" : bytes < 0 ? "−" : ""}${size(Math.abs(bytes))}`;
}

function deltaColor(bytes: number) {
  return bytes > 0 ? "delta increase" : bytes < 0 ? "delta decrease" : "delta";
}

export function ScanComparison({ history, activeScan, onOpen, identify, refresh }: {
  refresh: number;
  history: Scan[];
  activeScan: Scan;
  onOpen: (report: Scan, entry: Entry, opener: HTMLElement) => void;
  identify: (path: string) => string | undefined;
}) {
  const reports = history.filter((report) => history.some((earlier) => earlier.root === report.root && earlier.id < report.id));
  const [newerId, setNewerId] = useState(activeScan.id);
  const [olderId, setOlderId] = useState<number | null>(null);
  const [folder, setFolder] = useState<{ pair: string; trail: Entry[] } | null>(null);
  const [limit, setLimit] = useState(pageSize);
  const [loaded, setLoaded] = useState<{ key: string; report?: Comparison; error?: string } | null>(null);
  const newer = reports.find(({ id }) => id === newerId) ?? reports[0];
  const olderReports = history.filter((report) => newer && report.root === newer.root && report.id < newer.id);
  const older = olderReports.find(({ id }) => id === olderId) ?? olderReports[0];
  const oldId = older?.id;
  const newId = newer?.id;
  const pair = `${oldId}:${newId}`;
  const trail = folder?.pair === pair ? folder.trail : [];
  const parentPath = trail.at(-1)?.path ?? null;
  const key = JSON.stringify([oldId, newId, parentPath, limit]);

  useEffect(() => {
    if (oldId === undefined || newId === undefined) return;
    let active = true;
    if (desktop) {
      void api.compare(oldId, newId, parentPath, limit)
        .then((report) => { if (active) setLoaded({ key, report }); })
        .catch((error: unknown) => { if (active) setLoaded({ key, error: String(error) }); });
    } else {
      setLoaded({ key, report: demoCompare(parentPath, limit) });
    }
    return () => { active = false; };
  }, [key, newId, oldId, parentPath, limit]);

  const result = loaded?.key === key ? loaded : null;
  const delta = newer && older ? newer.bytes - older.bytes : 0;
  const partial = newer && older && (newer.skipped > 0 || older.skipped > 0 || newer.estimatedFiles > 0 || older.estimatedFiles > 0);

  function changeFolder(path: Entry[]) {
    setFolder({ pair, trail: path });
    setLimit(pageSize);
  }

  return (
    <main className="main tools-main">
      <div className="page-heading"><div><h1 tabIndex={-1}>Сравнение сканов</h1><p>Что изменилось на диске между двумя отчётами</p></div></div>
      <UsageChart key={activeScan.root} active={activeScan} reports={history} refresh={refresh}/>
      {!newer || !older ? (
        <div className="panel tool-empty"><p>Нужны два сканирования одного диска или папки.</p>
          <p>Оба отчёта должны быть доступны в истории.</p></div>
      ) : <>
        <div className="panel report-pair">
          <label><span>Было</span><select value={older.id} onChange={(event) => {
            setOlderId(Number(event.target.value)); changeFolder([]);
          }}>{olderReports.map((report) => <option key={report.id} value={report.id}>{reportDate(report.createdAt)}</option>)}</select></label>
          <label><span>Стало</span><select value={newer.id} onChange={(event) => {
            setNewerId(Number(event.target.value)); setOlderId(null); changeFolder([]);
          }}>{reports.map((report) => <option key={report.id} value={report.id}>{reportSource(report)} · {reportDate(report.createdAt)}</option>)}</select></label>
        </div>
        <div className="metrics comparison-metrics">
          <div className="metric"><div><span>Было учтено</span><strong>{size(older.bytes)}</strong></div></div>
          <div className="metric"><div><span>Стало учтено</span><strong>{size(newer.bytes)}</strong></div></div>
          <div className="metric"><div><span>Изменение всего отчёта</span><strong className={deltaColor(delta)}>{deltaLabel(delta)}</strong></div></div>
        </div>
        {older.freeBytes != null && newer.freeBytes != null && <div className="comparison-free">
          <span>Свободное место на диске</span>
          <span>{size(older.freeBytes)} → {size(newer.freeBytes)}</span>
          <strong className={deltaColor(older.freeBytes - newer.freeBytes)}>{deltaLabel(newer.freeBytes - older.freeBytes)}</strong>
        </div>}
        {partial && <div className="notice" role="note"><Info size={16} /><span>В отчётах есть пропуски или оценки. Часть различий может быть связана с доступом и способом подсчёта.</span></div>}
        <section className="panel comparison-list" aria-busy={!result} aria-label="Изменения по папкам и файлам">
          <div className="panel-heading"><h2>Изменения по размеру</h2></div>
          <nav className="breadcrumbs comparison-path" aria-label="Путь в сравнении">
            <button type="button" onClick={() => changeFolder([])} aria-current={trail.length === 0 ? "page" : undefined}>{reportSource(newer)}</button>
            {trail.map((folder, index) => <span key={folder.path}><ChevronRight size={14} />
              <button type="button" onClick={() => changeFolder(trail.slice(0, index + 1))}
                aria-current={index === trail.length - 1 ? "page" : undefined}>{folder.name}</button></span>)}
          </nav>
          {!result && <p className="tool-empty" role="status">Сравниваю папку…</p>}
          {result?.error && <p className="tool-empty error-text" role="alert">{result.error}</p>}
          {result?.report && <div className="table-scroll">
            <table className="comparison-table">
              <thead><tr><th>Название</th><th className="numeric">Было</th><th className="numeric">Стало</th>
                <th className="numeric">Разница</th><th className="open-column"><span className="sr-only">Отчёт</span></th></tr></thead>
              <tbody>
                {result.report.changes.map(({ before, after }) => {
                  const entry = after ?? before!;
                  const report = after ? newer : older;
                  const change = (after?.bytes ?? 0) - (before?.bytes ?? 0);
                  const owner = identify(entry.path);
                  const Icon = entry.directory ? Folder : File;
                  return <tr key={`${report.id}:${entry.id}`}>
                    <td><button className="item-name comparison-name" type="button" title={entry.path}
                      onClick={(event) => entry.directory ? changeFolder([...trail, entry]) : onOpen(report, entry, event.currentTarget)}>
                      <Icon size={16} aria-hidden="true" /><span><strong>{entry.name}</strong>
                        {(owner || !before || !after) && <small>{[owner, !before ? "Добавлено" : !after ? "Нет в новом отчёте" : null].filter(Boolean).join(" · ")}</small>}</span>
                    </button></td>
                    <td className="numeric">{before ? size(before.bytes) : "—"}</td>
                    <td className="numeric">{after ? size(after.bytes) : "—"}</td>
                    <td className={`numeric ${deltaColor(change)}`}>{deltaLabel(change)}</td>
                    <td className="open-column"><button className="icon-button" type="button"
                      aria-label={`Открыть в отчёте ${entry.name}`} title="Открыть в отчёте"
                      onClick={(event) => onOpen(report, entry, event.currentTarget)}>
                      <ArrowUpRight size={16} /></button></td>
                  </tr>;
                })}
                {result.report.changes.length === 0 && <tr><td className="empty-row" colSpan={5}>Изменений в этой папке нет</td></tr>}
              </tbody>
            </table>
          </div>}
          {result?.report?.hasMore && <div className="table-footer">
            <span>Показано {result.report.changes.length} крупнейших изменений</span>
            {limit < 600 && <button className="text-button" type="button" onClick={() => setLimit(Math.min(limit + pageSize, 600))}>Показать ещё</button>}
          </div>}
        </section>
      </>}
    </main>
  );
}
