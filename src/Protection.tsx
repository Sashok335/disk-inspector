import { FolderPlus, ShieldCheck, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { api, desktop, pathKey, protectedBy } from "./data";

const demoKey = "disk-inspector.demo-protected";

export function useProtection() {
  const [folders, setFolders] = useState<string[]>([]);
  const [busy, setBusy] = useState(desktop);
  const [error, setError] = useState<string | null>(null);
  const request = useRef(desktop);

  useEffect(() => {
    if (!desktop) {
      try {
        const saved: unknown = JSON.parse(localStorage.getItem(demoKey) ?? "[]");
        if (Array.isArray(saved)) setFolders(saved.filter((item): item is string => typeof item === "string"));
      } catch { /* An empty demo list is usable without storage. */ }
      return;
    }
    let active = true;
    void api.protected().then((items) => { if (active) setFolders(items); })
      .catch((failure: unknown) => { if (active) setError(String(failure)); })
      .finally(() => { request.current = false; if (active) setBusy(false); });
    return () => { active = false; };
  }, []);

  async function change(path: string | null, enabled: boolean) {
    if (request.current) return false;
    request.current = true;
    setBusy(true);
    setError(null);
    try {
      const selected = path ?? (desktop ? await api.pickFolder("Защищённая папка") : "C:\\Development");
      if (typeof selected !== "string") return false;
      if (desktop) setFolders(await api.protect(selected, enabled));
      else {
        const next = enabled ? [...new Set([...folders, selected])] : folders.filter((item) => pathKey(item) !== pathKey(selected));
        setFolders(next);
        try { localStorage.setItem(demoKey, JSON.stringify(next)); } catch { /* Still usable for this session. */ }
      }
      return true;
    } catch (failure) { setError(String(failure)); return false; }
    finally { request.current = false; setBusy(false); }
  }

  return { folders, busy, error, change, matches: (path: string) => protectedBy(path, folders) };
}

export function ProtectionSettings({ protection, disabled }: { protection: ReturnType<typeof useProtection>; disabled: boolean }) {
  const { folders, busy, error } = protection;
  return <section className="panel protection-panel" aria-labelledby="protected-heading">
    <div className="panel-heading"><h2 id="protected-heading">Защищённые папки</h2>
      <button type="button" className="button secondary" disabled={busy || disabled}
        onClick={() => void protection.change(null, true)}><FolderPlus size={16} /> Добавить папку</button></div>
    <p className="protection-hint">Файлы внутри этих папок видны в отчётах. Очистка Disk Inspector пропускает их.</p>
    {desktop && <p className="protection-hint">У альфа-версии свой список защиты. Папки из стабильной версии сюда не переносятся.</p>}
    {error && <p className="tool-empty error-text" role="alert">{error}</p>}
    {!folders.length && <p className="tool-empty quiet">{busy ? "Загружаю папки…" : "Защищённых папок пока нет"}</p>}
    <ul className="tool-list">
      {folders.map((path) => <li className="tool-row" key={path}>
        <div className="tool-row-object"><ShieldCheck size={16} aria-hidden="true" /><span><code>{path}</code></span></div>
        <button type="button" className="icon-button" disabled={busy || disabled} title="Снять защиту" aria-label={`Снять защиту ${path}`}
          onClick={() => void protection.change(path, false)}><X size={16} /></button>
      </li>)}
    </ul>
  </section>;
}
