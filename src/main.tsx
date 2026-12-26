import { createRoot } from "react-dom/client";
import {
  ArrowDown, ArrowLeft, ArrowUpRight, Box, ChevronRight, Clock3, File,
  Folder, FolderOpen, Gauge, GitCompareArrows, HardDrive, Info, LayoutGrid, ListPlus, ScanLine, Search,
  Settings, ShieldCheck, Trash2, X,
} from "lucide-react";
import {
  useEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode,
} from "react";
import {
  api, categories, classification, count, demoCategories, demoDrive, demoFolder, demoFolderAt, demoHistory, demoReportFolder, demoScan,
  desktop, scanDate, size, type CategoryTotal, type Drive, type Entry, type FolderView,
  type Progress, type Scan,
} from "./data";
import { Treemap } from "./Treemap";
import { Appearance, useAppearance } from "./Appearance";
import { Applications } from "./Applications";
import { FileCleanup } from "./FileCleanup";
import { ScanComparison } from "./ScanComparison";
import { CleanupQueue, useCleanupQueue } from "./CleanupQueue";
import {
  appApi, evidenceLabel, findOwner, ownerIndex, roleLabel, type InstalledApp,
} from "./applications-data";
import { useApplications, type Notice } from "./useApplications";
import "./styles.css";

const initialLimit = 120;
const pageLimit = 600;
const historyLimit = 8;
type Tab = "disk" | "apps" | "comparison" | "cleanup" | "settings";

function message(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}

function IconButton({ label, children, onClick, disabled }: {
  label: string;
  children: ReactNode;
  onClick: () => void;
  disabled?: boolean;
}) {
  return <button className="icon-button" type="button" onClick={onClick} disabled={disabled}
    title={label} aria-label={label}>{children}</button>;
}

