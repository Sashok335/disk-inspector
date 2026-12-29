import { ArrowDownToLine, ArrowUpFromLine, Clock3, FolderOpen, Gauge, Square } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { api, desktop, driveLabel, scanDate, size, type BenchmarkProgress, type BenchmarkRecord, type BenchmarkRun } from "./data";

const speed = new Intl.NumberFormat("ru-RU", { maximumFractionDigits: 1 });
const demoResult: BenchmarkRun = {
  bytes: 512 * 1024 ** 2, readMbPerSecond: 1838.4, writeMbPerSecond: 1264.7, historySaved: true,
};

function errorMessage(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}

export function DiskBenchmarkPanel({ drive, blocked, blockReason, onRunningChange }: {
  drive: string;
  blocked: boolean;
  blockReason?: string;
  onRunningChange: (running: boolean) => void;
}) {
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
    setProgress(null);
    setResult(null);
    setCancelled(false);
    setError(null);
    try {
      const measured = desktop ? await api.benchmark(drive, folder, (update) => {
        if (activeRequest.current === request) setProgress(update);
      }) : demoResult;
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

  return <section className="disk-benchmark" aria-labelledby="disk-benchmark-heading">
    <div className="benchmark-heading">
      <div>
        <h3 id="disk-benchmark-heading">Тест скорости {driveLabel(drive)}</h3>
        <p>Последовательное чтение и запись · 512 МиБ · временный файл</p>
      </div>
      {running ? <button type="button" className="button secondary" onClick={() => void stop()} disabled={!progress || stopping}>
        <Square size={15} aria-hidden="true" /> Остановить
      </button> : <button type="button" className="button primary" onClick={() => void start()} disabled={blocked || picking}>
        <Gauge size={17} aria-hidden="true" /> {result || history?.length ? "Повторить тест" : "Запустить тест"}
      </button>}
    </div>
    {desktop && !running && <div className="benchmark-folder">
      <button type="button" className="text-button" onClick={() => void pickFolder()} disabled={picking}>
        <FolderOpen size={15} aria-hidden="true" /> Выбрать папку теста
      </button>
      {folder && <><span title={folder}>{folder}</span>
        <button type="button" className="text-button" onClick={() => setFolder(null)} disabled={picking}>Сбросить</button></>}
    </div>}
    {blocked && !running && <p className="benchmark-status">{blockReason ?? "Дождись завершения сканирования или замера приложений."}</p>}
    {running && <div className="benchmark-progress">
      <span role="status">{status}</span>
      {progress?.phase && <><span aria-hidden="true">{percent}%</span><progress aria-label={phase} max={100} value={percent} /></>}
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
              <small>{size(entry.bytes)}</small></td>
            <td>{speed.format(entry.readMbPerSecond)} <small>МБ/с</small></td>
            <td>{speed.format(entry.writeMbPerSecond)} <small>МБ/с</small></td>
          </tr>)}
        </tbody>
      </table>}
    </div>
  </section>;
}
