import {
  ArrowDown, ArrowUpRight, Folder, FolderOpen, Info,
  RefreshCw, Search, Settings, ShieldCheck, Trash2, X,
} from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import {
  evidenceLabel, roleLabel, type AppSize, type InstalledApp,
} from "./applications-data";
import { count, size } from "./data";
import { AppGlyph } from "./AppGlyph";
import { Inspector } from "./Inspector";
import type { ApplicationState } from "./useApplications";

type Props = {
  state: ApplicationState;
  selectedId: string | null;
  onSelect: (id: string) => void;
  notice: ReactNode;
  onInspect: (app: InstalledApp, index: number) => void;
  onReveal: (app: InstalledApp, index: number) => void;
  onSettings: () => void;
  revealLabel: string;
  scanBusy: boolean;
  onRescan: (path: string) => void;
};

function AppSizeValue({ app, measurement }: { app: InstalledApp; measurement?: AppSize }) {
  if (measurement?.bytes != null) {
    const date = measurement.measuredAt && new Date(measurement.measuredAt).toLocaleDateString("ru-RU");
    return <span className="app-size-value"><strong>{size(measurement.bytes)}</strong>
      <small>{measurement.partial ? "Частичный замер" : "Замер папок"}{date ? ` · ${date}` : ""}</small></span>;
  }
  if (app.reportedBytes != null) {
    return <span className="app-size-value"><strong>{size(app.reportedBytes)}</strong>
      <small>{measurement?.partial ? "Оценка · доступ ограничен" : "Оценка Windows"}</small></span>;
  }
  return <span className="app-size-value"><strong>—</strong>
    <small>{measurement?.partial ? "Часть папок недоступна" : "Размер неизвестен"}</small></span>;
}

function LocationBreakdown({ app, measurement }: { app: InstalledApp; measurement?: AppSize }) {
  if (!app.locations.length) return null;
  const groupedRoles = [["install", "Установка"], ["data", "Данные и настройки"], ["cache", "Кэш и локальные данные"]] as const;
  return <dl className="app-breakdown" aria-label="Размеры связанных папок">
    {groupedRoles.map(([role, label]) => {
      const locations = app.locations.filter((location) => location.role === role);
      if (!locations.length) return null;
      const own = locations.filter((location) => !location.shared);
      const sizes = own.map((location) => measurement?.locations.find((item) => item.path === location.path));
      const known = sizes.filter((item) => item?.bytes != null);
      const partial = sizes.some((item) => item?.partial);
      const shared = locations.length - own.length;
      return <div key={role}>
        <dt>{label}{shared > 0 && <small>{shared === 1 ? "1 общая папка" : `Общих папок ${count(shared)}`}</small>}</dt>
        <dd>{known.length ? <>{size(known.reduce((sum, item) => sum + (item?.bytes ?? 0), 0))}
          {(partial || known.length < own.length) && <small>Частичный замер</small>}</>
          : partial ? "Недоступно" : own.length ? "Без замера" : "Общие данные"}</dd>
      </div>;
    })}
  </dl>;
}

function UninstallDialog({ app, measurement, onDismiss, onConfirm }: {
  app: InstalledApp;
  measurement?: AppSize;
  onDismiss: () => void;
  onConfirm: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const element = dialog.current;
    element?.showModal();
    return () => { if (element?.open) element.close(); };
  }, []);

  return (
    <dialog
      className="uninstall-dialog"
      ref={dialog}
      aria-labelledby="uninstall-title"
      aria-describedby="uninstall-description"
      onCancel={(event) => { event.preventDefault(); onDismiss(); }}
    >
      <div className="dialog-header">
        <div className="dialog-icon"><Trash2 size={21} /></div>
        <button type="button" className="icon-button" aria-label="Закрыть" onClick={onDismiss}><X size={18} /></button>
      </div>
      <h2 id="uninstall-title">Удалить {app.name}?</h2>
      {(app.publisher || app.version) && <p className="dialog-app-meta">{[app.publisher, app.version].filter(Boolean).join(" · ")}</p>}
      <p id="uninstall-description">{app.source === "store"
        ? "Windows удалит пакет из твоей учётной записи. Вместе с ним могут удалиться локальные данные приложения."
        : "Запустится штатный деинсталлятор программы. Какие настройки и данные сохранятся, зависит от деинсталлятора."}</p>
      <div className="uninstall-size"><AppSizeValue app={app} measurement={measurement} />
        <LocationBreakdown app={app} measurement={measurement} /></div>
      <div className="dialog-actions">
        <button type="button" className="button secondary" onClick={onDismiss} autoFocus>Отмена</button>
        <button type="button" className="button danger" onClick={onConfirm}><Trash2 size={15} /> Удалить приложение</button>
      </div>
    </dialog>
  );
}

