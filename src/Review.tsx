import { ArrowUpRight, Brush, Check, ChevronDown, Copy, Download, File, Folder, Image, ListPlus, ScanLine, ShieldCheck, Timer, X } from "lucide-react";
import { useState, useEffect, useRef, type ReactNode } from "react";
import { api, count, demoSearch, desktop, pathKey, reportSource, scanDate, size, type Duplicates, type Entry, type Review, type Scan, type Selection } from "./data";
import type { useCleanupQueue } from "./CleanupQueue";

type Queue = ReturnType<typeof useCleanupQueue>;
export type ReviewTarget = { report: Scan; scope: Entry | null; duplicates: boolean };
const demo = (id: number) => demoSearch("", 100).find(x => x.entry.id === id)!.entry;
const groups = [
  ["cache", "Кэш приложений", Brush, "Закрой программы и проверь, нет ли здесь нужных офлайн-файлов."],
  ["temporary", "Временные файлы", Timer, "В папках Temp и Tmp могут оставаться незавершённые загрузки."],
  ["installers", "Старые установщики", Download, "Эти установщики Windows последний раз менялись больше 30 дней назад."],
] as const;

function demoReview(): Review {
  const group = (id: number) => ({ count: 1, bytes: demo(id).bytes, files: [demo(id)] });
  return { cache: group(81), temporary: group(82), installers: group(83), leftovers: [],
    catalogIncomplete: false, datesMissing: false, system: demo(4).bytes };
}

