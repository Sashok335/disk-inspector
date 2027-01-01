import { Clock3, Files } from "lucide-react";
import { count, size, type Scan } from "./data";

const percentage = new Intl.NumberFormat("ru-RU", { maximumFractionDigits: 1 });

export function StorageOverview({ scan, total, free, elapsed }: {
  scan: Scan | null;
  total: number | null | undefined;
  free: number | null | undefined;
  elapsed: string;
}) {
  const capacity = total != null && free != null && total > 0 ? { total, free } : null;
  if (!scan && !capacity) return null;

  const used = capacity ? Math.max(0, capacity.total - capacity.free) : 0;
  const percent = capacity ? Math.min(100, used * 100 / capacity.total) : 0;
  const display = size(scan?.bytes ?? used);
  const split = display.lastIndexOf(" ");
  const estimate = scan?.estimatedFiles ? `Оценок: ${count(scan.estimatedFiles)}` : "Обход завершён";

  return (
    <section className="storage-overview" aria-label="Сводка по хранилищу">
      <div className="volume-summary">
        <div className="volume-summary-heading">
          <div>
            <p>{scan ? "Учтено в отчёте" : "Занято на диске"}</p>
            <strong className="volume-reading">{display.slice(0, split)} <span>{display.slice(split + 1)}</span></strong>
          </div>
          {capacity && <div className="volume-remaining">
            <span>Свободно</span><strong>{size(capacity.free)}</strong>
          </div>}
        </div>
        {capacity ? <>
          <div className="volume-track" role="meter" aria-label="Использование диска" aria-valuemin={0} aria-valuemax={100}
            aria-valuenow={percent} aria-valuetext={`Занято ${size(used)} из ${size(capacity.total)}`}>
            <span style={{ width: `${percent}%` }} />
          </div>
          <div className="volume-caption"><span>Занято {percentage.format(percent)}%</span><span>Ёмкость диска · {size(capacity.total)}</span></div>
        </> : <p className="volume-caption">В выбранной папке</p>}
      </div>
      {scan && <dl className="storage-facts">
        <div><Files size={17} aria-hidden="true" /><dt>Файлы</dt><dd>{count(scan.files)}</dd><small>{count(scan.folders)} папок</small></div>
        <div title={scan.timings
          ? `Обход и индекс: ${count(scan.timings.indexMs)} мс · Завершение записи: ${count(scan.timings.commitMs)} мс` : undefined}>
          <Clock3 size={17} aria-hidden="true" /><dt>Время сканирования</dt><dd>{elapsed}</dd>
          <small title={scan.estimatedFiles ? estimate : undefined}>{scan.skipped ? `Пропущено: ${count(scan.skipped)}`
            : scan.timings?.reusedFolders ? `Из отчёта: ${count(scan.timings.reusedFolders)} папок`
            : scan.timings?.usnAvailable === false ? "Полный обход · USN недоступен"
            : scan.timings?.pausedMs ? "Без учёта пауз"
            : scan.timings?.parallel && !scan.estimatedFiles ? "Два потока" : estimate}</small></div>
      </dl>}
    </section>
  );
}