function App() {
  const appearance = useAppearance();
  const [drives, setDrives] = useState<Drive[]>(desktop ? [] : [demoDrive]);
  const [drivePath, setDrivePath] = useState(desktop ? "" : demoDrive.path);
  const [history, setHistory] = useState<Scan[]>([]);
  const [scan, setScan] = useState(demoScan);
  const [folderId, setFolderId] = useState(demoScan.rootId);
  const [view, setView] = useState<FolderView>(() => demoFolder(demoScan.rootId, "", null, initialLimit));
  const [viewScanId, setViewScanId] = useState(demoScan.id);
  const [unfiltered, setUnfiltered] = useState<FolderView>(view);
  const [totals, setTotals] = useState<CategoryTotal[]>(demoCategories);
  const [selectedId, setSelectedId] = useState<number | null>(null);
  const [selectedFromComparison, setSelectedFromComparison] = useState<Entry | null>(null);
  const [search, setSearch] = useState("");
  const [searchKey, setSearchKey] = useState("");
  const [category, setCategory] = useState<string | null>(null);
  const [limit, setLimit] = useState(initialLimit);
  const [busy, setBusy] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [progress, setProgress] = useState<Progress | null>(null);
  const [notice, setNotice] = useState<Notice>(null);
  const [cleanupTarget, setCleanupTarget] = useState<{ entry: Entry; scanId: number; owner?: string } | null>(null);
  const [recycled, setRecycled] = useState<Set<string>>(() => new Set());
  const queue = useCleanupQueue(setNotice, (files) => {
    setRecycled((items) => new Set([...items, ...files.map(({ scanId, entry }) => `${scanId}:${entry.id}`)]));
  });
  const [tab, setTab] = useState<Tab>("disk");
  const [appId, setAppId] = useState<string | null>(null);
  const [picking, setPicking] = useState(false);
  const scanInFlight = useRef(false);
  const application = useApplications(setNotice);
  const ownership = useMemo(() => ownerIndex(application.catalog.apps), [application.catalog.apps]);
  const demo = scan.id <= 0;
  const showingDemo = tab === "disk" ? demo : !desktop;
  const selected = view.items.find((item) => item.id === selectedId)
    ?? (selectedFromComparison?.id === selectedId ? selectedFromComparison : null) ?? view.items[0] ?? view.folder;
  const selectedRule = classification(selected.rule);
  const owner = !demo || !desktop ? findOwner(ownership, selected.path) : undefined;
  const selectedRecycled = recycled.has(`${scan.id}:${selected.id}`);
  const selectedQueued = queue.files.some(({ entry }) => entry.path === selected.path);
  const reportReady = viewScanId === scan.id && view.folder.id === folderId;
  const filtering = searchKey.trim().length > 0 || category !== null;

  function showScan(next: Scan) {
    setScan(next);
    setFolderId(next.rootId);
    setSelectedId(null);
    setSelectedFromComparison(null);
    setSearch("");
    setSearchKey("");
    setCategory(null);
    setLimit(initialLimit);
  }

  useEffect(() => {
    if (!desktop) return;
    let active = true;
    void api.drives().then((items) => {
      if (!active) return;
      setDrives(items);
      setDrivePath(items[0]?.path ?? "");
    }).catch((error: unknown) => active && setNotice({ text: message(error), error: true }));
    void api.history().then((items) => {
      if (!active) return;
      setHistory(items);
      if (items[0]) showScan(items[0]);
    }).catch((error: unknown) => active && setNotice({ text: message(error), error: true }));
    return () => { active = false; };
  }, []);

  useEffect(() => {
    const timer = window.setTimeout(() => setSearchKey(search), 200);
    return () => window.clearTimeout(timer);
  }, [search]);

  useEffect(() => {
    let active = true;
    if (scan.id <= 0) setTotals(demoCategories);
    else void api.categories(scan.id).then((items) => {
      if (active) setTotals(items);
    }).catch((error: unknown) => active && setNotice({ text: message(error), error: true }));
    return () => { active = false; };
  }, [scan.id]);

  useEffect(() => {
    let active = true;
    const render = (folder: FolderView) => {
      if (!active) return;
      setView(folder);
      setViewScanId(scan.id);
      if (!searchKey.trim() && category === null) setUnfiltered(folder);
    };
    if (scan.id <= 0) render(demoReportFolder(scan.id, folderId, searchKey, category, limit));
    else void api.folder(scan.id, folderId, searchKey, category, limit).then((folder) => {
      render(folder);
    }).catch((error: unknown) => active && setNotice({ text: message(error), error: true }));
    return () => { active = false; };
  }, [scan.id, folderId, searchKey, category, limit]);

  function enter(folder: number) {
    setFolderId(folder);
    setSearch("");
    setSearchKey("");
    setCategory(null);
    setSelectedId(null);
    setSelectedFromComparison(null);
    setLimit(initialLimit);
  }

  function openEntry(entry: Entry) {
    if (entry.directory) enter(entry.id);
    else setSelectedId(entry.id);
  }

  async function startScan(path: string) {
    if (!desktop) {
      setNotice({ text: "Сканирование доступно в приложении Disk Inspector. Здесь открыта демонстрация." });
      return;
    }
    if (scanInFlight.current) return;
    scanInFlight.current = true;
    setBusy(true);
    setProgress(null);
    setNotice(null);
    try {
      const result = await api.scan(path, setProgress);
      if (result) {
        setHistory((previous) => [result, ...previous].slice(0, historyLimit));
        showScan(result);
        const freshDrives = await api.drives().catch(() => undefined);
        if (freshDrives) setDrives(freshDrives);
      } else {
        setNotice({ text: "Сканирование остановлено. Предыдущий отчёт доступен." });
      }
    } catch (error) {
      setNotice({ text: message(error), error: true });
    } finally {
      scanInFlight.current = false;
      setBusy(false);
      setCancelling(false);
    }
  }

  async function chooseFolder() {
    if (!desktop) {
      setNotice({ text: "Выбор папки доступен в приложении Disk Inspector." });
      return;
    }
    if (picking || busy) return;
    setPicking(true);
    try {
      const path = await api.pickFolder();
      if (typeof path === "string") await startScan(path);
    } catch (error) {
      setNotice({ text: message(error), error: true });
    } finally {
      setPicking(false);
    }
  }

  async function cancel() {
    setCancelling(true);
    try {
      await api.cancel();
    } catch (error) {
      setCancelling(false);
      setNotice({ text: message(error), error: true });
    }
  }

  async function reveal() {
    if (demo) {
      setNotice({ text: "Путь показан для примера. После сканирования здесь откроется реальный файл." });
      return;
    }
    try {
      await api.reveal(scan.id, selected.id);
    } catch (error) {
      setNotice({ text: message(error), error: true });
    }
  }

  function navigate(next: Tab) {
    if (next === tab) return;
    setTab(next);
    setNotice(null);
  }

  function openComparedEntry(report: Scan, entry: Entry) {
    showScan(report);
    setFolderId(entry.directory ? entry.id : entry.parentId ?? report.rootId);
    if (!entry.directory) {
      setSelectedId(entry.id);
      setSelectedFromComparison(entry);
    }
    navigate("disk");
  }

  async function openWindowsSettings() {
    if (!desktop) {
      setNotice({ text: "В Windows эта кнопка откроет страницу установленных приложений." });
      return;
    }
    try { await appApi.settings(); }
    catch (error) { setNotice({ text: message(error), error: true }); }
  }

  async function inspectApp(app: InstalledApp, index: number) {
    const location = app.locations[index];
    if (!location) return;
    if (!desktop) {
      const target = demoFolderAt(location.path);
      if (target === undefined) {
        setNotice({ text: "Эта папка находится за пределами демонстрационного отчёта." });
        return;
      }
      navigate("disk");
      enter(target);
      return;
    }
    try {
      const target = demo ? null : await appApi.folder(app.id, index, scan.id);
      navigate("disk");
      if (target == null) await startScan(location.path);
      else enter(target);
    } catch (error) { setNotice({ text: message(error), error: true }); }
  }

  async function revealApp(app: InstalledApp, index: number) {
    if (!desktop) {
      setNotice({ text: "Демонстрационная папка. В Windows здесь откроется Проводник." });
      return;
    }
    try { await appApi.reveal(app.id, index); }
    catch (error) { setNotice({ text: message(error), error: true }); }
  }

  const listedDrives = drives.length ? drives : (demo ? [demoDrive] : []);
  const capacity = demo ? demoDrive : drives.find((drive) => drive.path === scan.root);
  const isWindows = navigator.userAgent.includes("Windows") || demo;
  const elapsed = scan.durationMs < 1000
    ? `${count(scan.durationMs)} мс`
    : `${count(Math.round(scan.durationMs / 1000))} с`;
  const noticePanel = notice && (
    <div className={notice.error ? "notice error" : "notice"} role={notice.error ? "alert" : "status"}>
      <Info size={17} /><span>{notice.text}</span>
      <IconButton label="Закрыть сообщение" onClick={() => setNotice(null)}><X size={15} /></IconButton>
    </div>
  );

  return (
    <div className="app">
      <header className="titlebar">
        <div className="app-title">
          <div className="app-logo" aria-hidden="true"><LayoutGrid size={19} /></div>
          <span>Анализатор диска</span>
        </div>
        {tab !== "settings" && <div className="title-actions">
          <span className={showingDemo ? "state-pill demo" : "state-pill"}>
            <i aria-hidden="true" />{showingDemo ? "Демо-данные" : "Локальные данные"}
          </span>
          {tab === "apps" ? (
            application.measuring ? (
              <button type="button" className="button primary" onClick={() => void application.stopMeasurement()} disabled={application.stopping}>
                <X size={16} /> {application.stopping ? "Останавливаю…" : "Остановить замер"}
              </button>
            ) : (
              <button type="button" className="button primary" onClick={() => void application.measure(null)}
                disabled={application.loading || application.uninstalling !== null
                  || !application.catalog.apps.some((app) => app.locations.some((location) => !location.shared))}>
                <Gauge size={17} /> Измерить размеры
              </button>
            )
          ) : tab === "disk" ? <>
          <button type="button" className="button secondary" onClick={() => void chooseFolder()} disabled={busy || picking}>
            <FolderOpen size={16} /> Выбрать папку
          </button>
          {busy ? (
            <button type="button" className="button primary" onClick={() => void cancel()} disabled={cancelling}>
              <X size={16} /> {cancelling ? "Останавливаю…" : "Остановить"}
            </button>
          ) : (
            <button type="button" className="button primary" disabled={picking}
              onClick={() => void (drivePath ? startScan(drivePath) : chooseFolder())}>
              <ScanLine size={17} /> Сканировать
            </button>
          )}</> : null}
        </div>}
      </header>

      <div className="workspace">
        <aside className="sidebar" aria-label="Навигация">
          <div className={tab === "disk" ? "side-content with-drives" : "side-content"}>
            <nav className="sections" aria-label="Разделы">
              <button type="button" aria-current={tab === "disk" ? "page" : undefined} onClick={() => navigate("disk")}>
                <HardDrive size={17} /> Хранилище
              </button>
              <button type="button" aria-current={tab === "apps" ? "page" : undefined} onClick={() => navigate("apps")}>
                <Box size={17} /> Приложения
              </button>
              <button type="button" aria-current={tab === "comparison" ? "page" : undefined} onClick={() => navigate("comparison")}>
                <GitCompareArrows size={17} /> Сравнение
              </button>
              <button type="button" aria-current={tab === "cleanup" ? "page" : undefined} onClick={() => navigate("cleanup")}>
                <Trash2 size={17} /> Очистка{queue.files.length > 0 && <span className="nav-count">{count(queue.files.length)}</span>}
              </button>
              <button type="button" aria-current={tab === "settings" ? "page" : undefined} onClick={() => navigate("settings")}>
                <Settings size={17} /> Настройки
              </button>
            </nav>
            {tab === "disk" && <>
            <h2 className="side-heading">Диски</h2>
            <div className="drive-list">
              {listedDrives.map((drive) => {
                const active = drive.path === (drivePath || demoDrive.path);
                const used = Math.max(0, drive.total - drive.free);
                const percent = drive.total ? used / drive.total * 100 : 0;
                return (
                  <button type="button" key={drive.path} className={active ? "drive active" : "drive"}
                    onClick={() => setDrivePath(drive.path)} aria-pressed={active}>
                    <span className="drive-title"><span className="drive-icon"><HardDrive size={17} /></span>
                      <strong>{drive.label}</strong></span>
                    <span className="usage-track"><span style={{ width: `${percent}%` }} /></span>
                    <span className="drive-caption">Свободно {size(drive.free)}</span>
                  </button>
                );
              })}
            </div>
            <h2 className="side-heading history-heading">История</h2>
            <div className="history">
              {history.length === 0 && <p>Здесь появятся завершённые сканирования.</p>}
              {history.map((item) => (
                <button type="button" key={item.id} className={item.id === scan.id ? "history-item active" : "history-item"}
                  onClick={() => showScan(item)} aria-pressed={item.id === scan.id}>
                  <Clock3 size={15} />
                  <span><strong title={item.root}>{item.root}</strong><small>{scanDate(item.createdAt)}</small></span>
                </button>
              ))}
            </div>
            </>}
          </div>
          <div className="privacy"><ShieldCheck size={17} /><span>Файлы остаются на устройстве</span></div>
        </aside>

        {tab === "settings" ? (
          <Appearance {...appearance} />
        ) : tab === "comparison" ? (
          <ScanComparison activeScan={scan} history={desktop ? history : demoHistory}
            onOpen={openComparedEntry} identify={(path) => findOwner(ownership, path)?.app.name} />
        ) : tab === "cleanup" ? (
          <CleanupQueue queue={queue} notice={noticePanel} identify={(path) => findOwner(ownership, path)?.app.name}
            onBrowse={() => navigate("disk")}
            onResolve={({ scanId, entry }) => setCleanupTarget({ entry, scanId, owner: findOwner(ownership, entry.path)?.app.name })} />
        ) : tab === "apps" ? (
          <Applications state={application} selectedId={appId} onSelect={setAppId} notice={noticePanel}
            onInspect={(app, index) => void inspectApp(app, index)}
            onReveal={(app, index) => void revealApp(app, index)} onSettings={() => void openWindowsSettings()}
            revealLabel={isWindows ? "Показать в Проводнике" : "Открыть папку"} />
        ) : <>
        <main className="main" aria-busy={busy}>
          <div className="page-heading">
            <div><h1>Обзор хранилища</h1><p className="volume-path" title={scan.root}><HardDrive size={16} />{scan.root}</p></div>
            {!demo && <span className="scan-date"><Clock3 size={14} />{scanDate(scan.createdAt)}</span>}
          </div>

          {noticePanel}
          {busy && (
            <div className="scan-progress" role="status" aria-live="polite">
              <span className="scan-spinner" aria-hidden="true" />
              <div><strong>{cancelling ? "Останавливаю сканирование" : "Сканирую файлы"}</strong>
                <small title={progress?.currentPath}>{progress?.currentPath || "Открываю папку…"}</small></div>
              {progress && <span className="progress-stats">{count(progress.files)} файлов · {size(progress.bytes)}</span>}
            </div>
          )}

          <div className="metrics">
            <div className="metric">
              <div><span>Учтено на диске</span><strong>{size(scan.bytes)}</strong>
                <small>{capacity ? `из ${size(capacity.total)}` : "в выбранной папке"}</small></div>
            </div>
            <div className="metric">
              <div><span>Файлы</span><strong>{count(scan.files)}</strong><small>{count(scan.folders)} папок</small></div>
            </div>
            <div className="metric">
              <div><span>Время сканирования</span><strong>{elapsed}</strong>
                <small title={scan.estimatedFiles ? `Оценка размера для ${count(scan.estimatedFiles)} файлов` : undefined}>
                  {scan.skipped ? `Пропущено: ${count(scan.skipped)}` : scan.estimatedFiles ? `Оценок: ${count(scan.estimatedFiles)}` : "Обход завершён"}
                </small></div>
            </div>
          </div>

          <section className="panel map-panel">
            <div className="panel-heading">
              <h2>Карта диска</h2>
              <span className="quiet" title={unfiltered.folder.path}>{filtering ? unfiltered.folder.name : "Крупнейшие объекты"}</span>
            </div>
            <Treemap items={unfiltered.items} selected={selected.id} onOpen={openEntry}
              totalBytes={unfiltered.folder.bytes} empty="Здесь нет объектов с ненулевым размером" />
          </section>

          <section className="panel list-panel">
            <div className="panel-heading list-heading">
              <h2>Файлы и папки</h2>
              <div className="search">
                <Search size={16} aria-hidden="true" />
                <input aria-label="Поиск по отчёту" placeholder="Поиск по отчёту" value={search}
                  onChange={(event) => { setSearch(event.target.value); setLimit(initialLimit); }} />
                {search && <IconButton label="Очистить поиск" onClick={() => { setSearch(""); setSearchKey(""); }}>
                  <X size={14} /></IconButton>}
              </div>
            </div>
            <div className="list-context">
              {filtering ? (
                <button type="button" className="text-button" onClick={() => enter(view.folder.id)}>
                  <ArrowLeft size={14} /> Сбросить фильтры <span className="quiet">· {count(view.matching)}</span>
                </button>
              ) : (
                <nav aria-label="Путь к папке" className="breadcrumbs">
                  {view.breadcrumbs.map((folder) => (
                    <span key={folder.id}><button type="button" onClick={() => enter(folder.id)}
                      title={folder.path}>{folder.name}</button><ChevronRight size={13} /></span>
                  ))}
                  <strong title={view.folder.path}>{view.folder.name}</strong>
                </nav>
              )}
            </div>
            <div className="table-scroll">
              <table>
                <thead><tr><th>Название</th><th>Категория</th><th className="numeric" aria-sort="descending">
                  <span>На диске <ArrowDown size={12} /></span></th><th className="open-column"><span className="sr-only">Действие</span></th></tr></thead>
                <tbody>
                  {view.items.map((entry) => {
                    const info = classification(entry.rule);
                    const appOwner = !demo || !desktop ? findOwner(ownership, entry.path) : undefined;
                    const Icon = entry.directory ? Folder : File;
                    return (
                      <tr key={entry.id} className={entry.id === selected.id ? "selected" : undefined}
                        onDoubleClick={() => openEntry(entry)}>
                        <td><button className="item-name" type="button" title={entry.path}
                          onClick={() => setSelectedId(entry.id)} aria-pressed={entry.id === selected.id}>
                          <Icon size={16} aria-hidden="true" /><span>{entry.name}</span></button></td>
                        <td><span className="table-category" title={appOwner ? `${info.label} · ${appOwner.app.name}` : info.label}>
                          <i style={{ "--category-color": info.color } as CSSProperties} /><span>{info.label}</span>
                          {appOwner && <small>{appOwner.app.name}</small>}</span></td>
                        <td className="numeric">{recycled.has(`${scan.id}:${entry.id}`) ? "В Корзине" : size(entry.bytes)}</td>
                        <td className="open-column">{entry.directory && (
                          <IconButton label={`Открыть папку ${entry.name}`} onClick={() => enter(entry.id)}>
                            <ChevronRight size={17} /></IconButton>
                        )}</td>
                      </tr>
                    );
                  })}
                  {view.items.length === 0 && <tr><td className="empty-row" colSpan={4}>Объекты не найдены</td></tr>}
                </tbody>
              </table>
            </div>
            {view.matching > view.items.length && (
              <div className="table-footer">
                <span>Показано {count(view.items.length)} из {count(view.matching)}</span>
                {limit < pageLimit && <button type="button" className="text-button" onClick={() => setLimit(Math.min(limit + initialLimit, pageLimit))}>
                  Показать ещё <ChevronRight size={14} /></button>}
              </div>
            )}
          </section>
        </main>

        <aside className="inspector" aria-label="Сведения об отчёте">
          <section className="panel category-panel">
            <div className="panel-heading"><div className="panel-title"><h2>По категориям</h2></div>
              <span className="quiet">Весь отчёт</span></div>
            <div className="category-chart">
              {totals.filter((item) => item.bytes > 0).map((item) => (
                <span key={item.category} style={{ "--category-color": categories[item.category]?.color ?? categories.other.color,
                  flexGrow: item.bytes } as CSSProperties} title={`${categories[item.category]?.label ?? item.category} · ${size(item.bytes)}`} />
              ))}
            </div>
            <div className="category-list">
              {totals.map((entry) => {
                const info = categories[entry.category] ?? categories.other;
                return (
                  <button type="button" key={entry.category} className={category === entry.category ? "category active" : "category"}
                    aria-pressed={category === entry.category} onClick={() => {
                      setCategory(category === entry.category ? null : entry.category);
                      setLimit(initialLimit);
                    }}>
                    <span className="category-name"><i style={{ "--category-color": info.color } as CSSProperties} />{info.label}</span>
                    <strong>{size(entry.bytes)}</strong>
                  </button>
                );
              })}
              {totals.length === 0 && <p className="quiet">Данных о файлах пока нет</p>}
            </div>
          </section>

          <section className="panel detail-panel">
            <div className="panel-heading"><h2>Сведения</h2></div>
            <div className="detail-object">
              <div className="detail-icon">
                {selected.directory ? <Folder size={21} /> : <File size={21} />}
              </div>
              <div><strong title={selected.name}>{selected.name}</strong><span>{selectedRule.label}</span></div>
            </div>
            <div className="detail-path" title={selected.path}>{selected.path}</div>
            {owner && <div className="file-owner">
              <Box size={17} />
              <div><button className="text-button" type="button" onClick={() => { setAppId(owner.app.id); navigate("apps"); }}>
                {owner.app.name}<ArrowUpRight size={13} /></button>
                <small title={evidenceLabel[owner.location.evidence]}>{roleLabel[owner.location.role]}</small></div>
            </div>}
            <dl className="detail-sizes">
              <div><dt>На диске</dt><dd>{size(selected.bytes)}</dd></div>
              <div><dt>Логический размер</dt><dd>{size(selected.logicalBytes)}</dd></div>
            </dl>
            <div className="explanation"><Info size={16} /><p>{selectedRule.detail}
              {selected.estimated && <span>Часть объёма оценена по доступным метаданным.</span>}
              {selected.shared && <span>Эти данные уже учтены по другой жёсткой ссылке.</span>}</p></div>
            <button type="button" className="button secondary reveal" disabled={selectedRecycled || !reportReady} onClick={() => void reveal()}>
              <FolderOpen size={16} /> {isWindows ? "Показать в Проводнике" : "Показать в файловом менеджере"}
              <ArrowUpRight size={14} />
            </button>
            {(!desktop || isWindows && !demo) && selected.parentId !== null
                && !["windows", "system-file", "recycle", "cloud"].includes(selected.rule) && (
              <button type="button" className="button secondary cleanup-trigger"
                disabled={!reportReady || selectedRecycled || queue.busy || selectedQueued}
                onClick={() => void queue.stage(scan.id, selected)}>
                <ListPlus size={16} /> {selectedQueued ? "Уже в очереди" : "В очередь очистки"}
              </button>
            )}
            {desktop && isWindows && !demo && !selected.directory && (
              <button type="button" className="button danger-quiet cleanup-trigger" disabled={selectedRecycled || !reportReady || queue.busy}
                onClick={() => setCleanupTarget({ entry: selected, scanId: scan.id, owner: owner?.app.name })}>
                <Trash2 size={15} />{selectedRecycled ? "Файл в Корзине" : "В Корзину"}
              </button>
            )}
          </section>
        </aside>
        </>}
      </div>
      {cleanupTarget && <FileCleanup {...cleanupTarget}
        onDismiss={() => setCleanupTarget(null)}
        onRecycled={() => {
          setRecycled((items) => new Set(items).add(`${cleanupTarget.scanId}:${cleanupTarget.entry.id}`));
          const queued = queue.files.filter(({ entry }) => entry.path === cleanupTarget.entry.path);
          if (queued.length) void queue.unstage(queued);
          setCleanupTarget(null);
          setNotice({ text: "Файл перемещён в Корзину. Чтобы обновить размеры, запусти сканирование снова." });
        }} />}
    </div>
  );
}

createRoot(document.getElementById("root")!).render(<App />);
