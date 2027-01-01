import { useSyncExternalStore } from "react";
import { ArrowUpRight, CirclePause, Pause, Play, Square } from "lucide-react";
import { api, count, size, type Progress, type Scan } from "./data";
import { LiveMap } from "./Insights";

type State = {
  progress?: Progress;
  paused: boolean;
  pending: boolean;
  stopping: boolean;
  error?: string;
};

let nextRequest = 0;

// The dashboard is the only frequent subscriber. Folders, apps and search
// keep their own state while progress events arrive from the scanner.
export class ScanSession {
  readonly id = ++nextRequest;
  readonly path: string;
  readonly label: string;
  private state: State = { paused: false, pending: false, stopping: false };
  private listeners = new Set<() => void>();
  private done = false;

  private visible = () => {
    if (!document.hidden) this.patch({});
  };

  constructor(path: string, readonly previous: Scan | null) {
    document.addEventListener("visibilitychange", this.visible);
    this.path = path;
    this.label = path.split(/[\\/]+/).filter(Boolean).at(-1) || path;
  }
  snapshot = () => this.state;
  subscribe = (fn: () => void) => {
    this.listeners.add(fn);
    return () => { this.listeners.delete(fn); };
  };

  private patch(change: Partial<State>) {
    if (this.done) return;
    this.state = {...this.state, ...change};
    if (document.hidden) return;
    for (const listener of this.listeners) listener();
  }

  update = (progress: Progress) => this.patch({progress});
  finish() { this.done = true; document.removeEventListener("visibilitychange", this.visible); }

  async toggle() {
    if (this.state.pending || this.state.stopping || this.state.progress?.saving) return;
    const paused = !this.state.paused;
    this.patch({pending: true, error: undefined});
    try {
      if (await api.pause(this.id, paused)) this.patch({paused});
    } catch (error) {
      this.patch({error: String(error)});
    } finally { this.patch({pending: false}); }
  }

  async cancel() {
    if (this.state.stopping) return;
    this.patch({stopping: true, error: undefined});
    try { await api.cancel(this.id); }
    catch (error) { this.patch({error: String(error), stopping: false}); }
  }
}

function status({stopping, paused, progress}: State) {
  if (stopping) return "Останавливаю сканирование";
  if (progress?.saving) return "Сохраняю отчёт";
  if (paused) return "Сканирование на паузе";
  return progress ? "Сканирую" : "Подготовка";
}

export function ScanControls({session, queued}: {session: ScanSession; queued: boolean}) {
  const {pending, paused, stopping, progress} = useSyncExternalStore(session.subscribe, session.snapshot);
  return <div className="scan-controls" role="group" aria-label="Управление сканированием">
    <button className={paused ? "button primary" : "button secondary"} type="button" onClick={()=>void session.toggle()}
      disabled={stopping || pending || !progress || progress.saving}>
      {paused ? <Play size={15}/> : <Pause size={15}/>}{paused ? "Продолжить" : "Пауза"}
    </button>
    <button className="button secondary" type="button" disabled={stopping} onClick={()=>void session.cancel()}>
      <Square size={14}/>{stopping ? "Останавливаю…" : queued ? "Пропустить" : "Остановить"}
    </button>
  </div>;
}

export function ScanShortcut({session, open}: {session: ScanSession; open: ()=>void}) {
  const state = useSyncExternalStore(session.subscribe, session.snapshot);
  return <button type="button" className="scan-shortcut" onClick={open} title={session.path}>
    {state.paused ? <CirclePause size={16}/> : <span className="scan-spinner" />}
    <span>{state.paused ? "На паузе" : status(state)}<small>{session.label}</small></span><ArrowUpRight size={14}/>
  </button>;
}

const elapsed = (ms: number) => {
  const seconds = Math.floor(ms / 1000);
  const minutes = Math.floor(seconds / 60);
  return (minutes >= 60 ? Math.floor(minutes / 60) + " ч " : "") + (minutes % 60) + " мин " + String(seconds % 60).padStart(2, "0") + " с";
};

export function ScanMonitor({session, live, radial}: {session: ScanSession; live: boolean; radial: boolean}) {
  const state = useSyncExternalStore(session.subscribe, session.snapshot);
  const {progress: p, paused, stopping, error} = state;
  const previous = session.previous;
  const remaining = previous && p && p.elapsedMs >= 1500 && p.files > 0 && !p.saving && !stopping
    ? (previous.files + previous.folders - p.files - p.folders) * p.elapsedMs / (p.files + p.folders) : 0;
  const speed = p && p.elapsedMs >= 100 ? count(Math.round(1000 * (p.files + p.folders) / p.elapsedMs)) : "—";
  return <>
    <section className="panel scan-monitor" aria-label="Ход сканирования">
      <div className="monitor-heading">
        {paused && !stopping ? <CirclePause size={19} aria-hidden="true"/> : <span className="scan-spinner" aria-hidden="true"/>}
        <h2 role="status">{status(state)}</h2>
        <span className="monitor-root" title={session.path}>{session.label}</span>
        {remaining >= 1000 && <span className="scan-estimate" title="Оценка по числу объектов в прошлом отчёте и текущей скорости">
          Осталось ≈ {elapsed(remaining)}
        </span>}
        <span className="monitor-clock" title="Время работы без пауз">{elapsed(p?.elapsedMs ?? 0)}</span>
      </div>
      <dl>
        <div><dt>На диске</dt><dd>{size(p?.bytes ?? 0)}</dd></div>
        <div><dt>Файлы</dt><dd>{count(p?.files ?? 0)}</dd></div>
        <div><dt>Папки</dt><dd>{count(p?.folders ?? 0)}</dd></div>
        <div title="Среднее число файлов и папок за секунду, без времени на паузе"><dt>Объектов/с</dt><dd>{speed}</dd></div>
        <div><dt>Пропущено</dt><dd>{count(p?.skipped ?? 0)}</dd></div>
      </dl>
      <div className="monitor-path">
        {p && <strong>{p.parallel ? "Два потока" : "Один поток"}</strong>}
        <span title={p?.currentPath}><bdi dir="ltr">{p?.saving ? "Запись в локальную историю" : p?.currentPath || "Открываю папку…"}</bdi></span>
      </div>
      {error && <p className="error-text" role="alert">{error}</p>}
    </section>
    {live && p && <LiveMap progress={p} radial={radial} path={session.path}/>}
  </>;
}
