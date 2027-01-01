import { invoke } from "@tauri-apps/api/core";
import { LockKeyhole, Trash2, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { Entry } from "./data";

type Locker = { key: string; pid: number; name: string; canStop: boolean };
type Prepared = { token: string; path: string; lockers?: Locker[] };
type Outcome = { status: "recycled" } | { status: "locked"; lockers: Locker[] };

export function FileCleanup({ entry, scanId, owner, queueToken, onDismiss, onRecycled }: {
  entry: Entry;
  scanId: number;
  owner?: string;
  queueToken?: string;
  onDismiss: () => void;
  onRecycled: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const running = useRef(false);
  const [prepared, setPrepared] = useState<Prepared | null>(null);
  const [lockers, setLockers] = useState<Locker[] | null>(null);
  const [chosen, setChosen] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    const element = dialog.current;
    element?.showModal();
    const inspection = queueToken ? invoke<Prepared>("inspect_cleanup_item", { token: queueToken })
      : invoke<Prepared>("prepare_file_cleanup", { scanId, entryId: entry.id });
    void inspection.then((result) => {
      if (!active) return;
      setPrepared(result);
      setLockers(result.lockers ?? null);
    })
      .catch((failure: unknown) => { if (active) setError(String(failure)); });
    return () => {
      active = false;
      if (element?.open) element.close();
    };
  }, [entry.id, scanId, queueToken]);

  async function recycle(locker: string | null) {
    if (!prepared || running.current) return;
    running.current = true;
    setBusy(true);
    setError(null);
    try {
      const result = await invoke<Outcome>("recycle_report_file", { token: prepared.token, locker });
      if (result.status === "recycled") {
        onRecycled();
      } else {
        setLockers(result.lockers);
        setChosen(null);
      }
    } catch (failure) {
      setError(String(failure));
    } finally {
      running.current = false;
      setBusy(false);
    }
  }

  const locked = lockers !== null;
  const selectedLocker = lockers?.find((item) => item.key === chosen && item.canStop);
  const Icon = locked ? LockKeyhole : Trash2;

  return (
    <dialog
      className="uninstall-dialog file-cleanup-dialog"
      ref={dialog}
      aria-labelledby="file-cleanup-heading"
      onCancel={(event) => {
        event.preventDefault();
        if (!running.current) onDismiss();
      }}
    >
      <div className="dialog-header">
        <div className={locked ? "dialog-icon lock-icon" : "dialog-icon"}><Icon size={20} /></div>
        <button type="button" className="icon-button" disabled={busy} aria-label="Закрыть" onClick={onDismiss}>
          <X size={18} />
        </button>
      </div>
      <h2 id="file-cleanup-heading">{locked ? "Файл занят" : "Переместить файл в Корзину?"}</h2>
      <p className="cleanup-file-name">{entry.name}{owner && <span> · {owner}</span>}</p>
      <code className="cleanup-path">{prepared?.path ?? entry.path}</code>
      {prepared && !locked && <p>Проверь путь. Защита папок из стабильной версии в альфу не переносится.</p>}
      {!prepared && !error && <p role="status">Проверяю файл…</p>}
      {locked && (
        <div className="cleanup-conflict" aria-live="polite">
          {lockers.length === 0 ? (
            <p>Windows блокирует файл. Закрой программу, в которой он открыт, затем повтори попытку.</p>
          ) : (
            <>
              <p>Выбери процесс, который можно завершить. В нём могут пропасть несохранённые изменения.</p>
              <fieldset className="locker-list" disabled={busy}>
                <legend className="sr-only">Процессы, использующие файл</legend>
                {lockers.map((locker) => (
                  <label key={locker.key} className={locker.canStop ? "locker" : "locker unavailable"}>
                    <input type="radio" name="file-locker" value={locker.key}
                      disabled={!locker.canStop} checked={chosen === locker.key}
                      onChange={() => setChosen(locker.key)} />
                    <span><strong>{locker.name}</strong>
                      <small>PID {locker.pid}{!locker.canStop && " · завершение недоступно"}</small></span>
                  </label>
                ))}
              </fieldset>
            </>
          )}
        </div>
      )}
      {error && <p className="cleanup-error" role="alert">{error}</p>}
      <div className="dialog-actions">
        <button type="button" className="button secondary" onClick={onDismiss} disabled={busy} autoFocus>Отмена</button>
        {locked && <button type="button" className="button secondary" disabled={busy || !prepared}
          onClick={() => void recycle(null)}>Повторить</button>}
        {(!locked || lockers.some((locker) => locker.canStop)) && (
          <button type="button" className="button danger" disabled={busy || !prepared || (locked && !selectedLocker)}
            onClick={() => void recycle(selectedLocker?.key ?? null)}>
            {busy ? "Подожди…" : locked ? "Завершить и повторить" : "В Корзину"}
          </button>
        )}
      </div>
    </dialog>
  );
}
