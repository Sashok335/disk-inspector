import { useState } from "react";
import { ChevronRight, Info } from "lucide-react";
import { api, count, type Scan, type ScanIssue } from "./data";

const reasons: Record<string, [string, string]> = {
  excluded: ["Исключено в настройках", "Содержимое этих папок не входит в объём отчёта."],
  permission: ["Нет доступа", "Windows ограничила чтение для текущей учётной записи."],
  missing: ["Объект исчез", "Во время обхода файл или папка могли переместиться или измениться."],
  boundary: ["Ссылка или граница тома", "Сканер пропускает такие переходы, чтобы избежать циклов и повторного учёта."],
  special: ["Специальные объекты", "Для этих объектов файловой системы обычный размер файла неприменим."],
  io: ["Ошибка чтения", "Устройство или папка могли стать недоступны. Проверь подключение и повтори сканирование."],
};

export function ScanIssues({scan}: {scan: Scan}) {
  const [groups, setGroups] = useState<ScanIssue[]>();
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  async function load() {
    if (busy || groups) return;
    setBusy(true);
    setError("");
    try { setGroups(await api.issues(scan.id)); }
    catch (e) { setError(String(e)); }
    finally { setBusy(false); }
  }

  return <details className="panel scan-issues" onToggle={event=>{if(event.currentTarget.open) void load();}}>
    <summary><Info size={16}/> Что пропущено <span>{count(scan.skipped)}</span><ChevronRight size={16}/></summary>
    {busy && <p role="status">Загружаю причины…</p>}
    {error && <p role="alert">{error} <button type="button" className="text-button" onClick={()=>void load()}>Повторить</button></p>}
    {groups?.length === 0 && <p>Подробностей в этом отчёте нет. Повтори сканирование.</p>}
    {!!groups?.length && <p>Размеры отчёта могут быть неполными. Для каждой причины сохранено до 20 примеров. Если имя неизвестно, указан путь к папке.</p>}
    {groups?.map(group=>{
      const [label, hint] = reasons[group.reason] ?? reasons.io;
      return <details className="issue-group" key={group.reason}>
        <summary><ChevronRight size={15}/>{label}<span>{count(group.total)}</span></summary>
        <p>{hint}</p>
        <ul>{group.paths.map(path=><li key={path}><code>{path}</code></li>)}</ul>
      </details>;
    })}
  </details>;
}
