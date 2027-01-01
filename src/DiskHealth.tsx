import { Activity, HardDrive, RefreshCw, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { DiskBenchmarkPanel, Trace } from "./DiskBenchmark";
import { api, count, desktop, driveLabel, pathKey, size, type DiskHealth, type Drive } from "./data";

const statuses: Record<DiskHealth["status"], string> = {
  healthy: "В норме", warning: "Предупреждение", unhealthy: "Есть проблема", unknown: "Неизвестно",
};
const busNames: Record<string, string> = {
  0: "", 1: "SCSI", 2: "ATAPI", 3: "ATA", 4: "IEEE 1394", 5: "SSA", 6: "Fibre Channel",
  7: "USB", 8: "RAID", 9: "iSCSI", 10: "SAS", 11: "SATA", 12: "SD", 13: "MMC",
  14: "Виртуальный диск", 15: "Виртуальный диск", 16: "Storage Spaces", 17: "NVMe",
  18: "SCM", 19: "UFS", "File Backed Virtual": "Виртуальный диск", Virtual: "Виртуальный диск",
  Unknown: "",
};
const demoDisks: DiskHealth[] = [{
  number: 0, model: "NVMe SSD", bus: "NVMe", bytes: 512 * 1024 ** 3, volumes: ["C:"],
  history:[32,35,38,33,34,41,43,38,39,36].map((temperature,i)=>({
    stamp:Date.now()-(9-i)*3600000,temperature,wear:3,status:"healthy"
  })),
  correctedReads:0,correctedWrites:0,maxTemperature:49,cycles:340,
  status: "healthy", counterAccessDenied: false, temperature: 36, wear: 3, powerOnHours: 2408, readErrors: 0, writeErrors: 0,
}];

function Reading({ label, value, unit = "" }: { label: string; value: number | null; unit?: string }) {
  return <div><dt>{label}</dt><dd className={value === null ? "missing" : undefined}>
    {value === null ? "Нет данных" : `${count(value)}${unit}`}
  </dd></div>;
}

function isVolume({ path }: Drive) {
  return /^[A-Z]:[\\/]*$/i.test(path);
}

export function DiskHealthDialog({ volume, drives, benchmarkBlocked, onRefreshDrives, onClose }: {
  volume: Drive; drives: Drive[]; benchmarkBlocked: boolean; onRefreshDrives: () => Promise<Drive[]>; onClose: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const pending = useRef(false);
  const [selected, setSelected] = useState(pathKey(volume.path));
  const [page,setPage]=useState<"speed"|"smart"|"history">("speed");
  const [testing, setTesting] = useState(false);
  const [disks, setDisks] = useState<DiskHealth[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const choices = drives.filter(isVolume);
  const drive = choices.find(({ path }) => pathKey(path) === selected) ?? choices[0];
  const selectedKey = drive ? pathKey(drive.path) : null;
  const letter = drive ? driveLabel(drive.path) : "";
  const disk = disks.find(({ volumes }) => volumes.includes(letter));
  const bus = disk ? busNames[disk.bus] ?? disk.bus : "";
  const related = disk && disk.volumes.length > 1 ? `Разделы ${disk.volumes.join(", ")}` : null;
  const capacity = disk?.bytes != null ? size(disk.bytes)
    : drive?.total != null ? `Раздел ${size(drive.total)}` : null;
  const meta = [bus, capacity, related].filter(Boolean).join(" · ");
  const readings = disk && [
    { label: "Температура", value: disk.temperature, unit: " °C" },
    { label: "Максимальная температура", value:disk.maxTemperature??null, unit:" °C" },
    { label: "Износ", value: disk.wear, unit: "%" },
    { label: "Время работы", value: disk.powerOnHours, unit: " ч" },
    { label: "Циклы запуска и остановки", value: disk.cycles??null },
    { label: "Исправленные ошибки чтения", value:disk.correctedReads??null },
    { label: "Исправленные ошибки записи", value:disk.correctedWrites??null },
    { label: "Макс. задержка чтения", value:disk.maxReadLatency??null,unit:" мс" },
    { label: "Макс. задержка записи", value:disk.maxWriteLatency??null,unit:" мс" },
    { label: "Неисправленные ошибки чтения", value: disk.readErrors },
    { label: "Неисправленные ошибки записи", value: disk.writeErrors },
  ];
  const showReadings = readings?.some(({ value }) => value != null);
  const history=disk?.history??[];
  const temperatures=history.flatMap(p=>p.temperature==null?[]:[p.temperature]);
  const wear=disk?.wear;

  async function refresh(refreshVolumes = false) {
    if (pending.current) return;
    pending.current = true;
    setLoading(true);
    setError(null);
    try {
      const [health, volumes] = await Promise.allSettled([
        desktop ? api.diskHealth() : Promise.resolve(demoDisks),
        refreshVolumes ? onRefreshDrives() : Promise.resolve(drives),
      ]);
      if (health.status === "fulfilled") setDisks(health.value);
      else setDisks([]);
      if (volumes.status === "fulfilled") {
        const available = volumes.value.filter(isVolume);
        setSelected((previous) => available.some(({ path }) => pathKey(path) === previous)
          ? previous : available[0] ? pathKey(available[0].path) : previous);
      }
      const problems = [
        health.status === "rejected" && `Не удалось обновить состояние накопителей. ${String(health.reason)}`,
        volumes.status === "rejected" && `Не удалось обновить список дисков. ${String(volumes.reason)}`,
      ].filter(Boolean);
      setError(problems.join(" · ") || null);
    } finally {
      pending.current = false;
      setLoading(false);
    }
  }

  useEffect(() => {
    const element = dialog.current;
    if (element && !element.open) element.showModal();
    void refresh();
  }, []);

  return <dialog ref={dialog} className="uninstall-dialog disk-health-dialog"
    aria-labelledby="disk-health-heading" onClose={onClose}
    onCancel={(event) => { if (testing) event.preventDefault(); }}>
    <header className="disk-health-header">
      <span className="disk-health-icon"><Activity size={21} aria-hidden="true" /></span>
      <div>
        <h2 id="disk-health-heading">Состояние накопителя</h2>
        {!desktop && <p>Демонстрационные данные</p>}
      </div>
      <button type="button" className="icon-button" aria-label="Закрыть состояние накопителя" autoFocus disabled={testing}
        onClick={() => dialog.current?.close()}><X size={18} aria-hidden="true" /></button>
    </header>
    <div className="disk-health-selector" role="group" aria-label="Выбрать диск">
      {choices.map((choice) => <button key={choice.path} type="button" disabled={testing || loading}
        aria-label={`Выбрать диск ${driveLabel(choice.path)}`} aria-pressed={pathKey(choice.path) === selectedKey}
        onClick={() => setSelected(pathKey(choice.path))}>
        <HardDrive size={15} aria-hidden="true" />{driveLabel(choice.path)}
      </button>)}
    </div>
    <div className="selected-disk" aria-busy={loading}>
      <div>
        <h3>{disk?.model || drive?.label || "Нет доступных дисков"}</h3>
        {meta && <p>{meta}</p>}
      </div>
      {disk && disk.status !== "unknown" && <span className={`health-status ${disk.status}`} title="Статус Windows">
        {statuses[disk.status]}
      </span>}
      {desktop && <button type="button" className="icon-button" disabled={loading || testing}
        aria-label="Обновить состояние накопителя" title="Обновить состояние накопителя"
        onClick={() => void refresh(true)}><RefreshCw size={16} aria-hidden="true" /></button>}
    </div>
    {error && <p className="health-message" role="status">{error}</p>}
    <div className="segmented health-tabs" aria-label="Диагностика">
      {(["speed","smart","history"] as const).map((id,i)=><button key={id} disabled={testing}
        onClick={()=>setPage(id)} aria-pressed={page===id}>{["Тест скорости","SMART","История состояния"][i]}</button>)}
    </div>
    <div hidden={page!=="speed"}>
      {drive && <DiskBenchmarkPanel key={drive.path} drive={drive.path} drives={choices.map(d=>d.path)}
        blocked={benchmarkBlocked || loading} onRunningChange={setTesting}
        blockReason={loading ? "Обновляю данные о накопителях." : undefined} />}
    </div>
    {page==="smart" && <section className="sensor-panel">
      {wear!=null && <div className="wear-meter"><b>Износ по данным накопителя</b><strong>{wear}%</strong>
        <progress value={wear} max={100} aria-label="Износ"/>
      </div>}
      {showReadings ? <dl className="hardware-readings">
        {readings?.map(reading=>reading.value!=null && <Reading key={reading.label} {...reading}/>)}
      </dl> : <p>{loading?"Запрашиваю показатели…":"Windows не передала показатели SMART для этого накопителя."}</p>}
      <p>Показаны только доступные счётчики Windows. Процент износа не определяет дату отказа диска.</p>
    </section>}
    {page==="history" && <section className="sensor-panel">
      <p>{disk?.historyError?"Не удалось привязать запись к накопителю или сохранить историю.":"До 120 последних показаний. Замер выполняется при открытии и обновлении окна."}</p>
      {temperatures.length>1 && <div className="temperature-line">
        <b>Температура · {Math.min(...temperatures)}…{Math.max(...temperatures)} °C</b>
        <Trace values={temperatures.map(n=>n-Math.min(...temperatures)+2)}/>
      </div>}
      {!!history.length && <div className="sensor-history"><table>
        <thead><tr><th>Дата и время</th><th>Температура</th><th>Износ</th><th>Статус</th></tr></thead>
        <tbody>{[...history].reverse().map(point=><tr key={point.stamp}>
          <td>{new Date(point.stamp).toLocaleString("ru-RU")}</td>
          <td>{point.temperature==null?"—":point.temperature+" °C"}</td>
          <td>{point.wear==null?"—":point.wear+"%"}</td>
          <td>{statuses[point.status]}</td>
        </tr>)}</tbody>
      </table></div>}
    </section>}
  </dialog>;
}
