import { ArrowDownToLine, ArrowUpFromLine, Clock3, FolderOpen, Gauge, Square } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { api, desktop, driveLabel, scanDate, size, type BenchmarkProgress, type BenchmarkRecord, type BenchmarkRun } from "./data";

const speed = new Intl.NumberFormat("ru-RU", { maximumFractionDigits: 1 });
const demoResult: BenchmarkRun = {
  random:false,passes:1,bytes: 512 * 1024 ** 2, readMbPerSecond: 1838.4, writeMbPerSecond: 1264.7, historySaved: true,
};

function errorMessage(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}

export function DiskBenchmarkPanel({ drive, drives, blocked, blockReason, onRunningChange }: {
  drive: string;
  drives:string[];
  blocked: boolean;
  blockReason?: string;
  onRunningChange: (running: boolean) => void;
}) {
  const [random,setRandom]=useState(false);
  const [passes,setPasses]=useState(1);
  const [sizeMib,setSize]=useState(512);
  const [samples,setSamples]=useState<BenchmarkProgress[]>([]);
  const [peer,setPeer]=useState("");
  const [records,setRecords]=useState<BenchmarkRecord[]>([]);
  const [peerError,setPeerError]=useState("");
  const activeRequest = useRef<symbol | null>(null);
  const [running, setRunning] = useState(false);
  const [stopping, setStopping] = useState(false);
  const [picking, setPicking] = useState(false);
  const [folder, setFolder] = useState<string | null>(null);
  const [progress, setProgress] = useState<BenchmarkProgress | null>(null);
  const [result, setResult] = useState<BenchmarkRun | null>(null);
  const [history, setHistory] = useState<BenchmarkRecord[] | null>(desktop ? null : []);
  const [historyError, setHistoryError] = useState(false);
  const [historyRevision, setHistoryRevision] = useState(0);
  const [cancelled, setCancelled] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!desktop) return;
    let active = true;
    setHistoryError(false);
    void api.benchmarkHistory(drive).then((entries) => {
      if (active) setHistory(entries);
    }).catch(() => {
      if (active) setHistoryError(true);
    });
    return () => { active = false; };
  }, [drive, historyRevision]);

  useEffect(()=>{
    let active=true;
    setRecords([]);setPeerError("");
    if(peer) void api.benchmarkHistory(peer).then(rows=>{if(active)setRecords(rows);})
      .catch(()=>{if(active)setPeerError("Не удалось прочитать замеры второго диска.");});
    return ()=>{active=false;};
  },[peer,historyRevision]);

  async function pickFolder() {
    setPicking(true);
    setError(null);
    try {
      const picked = await api.pickFolder(`Папка для теста скорости на ${driveLabel(drive)}`);
      if (typeof picked === "string") setFolder(picked);
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setPicking(false);
    }
  }

  async function start() {
    if (activeRequest.current || blocked || picking) return;
    const request = Symbol();
    activeRequest.current = request;
    setRunning(true);
    onRunningChange(true);
    setProgress(null);setSamples([]);
    setResult(null);
    setCancelled(false);
    setError(null);
    try {
      const measured = desktop ? await api.benchmark(drive, folder, {random,passes,sizeMib}, (update) => {
        if (activeRequest.current !== request) return;
        setProgress(update);
        if(update.phase) setSamples(previous=>[...previous.slice(-239),update]);
      }) : {...demoResult,random,passes,bytes:sizeMib*1024**2,...(random?{readMbPerSecond:66.8,writeMbPerSecond:48.2}:{})};
      setResult(measured);
      setCancelled(measured === null);
      if (measured && desktop && measured.historySaved) setHistoryRevision((value) => value + 1);
      if (measured && !desktop) {
        const measuredAt = Date.now();
        setHistory((previous) => [{ ...measured, measuredAt, id: (previous?.[0]?.id ?? 0) + 1 },
          ...(previous ?? [])].slice(0, 3));
      }
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      activeRequest.current = null;
      setRunning(false);
      setStopping(false);
      onRunningChange(false);
    }
  }

  async function stop() {
    if (stopping || !progress) return;
    setStopping(true);
    setError(null);
    try {
      await api.cancelBenchmark();
    } catch (reason) {
      setStopping(false);
      setError(errorMessage(reason));
    }
  }

  const percent = progress?.totalBytes ? Math.min(100, Math.round(100 * progress.completedBytes / progress.totalBytes)) : 0;
  const phase = progress?.phase === "reading" ? "Чтение" : "Запись";
  const status = stopping ? "Останавливаю тест…" : progress?.phase ? phase : "Подготовка…";

  const match=(row:BenchmarkRecord)=>row.bytes===sizeMib*1024**2 && row.passes===passes && row.random===random;
  const local=history?.find(match);
  const remote=records.find(match);
  const mode=random?"4 КиБ · случайный":"4 МиБ · последовательный";
  return <section className="disk-benchmark" aria-labelledby="disk-benchmark-heading">
    <div className="benchmark-heading">
      <div>
        <h3 id="disk-benchmark-heading">Тест скорости {driveLabel(drive)}</h3>
        <p>Запись во временный файл · {size(sizeMib*1024**2*(passes+Number(random)))}{random && " с подготовкой"}</p>
      </div>
      {running ? <button type="button" className="button secondary" onClick={() => void stop()} disabled={!progress || stopping}>
        <Square size={15} aria-hidden="true" /> Остановить
      </button> : <button type="button" className="button primary" onClick={() => void start()} disabled={blocked || picking}>
        <Gauge size={17} aria-hidden="true" /> {result || history?.length ? "Повторить тест" : "Запустить тест"}
      </button>}
    </div>
    <fieldset className="test-options" disabled={running || picking}>
      <label>Доступ<select value={random?"rnd":"seq"} onChange={e=>{
        const next=e.target.value==="rnd"; setRandom(next); setSize(next?64:512);setResult(null);setSamples([]);
      }}><option value="seq">Последовательный · 4 МиБ</option><option value="rnd">Случайный · 4 КиБ</option></select></label>
      <label>Размер файла<select value={sizeMib} onChange={e=>{setSize(+e.target.value);setResult(null);setSamples([]);}}>
        {(random?[16,64,256]:[64,256,512,1024]).map(mib=><option key={mib} value={mib}>{mib} МиБ</option>)}</select></label>
      <label>Проходы<select value={passes} onChange={e=>{setPasses(+e.target.value);setResult(null);setSamples([]);}}>
        {[1,3,5].map(n=><option key={n}>{n}</option>)}</select></label>
    </fieldset>
    {desktop && !running && <div className="benchmark-folder">
      <button type="button" className="text-button" onClick={() => void pickFolder()} disabled={picking}>
        <FolderOpen size={15} aria-hidden="true" /> Выбрать папку теста
      </button>
      {folder && <><span title={folder}>{folder}</span>
        <button type="button" className="text-button" onClick={() => setFolder(null)} disabled={picking}>Сбросить</button></>}
    </div>}
    {blocked && !running && <p className="benchmark-status">{blockReason ?? "Дождись завершения сканирования или замера приложений."}</p>}
    {running && <div className="benchmark-progress">
      <span role="status">{status} {progress?.phase && " · "+progress.pass+" из "+passes}</span>
      {progress?.phase && <><span aria-hidden="true">{percent}%</span><progress aria-label={phase} max={100} value={percent} /></>}
    </div>}
    {(running || (result && !cancelled)) && <div className="test-graphs">
      {(["reading","writing"] as const).map(phase=>{
        const series=samples.filter(p=>p.phase===phase).map(p=>p.speed);
        const value=result ? phase==="reading"?result.readMbPerSecond:result.writeMbPerSecond : series.at(-1);
        return <div key={phase} data-phase={phase}><span>{phase==="reading"?"Чтение":"Запись"}</span>
          <strong>{value!=null?speed.format(value):"—"} <small>МБ/с</small></strong>
          {series.length>0 && <Trace values={series}/>}
          {random && value!=null && <small>{speed.format(value*1e6/4096)} IOPS</small>}
        </div>;
      })}
    </div>}
    {cancelled && <p className="benchmark-status" role="status">Тест остановлен.</p>}
    {error && <p className="benchmark-status health-error" role="alert">{error}</p>}
    {result?.historySaved && !historyError && <p className="sr-only" role="status">
      Замер сохранён. Чтение {speed.format(result.readMbPerSecond)} МБ/с, запись {speed.format(result.writeMbPerSecond)} МБ/с.
    </p>}
    {result && (!result.historySaved || historyError) && <p className="benchmark-status" role="status">
      Чтение {speed.format(result.readMbPerSecond)} МБ/с · Запись {speed.format(result.writeMbPerSecond)} МБ/с.
      {!result.historySaved && " Сохранить замер не удалось."}
    </p>}
    <div className="benchmark-history" aria-labelledby="benchmark-history-heading">
      <h4 id="benchmark-history-heading"><Clock3 size={15} aria-hidden="true" /> Последние 3 замера</h4>
      {historyError && <p className="benchmark-status" role="status">Не удалось загрузить историю.
        <button type="button" className="text-button" onClick={() => setHistoryRevision((value) => value + 1)}>Повторить</button>
      </p>}
      {!historyError && history === null && <p className="benchmark-status" role="status">Загружаю замеры…</p>}
      {!historyError && history?.length === 0 && <p className="benchmark-status">Здесь появятся результаты этого раздела.</p>}
      {!!history?.length && <table>
        <thead><tr>
          <th scope="col">Дата и объём</th>
          <th scope="col"><ArrowDownToLine size={14} aria-hidden="true" /> Чтение</th>
          <th scope="col"><ArrowUpFromLine size={14} aria-hidden="true" /> Запись</th>
        </tr></thead>
        <tbody>
          {history.map((entry) => <tr key={entry.id}>
            <td><time dateTime={new Date(entry.measuredAt).toISOString()}>{scanDate(entry.measuredAt)}</time>
              <small>{entry.random?"RND 4К":"SEQ 4М"} · {size(entry.bytes)} × {entry.passes}</small></td>
            <td>{speed.format(entry.readMbPerSecond)} <small>МБ/с</small></td>
            <td>{speed.format(entry.writeMbPerSecond)} <small>МБ/с</small></td>
          </tr>)}
        </tbody>
      </table>}
    </div>
    {desktop && drives.length>1 && <div className="compare-speed">
      <label>Сравнить с диском <select disabled={running} value={peer} onChange={e=>setPeer(e.target.value)}>
        <option value="">Выбери диск</option>
        {drives.filter(d=>d!==drive).map(d=><option key={d} value={d}>{driveLabel(d)}</option>)}
      </select></label>
      {peer && <p>{mode} · {sizeMib} МиБ × {passes}</p>}
      {peer && local && remote ? <>{(["readMbPerSecond","writeMbPerSecond"] as const).map(key=><div key={key}>
        <h4>{key==="readMbPerSecond"?"Чтение":"Запись"} · МБ/с</h4>
        {[local,remote].map((r,i)=><div className="compare-drive" key={i} title={scanDate(r.measuredAt)}>
          {driveLabel(i?peer:drive)}<i style={{width:r[key]/Math.max(local[key],remote[key],0.001)*100+"%"}}/><b>{speed.format(r[key])}</b>
        </div>)}
      </div>)}</> : peer && <p role="status">{peerError || "Среди последних трёх замеров нет пары. Проведи тест с одинаковыми настройками на обоих дисках."}</p>}
    </div>}
  </section>;
}

export function Trace({values}:{values:number[]}){
  const max=Math.max(...values,1);
  const path=values.map((n,i)=>(i?"L":"M")+(i*300/Math.max(values.length-1,1))+","+(46-n/max*42)).join(" ");
  const line=values.length===1?path+" H300":path;
  return <svg viewBox="0 0 300 48" preserveAspectRatio="none" aria-hidden="true">
    <path d={line+" V48 H0 Z"} fill="currentColor" opacity=".12"/>
    <path d={line} fill="none" stroke="currentColor" strokeWidth="2" vectorEffect="non-scaling-stroke"/>
  </svg>;
}
