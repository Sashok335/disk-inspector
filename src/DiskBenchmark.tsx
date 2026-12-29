import { ArrowDownToLine, ArrowUpFromLine, FolderOpen, Gauge, Square } from "lucide-react";
import { useRef, useState } from "react";
import { api, desktop, driveLabel, size, type Benchmark, type BenchmarkProgress } from "./data";

const speed = new Intl.NumberFormat("ru-RU", { maximumFractionDigits: 1 });
const demoResult: Benchmark = { bytes: 512 * 1024 ** 2, readMbPerSecond: 1838.4, writeMbPerSecond: 1264.7 };

function errorMessage(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}

export function DiskBenchmarkPanel({ drive, blocked, onRunningChange }: {
  drive: string;
  blocked: boolean;
  onRunningChange: (running: boolean) => void;
}) {
  const activeRequest = useRef<symbol | null>(null);
  const [running, setRunning] = useState(false);
  const [stopping, setStopping] = useState(false);
  const [picking, setPicking] = useState(false);
  const [folder, setFolder] = useState<string | null>(null);
  const [progress, setProgress] = useState<BenchmarkProgress | null>(null);
  const [result, setResult] = useState<Benchmark | null>(null);
  const [cancelled, setCancelled] = useState(false);
  const [error, setError] = useState<string | null>(null);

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

  const percent = progress ? Math.min(100, Math.round(100 * progress.completedBytes / progress.totalBytes)) : 0;
  const phase = progress?.phase === "reading" ? "Чтение" : "Запись";
  const status = stopping ? "Останавливаю тест…" : progress ? phase : "Подготовка…";

  return <section className="disk-benchmark" aria-labelledby="disk-benchmark-heading">
    <div className="benchmark-heading">
      <div>
        <h3 id="disk-benchmark-heading">Тест скорости {driveLabel(drive)}</h3>
        <p>Последовательное чтение и запись · 512 МиБ · временный файл</p>
      </div>
      {running ? <button type="button" className="button secondary" onClick={() => void stop()} disabled={!progress || stopping}>
        <Square size={15} aria-hidden="true" /> Остановить
      </button> : <button type="button" className="button primary" onClick={() => void start()} disabled={blocked || picking}>
        <Gauge size={17} aria-hidden="true" /> {result ? "Повторить тест" : "Запустить тест"}
      </button>}
    </div>
    {desktop && !running && <div className="benchmark-folder">
      <button type="button" className="text-button" onClick={() => void pickFolder()} disabled={picking}>
        <FolderOpen size={15} aria-hidden="true" /> Выбрать папку теста
      </button>
      {folder && <><span title={folder}>{folder}</span>
        <button type="button" className="text-button" onClick={() => setFolder(null)} disabled={picking}>Сбросить</button></>}
    </div>}
    {blocked && !running && <p className="benchmark-status">Дождись завершения сканирования или замера приложений.</p>}
    {running && <div className="benchmark-progress">
      <span role="status">{status}</span>
      {progress && <><span aria-hidden="true">{percent}%</span><progress aria-label={phase} max={100} value={percent} /></>}
    </div>}
    {cancelled && <p className="benchmark-status" role="status">Тест остановлен.</p>}
    {error && <p className="benchmark-status health-error" role="alert">{error}</p>}
    {result && <div className="benchmark-result" role="status">
      <dl>
        <div><dt><ArrowDownToLine size={15} aria-hidden="true" /> Чтение</dt>
          <dd>{speed.format(result.readMbPerSecond)} <small>МБ/с</small></dd></div>
        <div><dt><ArrowUpFromLine size={15} aria-hidden="true" /> Запись</dt>
          <dd>{speed.format(result.writeMbPerSecond)} <small>МБ/с</small></dd></div>
      </dl>
      <p>Объём теста {size(result.bytes)}{desktop ? "" : " · пример результата"}</p>
    </div>}
  </section>;
}