function Preview({ scanId, entry, close }: { scanId: number; entry: Entry; close: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [src, setSrc] = useState("");
  const [error, setError] = useState("");
  useEffect(() => {
    dialog.current?.showModal();
    let active = true;
    void api.preview(scanId, entry.id).then(buffer => {
      if (!active) return;
      const bytes = new Uint8Array(buffer);
      let encoded = "";
      for (let i = 0; i < bytes.length; i += 8192) encoded += String.fromCharCode(...bytes.subarray(i, i + 8192));
      const format = bytes[0] === 255 ? "jpeg" : bytes[0] === 137 ? "png" : bytes[0] === 71 ? "gif" : "webp";
      setSrc("data:image/" + format + ";base64," + btoa(encoded));
    }).catch(e => { if (active) setError(String(e)); });
    return () => { active = false; };
  }, [entry.id, scanId]);
  return <dialog ref={dialog} onClose={close} className="uninstall-dialog copy-preview" aria-label="Предпросмотр изображения">
    <div className="review-bar"><strong>{entry.name}</strong><button className="icon-button" autoFocus aria-label="Закрыть" onClick={() => dialog.current?.close()}><X size={17}/></button></div>
    {error ? <p role="alert">{error}</p> : src ? <img alt={entry.name} src={src} onError={() => setError("Не удалось открыть изображение.")}/> : <p>Открываю…</p>}
  </dialog>;
}

export function ReviewPage({ reports, target, change, queue, blocked, running, setRunning, protectedBy, revision, notice, browse, open, moved }: {
  reports: Scan[]; target: ReviewTarget | null; change: (target: ReviewTarget) => void; queue: Queue;
  blocked: boolean; running: boolean; setRunning: (value: boolean) => void;
  protectedBy: (path: string) => string | undefined; revision: string; notice: ReactNode;
  browse: () => void; open: (report: Scan, entry: Entry, opener: HTMLElement) => void; moved: Set<string>;
}) {
  const report = reports.find(s => s.id === target?.report.id) ?? reports[0];
  const scoped = report?.id === target?.report.id;
  const scope = scoped ? target?.scope : null;
  const duplicates = scoped && !!target?.duplicates;
  const [data, setData] = useState<Review | null>(null);
  const [result, setResult] = useState<Duplicates | null>(null);
  const [checked, setChecked] = useState(0);
  const [minimum, setMinimum] = useState(1024 ** 2);
  const [error, setError] = useState("");
  const [preview, setPreview] = useState<Entry | null>(null);
  const [picked, setPicked] = useState(new Set<number>());
  const [keepers, setKeepers] = useState<Record<string, number>>({});
  const [stopped, setStopped] = useState(false);
  const [limit, setLimit] = useState(30);
  const [retry, setRetry] = useState(0);

  useEffect(() => {
    let active = true;
    setData(null);
    setError("");
    setPicked(new Set());
    setResult(null);
    setStopped(false);
    setKeepers({});
    setLimit(30);
    if (report && !duplicates) {
      void (desktop ? api.review(report.id) : Promise.resolve(demoReview())).then(r => {
        if (active) setData(r);
      }).catch(e => { if (active) setError(String(e)); });
    }
    return () => { active = false; };
  }, [report?.id, duplicates, scope?.id, retry, duplicates ? "" : revision]);

  if (!report) return <main className="main tools-main"><h1>Рекомендации</h1>
    <div className="panel tool-empty"><p>Сначала просканируй диск или папку.</p>
      <button className="button primary" onClick={browse}><ScanLine size={16}/>К сканированию</button></div></main>;

  const queued = new Set(queue.files.map(f => pathKey(f.entry.path)));
  const reserved = new Set(queue.files.flatMap(f => f.keeper ? [pathKey(f.keeper)] : []));
  const missing = (e: Entry) => moved.has(report.id + ":" + e.id);
  const unavailable = (e: Entry) => missing(e) ? "В Корзине" : queued.has(pathKey(e.path)) ? "В очереди"
    : protectedBy(e.path) ? "Защищён" : reserved.has(pathKey(e.path)) ? "Оставлен" : "";
  const matches = (result?.groups ?? []).map(({ files, hash }) => {
    const available = files.filter(e => !missing(e) && !queued.has(pathKey(e.path)));
    const keeper = available.find(e => e.id === keepers[hash]) ?? available.find(e => !!unavailable(e))
      ?? available.find(e => e.id === scope?.id) ?? available[0];
    const extras = keeper ? files.filter(e => e.id !== keeper.id && !unavailable(e)) : [];
    return { files, hash, keeper, extras };
  });
  const choices: Selection[] = duplicates ? matches.flatMap(({ hash, keeper, extras }) =>
    extras.map(entry => ({ entry, keep: keeper.id, hash }))) : data ? groups.flatMap(([key]) =>
      data[key].files.filter(e => !unavailable(e)).map(entry => ({ entry }))) : [];
  const selected = choices.filter(item => picked.has(item.entry.id));
  const total = (list: Selection[]) => list.reduce((sum, item) => sum + item.entry.bytes, 0);
  const eligible = matches.reduce((sum, g) => sum + g.extras.length, 0);
  const capacity = Math.max(0, 1000 - queue.files.length);

  function toggle(entries: Entry[], on: boolean) {
    const next = new Set(picked);
    entries.forEach(e => on ? next.add(e.id) : next.delete(e.id));
    setPicked(next);
  }
  async function find() {
    setRunning(true); setChecked(0); setError(""); setStopped(false); setResult(null);
    setPicked(new Set()); setKeepers({}); setLimit(30);
    try {
      const match = desktop ? await api.duplicates(report.id, scope?.id ?? null, scope && !scope.directory ? 1 : minimum, setChecked)
        : { groups: !scope || [33, 84].includes(scope.id) ? [{ hash: "demo", files: [demo(33), demo(84)] }] : [], checked: 5, skipped: 0, truncated: false };
      if (match) setResult(match); else setStopped(true);
    } catch (e) { setError(String(e)); }
    finally { setRunning(false); }
  }
  function fileRow(entry: Entry, hash?: string, keep?: Entry) {
    const retained = hash && entry.id === keep?.id;
    const state = unavailable(entry);
    const allowed = !state && !retained && (!hash || !!keep);
    return <div key={entry.id} className="review-file">
      <input type="checkbox" aria-label={"Выбрать " + entry.path} disabled={!allowed || queue.busy} checked={allowed && picked.has(entry.id)}
        onChange={e => toggle([entry], e.target.checked)} />
      <button className="tool-row-object" onClick={e => open(report, entry, e.currentTarget)} title="Открыть в отчёте">
        {entry.directory ? <Folder size={17}/> : <File size={17}/>}<span><strong>{entry.name}</strong><code>{entry.path}</code></span>
      </button>
      {hash && entry.logicalBytes <= 12 * 1024 ** 2 && /\.(jpe?g|png|gif|webp)$/i.test(entry.name) &&
        <button className="icon-button" title="Предпросмотр" aria-label={"Предпросмотр " + entry.name} onClick={() => setPreview(entry)}><Image size={16}/></button>}
      <span className="queue-bytes">{size(entry.bytes)}</span>
      {retained ? <span className="kept"><Check size={14}/>Останется</span> : state ? <small>{state}</small>
        : hash && <button className="text-button" onClick={() => {setKeepers({ ...keepers, [hash]: entry.id }); toggle([entry], false);}}>Оставить</button>}
    </div>;
  }
  return <main className="main tools-main review-main">
    <div className="page-heading app-page-heading"><div><h1 tabIndex={-1}>Рекомендации</h1><p>Проверь файлы перед добавлением в очередь</p></div>
      <select aria-label="Отчёт для анализа" className="review-select" disabled={running} value={report.id}
        onChange={e => change({ report: reports.find(r => r.id === Number(e.target.value))!, duplicates, scope: null })}>
        {reports.map(s => <option key={s.id} value={s.id}>{reportSource(s)} · {scanDate(s.createdAt)}</option>)}
      </select>
    </div>
    <div className="review-tabs">
      <button aria-pressed={!duplicates} disabled={running} onClick={() => change({ report, scope: null, duplicates: false })}><Brush size={16}/>Для проверки</button>
      <button aria-pressed={duplicates} disabled={running} onClick={() => !duplicates && change({ report, scope: null, duplicates: true })}><Copy size={16}/>Дубликаты</button>
    </div>
    {notice}
    {!!selected.length && <div className="panel review-bar selection-bar">
      <strong>Выбрано {count(selected.length)} · {size(total(selected))}</strong>
      <button className="text-button" onClick={() => setPicked(new Set())}>Сбросить</button>
      <button className="button primary" disabled={queue.busy || selected.length > capacity}
        onClick={() => void queue.stageMany(report.id, selected, reportSource(report))}>
        <ListPlus size={16}/>{selected.length > capacity ? "Доступно мест " + capacity : "В очередь очистки"}</button>
    </div>}
    {error && <div className="notice error" role="alert">{error}{!duplicates && <button className="text-button" onClick={() => setRetry(retry + 1)}>Повторить</button>}</div>}
    {!duplicates && !data && !error && <p role="status">Проверяю отчёт…</p>}
    {!duplicates && data && <>
      <section className="panel review-groups">
        <div className="review-summary"><div><span>На проверку по отчёту</span><strong>{size(groups.reduce((sum, [k]) => sum + data[k].bytes, 0))}</strong></div>
          <p>Раскрой категорию и отметь нужные файлы. Место освободится после очистки Корзины Windows.</p></div>
        {groups.map(([key, title, Icon, description]) => {
          const group = data[key];
          const available = group.files.filter(e => !unavailable(e));
          const all = available.length > 0 && available.every(e => picked.has(e.id));
          return <details key={key} className="review-group">
            <summary><Icon size={19}/><span><strong>{title}</strong><small>Файлов в отчёте · {count(group.count)}</small></span>
              <b>{size(group.bytes)}</b><ChevronDown size={16}/></summary>
            <div className="review-hint"><p>{group.files.length ? description : "В этой категории нет подходящих файлов."}</p>
              {group.count > group.files.length && <p>Показаны 1000 крупнейших файлов. Для остальных пересканируй отдельную папку.</p>}
              {group.files.length > 0 && <button className="text-button" disabled={!available.length || queue.busy}
                onClick={() => toggle(available, !all)}>{all ? "Снять выделение" : "Выбрать доступные"}</button>}
            </div>
            {group.files.map(entry => fileRow(entry))}
          </details>;
        })}
        <div className="review-foot"><ShieldCheck size={16}/>Системные файлы исключены · {size(data.system)}</div>
      </section>
      {data.datesMissing && <p className="quiet">У части установщиков нет даты. Повтори сканирование для проверки их возраста.</p>}
      <section className="panel review-profiles"><div className="panel-heading"><h2>Возможные остатки программ</h2></div>
        <p>{data.catalogIncomplete ? "Для проверки нужен полный список приложений Windows." : !data.leftovers.length
          ? "В этом отчёте нет известных папок без установленной программы."
          : "Эти программы не найдены в списке Windows. Проверь профили и сохранения вручную."}</p>
        {data.leftovers.map(([name, entry]) => <button key={entry.id} className="tool-row-object" onClick={e => open(report, entry, e.currentTarget)}>
          <Folder size={16}/><span><strong>{name}</strong><code>{entry.path}</code></span><b>{size(entry.bytes)}</b><ArrowUpRight size={16}/>
        </button>)}
      </section>
    </>}
    {duplicates && <>
      <section className="panel review-scan">
        <h2>{scope ? scope.directory ? "Поиск внутри папки" : "Копии файла в отчёте" : "Поиск одинаковых файлов"}</h2>
        {scope && <p className="review-scope">{scope.path}<button disabled={running} className="text-button" onClick={() => change({ report, duplicates, scope: null })}>Весь отчёт</button></p>}
        <p>Сначала сравним размеры, затем прочитаем содержимое совпавших файлов и сверим BLAKE3. Файлы, которые хранятся только в облаке, и системные папки пропускаются.</p>
        <div className="review-bar">
          {(!scope || scope.directory) && <select className="review-select" disabled={running} aria-label="Минимальный размер" value={minimum}
            onChange={e => { setMinimum(Number(e.target.value)); setResult(null); setPicked(new Set()); }}>
            <option value="1">Все непустые файлы</option>{[1, 10, 100, 1024].map(n => <option key={n} value={n * 1024 ** 2}>От {size(n * 1024 ** 2)}</option>)}
          </select>}
          {running ? <><span role="status">Обработано {count(checked)}</span>
            <button className="button secondary" onClick={() => void api.cancelDuplicates().catch(e => setError(String(e)))}><X size={16}/>Остановить</button></>
          : <button className="button primary" disabled={blocked || queue.busy} onClick={() => void find()}><Copy size={16}/>Найти дубликаты</button>}
        </div>
        {stopped && <p role="status">Поиск остановлен</p>}
        {result && <p role="status">Проверено {count(result.checked)} · Пропущено {count(result.skipped)}{result.truncated && " · Достигнут лимит в 2000 файлов. Уточни папку или размер."}</p>}
      </section>
      {result && (matches.length ? <>
        <div className="review-bar"><div><h2>Совпадения · {count(matches.length)}</h2><p className="quiet">Лишних копий {count(eligible)} · {size(total(choices))}</p></div>
          <button className="button secondary" disabled={!eligible || capacity === 0 || queue.busy} onClick={() => setPicked(new Set(choices.slice(0, capacity).map(item => item.entry.id)))}>
            {eligible > capacity ? "Выбрать первые " + capacity : "Выбрать лишние копии"}</button></div>
        <p className="quiet">В каждой группе оставляем одну копию. Чтобы сохранить другую, нажми «Оставить». Проверь, нужны ли копии разным программам.</p>
        {matches.slice(0, limit).map(({ hash, files, keeper }) => <section key={hash} className="panel review-copies">
          <div className="panel-heading"><h2>{size(files[0].logicalBytes)} · {count(files.length)} экз.</h2><small>Содержимое совпадает</small></div>
          {files.map(entry => fileRow(entry, hash, keeper))}
        </section>)}
        {limit < matches.length && <button className="button secondary" onClick={() => setLimit(limit + 30)}>Показать ещё</button>}
      </> : <div className="panel tool-empty">Одинаковых файлов среди проверенных нет</div>)}
    </>}
    {preview && <Preview scanId={report.id} entry={preview} close={() => setPreview(null)} />}
  </main>;
}
