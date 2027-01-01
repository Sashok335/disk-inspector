import { useState, useEffect, useMemo } from "react";
import { ArrowUpRight, ChartNoAxesCombined, ChevronRight, File, Folder, TrendingUp } from "lucide-react";
import { api, count, demoCompare, demoHistory, desktop, reportSource, scanDate, size, type Entry, type Progress, type Sample, type Scan } from "./data";
import { Treemap } from "./Treemap";
import { Sunburst } from "./Sunburst";

const DAY = 86_400_000;
const delta = (n: number) => (n > 0 ? "+" : n < 0 ? "−" : "") + size(Math.abs(n));
const date = new Intl.DateTimeFormat("ru-RU", { day: "numeric", month: "short", year: "numeric" });

export function LiveMap({ progress, radial, path }: { progress: Progress; radial: boolean; path: string }) {
  const items = progress.largest ?? [];
  if (!items.length) return null;
  const folder = { ...items[0], id: -1, name: path, bytes: progress.bytes };
  const handlers = { selected: undefined, onMenu: () => {}, onOpen: () => {}, empty: "Собираю данные…" };
  return <section className="panel map-panel live-map">
    <div className="panel-heading"><h2>Карта сканирования</h2><span className="quiet">Предварительно · {size(progress.bytes)}</span></div>
    <div inert>
      {radial ? <Sunburst {...handlers} folder={folder} branches={items.map(entry => ({ entry, children: [] }))} />
        : <Treemap {...handlers} items={items} totalBytes={progress.bytes}/>}
    </div>
    <p className="quiet">Крупнейшие объекты из уже проверенных. Открыть их можно после сканирования.</p>
  </section>;
}

export function demoTrend(): Sample[] {
  return [281, 282, 286, 286, 285, 291, 301, 302, 301, 299, 303, 305, 309, 310, 308, 308, 312.6, 319, 323, 321, 322, 322.1]
    .map((n, i) => ({ stamp: demoHistory[0].createdAt - (21-i)*DAY, used: n * 1024 ** 3, bytes: n * 1024 ** 3 }));
}

export function UsageChart({ reports, active, refresh }: { reports: Scan[]; active: Scan; refresh: number }) {
  const [chosen, setChosen] = useState(active.root);
  const [days, setDays] = useState(30);
  const [cursor, setCursor] = useState<number | null>(null);
  const [data, setData] = useState<{ root: string; samples: Sample[]; error?: string }>();
  const sources = [...new Map([...reports].reverse().map(r => [r.root, r])).values()].reverse();
  const report = sources.find(s => s.root === chosen) ?? sources[0];
  const root = report?.root;
  const id = report?.id;
  useEffect(() => {
    if (id == null) return;
    let valid = true;
    setCursor(null);
    void (desktop ? api.samples(id) : Promise.resolve(demoTrend())).then(samples => {
      if (valid) setData({ root, samples });
    }).catch(e => { if (valid) setData({ root, samples: [], error: String(e) }); });
    return () => { valid = false; };
  }, [root, id, refresh]);
  const source = data?.root === root ? data : undefined;
  const series = useMemo(() => {
    const cutoff = Date.now() - days * DAY;
    return source?.samples.filter(item => item.stamp >= cutoff) ?? [];
  }, [source, days]);
  if (!report) return null;
  const points = series.length <= 120 ? series :
    Array.from({length:120},(_,i)=>series[Math.round(i * (series.length - 1) / 119)]);
  const fullDisk = series.every(p=>p.used != null);
  const measure = (sample:Sample) => fullDisk ? sample.used! : sample.bytes;
  const values = points.map(measure);
  const index = Math.min(cursor ?? points.length - 1, points.length - 1);
  const first = points[0], last = points.at(-1);
  const change = values.at(-1)! - values[0];
  const low = Math.min(...values), high = Math.max(...values);
  const x = (i: number) => 8 + 884 * (points[i].stamp - first.stamp) / Math.max(1, last!.stamp - first.stamp);
  const y = (i: number) => low === high ? 68 : 126 - 112 * (values[i] - low) / (high - low);
  const path = values.map((_, i) => (i === 0 ? "M " : "L ") + x(i) + " " + y(i)).join(" ");
  return <section className="panel usage-chart" aria-label="История заполнения">
    <div className="review-bar">
      <h2><ChartNoAxesCombined size={18}/> Заполнение</h2>
      <select className="review-select" aria-label="Путь для графика" value={root} onChange={e => setChosen(e.target.value)}>
        {sources.map(s => <option value={s.root} key={s.root}>{reportSource(s)}</option>)}
      </select>
      <div className="periods">{[[7, "Неделя"], [30, "Месяц"], [365, "Год"]].map(([n, title]) =>
        <button key={title} aria-pressed={days === n} onClick={() => {setDays(Number(n)); setCursor(null);}}>{title}</button>)}</div>
    </div>
    {source?.error ? <p className="error-text">{source.error}</p> : !source ? <p>Загружаю замеры…</p> : !last ?
      <p className="quiet">За этот период замеров нет. С версии 1.5.0 они сохраняются при каждом завершённом сканировании.</p> :
      <>
        <div className="trend-caption">
          <div><small>{fullDisk ? "Занято на диске" : "Учтено в отчёте"} · {scanDate(points[index].stamp)}</small>
            <strong>{size(values[index])}</strong></div>
          {values.length > 1 && <div><small>За период между замерами</small><strong className={change > 0 ? "increase" : "decrease"}>{delta(change)}</strong></div>}
        </div>
        {values.length >= 4 ? <>
          <div className="trend-plot" onPointerLeave={() => setCursor(null)} onPointerMove={event => {
            const rect = event.currentTarget.getBoundingClientRect();
            const p = 900 * (event.clientX - rect.left) / rect.width;
            setCursor(values.reduce((best, _, i) => Math.abs(x(i)-p) < Math.abs(x(best)-p) ? i : best, 0));
          }}>
            <svg viewBox="0 0 900 142" preserveAspectRatio="none" aria-hidden="true">
              <defs><linearGradient id="trend-fill" x1="0" x2="0" y1="0" y2="1"><stop stopColor="var(--accent)" stopOpacity=".24"/><stop offset="1" stopColor="var(--accent)" stopOpacity=".015"/></linearGradient></defs>
              {[14,70,126].map(n => <path d={"M 0 " + n + " H 900"} stroke="var(--line)" strokeDasharray="4 5" key={n}/>)}
              <path d={path + " L 892 142 L 8 142 Z"} fill="url(#trend-fill)"/>
              <path d={path} fill="none" stroke="var(--accent)" strokeLinejoin="round" strokeWidth="2.5" vectorEffect="non-scaling-stroke"/>
              <path d={"M " + x(index) + " 0 V 142"} stroke="var(--accent)" opacity=".55"/>
              <circle cx={x(index)} cy={y(index)} r="5" stroke="var(--surface)" strokeWidth="2" fill="var(--accent)"/>
            </svg>
            <input aria-label="Выбрать замер на графике" type="range" min="0" max={points.length - 1} value={index}
              aria-valuetext={scanDate(points[index].stamp) + " · " + size(values[index])}
              onChange={event => setCursor(Number(event.target.value))}/>
          </div>
          <div className="review-bar quiet"><span>{date.format(first.stamp)}</span><span>{date.format(last.stamp)}</span></div>
        </> : <p className="quiet">Для линии на графике нужны четыре замера. Сейчас доступно {values.length}.</p>}
        <details><summary>Посмотреть замеры · {series.length}</summary>
          {series.map(p => <div key={p.stamp} className="review-bar"><span>{scanDate(p.stamp)}</span><strong>{size(measure(p))}</strong></div>)}
        </details>
      </>}
  </section>;
}