export function Applications({ state, selectedId, onSelect, notice, onInspect, onReveal, onSettings, revealLabel, onRescan, scanBusy }: Props) {
  const [query, setQuery] = useState("");
  const [source, setSource] = useState("all");
  const [sort, setSort] = useState("size");
  const [limit, setLimit] = useState(60);
  const [expanded, setExpanded] = useState(false);
  const card = useRef<HTMLDialogElement>(null);
  useEffect(() => { if (expanded) card.current?.showModal(); }, [expanded]);
  const [confirm, setConfirm] = useState<InstalledApp | null>(null);
  const { catalog, measurements, loading, measuring, progress, uninstalling } = state;
  const disabled = loading || measuring || uninstalling !== null;
  const key = query.trim().toLowerCase();
  const apps = catalog.apps.filter((app) =>
    (source === "all" || app.source === source)
    && [app.name, app.publisher, app.version].join(" ").toLowerCase().includes(key));
  const reported = (app: InstalledApp) => measurements[app.id]?.bytes ?? app.reportedBytes ?? -1;
  const largest = catalog.apps.reduce((maximum, app) => Math.max(maximum, reported(app)), 0);
  apps.sort((a, b) => sort === "size"
    ? reported(b) - reported(a) || a.name.localeCompare(b.name, "ru")
    : a.name.localeCompare(b.name, "ru"));
  const chosen = apps.find((item) => item.id === selectedId) ?? apps[0];
  const measured = catalog.apps.map((app) => measurements[app.id]).filter((item) => item?.bytes != null);
  const known = measured.reduce((total, item) => total + (item.bytes ?? 0), 0);

  const folders = (
          <div className="locations">
            {chosen?.locations.length ? chosen.locations.map((location, index) => {
              const measurement = measurements[chosen.id]?.locations.find((item) => item.path === location.path);
              return (
                <div className="location" data-role={location.role} key={location.path}>
                  <div className="location-title"><Folder size={16} /><strong>{roleLabel[location.role]}</strong>
                    <small>{location.shared ? "Общая" : measurement?.bytes != null ? size(measurement.bytes)
                      : measurement?.partial ? "Недоступна" : "Без замера"}</small></div>
                  <p className="location-path" title={location.path}>{location.path}</p>
                  <p className="location-evidence">{location.shared ? "Общая папка нескольких программ" : [
                    evidenceLabel[location.evidence], measurement?.partial && measurement.bytes != null ? "Частичный замер" : null,
                  ].filter(Boolean).join(" · ")}</p>
                  <div className="location-actions">
                    <button className="text-button" type="button" onClick={() => { setExpanded(false); onInspect(chosen, index); }}>Файлы <ArrowUpRight size={13} /></button>
                    <button className="icon-button" type="button" aria-label={`${revealLabel}: ${location.path}`}
                      title={revealLabel} onClick={() => onReveal(chosen, index)}><FolderOpen size={16} /></button>
                  </div>
                </div>
              );
            }) : <p className="app-info-text">Windows не указала отдельную папку программы.</p>}
          </div>
  );
  const current = chosen && measurements[chosen.id];
  const review = state.review;

  function action(app: InstalledApp) {
    setExpanded(false);
    onSelect(app.id);
    if (app.action === "uninstall") setConfirm(app);
    if (app.action === "settings") onSettings();
  }

  function appAction(app: InstalledApp, wide = false) {
    if (app.action === "protected") return <span className="protected"><ShieldCheck size={14} /> Защищено</span>;
    const isRemoving = uninstalling === app.id;
    return (
      <button type="button" className={`button ${app.action === "uninstall" ? "danger-quiet" : "secondary"} ${wide ? "app-action-wide" : ""}`}
        disabled={disabled} onClick={() => action(app)}
        aria-label={app.action === "uninstall" ? `Удалить ${app.name}` : `Открыть параметры Windows для ${app.name}`}>
        {app.action === "uninstall" ? <Trash2 size={15} /> : <Settings size={15} />}
        {isRemoving ? "Удаление…" : app.action === "uninstall" ? "Удалить" : "Параметры"}
      </button>
    );
  }

  return (
    <>
      <main className="main apps-main" aria-busy={loading}>
        <div className="page-heading app-page-heading">
          <div>
            <h1>Приложения</h1>
            <p>Папки установки и локальные данные</p>
          </div>
          <button type="button" className="button secondary" onClick={onSettings}>
            <Settings size={15} /> Настройки Windows
          </button>
        </div>
        {notice}
        {review && <section className="panel remaining-review" aria-label="Проверка после удаления">
          <div className="panel-heading"><h2>После удаления · {review.app.name}</h2>
            <button type="button" className="icon-button" aria-label="Закрыть проверку" onClick={state.dismissReview}><X size={16}/></button>
          </div>
          <div role="status">{review.error || (!review.result ? "Проверяю связанные папки…" :
            !review.app.locations.length ? "У программы не было известных папок." :
            review.result.folders.length ? "Здесь могут остаться сохранения и настройки. Проверь содержимое перед очисткой." :
            review.result.skipped === review.app.locations.length ? "Проверить связанные папки не удалось." :
            "В проверенных папках файлов не найдено.")}</div>
          {!!review.result?.skipped && <p>Пропущено общих, изменённых или недоступных папок · {review.result.skipped}</p>}
          {review.result?.folders.map(loc => <div key={loc.path} className="remaining-folder">
            <Folder size={16}/><div><strong>{roleLabel[loc.role]}</strong><code>{loc.path}</code></div>
            <button className="button secondary" disabled={scanBusy} onClick={() => onRescan(loc.path)}>Сканировать</button>
          </div>)}
          <button type="button" className="text-button" disabled={disabled || !(review.result || review.error)}
            onClick={() => void state.checkRemaining(review.app)}><RefreshCw size={14}/> Проверить снова</button>
        </section>}
        {catalog.warning && <div className="notice" role="status"><Info size={16} /><span>{catalog.warning}</span></div>}
        {measuring && (
          <div className="scan-progress" role="status">
            <span className="scan-spinner" aria-hidden="true" />
            <div><strong>{state.stopping ? "Останавливаю замер" : "Измеряю папки приложений"}</strong>
              <small>{progress?.current || "Получаю список папок…"}</small></div>
            {progress?.total ? <span className="progress-stats">{count(progress.completed)} из {count(progress.total)}</span> : null}
          </div>
        )}
        {uninstalling && <div className="scan-progress" role="status"><span className="scan-spinner"
          aria-hidden="true" /><div><strong>Ожидаю завершения удаления</strong></div></div>}
        <div className="metrics apps-metrics">
          <div className="metric">
            <div><span>Программы</span><strong>{loading ? "—" : count(catalog.apps.length)}</strong>
              <small>Классические и Store</small></div>
          </div>
          <div className="metric">
            <div><span>Измерено программ</span><strong>{count(measured.length)}</strong>
              <small>По связанным папкам</small></div>
          </div>
          <div className="metric">
            <div><span>Объём по замерам</span><strong>{measured.length ? size(known) : "—"}</strong>
              <small>Файлы и локальные данные</small></div>
          </div>
        </div>

        <section className="panel list-panel applications-list">
          <div className="panel-heading"><h2>Список программ</h2>
            <div className="list-tools">
              <label className="search"><Search size={16} aria-hidden="true" />
                <input aria-label="Поиск приложений" placeholder="Поиск приложений" value={query} type="search"
                  onChange={(event) => { setQuery(event.target.value); setLimit(60); }} />
              </label>
              <button type="button" className="icon-button" title="Обновить список" aria-label="Обновить список"
                disabled={disabled} onClick={() => void state.refresh()}><RefreshCw size={17} /></button>
            </div>
          </div>
          <div className="apps-filters">
            <div className="segmented" aria-label="Источник программы">
              {[["all", "Все"], ["desktop", "Классические"], ["store", "Microsoft Store"]].map(([value, name]) =>
                <button key={value} type="button" aria-pressed={source === value} onClick={() => { setSource(value); setLimit(60); }}>
                  {name}
                </button>)}
            </div>
            <label className="sort-select"><span className="sr-only">Сортировка приложений</span>
              <select value={sort} onChange={(event) => { setSort(event.target.value); setLimit(60); }}>
                <option value="size">По размеру</option><option value="name">По названию</option>
              </select>
            </label>
          </div>
          <div className="table-scroll">
            <table className="apps-table">
              <thead><tr>
                <th scope="col">Программа</th>
                <th scope="col" className="app-source-column">Источник</th>
                <th scope="col" className="numeric" aria-sort={sort === "size" ? "descending" : "none"}>
                  <span>Размер {sort === "size" && <ArrowDown size={12} />}</span>
                </th>
                <th scope="col" className="app-action-column"><span className="sr-only">Действие</span></th>
              </tr></thead>
              <tbody>
              {apps.slice(0, limit).map((app) => (
                <tr key={app.id} className={chosen?.id === app.id ? "selected" : undefined}>
                  <td><button className="app-row" type="button" onClick={() => { onSelect(app.id); setExpanded(true); }} aria-haspopup="dialog"
                    aria-pressed={chosen?.id === app.id} title={app.name}>
                    <AppGlyph app={app} /><span><strong>{app.name}</strong>
                      <small>{[app.publisher, app.version].filter(Boolean).join(" · ") || "Издатель не указан"}</small></span>
                  </button></td>
                  <td className="app-source-column"><span className="source-tag">{app.source === "store" ? "Store" : "Win32"}</span></td>
                  <td className="numeric">
                    <AppSizeValue app={app} measurement={measurements[app.id]} />
                    {largest > 0 && reported(app) > 0 && (
                      <span className="app-size-meter" aria-hidden="true">
                        <span style={{ width: `${reported(app) / largest * 100}%` }} />
                      </span>
                    )}
                  </td>
                  <td className="app-action-column">{appAction(app)}</td>
                </tr>
              ))}
              {apps.length === 0 && <tr><td className="empty-row" colSpan={4}>
                {loading ? "Получаю список программ…" : key || source !== "all" ? "По этим фильтрам ничего не найдено" : "Windows не вернула список программ"}
              </td></tr>}
              </tbody>
            </table>
          </div>
          <div className="table-footer"><span>{count(Math.min(apps.length, limit))} из {count(apps.length)}</span>
            {limit < apps.length && <button className="text-button" type="button" onClick={() => setLimit((value) => value + 60)}>Показать ещё</button>}
          </div>
        </section>
      </main>

      <Inspector className="apps-inspector" label="Сведения о программе">
        <section className="panel app-inspector-panel">
          <div className="panel-heading"><h2>О программе</h2>
            {chosen && <button className="text-button" onClick={() => setExpanded(true)}>Карточка <ArrowUpRight size={14}/></button>}
          </div>
          {chosen ? <>
            <div className="app-inspector-object">
              <AppGlyph app={chosen} large />
              <div><strong>{chosen.name}</strong><span>{chosen.publisher || "Издатель не указан"}</span></div>
            </div>
            <div className="app-inspector-size">
              <AppSizeValue app={chosen} measurement={measurements[chosen.id]} />
              {chosen.locations.some((item) => !item.shared) && <button type="button" className="text-button"
                disabled={disabled} onClick={() => void state.measure(chosen.id)}>Измерить</button>}
            </div>
            <LocationBreakdown app={chosen} measurement={measurements[chosen.id]} />
            <div className="app-inspector-action">{appAction(chosen, true)}</div>
          </> : <p className="app-info-text">Выбери программу в списке.</p>}
        </section>

        <section className="panel location-panel">
          <div className="panel-heading"><h2>Связанные папки</h2>
            {chosen && <span className="quiet">{count(chosen.locations.length)}</span>}</div>
          {folders}
        </section>
        <div className="apps-size-note"><Info size={15} /><p>Замер показывает объём известных папок. Сколько места освободится, зависит от деинсталлятора.</p></div>
      </Inspector>
      {expanded && chosen && <dialog className="uninstall-dialog app-card" ref={card} aria-label="Карточка программы" onClose={() => setExpanded(false)}>
        <header className="dialog-header">
          <AppGlyph app={chosen} large/>
          <div><h2>{chosen.name}</h2><p>{[chosen.publisher, chosen.version, chosen.source === "store" ? "Microsoft Store" : "Win32"].filter(Boolean).join(" · ")}</p></div>
          <button type="button" autoFocus aria-label="Закрыть" className="icon-button" onClick={() => card.current?.close()}><X size={17}/></button>
        </header>
        {notice}
        <div className="app-inspector-size">
          <AppSizeValue app={chosen} measurement={current}/>
          {measuring ? <button className="text-button" disabled={state.stopping} onClick={() => void state.stopMeasurement()}>Остановить замер</button>
            : chosen.locations.some(l => !l.shared) && <button className="button secondary" disabled={disabled} onClick={() => void state.measure(chosen.id)}>
              <RefreshCw size={14}/> {current ? "Измерить заново" : "Измерить папки"}</button>}
        </div>
        {!!current?.bytes && <div className="app-usage" aria-hidden="true">
          {chosen.locations.map(loc => {
            const bytes = current.locations.find(l => l.path === loc.path)?.bytes;
            return !loc.shared && bytes ? <i key={loc.path} data-role={loc.role} style={{flex: bytes}}/> : null;
          })}
        </div>}
        <h3>Связанные папки · {chosen.locations.length}</h3>
        {folders}
        <footer><span>Часть данных может сохраниться после удаления.</span>{appAction(chosen)}</footer>
      </dialog>}
      {confirm && <UninstallDialog app={confirm} measurement={measurements[confirm.id]} onDismiss={() => setConfirm(null)} onConfirm={() => {
        setConfirm(null);
        void state.uninstall(confirm);
      }} />}
    </>
  );
}
