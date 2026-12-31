import { ArrowDownToLine, ArrowRight, ArrowUpRight, ListChecks, RefreshCw, RotateCw } from "lucide-react";
import { getVersion } from "@tauri-apps/api/app";
import { useEffect, useEffectEvent, useRef, useState } from "react";
import { api, count, desktop, scanDate, size, type ExeNameRepair, type UpdateProgress, type UpdateStatus } from "./data";

const preferenceKey = "disk-inspector.check-updates-on-start";
type UpdateAction = "check" | "download" | "install" | "rename";

function savedPreference() {
  try { return localStorage.getItem(preferenceKey) !== "off"; }
  catch { return true; }
}

function errorMessage(error: unknown) {
  return error && typeof error === "object" && "message" in error && typeof error.message === "string"
    ? error.message : String(error);
}

export function useUpdates() {
  const [automatic, setAutomatic] = useState(savedPreference);
  const [installed, setInstalled] = useState<string | null>(null);
  const [release, setRelease] = useState<UpdateStatus | null>(null);
  const [checked, setChecked] = useState<number | null>(null);
  const [action, setAction] = useState<UpdateAction | null>(null);
  const [nameRepair, setNameRepair] = useState<ExeNameRepair | null>(null);
  const [progress, setProgress] = useState<UpdateProgress | null>(null);
  const [failure, setFailure] = useState<{ message: string; duringInstall?: boolean } | null>(null);
  const [installError, setInstallError] = useState<string | null>(null);
  const [postponedVersion, setPostponedVersion] = useState<string | null>(null);
  const pending = useRef<symbol | null>(null);

  function begin(next: UpdateAction) {
    if (!desktop || pending.current) return null;
    const token = Symbol(next);
    pending.current = token;
    setFailure(null);
    setAction(next);
    return token;
  }

  function finish() {
    pending.current = null;
    setAction(null);
  }

  async function download() {
    const token = begin("download");
    if (!token) return;
    setProgress(null);
    try {
      await api.downloadUpdate((update) => {
        if (pending.current === token) setProgress(update);
      });
      setRelease((current) => current && { ...current, ready: true });
    } catch (reason) {
      setFailure({ message: errorMessage(reason) });
    } finally {
      finish();
    }
  }

  async function check(downloadAtStartup = false) {
    if (!begin("check")) return;
    let fetchRelease = false;
    try {
      const result = await api.updateStatus();
      setInstalled(result.current);
      setRelease(result);
      setChecked(Date.now());
      fetchRelease = downloadAtStartup && result.available && result.downloadAvailable && !result.ready;
    } catch (reason) {
      setFailure({ message: errorMessage(reason) });
    } finally {
      finish();
    }
    if (fetchRelease) void download();
  }

  async function install() {
    if (!begin("install")) return;
    setInstallError(null);
    try {
      await api.installUpdate();
    } catch (reason) {
      setFailure({ message: errorMessage(reason), duringInstall: true });
      if (reason && typeof reason === "object" && "needsDownload" in reason && reason.needsDownload === true) {
        setRelease((current) => current && { ...current, ready: false });
      }
      finish();
    }
  }

  async function repairName() {
    if (!nameRepair || !begin("rename")) return;
    setInstallError(null);
    try { await api.repairExeName(); }
    catch (reason) { setFailure({ message: errorMessage(reason) }); finish(); }
  }

  const checkAtStartup = useEffectEvent(() => {
    if (automatic) void check(true);
  });

  useEffect(() => {
    if (!desktop) return;
    void getVersion().then(setInstalled).catch(() => { /* The release check can also report the version. */ });
    void api.exeNameRepair().then(setNameRepair).catch(() => {});
    void api.updateInstallError().then(setInstallError).catch(() => {});
    checkAtStartup();
  }, []);

  function changeAutomatic(enabled: boolean) {
    setAutomatic(enabled);
    try { localStorage.setItem(preferenceKey, enabled ? "on" : "off"); }
    catch { /* The setting is still applied during this session. */ }
  }

  async function openDownload() {
    setFailure(null);
    try { await api.openUpdateDownload(); }
    catch (reason) { setFailure({ message: errorMessage(reason) }); }
  }

  return {
    automatic, changeAutomatic, installed, release, checked, action, failure, installError, progress,
    nameRepair, repairName, check, download, install, openDownload,
    postponed: release?.latest === postponedVersion,
    postpone: () => { if (release) setPostponedVersion(release.latest); },
    showPrompt: () => setPostponedVersion(null),
  };
}

