import { Activity, HardDrive, RefreshCw, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { DiskBenchmarkPanel } from "./DiskBenchmark";
import { api, count, desktop, driveLabel, size, type DiskHealth, type Drive } from "./data";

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

export function DiskHealthDialog({ volume, benchmarkBlocked, onClose }: {
  volume: Drive | null; benchmarkBlocked: boolean; onClose: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const pending = useRef(false);
  const [testing, setTesting] = useState(false);
  const [disks, setDisks] = useState<DiskHealth[] | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const letter = volume ? driveLabel(volume.path) : "";
  const matches = (disk: DiskHealth) => disk.volumes.includes(letter);
  const knownVolume = disks?.some(matches);
  const ordered = disks?.slice().sort((a, b) => Number(matches(b)) - Number(matches(a)));

  async function refresh() {
    if (pending.current) return;
    pending.current = true;
    setLoading(true);
    setError(null);
    try {
      setDisks(desktop ? await api.diskHealth() : demoDisks);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      pending.current = false;
      setLoading(false);
    }
  }

  useEffect(() => {
    const element = dialog.current;
    if (!element || !volume) return;
    if (!element.open) element.showModal();
    void refresh();
  }, [volume]);

  return <dialog ref={dialog} className="uninstall-dialog disk-health-dialog"
    aria-labelledby="disk-health-heading" onClose={onClose}
    onCancel={(event) => { if (testing) event.preventDefault(); }}>
    <header className="disk-health-header">
      <span className="disk-health-icon"><Activity size={21} aria-hidden="true" /></span>
      <div>
        <h2 id="disk-health-heading">Состояние накопителей</h2>
        <p>{desktop ? "Показатели, которые сообщает Windows" : "Демонстрационные показатели"}</p>
      </div>
      <button type="button" className="icon-button" aria-label="Закрыть состояние накопителей" autoFocus disabled={testing}
        onClick={() => dialog.current?.close()}><X size={18} aria-hidden="true" /></button>
    </header>
    {volume && <DiskBenchmarkPanel key={volume.path} drive={volume.path} blocked={benchmarkBlocked}
      onRunningChange={setTesting} />}
    {loading && <p className="health-message" role="status">Получаю сведения о накопителях…</p>}
    {error && <p className="health-message health-error" role="alert">
      {error}{disks?.length ? " Показаны предыдущие данные." : ""}
    </p>}
    {!loading && !error && disks?.length === 0 && <p className="health-message" role="status">Windows не вернула список накопителей.</p>}
    {!loading && !error && disks?.length && !knownVolume ? <p className="health-message">
      Windows не связала раздел {letter} с накопителем из списка.
    </p> : null}
    <div className="hardware-disks" aria-busy={loading}>
      {ordered?.map((disk) => {
        const bus = busNames[disk.bus] ?? disk.bus;
        const meta = [bus, disk.bytes ? size(disk.bytes) : null, disk.volumes.join(", ")].filter(Boolean).join(" · ");
        return <article key={disk.number} className={matches(disk) ? "hardware-disk current" : "hardware-disk"}>
          <div className="hardware-heading">
            <HardDrive size={19} aria-hidden="true" />
            <div><h3>{disk.model || `Диск ${disk.number}`}</h3>
              <span>{meta || `Диск ${disk.number}`}</span></div>
            <span className={`health-status ${disk.status}`}>{statuses[disk.status]}</span>
          </div>
          {disk.counterAccessDenied && <p className="hardware-access">
            Windows ограничила доступ к счётчикам этого накопителя.
          </p>}
          <dl className="hardware-readings">
            <Reading label="Температура" value={disk.temperature} unit=" °C" />
            <Reading label="Износ" value={disk.wear} unit="%" />
            <Reading label="Время работы" value={disk.powerOnHours} unit=" ч" />
            <Reading label="Неисправленные ошибки чтения" value={disk.readErrors} />
            <Reading label="Неисправленные ошибки записи" value={disk.writeErrors} />
          </dl>
        </article>;
      })}
    </div>
    <footer className="dialog-actions">
      <button type="button" className="button secondary" onClick={() => void refresh()} disabled={loading || testing}>
        <RefreshCw size={16} aria-hidden="true" /> Обновить
      </button>
    </footer>
  </dialog>;
}