type Reason = { entry: Entry; delta: number };
export function Growth({ scan, before, identify, open, compare }: { scan: Scan; before: Scan; identify: (path: string) => string | undefined;
  open: (entry: Entry) => void; compare: () => void }) {
  const [rows, setRows] = useState<Reason[]>([]);
  const [expanded, setExpanded] = useState(false);
  const [error, setError] = useState("");
  const [loaded, setLoaded] = useState(false);
  useEffect(() => {
    if (!expanded || loaded) return;
    let valid = true;
    const changes = async (path: string | null) => {
      const result = desktop ? await api.compare(before.id, scan.id, path, 32) : demoCompare(path,32);
      return result.changes.flatMap(c => c.after ? [{ entry: c.after, delta: c.after.bytes - (c.before?.bytes ?? 0) }] : [])
        .filter(c => c.delta > 0);
    };
    void (async () => {
      const largest = (await changes(null)).slice(0,5);
      // Descend through a dominant branch without adding its parent twice.
      for (let i=0; i<largest.length && valid; i++) {
        for (let depth=0; depth<5 && largest[i].entry.directory && valid; depth++) {
          const next = await changes(largest[i].entry.path);
          if (!next.length || next[0].delta < largest[i].delta * .8 || next[0].delta > largest[i].delta) break;
          largest[i] = next[0];
        }
      }
      if (valid) {setRows(largest.sort((a,b) => b.delta - a.delta)); setLoaded(true);}
    })().catch(e => { if (valid) {setError(String(e)); setLoaded(true);} });
    return () => { valid=false; };
  }, [expanded,loaded,scan.id,before.id]);
  return <section className="panel growth">
    <div className="review-bar">
      <button className="text-button" aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>
        <TrendingUp size={17}/> Что выросло <ChevronRight size={14}/>
      </button>
      <span className="quiet">С {scanDate(before.createdAt)} · по отчёту <strong>{delta(scan.bytes-before.bytes)}</strong></span>
      <button className="text-button" onClick={compare}>Сравнить <ArrowUpRight size={14}/></button>
    </div>
    {expanded && (!loaded ? <p className="quiet">Сравниваю папки…</p> : error ? <p className="error-text">{error}</p> : !rows.length
      ? <p className="quiet">Среди крупнейших изменений роста нет.</p> : rows.map(({ entry, delta: amount }) =>
        <button className="growth-item" key={entry.id} onClick={() => open(entry)} title={entry.path}>
          {entry.directory ? <Folder size={15}/> : <File size={15}/>}<span>{identify(entry.path) ?? entry.name}<small>{entry.path}</small></span>
          <i><i style={{width: amount / rows[0].delta * 100 + "%"}}/></i><strong>{delta(amount)}</strong>
        </button>))}
    {expanded && (scan.skipped > 0 || before.skipped > 0) && <p className="quiet">В отчётах есть пропуски. Данные могут быть неполными.</p>}
  </section>;
}