export function UpdatesPanel({ state, blocked, queued }: {
  state: ReturnType<typeof useUpdates>; blocked: boolean; queued: number;
}) {
  const { installed, automatic, release, checked, action, failure, installError, progress, nameRepair } = state;
  const percent = progress ? Math.min(100, Math.round(100 * progress.received / progress.total)) : 0;
  return <section className="panel updates-panel" aria-labelledby="updates-heading">
    <div className="updates-heading">
      <div className="updates-icon"><ArrowDownToLine size={19} aria-hidden="true" /></div>
      <div>
        <h2 id="updates-heading">Обновления</h2>
        <p>{installed ? `Установлена версия ${installed}` : "Версии Disk Inspector на GitHub"}</p>
      </div>
      <button type="button" className="button secondary" onClick={() => void state.check()} disabled={action !== null || !desktop}>
        <RefreshCw size={15} aria-hidden="true" />{action === "check" ? "Проверяю…" : "Проверить обновления"}
      </button>
    </div>
    {release?.available ? <div className="update-available">
      <div>
        <strong role="status">{release.ready ? `Версия ${release.latest} готова к установке` : `Доступна версия ${release.latest}`}</strong>
      </div>
      {release.ready ? null : release.downloadAvailable ? <button type="button" className="button primary"
        disabled={action !== null} onClick={() => void state.download()}>
        <ArrowDownToLine size={16} aria-hidden="true" />{action === "download" ? "Скачиваю…" : "Скачать обновление"}
      </button> : <button type="button" className="button secondary" onClick={() => void state.openDownload()}>
        Открыть релиз <ArrowUpRight size={15} aria-hidden="true" />
      </button>}
      {action === "download" && <div className="update-download-progress">
        {progress ? <>
          <progress aria-label="Загрузка обновления" max={100} value={percent} />
          <span>{size(progress.received)} из {size(progress.total)}</span>
        </> : <span role="status">Подключаюсь к GitHub…</span>}
      </div>}
    </div> : checked !== null && <p className="update-status" role="status">
      Установлена актуальная версия · {scanDate(checked)}
    </p>}
    {nameRepair && <div className="update-available exe-name-repair">
      <div>
        <strong>В имени EXE указана прежняя версия</strong>
        <p><code>{nameRepair.current}</code><ArrowRight size={14} aria-hidden="true" /><code>{nameRepair.expected}</code></p>
        <small>{queued > 0 ? "Заверши работу с очередью очистки перед перезапуском."
          : "Disk Inspector перезапустится после переименования."}</small>
      </div>
      <button type="button" className="button secondary" onClick={() => void state.repairName()}
        disabled={action !== null || blocked || queued > 0}>
        {action === "rename" ? "Перезапускаю…" : "Исправить имя EXE"}
      </button>
    </div>}
    {(failure || installError) && <p className="update-status error-text" role="status">{failure?.message ?? installError}</p>}
    <label className="update-preference">
      <span>Проверять и скачивать при запуске</span>
      <input className="appearance-switch" type="checkbox" role="switch" checked={automatic} disabled={!desktop}
        onChange={(event) => state.changeAutomatic(event.target.checked)} />
    </label>
  </section>;
}


export function UpdatePrompt({ state, blocked, queued, onOpenCleanup }: {
  state: ReturnType<typeof useUpdates>; blocked: boolean; queued: number; onOpenCleanup: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const { action, release, postponed } = state;
  const version = release?.available ? release.latest : null;
  const ready = release?.ready ?? false;
  const warnAboutQueue = ready && queued > 0;
  const error = state.failure?.message ?? state.installError;

  useEffect(() => {
    const element = dialog.current;
    if (!element) return;
    if (!version || postponed) {
      if (element.open) element.close();
      return;
    }
    if (!ready || blocked || element.open) return;

    if (!document.querySelector("dialog[open]")) {
      element.showModal();
      return;
    }

    const observer = new MutationObserver(() => {
      if (document.querySelector("dialog[open]")) return;
      observer.disconnect();
      element.showModal();
    });
    observer.observe(document.body, { attributes: true, attributeFilter: ["open"], childList: true, subtree: true });
    return () => observer.disconnect();
  }, [version, ready, blocked, postponed]);

  return <dialog ref={dialog} className="uninstall-dialog update-dialog" aria-labelledby="update-heading"
    aria-describedby={warnAboutQueue ? "update-description update-queue-description" : "update-description"}
    onCancel={(event) => {
      event.preventDefault();
      if (action !== "install") state.postpone();
    }}>
    <div className="update-dialog-header">
      <span className="updates-icon"><ArrowDownToLine size={21} aria-hidden="true" /></span>
      <div>
        <h2 id="update-heading">{ready ? "Обновление готово" : "Обновление приложения"}</h2>
        <p id="update-description">{ready
          ? `Версия ${version} скачана. Disk Inspector перезапустится после установки.`
          : `Версия ${version ?? ""}`}</p>
      </div>
    </div>
    {blocked && <p role="status">Дождись завершения текущей операции.</p>}
    {warnAboutQueue && <div className="update-queue-warning">
      <ListChecks size={18} aria-hidden="true" />
      <div>
        <strong>Файлы в очереди · {count(queued)}</strong>
        <p id="update-queue-description">После перезапуска список очистки сбросится.</p>
        <button type="button" className="text-button" disabled={action === "install"}
          onClick={() => { state.postpone(); onOpenCleanup(); }}>
          Вернуться к очистке <ArrowRight size={14} aria-hidden="true" />
        </button>
      </div>
    </div>}
    {error && <p className="update-status error-text" role="alert">{error}</p>}
    <div className="dialog-actions">
      <button type="button" className="button secondary" autoFocus disabled={action === "install"}
        onClick={state.postpone}>Позже</button>
      {ready ? <button type="button" className="button primary"
        disabled={blocked || action !== null} onClick={() => void state.install()}>
        <RotateCw size={16} aria-hidden="true" />{action === "install" ? "Перезапускаю…"
          : state.failure?.duringInstall || state.installError ? "Повторить установку" : "Обновить"}
      </button> : <button type="button" className="button primary"
        disabled={action !== null} onClick={() => void state.download()}>
        <ArrowDownToLine size={16} aria-hidden="true" />{action === "download" ? "Скачиваю…" : "Скачать заново"}
      </button>}
    </div>
  </dialog>;
}
