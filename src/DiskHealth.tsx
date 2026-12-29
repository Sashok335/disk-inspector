import { Activity, ChevronDown, HardDrive, RefreshCw, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { DiskBenchmarkPanel } from "./DiskBenchmark";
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
    { label: "Износ", value: disk.wear, unit: "%" },
    { label: "Время работы", value: disk.powerOnHours, unit: " ч" },
    { label: "Неисправленные ошибки чтения", value: disk.readErrors },
    { label: "Неисправленные ошибки записи", value: disk.writeErrors },
  ];
  const showReadings = disk && !disk.counterAccessDenied && readings?.some(({ value }) => value !== null);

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
    {drive && <DiskBenchmarkPanel key={drive.path} drive={drive.path} blocked={benchmarkBlocked || loading}
      onRunningChange={setTesting} blockReason={loading ? "Обновляю данные о накопителях." : undefined} />}
    {showReadings && <details className="disk-counters" key={`counters:${drive.path}`}>
      <summary>Показатели Windows <ChevronDown size={16} aria-hidden="true" /></summary>
      <dl className="hardware-readings">
        {readings?.map((reading) => reading.value !== null && <Reading key={reading.label} {...reading} />)}
      </dl>
    </details>}
  </dialog>;
}
