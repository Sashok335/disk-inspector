import { createRoot } from "react-dom/client";
import {
  ChartNoAxesCombined, PanelsTopLeft, PanelLeft, Code2, Eye, Pin, Star, Brush, Copy, Clipboard, FileSearch, Activity, ArrowDown, ArrowDownToLine, ArrowLeft, ArrowRight, ArrowUpRight, Box, ChevronDown, ChevronRight, Clock3, File,
  Folder, FolderOpen, Gamepad2, Gauge, GitCompareArrows, HardDrive, Info, ListPlus, RefreshCw, ScanLine, Search,
  Settings, ShieldCheck, Trash2, X,
} from "lucide-react";
import {
  useEffect, useEffectEvent, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type CSSProperties, type ReactNode,
} from "react";
import {
  api, categories, classification, count, demoCategories, demoDrive, demoFolder, demoFolderAt, demoHistory, demoReportFolder, demoScan,
  desktop, driveLabel, pathKey, recentReport, reportSource, scanDate, size, type CategoryTotal, type Drive, type Entry, type FolderView,
  type JournalEntry, type LibraryGame,
  type Scan,
} from "./data";
import { listen } from "@tauri-apps/api/event";
import { Analytics } from "./Analytics";
import { Growth } from "./Insights";
import { ScanIssues } from "./ScanIssues";
import { ScanSession, ScanMonitor, ScanControls, ScanShortcut } from "./ScanMonitor";
import { Developer } from "./Developer";
import { Preview, previewType } from "./Preview";
import { EntryMenu, type EntryMenuTarget } from "./EntryMenu";
import { ReviewPage, type ReviewTarget } from "./Review";
import { Treemap } from "./Treemap";
import { SunburstMap } from "./Sunburst";
import { StorageOverview } from "./StorageOverview";
import { DiskHealthDialog } from "./DiskHealth";
import { UpdatePrompt, UpdatesPanel, useUpdates } from "./Updates";
import { Inspector, ObjectDrawer } from "./Inspector";
import { Appearance, useAppearance } from "./Appearance";
import { Applications } from "./Applications";
import { FileCleanup } from "./FileCleanup";
import { ScanComparison } from "./ScanComparison";
import { CleanupQueue, useCleanupQueue } from "./CleanupQueue";
import { CleanupJournal } from "./CleanupJournal";
import { GameLibrary } from "./GameLibrary";
import { GlobalSearch } from "./GlobalSearch";
import { ProtectionSettings, useProtection } from "./Protection";
import {
  appApi, evidenceLabel, findOwner, ownerIndex, roleLabel, type InstalledApp,
} from "./applications-data";
import { useApplications, type Notice } from "./useApplications";
import "@fontsource-variable/manrope";
import { Commands, Exclusions, Overview, RankedMap, ScanQueue, savedExclusions } from "./Workspace";
import "./styles.css";
import "./workspace.css";
import "./library.css";
import "./safety.css";
import { ProfileSettings } from "./ProfileSettings";

const initialLimit = 120;
const pageLimit = 600;
const favoritesKey = "disk-inspector.favorite-paths";
function favoritesFromSettings(): string[] {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(favoritesKey) || "[]");
    return Array.isArray(saved) ? saved.filter((v): v is string => typeof v === "string" && !!v) : [];
  } catch {return [];}
}
const quickCategories = ["cache", "installers", "archives"];
const demoRoot = demoFolder(demoScan.rootId, "", null, initialLimit);
type Tab = "analytics" | "overview" | "dev" | "review" | "disk" | "apps" | "comparison" | "cleanup" | "journal" | "settings" | "search" | "games";
type ResultsTab = "analytics" | "dev" | "review" | "search" | "comparison";
type FolderStep = { scanId: number; folderId: number };
type FolderTrail = { back: FolderStep[]; forward: FolderStep[] };
const compactViewport = window.matchMedia("(max-width: 1040px)");
const subscribeToViewport = (notify: () => void) => {
  compactViewport.addEventListener("change", notify);
  return () => compactViewport.removeEventListener("change", notify);
};
const tabLabels: Record<Tab, string> = {
  analytics: "Аналитика", overview: "Мои диски", dev: "Разработка", review: "Рекомендации", disk: "Хранилище", apps: "Приложения", comparison: "Сравнение", cleanup: "Очистка",
  journal: "Журнал очистки", settings: "Настройки", search: "Поиск по дискам", games: "Игры",
};

function Brand({ compact = false }: { compact?: boolean }) {
  return <div className={`app-title${compact ? " compact-brand" : " sidebar-brand"}`}>
    <span className="app-logo" aria-hidden="true"><i /><i /><i /></span><span>Disk Inspector</span>
  </div>;
}

function message(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}

function IconButton({ label, children, onClick, disabled, shortcut }: {
  label: string;
  children: ReactNode;
  onClick: () => void;
  disabled?: boolean;
  shortcut?: string;
}) {
  return <button className="icon-button" type="button" onClick={onClick} disabled={disabled}
    title={label} aria-label={label} aria-keyshortcuts={shortcut}>{children}</button>;
}

const interruptedKey = "disk-inspector.unfinished-scans";
function interruptedScans(): string[] {
  try {
    const paths: unknown = JSON.parse(localStorage.getItem(interruptedKey) ?? "[]");
    return Array.isArray(paths) ? paths.filter((p): p is string => typeof p === "string" && !!p.trim()) : [];
  } catch { return []; }
}
function rememberScans(paths: string[]) {
  try {
    if (paths.length) localStorage.setItem(interruptedKey, JSON.stringify(paths));
    else localStorage.removeItem(interruptedKey);
  } catch { /* Storage restrictions should not prevent a scan. */ }
}

function App() {
  const appearance = useAppearance();
  const updates = useUpdates();
  const [drives, setDrives] = useState<Drive[]>(desktop ? [] : [demoDrive]);
  const [healthVolume, setHealthVolume] = useState<Drive | null>(null);
  const [targetPath, setTargetPath] = useState(desktop ? "" : demoDrive.path);
  const target = useRef({ path: targetPath, followLatest: true });
  const [loadingStorage, setLoadingStorage] = useState(desktop);
  const [refreshingDrives, setRefreshingDrives] = useState(false);
  const driveRequest = useRef<Promise<Drive[]> | null>(null);
  const [history, setHistory] = useState<Scan[]>([]);
  const [pinning,setPinning]=useState(false);
  const [favorites,setFavorites]=useState(favoritesFromSettings);
  const [preview,setPreview]=useState<{ scanId:number; entry:Entry } | null>(null);
  const [pairKey,setPairKey]=useState(0);
  const [sampleRevision,setSampleRevision]=useState(0);
  const [lastRun, setLastRun] = useState<Scan | null>(null);
  const historyDialog = useRef<HTMLDialogElement>(null);
  const clearInFlight = useRef(false);
  const [clearingHistory, setClearingHistory] = useState(false);
  const [historyStatus, setHistoryStatus] = useState<{ text: string; error?: boolean } | null>(null);
  const [activeReport, setActiveReport] = useState<Scan | null>(desktop ? null : demoScan);
  const [folderId, setFolderId] = useState(demoScan.rootId);
  const [folderTrail, setFolderTrail] = useState<FolderTrail>({ back: [], forward: [] });
  const folderVisit = useRef(0);
  const mapLocation = useRef<HTMLButtonElement>(null);
  const focusFolder = useRef<number | null>(null);
  const [viewResult, setViewResult] = useState<{ key: string; folder: FolderView } | null>(null);
  const [mapResult, setMapResult] = useState<{ key: string; folder?: FolderView; error?: string } | null>(null);
  const [mapRetry, setMapRetry] = useState(0);
  const [viewFailure, setViewFailure] = useState<{ key: string; message: string } | null>(null);
  const [viewRetry, setViewRetry] = useState(0);
  const [categoryResult, setCategoryResult] = useState<{ report: number; totals: CategoryTotal[]; error: string | null } | null>(null);
  const [menu, setMenu] = useState<EntryMenuTarget | null>(null);
  const [reviewTarget, setReviewTarget] = useState<ReviewTarget | null>(null);
  const [reviewing, setFinding] = useState(false);
  const [analyzing,setAnalyzing] = useState(false);
  const finding = reviewing || analyzing;
  const [marks, setMarks] = useState(new Set<number>());
  const anchor = useRef<number | null>(null);
  const [pickedEntry, setPickedEntry] = useState<Entry | null>(null);
  const [drawerOpen, setDrawerOpen] = useState(false);
  const compact = useSyncExternalStore(subscribeToViewport, () => compactViewport.matches);
  const [search, setSearch] = useState("");
  const [searchKey, setSearchKey] = useState("");
  const [category, setCategory] = useState<string | null>(null);
  const [limit, setLimit] = useState(initialLimit);
  const [session, setSession] = useState<ScanSession | null>(null);
  const scanningPath = session?.path ?? null;
  const [backgroundScanId, setBackgroundScanId] = useState<number | null>(null);
  const [notice, setNotice] = useState<Notice>(null);
  const [cleanupTarget, setCleanupTarget] = useState<{ entry: Entry; scanId: number; owner?: string; queueToken?: string } | null>(null);
  const movedPaths=useRef(new Map<string,string>());
  const [recycled, setRecycled] = useState<Set<string>>(() => new Set());
  const protection = useProtection();
  const [demoJournal, setDemoJournal] = useState<JournalEntry[]>([]);
  const journalId = useRef(0);
  const queue = useCleanupQueue(setNotice, (files) => {
    for(const file of files) movedPaths.current.set(file.scanId+":"+file.entry.id, pathKey(file.entry.path));
    setRecycled((items) => new Set([...items, ...files.map(({ scanId, entry }) => `${scanId}:${entry.id}`)]));
  }, protection.matches, (entries) => {
    const newEntries = entries.map((entry) => ({ ...entry, id: ++journalId.current })).reverse();
    setDemoJournal((previous) => [...newEntries, ...previous]);
  });
  const [tab, setTab] = useState<Tab>(desktop ? "overview" : "disk");
  const currentTab = useRef<Tab>(tab);
  const [pendingScans, setPendingScans] = useState<string[]>([]);
  const [interrupted, setInterrupted] = useState(() => desktop ? interruptedScans() : []);
  const tracking = useRef(false);
  useEffect(() => {
    if (!desktop) return;
    if (scanningPath || pendingScans.length) {
      tracking.current = true;
      rememberScans(scanningPath ? [scanningPath, ...pendingScans] : pendingScans);
      setInterrupted(prev => prev.length ? [] : prev);
    } else if (tracking.current) {
      rememberScans([]);
      tracking.current = false;
    }
  }, [scanningPath, pendingScans]);
  const [scanErrors, setScanErrors] = useState<string[]>([]);
  const [exclusions, setExclusions] = useState(savedExclusions);
  const [commands, setCommands] = useState(false);
  const [folded, setFolded] = useState(()=>{
    try { return localStorage.getItem("disk-inspector.folded")==="yes"; } catch { return false; }
  });
  function toggleSidebar() {
    setFolded(!folded);
    try { localStorage.setItem("disk-inspector.folded",folded?"no":"yes"); } catch { /* Session only */ }
  }
  useEffect(()=>{
    function shortcut(e:KeyboardEvent) {
      if (!(e.ctrlKey || e.metaKey) || e.code!=="KeyK" || e.altKey || e.shiftKey) return;
      e.preventDefault();
      if (!document.querySelector("dialog[open]")) { setMenu(null); setCommands(true); }
    }
    window.addEventListener("keydown",shortcut);
    return ()=>window.removeEventListener("keydown",shortcut);
  },[]);
  const [openedResults, setOpenedResults] = useState<Partial<Record<ResultsTab, boolean>>>({});
  const [reportBack, setReportBack] = useState<ResultsTab | null>(null);
  const reportReturnButton = useRef<HTMLButtonElement>(null);
  const resultsPosition = useRef<Partial<Record<ResultsTab, { top: number; opener: HTMLElement | null }>>>({});
  const [appId, setAppId] = useState<string | null>(null);
  const [picking, setPicking] = useState(false);
  const scanInFlight = useRef(false);
  const application = useApplications(setNotice, !loadingStorage || tab === "apps", tab === "apps");
  const ownership = useMemo(() => ownerIndex(application.catalog.apps), [application.catalog.apps]);
  const scan = activeReport ?? demoScan;
  const knownReports = desktop ? history : demoHistory;
  const isAvailable = (step: FolderStep) => knownReports.some(({ id }) => id === step.scanId);
  const canGoBack = folderTrail.back.some(isAvailable);
  const canGoForward = folderTrail.forward.some(isAvailable);
  const demo = activeReport !== null && scan.id <= 0;
  const busy = scanningPath !== null;
  const showingDemo = tab === "disk" ? demo : !desktop;
  const mapKey = `${scan.id}:${folderId}`;
  const mapLoadKey = `${mapKey}:${mapRetry}`;
  const filtering = searchKey.trim().length > 0 || category !== null;
  const useMapRows = !filtering && limit === initialLimit;
  const viewKey = JSON.stringify([mapKey, searchKey.trim(), category, limit, viewRetry]);
  const mapLoad = mapResult?.key === mapLoadKey ? mapResult : null;
  const unfiltered = mapLoad?.folder ?? null;
  const rows = useMapRows ? unfiltered : viewResult?.key === viewKey ? viewResult.folder : null;
  const reportReady = activeReport !== null && rows !== null && search.trim() === searchKey.trim();
  const view = reportReady ? rows : demoRoot;
  const mapFolderPath = unfiltered && (unfiltered.folder.id === scan.rootId ? reportSource(scan) : unfiltered.folder.path);
  const largest = unfiltered?.largestFolders ?? [];
  const viewError = useMapRows ? mapLoad?.error : viewFailure?.key === viewKey ? viewFailure.message : null;
  const reportCategories = categoryResult?.report === scan.id ? categoryResult : null;
  const totals = demo ? demoCategories : reportCategories?.totals ?? [];
  const totalsReady = demo || (reportCategories !== null && reportCategories.error === null);
  const selected = reportReady ? pickedEntry : null;
  const selectedRule = selected && classification(selected.rule);
  const owner = selected && (!demo || !desktop) ? findOwner(ownership, selected.path) : undefined;
  const selectedRecycled = selected !== null && recycled.has(`${scan.id}:${selected.id}`);
  const selectedQueued = selected !== null && queue.files.some(({ entry }) => entry.path === selected.path);
  const selectedProtection = selected && protection.matches(selected.path);
  const showingDrawer = tab === "disk" && compact && drawerOpen && selected !== null;

  function clearSelection() {
    setMarks(new Set());
    anchor.current = null;
    setMenu(null);
    setPickedEntry(null);
    setDrawerOpen(false);
  }

  function toggleCategory(key: string) {
    setCategory((current) => current === key ? null : key);
    clearSelection();
    setLimit(initialLimit);
  }

  function showScan(next: Scan | null, path = next ? reportSource(next) : "", followLatest = false,
    folder?: { id?: number; preserveTrail?: boolean }) {
    target.current = { path, followLatest };
    setTargetPath(path);
    setActiveReport(next);
    const rootId = next?.rootId ?? demoScan.rootId;
    const initialFolder = folder?.id ?? rootId;
    if (!folder?.preserveTrail) {
      setFolderTrail({ back: next && initialFolder !== rootId ? [{ scanId: next.id, folderId: rootId }] : [], forward: [] });
    }
    showFolder(initialFolder);
  }

  useLayoutEffect(() => {
    const position = tab === "analytics" || tab === "dev" || tab === "review" || tab === "search" || tab === "comparison" ? resultsPosition.current[tab] : undefined;
    window.scrollTo(0, position?.top ?? 0);
    if (position?.opener?.isConnected && position.opener.getClientRects().length) {
      position.opener.focus({ preventScroll: true });
    } else if (position?.opener) {
      document.querySelector<HTMLElement>(".results-view:not([hidden]) h1")?.focus({ preventScroll: true });
    }
    if (tab === "disk") reportReturnButton.current?.focus({ preventScroll: true });
  }, [tab]);

  useEffect(() => {
    if (!desktop) return;
    let active = true;
    void Promise.allSettled([loadDrives(), api.history()]).then(([devices, reports]) => {
      if (!active) return;
      const volumes = devices.status === "fulfilled" ? devices.value : [];
      const items = reports.status === "fulfilled" ? reports.value : [];
      const problems = [devices, reports].flatMap((result) => result.status === "rejected" ? [message(result.reason)] : []);
      setHistory(items);
      const drivePaths = new Map(volumes.map(({ path }) => [pathKey(path), path]));
      const initial = items.find((report) => drivePaths.has(pathKey(reportSource(report)))) ?? null;
      const initialPath = initial ? drivePaths.get(pathKey(reportSource(initial))) : volumes[0]?.path;
      showScan(initial, initialPath ?? "", true);
      setLoadingStorage(false);
      if (problems.length) setNotice({ text: problems.join(" · "), error: true });
    });
    return () => { active = false; };
  }, []);

  useEffect(() => {
    const timer = window.setTimeout(() => setSearchKey(search), 200);
    return () => window.clearTimeout(timer);
  }, [search]);

  useEffect(() => {
    if (!activeReport || activeReport.id <= 0 || history.some(({ id }) => id === activeReport.id)) return;
    const remaining = recentReport(history, targetPath);
    showScan(remaining, targetPath, true);
    setNotice({ text: remaining ? "Этот отчёт вышел из истории. Открыт последний доступный результат."
      : "Этот отчёт вышел из истории. Запусти сканирование выбранного пути снова." });
  }, [activeReport, history, targetPath]);

  useEffect(() => {
    if (!activeReport || demo) return;
    let active = true;
    void api.categories(scan.id).then((items) => {
      if (active) setCategoryResult({ report: scan.id, totals: items, error: null });
    }).catch((error: unknown) => {
      if (active) setCategoryResult({ report: scan.id, totals: [], error: message(error) });
    });
    return () => { active = false; };
  }, [activeReport, demo, scan.id]);

  useEffect(() => {
    if (!activeReport) return;
    let active = true;
    const request = demo ? demoReportFolder(scan.id, folderId, "", null, initialLimit)
      : api.folder(scan.id, folderId, "", null, initialLimit);
    void Promise.resolve(request).then((folder) => {
      if (active) setMapResult({ key: mapLoadKey, folder });
    }).catch((error: unknown) => {
      if (active) setMapResult({ key: mapLoadKey, error: message(error) });
    });
    return () => { active = false; };
  }, [activeReport, demo, scan.id, folderId, mapLoadKey]);

  useEffect(() => {
    if (!activeReport || useMapRows) return;
    let active = true;
    const request = demo ? demoReportFolder(scan.id, folderId, searchKey, category, limit)
      : api.folder(scan.id, folderId, searchKey, category, limit);
    void Promise.resolve(request).then((folder) => {
      if (!active) return;
      setViewFailure(null);
      setViewResult({ key: viewKey, folder });
    }).catch((error: unknown) => {
      if (active) setViewFailure({ key: viewKey, message: message(error) });
    });
    return () => { active = false; };
  }, [activeReport, demo, scan.id, folderId, searchKey, category, limit, viewKey, useMapRows]);

  useLayoutEffect(() => {
    if (unfiltered && unfiltered.folder.id === focusFolder.current) {
      focusFolder.current = null;
      mapLocation.current?.focus();
    }
  }, [unfiltered]);

  function showFolder(folder: number, changed = true) {
    if (changed) folderVisit.current++;
    setFolderId(folder);
    setSearch("");
    setSearchKey("");
    setCategory(null);
    clearSelection();
    setLimit(initialLimit);
  }

  function enter(folder: number) {
    if (activeReport && folder !== folderId) {
      setFolderTrail(({ back }) => ({ back: [...back.filter(isAvailable), { scanId: scan.id, folderId }], forward: [] }));
    }
    showFolder(folder, folder !== folderId);
  }

  function stepFolder(direction: keyof FolderTrail) {
    const steps = folderTrail[direction].filter(isAvailable);
    const step = steps.pop();
    const report = step && knownReports.find(({ id }) => id === step.scanId);
    if (!step || !report || !activeReport) return;
    const opposite = direction === "back" ? "forward" : "back";
    const nextTrail = { ...folderTrail };
    nextTrail[direction] = steps;
    nextTrail[opposite] = [...folderTrail[opposite].filter(isAvailable), { scanId: scan.id, folderId }];
    setFolderTrail(nextTrail);
    if (report.id === activeReport.id) showFolder(step.folderId);
    else showScan(report, reportSource(report), false, { id: step.folderId, preserveTrail: true });
  }

  const folderShortcut = useEffectEvent((direction: keyof FolderTrail) => {
    if (!document.querySelector("dialog[open]")) stepFolder(direction);
  });

  useEffect(() => {
    if (tab !== "disk") return;
    function preventMouseNavigation(event: MouseEvent) {
      if (event.button === 3 || event.button === 4) event.preventDefault();
    }
    function onMouseUp(event: MouseEvent) {
      if (event.button !== 3 && event.button !== 4) return;
      event.preventDefault();
      folderShortcut(event.button === 3 ? "back" : "forward");
    }
    function onKeyDown(event: KeyboardEvent) {
      if (!event.altKey || event.ctrlKey || event.metaKey || event.shiftKey
          || (event.key !== "ArrowLeft" && event.key !== "ArrowRight")) return;
      event.preventDefault();
      if (!event.repeat) folderShortcut(event.key === "ArrowLeft" ? "back" : "forward");
    }
    window.addEventListener("mousedown", preventMouseNavigation, true);
    window.addEventListener("auxclick", preventMouseNavigation, true);
    window.addEventListener("mouseup", onMouseUp, true);
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      window.removeEventListener("mousedown", preventMouseNavigation, true);
      window.removeEventListener("auxclick", preventMouseNavigation, true);
      window.removeEventListener("mouseup", onMouseUp, true);
      window.removeEventListener("keydown", onKeyDown, true);
    };
  }, [tab]);

  function openFolder(folder: number) {
    if (folder !== folderId) focusFolder.current = folder;
    enter(folder);
  }

  function openEntry(entry: Entry) {
    if (entry.directory) openFolder(entry.id);
    else selectEntry(entry);
  }

  function openRingEntry(entry: Entry) {
    if (!entry.directory && entry.parentId !== null && entry.parentId !== folderId) enter(entry.parentId);
    openEntry(entry);
  }

  function selectEntry(entry: Entry) {
    setPickedEntry(entry);
    setDrawerOpen(compact);
  }

  function chooseDrive(drive: Drive) {
    const report = recentReport(desktop ? history : demoHistory, drive.path);
    setNotice(null);
    showScan(report, drive.path, true);
  }

  function loadDrives() {
    if (!driveRequest.current) {
      setRefreshingDrives(true);
      driveRequest.current = api.drives().then((volumes) => {
        setDrives(volumes);
        return volumes;
      }).finally(() => {
        driveRequest.current = null;
        setRefreshingDrives(false);
      });
    }
    return driveRequest.current;
  }

  useEffect(() => {
    if (!desktop) return;
    let timer: number | undefined;
    function focused() {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => void refreshDrives(false), 350);
    }
    window.addEventListener("focus", focused);
    return () => { window.removeEventListener("focus", focused); window.clearTimeout(timer); };
  }, []);

  async function refreshDrives(reportError = true) {
    if (!desktop) return;
    try { await loadDrives(); }
    catch (error) { if (reportError) setNotice({ text: message(error), error: true }); }
  }

  async function startScan(path: string, fromMap = false, queued = false) {
    if (!desktop) {
      setNotice({ text: "Сканирование доступно в приложении Disk Inspector. Здесь открыта демонстрация." });
      return;
    }
    if (scanInFlight.current || clearInFlight.current) return;
    scanInFlight.current = true;
    setNotice(null);
    const previous = activeReport && pathKey(reportSource(activeReport)) === pathKey(path)
      ? activeReport : recentReport(history, path);
    const job = new ScanSession(path, previous);
    setSession(job);
    const switched = !fromMap && (previous?.id !== activeReport?.id || pathKey(targetPath) !== pathKey(path));
    const priorTarget = target.current;
    if (switched) showScan(previous, path, true);
    const scanView = target.current;
    const visit = folderVisit.current;
    function restoreOnAbort() {
      if (!switched || target.current !== scanView || folderVisit.current !== visit) return;
      showScan(activeReport, priorTarget.path, priorTarget.followLatest, {id: folderId});
      setFolderTrail(folderTrail);
    }
    try {
      const result = await api.scan(path, job.id, job.update, appearance.scanLoad === "gentle", appearance.incremental,
        appearance.scanLoad === "adaptive", exclusions);
      if (result) {
        setLastRun(result);
        const stillFollowing = (target.current === scanView
          || target.current.followLatest && pathKey(target.current.path) === pathKey(path)) && (!fromMap || folderVisit.current === visit);
        setSampleRevision(n=>n+1);
        setHistory(reports => {
          if (reports.some(r=>r.id===result.id)) return reports;
          let regular=0;
          return [result,...reports].filter(item=>item.pinned || ++regular<=8);
        });
        if (result.reused) {
          setRecycled((items) => new Set([...items].filter((key) => !key.startsWith(`${result.id}:`))));
          setNotice({ text: `Отчёт совпал с предыдущим · ${path}` });
        } else {
          if (!stillFollowing || currentTab.current !== "disk") setBackgroundScanId(result.id);
        }
        if (stillFollowing && (!result.reused || result.id !== activeReport?.id || target.current !== scanView)) {
          showScan(result, reportSource(result), true, { preserveTrail: fromMap });
        }
        void refreshDrives(false);
      } else {
        restoreOnAbort();
        setNotice({ text: `Сканирование остановлено · ${path}` });
      }
    } catch (error) {
      restoreOnAbort();
      void refreshDrives(false);
      if (queued) setScanErrors(errors=>[...errors,path+" · "+message(error)]);
      else setNotice({ text: message(error), error: true });
    } finally {
      scanInFlight.current = false;
      job.finish();
      setSession(null);
    }
  }

  async function togglePin(report: Scan) {
    if (pinning || busy || finding || clearingHistory) return;
    setPinning(true);
    try {
      const remaining=await api.pin(report.id,!report.pinned);
      setHistory(remaining);
      setNotice({ text: report.pinned ? "Отчёт откреплён. При следующем изменении останутся восемь последних обычных отчётов." : "Отчёт закреплён и сохранится при следующих сканированиях." });
    } catch (error) {setNotice({error:true,text:message(error)});}
    finally {setPinning(false);}
  }

  function favorite(path:string) {
    return favorites.some(f=>pathKey(f)===pathKey(path));
  }
  function toggleFavorite(path:string) {
    const paths=favorite(path) ? favorites.filter(f=>pathKey(f)!==pathKey(path)) : [...favorites,path];
    try { localStorage.setItem(favoritesKey,JSON.stringify(paths)); setFavorites(paths); }
    catch {setNotice({text:"Не удалось сохранить избранное.",error:true});}
  }

  function enqueue(paths:string[]) {
    if (!paths.length) return;
    navigate("disk");
    if (!desktop) { void startScan(paths[0]); return; }
    setPendingScans(current=>{
      const seen = new Set([...current,scanningPath ?? ""].map(pathKey));
      const next = [...current];
      for (const path of paths) {
        if (!seen.has(pathKey(path))) next.push(path);
        seen.add(pathKey(path));
      }
      return next;
    });
  }
  const runNext = useEffectEvent(()=>{
    if (scanInFlight.current || clearInFlight.current || !pendingScans.length) return;
    setPendingScans(paths=>paths.slice(1));
    void startScan(pendingScans[0], false, true);
  });
  useEffect(()=>{
    if (!busy && !finding && !loadingStorage && !clearingHistory && !queue.busy && !picking && !healthVolume && pendingScans.length) runNext();
  },[pendingScans,busy,finding,loadingStorage,clearingHistory,queue.busy,picking,healthVolume]);

  const dropped = useEffectEvent((paths:string[])=>{
    if (!document.querySelector("dialog[open]")) enqueue(paths);
  });
  useEffect(()=>{
    if (!desktop) return;
    const off=listen<{paths:string[]}>("tauri://drag-drop",e=>dropped(e.payload.paths));
    return ()=>{void off.then(dispose=>dispose());};
  },[]);

  async function clearHistory() {
    if (!desktop || !history.length || scanInFlight.current || clearInFlight.current || queue.busy) return;
    clearInFlight.current = true;
    setClearingHistory(true);
    setHistoryStatus(null);
    try {
      const deleted = await api.clearHistory();
      setHistory([]);
      setInterrupted([]);
      rememberScans([]);
      setLastRun(null);
      setBackgroundScanId(null);
      setReportBack(null);
      movedPaths.current.clear();
      setRecycled(new Set());
      showScan(null, target.current.path, true);
      setHistoryStatus({ text: `История сканов очищена · отчётов удалено: ${count(deleted)}` });
      setNotice({ text: "История сканов очищена." });
    } catch (error) {
      const failure = { text: message(error), error: true };
      setHistoryStatus(failure);
      setNotice(failure);
    } finally {
      setClearingHistory(false);
      clearInFlight.current = false;
    }
  }

  function scanSelectedPath() {
    void (targetPath ? startScan(targetPath) : chooseFolder());
  }

  function rescan(path: string) {
    navigate("disk");
    void startScan(path);
  }

  async function chooseFolder() {
    if (!desktop) {
      navigate("disk");
      setNotice({ text: "Выбор папки доступен в приложении Disk Inspector." });
      return;
    }
    if (picking || clearInFlight.current) return;
    setPicking(true);
    try {
      const paths = await api.pickFolders();
      if (paths) enqueue(paths);
    } catch (error) {
      setNotice({ text: message(error), error: true });
    } finally {
      setPicking(false);
    }
  }

  async function reveal() {
    if (!selected) return;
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

  async function revealFolder(path: string) {
    if (!desktop) {
      setNotice({ text: "Эта папка откроется в Проводнике в версии для Windows." });
      return;
    }
    try { await api.revealFolder(path); }
    catch (error) { setNotice({ text: message(error), error: true }); }
  }

  function navigate(next: Tab, opener: HTMLElement | null = null) {
    const previous = currentTab.current;
    if (next === previous) return;
    setMenu(null);
    if (previous === "analytics" || previous === "dev" || previous === "review" || previous === "search" || previous === "comparison") {
      resultsPosition.current[previous] = { top: window.scrollY, opener };
    }
    if (next === "analytics" || next === "dev" || next === "review" || next === "search" || next === "comparison") {
      setOpenedResults((opened) => opened[next] ? opened : { ...opened, [next]: true });
    }
    if (previous === "disk") {
      setReportBack(null);
      setDrawerOpen(false);
    }
    currentTab.current = next;
    setTab(next);
    setNotice(null);
  }

  function openResult(report: Scan, entry: Entry, opener: HTMLElement) {
    const source = currentTab.current;
    if (source !== "analytics" && source !== "dev" && source !== "review" && source !== "search" && source !== "comparison") return;
    showScan(report, undefined, false, { id: entry.directory ? entry.id : entry.parentId ?? report.rootId });
    selectEntry(entry);
    setReportBack(source);
    navigate("disk", opener);
  }

  function inspectGame(game: LibraryGame) {
    const report = (desktop ? history : demoHistory).find(({ id }) => id === game.report?.scanId);
    if (game.report && report) {
      showScan(report, undefined, false, { id: game.report.folderId });
      navigate("disk");
    } else if (!scanInFlight.current) {
      navigate("disk");
      void startScan(game.path);
    }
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
    const intent = target.current;
    try {
      const locationId = activeReport && !demo ? await appApi.folder(app.id, index, scan.id) : null;
      if (target.current !== intent || currentTab.current !== "apps") return;
      if (locationId == null && (scanInFlight.current || picking)) {
        setNotice({ text: "Дождись завершения текущего сканирования или останови его в разделе «Хранилище»." });
        return;
      }
      navigate("disk");
      if (locationId == null) await startScan(location.path);
      else enter(locationId);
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

  const capacity = drives.find((drive) => pathKey(drive.path) === pathKey(targetPath));
  const volumeTotal = capacity?.total;
  const volumeFree = capacity?.free;
  const activeVolume = capacity ?? drives.filter((drive) => {
    const volumeKey = pathKey(drive.path);
    return pathKey(targetPath).startsWith(volumeKey === "/" ? volumeKey : `${volumeKey}/`);
  }).sort((a, b) => b.path.length - a.path.length)[0];
  const isWindows = navigator.userAgent.includes("Windows") || !desktop;
  const scanningSelected = scanningPath !== null && pathKey(scanningPath) === pathKey(targetPath);
  const live = !!(scanningPath && (scanningSelected || pathKey(scanningPath)===pathKey(mapFolderPath ?? "")));
  const prior = knownReports.find(r=>r.root===scan.root && r.id<scan.id);
  const summaryReport = activeReport && (lastRun?.id === activeReport.id ? lastRun : activeReport);
  const duration = summaryReport?.durationMs ?? 0;
  const elapsed = duration < 1000
    ? `${count(duration)} мс`
    : `${count(Math.round(duration / 1000))} с`;
  const scanLabel = !targetPath ? "Выбрать папку"
    : capacity && /^[A-Z]:[\\/]*$/i.test(capacity.path) ? `Сканировать ${driveLabel(capacity.path)}`
    : activeReport ? "Пересканировать папку" : "Сканировать папку";
  const scanActions = session ? <ScanControls session={session} queued={pendingScans.length>0}/> : <>
    <button type="button" className="button primary" disabled={finding || picking || loadingStorage}
      title={targetPath || undefined} onClick={scanSelectedPath}>
      {targetPath ? <ScanLine size={17} aria-hidden="true" /> : <FolderOpen size={16} aria-hidden="true" />} {scanLabel}
    </button>
    {targetPath && <button type="button" className="button secondary" onClick={() => void chooseFolder()}
      disabled={finding || busy || picking || loadingStorage}><FolderOpen size={16} aria-hidden="true" /> Выбрать папку</button>}
  </>;
  const driveList = <>
    <div className="drive-heading">
      <h2 className={activeReport ? "side-heading" : undefined}>{activeReport ? "Диски" : "Что сканировать?"}</h2>
      {desktop && <IconButton label="Обновить список дисков" disabled={loadingStorage || refreshingDrives}
        onClick={() => void refreshDrives()}><RefreshCw size={15} aria-hidden="true" /></IconButton>}
    </div>
    <div className="drive-list">
      {loadingStorage && <p className="quiet" role="status">Получаю список дисков…</p>}
      {!loadingStorage && drives.length === 0 && <p className="quiet">Доступных дисков нет. Можно выбрать папку.</p>}
      {drives.map((drive) => {
        const active = pathKey(drive.path) === pathKey(activeVolume?.path ?? "");
        const { total, free } = drive;
        const percent = total && free !== null ? Math.min(100, Math.max(0, total - free) * 100 / total) : null;
        return (
          <div className={active ? "drive-card active" : "drive-card"} key={drive.path}>
            <button type="button" className="drive" title={drive.path}
              onClick={() => chooseDrive(drive)} aria-pressed={active}>
              <span className="drive-title"><span className="drive-icon"><HardDrive size={17} aria-hidden="true" /></span>
                <strong>{drive.label}</strong></span>
              {percent !== null && <span className="usage-track"><span style={{ width: `${percent}%` }} /></span>}
              <span className="drive-caption">{free === null ? "Свободное место неизвестно" : `Свободно ${size(free)}`}</span>
            </button>
            {isWindows && /^[A-Z]:/i.test(drive.path) && <button type="button" className="drive-health"
              aria-haspopup="dialog" aria-label={`Состояние диска ${driveLabel(drive.path)}`} onClick={() => setHealthVolume(drive)}>
              <Activity size={14} aria-hidden="true" /> Состояние
            </button>}
          </div>
        );
      })}
    </div>
  </>;
  const largestFolders = largest.length > 0 && <section className="panel largest-folders">
    <div className="panel-heading"><h2>Крупнейшие папки</h2></div>
    <ul>{largest.map((entry) => <li key={entry.id}>
      <button type="button" title={entry.path} onContextMenu={e => context(e, entry)} onClick={() => openFolder(entry.id)}>
        <Folder size={16} aria-hidden="true" /><span>{entry.name}</span>
        <strong>{size(entry.bytes)}</strong><ChevronRight size={14} aria-hidden="true" />
      </button>
    </li>)}</ul>
  </section>;
  const noticeAction = notice?.action;
  const noticePanel = notice && (
    <div className={notice.error ? "notice error" : "notice"} role={notice.error ? "alert" : "status"}>
      <Info size={17} /><span>{notice.text}</span>
      {noticeAction?.kind === "queue" && tab !== "cleanup" && <button className="text-button" type="button" onClick={() => navigate("cleanup")}>
        К очереди <ChevronRight size={14} />
      </button>}
      {noticeAction?.kind === "rescan" && <button className="text-button" type="button" disabled={finding || busy || picking || loadingStorage}
        title={noticeAction.path} onClick={() => rescan(noticeAction.path)}><ScanLine size={16} /> Пересканировать</button>}
      <IconButton label="Закрыть сообщение" onClick={() => setNotice(null)}><X size={15} /></IconButton>
    </div>
  );
  const backgroundReport = history.find(({ id }) => id === backgroundScanId && id !== activeReport?.id);
  const detailsPanel = (
    <section className="panel detail-panel">
      <div className="panel-heading">
        <h2 id="selected-object-heading">Выбранный объект</h2>
        {compact && <IconButton label="Закрыть сведения" onClick={() => setDrawerOpen(false)}><X size={17} /></IconButton>}
      </div>
      {selected && selectedRule ? <>
        {showingDrawer && noticePanel}
        <div className="detail-object">
          <div className="detail-icon">{selected.directory ? <Folder size={21} /> : <File size={21} />}</div>
          <div><strong title={selected.name}>{selected.name}</strong><span>{selectedRule.label}</span></div>
        </div>
        <div className="detail-path" title={selected.path}>{selected.path}</div>
        {owner && <div className="file-owner"><Box size={17} />
          <div><button className="text-button" type="button" onClick={() => { setAppId(owner.app.id); navigate("apps"); }}>
            {owner.app.name}<ArrowUpRight size={13} /></button>
            <small title={evidenceLabel[owner.location.evidence]}>{roleLabel[owner.location.role]}</small></div>
        </div>}
        <dl className="detail-sizes">
          <div><dt>На диске</dt><dd>{size(selected.bytes)}</dd></div>
          <div><dt>Логический размер</dt><dd>{size(selected.logicalBytes)}</dd></div>
        </dl>
        {previewType(selected) && <button type="button" className="button secondary reveal" disabled={selectedRecycled}
          onClick={()=>setPreview({scanId:scan.id,entry:selected})}><Eye size={16}/>Предпросмотр</button>}
        <div className="explanation"><Info size={16} /><p>{selectedRule.detail}
          {selected.estimated && <span>Часть объёма оценена по доступным метаданным.</span>}
          {selected.shared && <span>Эти данные уже учтены по другой жёсткой ссылке.</span>}</p></div>
        {compact && selected.directory && selected.id !== folderId && <button type="button" className="button secondary reveal"
          disabled={selectedRecycled} onClick={() => enter(selected.id)}><FolderOpen size={16} /> Открыть в отчёте<ChevronRight size={14} /></button>}
        <button type="button" className="button secondary reveal" disabled={selectedRecycled} onClick={() => void reveal()}>
          <FolderOpen size={16} /> {isWindows ? "Показать в Проводнике" : "Показать в файловом менеджере"}
          <ArrowUpRight size={14} />
        </button>
        {selectedProtection ? <div className="file-protected" title={selectedProtection}><ShieldCheck size={16} />
          <button type="button" className="text-button" onClick={() => navigate("settings")}>Защищено от очистки</button></div>
        : selected.directory && (!desktop || !demo) && <button type="button" className="button secondary cleanup-trigger"
          disabled={queue.busy || protection.busy} onClick={() => {
            void protection.change(selected.path, true).then((ok) => {
              if (ok) setNotice({ text: `Папка защищена · ${selected.path}` });
              else navigate("settings");
            });
          }}><ShieldCheck size={16} /> Защитить папку</button>}
        {(!desktop || isWindows && !demo) && selected.parentId !== null
            && !selectedProtection && !["windows", "system-file", "recycle", "cloud"].includes(selected.rule) && (
          <button type="button" className="button secondary cleanup-trigger"
            disabled={selectedRecycled || queue.busy || selectedQueued}
            onClick={() => void queue.stage(scan.id, selected, reportSource(scan))}>
            <ListPlus size={16} /> {selectedQueued ? "Уже в очереди" : selected.directory ? "Добавить файлы из папки" : "В очередь очистки"}
          </button>
        )}
        {desktop && isWindows && !demo && !selected.directory && !selectedProtection
            && !["windows", "system-file", "recycle", "cloud"].includes(selected.rule) && (
          <button type="button" className="button danger-quiet cleanup-trigger" disabled={selectedRecycled || selectedQueued || queue.busy}
            onClick={() => setCleanupTarget({ entry: selected, scanId: scan.id, owner: owner?.app.name })}>
            <Trash2 size={15} />{selectedRecycled ? "Файл в Корзине" : "В Корзину"}
          </button>
        )}
      </> : <p className="detail-empty" role="status">{viewError ? "Папка недоступна" : !reportReady
        ? "Загружаю список…" : view.items.length ? "Выбери файл или папку, чтобы увидеть сведения." : "В списке нет объектов для выбора."}</p>}
    </section>
  );

  const selectable = (report: Scan, entry: Entry) => !["windows", "system-file", "cloud", "recycle"].includes(entry.rule)
    && !recycled.has(report.id + ":" + entry.id) && !protection.matches(entry.path)
    && !queue.files.some(file => file.entry.path === entry.path || file.keeper === entry.path);
  const eligible = reportReady ? view.items.filter(item => selectable(scan, item)) : [];
  const marked = eligible.filter(item => marks.has(item.id));
  function mark(entry: Entry, range: boolean) {
    if (!selectable(scan, entry)) return;
    const next = new Set(marks);
    const start = eligible.findIndex(item => item.id === anchor.current);
    const end = eligible.findIndex(item => item.id === entry.id);
    if (range && start !== -1 && end !== -1) {
      eligible.slice(Math.min(start, end), Math.max(start, end) + 1).forEach(item => next.add(item.id));
    } else {
      if (next.has(entry.id)) next.delete(entry.id); else next.add(entry.id);
      anchor.current = entry.id;
    }
    setMarks(next);
  }
  function stageMarked() {
    void queue.stageMany(scan.id, marked.map(entry => ({ entry })), reportSource(scan));
  }
  function context(event: React.MouseEvent, entry: Entry, report = scan) {
    event.preventDefault();
    setMenu({ report, entry, x: event.clientX, y: event.clientY, origin: event.currentTarget });
  }
  function review(report: Scan, scope: Entry | null = null) {
    if (!finding) setReviewTarget({ report, scope, duplicates: !!scope });
    navigate("review");
  }
  function menuCommands({ entry, report }: EntryMenuTarget) {
    const linked = findOwner(ownership, entry.path);
    const many = tab === "disk" && marked.length > 1 && marks.has(entry.id);
    const handle = (action: Promise<unknown>, success?: string) => void action.then(() => {
      if (success) setNotice({ text: success });
    }).catch(error => setNotice({ error: true, text: message(error) }));
    const windows = (task: () => Promise<unknown>) => desktop ? handle(task()) : setNotice({ text: "Действие доступно в приложении Windows." });
    return [
      ...(previewType(entry) ? [{name:"Предпросмотр",icon:<Eye size={16}/>,run:()=>setPreview({scanId:report.id,entry})}] : []),
      ...(entry.directory ? [{name:favorite(entry.path)?"Убрать из избранного":"В избранное",icon:<Star size={16}/>,run:()=>toggleFavorite(entry.path)}] : []),
      { name: "Показать в Проводнике", icon: <FolderOpen size={16}/>, run: () => windows(() => api.reveal(report.id, entry.id)) },
      { name: "Скопировать путь", icon: <Clipboard size={16}/>, run: () => handle(navigator.clipboard.writeText(entry.path), "Путь скопирован") },
      ...(entry.directory ? [{ name: "Сканировать папку", icon: <ScanLine size={16}/>, disabled: busy || finding || picking,
        run: () => { navigate("disk"); void startScan(entry.path, true); } }] : []),
      { name: "Найти дубликаты", icon: <Copy size={16}/>, disabled: finding || ["windows", "system-file", "cloud", "recycle"].includes(entry.rule),
        run: () => review(report, entry) },
      { name: linked ? "Открыть в приложениях" : "Связанные приложения", icon: <Box size={16}/>,
        run: () => {
          if (linked) { setAppId(linked.app.id); navigate("apps"); }
          else setNotice({ text: "В списке установленных программ нет точного совпадения с этим путём." });
        } },
      { name: many ? "В очередь · " + marked.length : "В очередь очистки", icon: <ListPlus size={16}/>,
        disabled: queue.busy || !selectable(report, entry), run: () => many ? stageMarked() : queue.stage(report.id, entry, reportSource(report)) },
      ...(entry.directory ? [{ name: protection.matches(entry.path) ? "Папка защищена" : "Защитить папку", icon: <ShieldCheck size={16}/>,
        disabled: !!protection.matches(entry.path) || protection.busy || queue.busy, run: () => void protection.change(entry.path, true).then(ok => {
          if (ok) setNotice({ text: "Папка защищена · " + entry.path }); else navigate("settings");
        }) }] : []),
      { name: "Свойства Windows", icon: <Info size={16}/>, run: () => windows(() => api.properties(report.id, entry.id)) },
    ];
  }
  const updateReady = updates.release?.available && updates.release.ready;
  const updateBlocked = commands || pendingScans.length>0 || !!preview || pinning || finding || busy || application.measuring || application.uninstalling !== null || updates.action === "rename"
    || queue.busy || picking || clearingHistory || showingDrawer || healthVolume !== null || cleanupTarget !== null;

  const scanJobs = (session || pendingScans.length>0 || scanErrors.length>0) && <ScanQueue
    paths={pendingScans} change={setPendingScans} add={()=>void chooseFolder()} failures={scanErrors} dismiss={()=>setScanErrors([])} />;
  const foldLabel = folded ? "Развернуть меню" : "Свернуть меню";
  return (
    <div className={folded ? "app folded" : "app"}>
      {commands && <Commands close={()=>setCommands(false)} actions={[
        {name:"Сканировать папки",run:()=>void chooseFolder()},
        ...(Object.keys(tabLabels) as Tab[]).map(key=>({name:tabLabels[key],run:()=> {
          if (key==="review" && activeReport) review(activeReport); else navigate(key);
        }})),
        ...drives.map(d=>({name:"Открыть "+d.label+" · "+d.path,run:()=>{navigate("disk");chooseDrive(d);}})),
        {name:foldLabel,run:toggleSidebar},
        ...(["treemap","sunburst","bars"] as const).map((style,i)=>({name:"Карта · "+["Блоки","Круговая","Полосы"][i],
          run:()=>{appearance.chooseChart(style);navigate("disk");}})),
      ]}/>}
      <header className="titlebar">
        <Brand compact />
        <div className="toolbar-route">
          <button type="button" className="icon-button fold-toggle" aria-label={foldLabel} title={foldLabel} onClick={toggleSidebar}><PanelLeft size={17}/></button>
          <strong>{tabLabels[tab]}</strong>
        </div>
        {(tab !== "settings" || updateReady) && <div className="title-actions">
          {(updates.release?.available || updates.installError) && <button type="button" className="button secondary update-indicator"
            aria-haspopup={updateReady ? "dialog" : undefined} disabled={updateReady && updateBlocked}
            onClick={() => updateReady ? updates.showPrompt() : navigate("settings")}><ArrowDownToLine size={15} aria-hidden="true" />
            {updates.release?.available ? `Обновление ${updates.release.latest}` : "Обновление не установилось"}</button>}
          {tab !== "settings" && <>{showingDemo && <span className="state-pill demo">
            <i aria-hidden="true" />Демо-данные
          </span>}
          {tab === "apps" ? (
            application.measuring ? (
              <button type="button" className="button primary" onClick={() => void application.stopMeasurement()} disabled={application.stopping}>
                <X size={16} /> {application.stopping ? "Останавливаю…" : "Остановить замер"}
              </button>
            ) : (
              <button type="button" className="button primary" onClick={() => void application.measure(null)}
                disabled={finding || application.loading || application.uninstalling !== null
                  || !application.catalog.apps.some((app) => app.locations.some((location) => !location.shared))}>
                <Gauge size={17} /> Измерить размеры
              </button>
            )
          ) : tab === "disk" && (session || activeReport) ? scanActions : null}</>}
        </div>}
      </header>

      <div className="workspace">
        <aside className="sidebar" aria-label="Навигация">
          <div className={tab === "disk" && (activeReport || history.length) ? "side-content with-drives" : "side-content"}>
            <Brand />
            <button type="button" className="command-open" aria-label="Быстрые команды" title="Быстрые команды (Ctrl+K)"
              aria-keyshortcuts="Control+k" onClick={()=>setCommands(true)}><Search size={16}/>Команды<kbd>Ctrl K</kbd></button>
            <nav className="sections" aria-label="Разделы">
              <button type="button" title={tabLabels.overview} aria-current={tab === "overview" ? "page" : undefined} onClick={()=>navigate("overview")}>
                <PanelsTopLeft size={17}/> Мои диски
              </button>
              <button type="button" title={tabLabels.disk} aria-current={tab === "disk" ? "page" : undefined} onClick={() => navigate("disk")}>
                <HardDrive size={17} /> Хранилище
              </button>
              <button type="button" title={tabLabels.analytics} aria-current={tab === "analytics" ? "page" : undefined} onClick={() => navigate("analytics")}>
                <ChartNoAxesCombined size={17}/> Аналитика{analyzing && <span className="scan-spinner"/>}
              </button>
              <button type="button" title={tabLabels.apps} aria-current={tab === "apps" ? "page" : undefined} onClick={() => navigate("apps")}>
                <Box size={17} /> Приложения
              </button>
              <button type="button" title={tabLabels.comparison} aria-current={tab === "comparison" ? "page" : undefined} onClick={() => navigate("comparison")}>
                <GitCompareArrows size={17} /> Сравнение
              </button>
              <button type="button" title={tabLabels.review} aria-current={tab === "review" ? "page" : undefined} onClick={() => {
                if (activeReport && (!reviewTarget || tab === "disk" && activeReport.id !== reviewTarget.report.id)) review(activeReport); else navigate("review");
              }}><Brush size={17} /> Рекомендации{reviewing && <span className="scan-spinner" />}</button>
              <button type="button" title={tabLabels.cleanup} aria-current={tab === "cleanup" || tab === "journal" ? "page" : undefined} onClick={() => navigate("cleanup")}>
                <Trash2 size={17} /> Очистка{queue.files.length > 0 && <span className="nav-count">{count(queue.files.length)}</span>}
              </button>
              <button type="button" title={tabLabels.search} aria-current={tab === "search" ? "page" : undefined} onClick={() => navigate("search")}>
                <Search size={17} /> Поиск
              </button>
              <button type="button" title={tabLabels.games} aria-current={tab === "games" ? "page" : undefined} onClick={() => navigate("games")}>
                <Gamepad2 size={17} /> Игры
              </button>
              <button type="button" title={tabLabels.dev} aria-current={tab === "dev" ? "page" : undefined} onClick={() => navigate("dev")}>
                <Code2 size={17} /> Разработка
              </button>
              <button type="button" title={tabLabels.settings} aria-current={tab === "settings" ? "page" : undefined} onClick={() => navigate("settings")}>
                <Settings size={17} /> Настройки
              </button>
            </nav>
            {tab !== "disk" && session && <ScanShortcut session={session} open={()=>navigate("disk")}/>}
            {tab === "disk" && <>
            {activeReport && driveList}
            {favorites.length>0 && <details className="scan-history" open>
              <summary><Star size={15}/> Избранное <ChevronDown size={14}/></summary>
              {favorites.map(path=><div key={path} className="history-pair">
                <button className="history-item" disabled={busy || finding || loadingStorage} title={path} onClick={()=>{
                  const prior=recentReport(knownReports,path);
                  if (prior) showScan(prior); else if(!desktop) {const folder=demoFolderAt(path);if(folder) enter(folder);}
                  else void startScan(path);
                }}><Folder size={14}/><span><strong>{path.split(/[\\/]/).filter(Boolean).at(-1)}</strong><small>{path}</small></span></button>
                <IconButton label={"Убрать из избранного "+path} onClick={()=>toggleFavorite(path)}><X size={14}/></IconButton>
              </div>)}
            </details>}
            {history.length > 0 && <details className="scan-history">
              <summary><Clock3 size={15} aria-hidden="true" /> История сканов <ChevronDown size={14} aria-hidden="true" /></summary>
              <div className="history">
                {history.map((item) => (
                  <div key={item.id} className="history-pair">
                  <button type="button" className={item.id === scan.id ? "history-item active" : "history-item"}
                    onClick={() => { setNotice(null); showScan(item); }} aria-pressed={item.id === activeReport?.id}>
                    <Clock3 size={15} aria-hidden="true" />
                    <span><strong title={reportSource(item)}>{reportSource(item)}</strong><small>{scanDate(item.createdAt)}</small></span>
                  </button>
                  <button className="icon-button" disabled={pinning || busy || finding || clearingHistory}
                    aria-pressed={!!item.pinned} aria-label={(item.pinned?"Открепить отчёт ":"Закрепить отчёт ")+reportSource(item)}
                    title={item.pinned?"Открепить отчёт":"Закрепить отчёт"} onClick={()=>void togglePin(item)}><Pin size={14}/></button>
                  </div>
                ))}
              </div>
              <button type="button" className="text-button history-clear" disabled={finding || busy || picking || queue.busy || clearingHistory}
                onClick={() => historyDialog.current?.showModal()}><Trash2 size={14} aria-hidden="true" /> Очистить историю</button>
            </details>}
            </>}
          </div>
          <div className="privacy"><ShieldCheck size={17} /><span>Файлы остаются на устройстве</span></div>
        </aside>

        {openedResults.analytics && <div className="results-view" hidden={tab!=="analytics"}>
          <Analytics reports={knownReports} drives={drives} active={scan} visible={tab==="analytics"}
            revision={JSON.stringify([sampleRevision,protection.folders,application.loading,application.catalog.apps.length])}
            blocked={busy||reviewing||application.measuring||clearingHistory||queue.busy||protection.busy}
            queue={queue} moved={recycled} protectedBy={protection.matches} busy={setAnalyzing}
            notice={noticePanel} browse={()=>navigate("disk")} open={openResult}/>
        </div>}
        {openedResults.dev && <div className="results-view" hidden={tab!=="dev"}>
          <Developer visible={tab==="dev"} reports={knownReports} active={scan} browse={()=>navigate("disk")} open={openResult} protectedBy={protection.matches}/>
        </div>}
        {openedResults.review && <div className="results-view" hidden={tab !== "review"}>
          <ReviewPage target={reviewTarget} change={next => { setNotice(null); setReviewTarget(next); }} reports={knownReports} queue={queue}
            blocked={busy || analyzing || application.measuring || clearingHistory} running={reviewing} setRunning={setFinding}
            protectedBy={protection.matches} revision={JSON.stringify([protection.folders, application.loading, application.catalog.apps.length])}
            notice={noticePanel} browse={() => navigate("disk")} open={openResult} moved={recycled} />
        </div>}
        {openedResults.search && <div className="results-view" hidden={tab !== "search"}>
          <GlobalSearch onMenu={context} notice={noticePanel} history={desktop ? history : demoHistory} loadingReports={loadingStorage} visible={tab === "search"}
            onOpen={openResult} onBrowse={() => navigate("disk")} />
        </div>}
        {openedResults.comparison && <div className="results-view" hidden={tab !== "comparison"}>
          <ScanComparison key={pairKey} refresh={sampleRevision} activeScan={scan} history={desktop ? history : demoHistory}
            onOpen={openResult} identify={(path) => findOwner(ownership, path)?.app.name} />
        </div>}
        {tab === "overview" ? (
          <Overview drives={drives} history={knownReports} loading={loadingStorage || refreshingDrives}
            open={drive=>{navigate("disk");chooseDrive(drive);}} show={report=>{navigate("disk");showScan(report);}}
            refresh={()=>void refreshDrives()} health={isWindows ? setHealthVolume : undefined} scan={enqueue} pick={()=>void chooseFolder()}>
            {noticePanel}{scanJobs}
            {!!interrupted.length && <section className="scan-recovery panel" role="status">
              <div><strong>Сканирование прервалось</strong>
                <p>Готовые отчёты сохранены. Незавершённые пути можно проверить заново.</p>
                <details><summary>Пути · {interrupted.length}</summary>
                  {interrupted.map(path => <code key={path}>{path}</code>)}</details>
              </div>
              <button className="button secondary" onClick={()=>{rememberScans([]);setInterrupted([]);}}>Закрыть</button>
              <button className="button primary" disabled={loadingStorage || busy || clearingHistory}
                onClick={()=>enqueue(interrupted)}><RefreshCw size={15}/>Начать заново</button>
            </section>}
          </Overview>
        ) : tab === "settings" ? (
          <Appearance {...appearance} updatesPanel={desktop && <UpdatesPanel state={updates} blocked={updateBlocked} queued={queue.files.length} />}>
            {desktop && <Exclusions paths={exclusions} change={setExclusions}/>}
            {desktop && <section className="panel settings-history">
              <div><h2>История сканов</h2>
                <p className="quiet">{history.length ? `Отчётов сохранено: ${count(history.length)}` : "Сохранённых отчётов нет."}</p>
                {historyStatus && <p className={historyStatus.error ? "error-text" : "quiet"} role="status">{historyStatus.text}</p>}
              </div>
              <button type="button" className="button secondary" disabled={!history.length || busy || picking || queue.busy || clearingHistory}
                onClick={() => historyDialog.current?.showModal()}><Trash2 size={15} aria-hidden="true" />
                {clearingHistory ? "Очищаю…" : "Очистить историю"}</button>
            </section>}
            {desktop && <ProfileSettings refresh={protection.refresh} folders={protection.folders} disabled={updateBlocked || protection.busy || !!protection.error || !!queue.files.length}/> }
            <ProtectionSettings protection={protection} disabled={queue.busy} />
          </Appearance>
        ) : tab === "games" ? (
          <GameLibrary drives={drives} onPart={(scanId,entry)=>{
            const report=knownReports.find(r=>r.id===scanId);
            if (report) {showScan(report,undefined,false,{id:entry.id}); navigate("disk");}
            else {navigate("disk");setNotice({text:"Обнови отчёт по игре."});}
          }} onInspect={inspectGame} scanBusy={finding || busy || loadingStorage} revision={history[0]?.id} />
        ) : tab === "cleanup" ? (
          <CleanupQueue queue={queue} notice={noticePanel} identify={(path) => findOwner(ownership, path)?.app.name} protectedBy={protection.matches}
            onBrowse={() => navigate("disk")} onJournal={() => navigate("journal")}
            scanBusy={finding || busy || picking || loadingStorage} onRescan={rescan}
            onResolve={({ scanId, entry, token }) => setCleanupTarget({ entry, scanId, queueToken: token, owner: findOwner(ownership, entry.path)?.app.name })} />
        ) : tab === "journal" ? (
          <CleanupJournal restored={path=>setRecycled(old=>new Set([...old].filter(id=>movedPaths.current.get(id)!==pathKey(path))))} onBack={() => navigate("cleanup")} onCompare={() => navigate("comparison")} demoEntries={demoJournal} revision={queue.busy} />
        ) : tab === "apps" ? (
          <Applications onRescan={rescan} scanBusy={busy || finding || loadingStorage} state={application} selectedId={appId} onSelect={setAppId} notice={noticePanel}
            onInspect={(app, index) => void inspectApp(app, index)}
            onReveal={(app, index) => void revealApp(app, index)} onSettings={() => void openWindowsSettings()}
            revealLabel={isWindows ? "Показать в Проводнике" : "Открыть папку"} />
        ) : tab === "disk" && <>
        <main className={activeReport ? "main storage-main" : "main storage-main storage-empty-main"} aria-busy={scanningSelected || loadingStorage}>
          {reportBack && <button ref={reportReturnButton} className="text-button report-return" type="button" onClick={() => navigate(reportBack)}>
            <ArrowLeft size={16} /> К результатам
          </button>}
          <div className="page-heading storage-heading">
            <h1>Обзор хранилища</h1>
            {activeReport && !demo && !live && <span className="scan-date"><Clock3 size={14} />{scanDate(scan.createdAt)}</span>}
          </div>

          {!showingDrawer && noticePanel}
          {backgroundReport && <div className="notice" role="status">
            <Clock3 size={17} aria-hidden="true" /><span>Отчёт сохранён в истории · <strong>{reportSource(backgroundReport)}</strong></span>
            <button type="button" className="text-button" onClick={() => {
              showScan(backgroundReport); setBackgroundScanId(null);
            }}>Открыть отчёт <ArrowUpRight size={14} /></button>
            <IconButton label="Скрыть сообщение об отчёте" onClick={() => setBackgroundScanId(null)}><X size={15} /></IconButton>
          </div>}
          {session && <ScanMonitor session={session} live={live} radial={appearance.chart==="sunburst"}/>}
          {scanJobs}
          {!activeReport ? <>
            <section className="panel storage-start">
              {driveList}
              {desktop && !session && !loadingStorage && <p className="start-tip">Выбери диск или перетащи сюда папку. Сканирование покажет размеры папок и файлов. Удаление выполняется отдельно.</p>}
              {!session && <div className="start-actions">
                {!loadingStorage && targetPath && !capacity && <span className="start-target" title={targetPath}>{targetPath}</span>}
                <div>{scanActions}</div>
              </div>}
            </section>
            <StorageOverview scan={null} total={volumeTotal} free={volumeFree} elapsed={elapsed} />
          </> : <>
          {live && <h2 className="previous-scan">Предыдущий отчёт · {scanDate(scan.createdAt)}</h2>}
          <StorageOverview scan={summaryReport} total={volumeTotal} free={volumeFree} elapsed={elapsed} />
          {!live && scan.skipped > 0 && <ScanIssues key={scan.id+":"+sampleRevision} scan={scan}/>}
          {!live && prior && <Growth key={scan.id+":"+prior.id} scan={scan} before={prior}
            identify={path=>findOwner(ownership,path)?.app.name} open={openRingEntry}
            compare={()=>{setPairKey(n=>n+1); navigate("comparison");}}/>}
          {compact && largestFolders}

          <section className="panel map-panel" data-large={appearance.large} hidden={live}>
            <div className="panel-heading map-heading">
              <div className="map-heading-start">
                <div className="folder-arrows" role="group" aria-label="Навигация по папкам">
                  <IconButton label="Назад по папкам" shortcut="Alt+ArrowLeft" disabled={!canGoBack} onClick={() => stepFolder("back")}>
                    <ArrowLeft size={17} aria-hidden="true" />
                  </IconButton>
                  <IconButton label="Вперёд по папкам" shortcut="Alt+ArrowRight" disabled={!canGoForward} onClick={() => stepFolder("forward")}>
                    <ArrowRight size={17} aria-hidden="true" />
                  </IconButton>
                </div>
                <div className="folder-context">
                  <h2>Карта папки</h2>
                  {mapFolderPath && <nav aria-label="Путь к папке" className="breadcrumbs">
                    {unfiltered.breadcrumbs.map((folder) => (
                      <span key={folder.id}><button type="button" onClick={() => openFolder(folder.id)}
                        title={folder.path}>{folder.name}</button><ChevronRight size={13} aria-hidden="true" /></span>
                    ))}
                    <button className="map-location path-link" ref={mapLocation} type="button"
                      title={mapFolderPath} aria-label={`Открыть папку ${mapFolderPath} в файловом менеджере`}
                      onClick={() => void revealFolder(mapFolderPath)}>
                      {unfiltered.breadcrumbs.length ? unfiltered.folder.name : mapFolderPath}
                      <ArrowUpRight size={13} aria-hidden="true" />
                    </button>
                  </nav>}
                </div>
              </div>
              {mapFolderPath && <div className="map-actions">
                <select aria-label="Вид карты" value={appearance.chart} onChange={event=>appearance.chooseChart(event.target.value as typeof appearance.chart)}>
                  <option value="treemap">Блоки</option><option value="sunburst">Круговая</option><option value="bars">Полосы</option>
                </select>
                <button className="icon-button favorite" type="button" aria-pressed={favorite(mapFolderPath)}
                  title={favorite(mapFolderPath)?"Убрать из избранного":"В избранное"} aria-label={favorite(mapFolderPath)?"Убрать из избранного":"В избранное"}
                  onClick={()=>toggleFavorite(mapFolderPath)}><Star size={16}/></button>
                <button className="button secondary map-refresh" type="button" disabled={finding || busy || picking || loadingStorage}
                  title={`Пересканировать ${mapFolderPath}`} onClick={() => void startScan(mapFolderPath, true)}>
                  <RefreshCw size={15} aria-hidden="true" /> Обновить папку
                </button>
              </div>}
            </div>
            {unfiltered ? <div className="map-stage" key={mapKey+appearance.chart}>
              {appearance.chart === "bars"
              ? <RankedMap items={unfiltered.items} total={unfiltered.folder.bytes} selected={selected?.id} onMenu={context} onOpen={openEntry}/>
              : appearance.chart === "sunburst"
              ? <SunburstMap key={mapKey} scanId={scan.id} folder={unfiltered.folder} demo={demo}
                selected={selected?.id} onMenu={context} onOpen={openRingEntry} />
              : <Treemap items={reportReady && !filtering ? view.items : unfiltered.items} selected={selected?.id} onMenu={context} onOpen={openEntry}
                totalBytes={unfiltered.folder.bytes} empty="Здесь нет объектов с ненулевым размером" />}</div>
              : mapLoad?.error ? <div className="tool-empty" role="alert">
                <p className="error-text">Карта папки недоступна</p>
                <p>{mapLoad.error}</p>
                <button className="button secondary" type="button" onClick={() => setMapRetry((value) => value + 1)}>Повторить</button>
              </div> : <p className="tool-empty quiet" role="status">Загружаю карту папки…</p>}
          </section>

          <section className="panel list-panel" aria-busy={!reportReady && !viewError}>
            <div className="panel-heading list-heading">
              <h2>Файлы и папки</h2>
              <button className="text-button review-link" onClick={() => review(scan)}><FileSearch size={15}/>Разобрать</button>
              <div className="search">
                <Search size={16} aria-hidden="true" />
                <input aria-label="Поиск по отчёту" placeholder="Поиск по отчёту" value={search}
                  onChange={(event) => { setSearch(event.target.value); clearSelection(); setLimit(initialLimit); }} />
                {search && <IconButton label="Очистить поиск" onClick={() => { setSearch(""); setSearchKey(""); clearSelection(); }}>
                  <X size={14} /></IconButton>}
              </div>
            </div>
            <div className="quick-categories" role="group" aria-label="Быстрые фильтры по категориям">
              {quickCategories.map((key) => {
                const info = categories[key];
                const bytes = totals.find((item) => item.category === key)?.bytes ?? 0;
                return <button type="button" className="quick-category" key={key}
                  aria-pressed={category === key}
                  onClick={() => toggleCategory(key)}>
                  <i style={{ "--category-color": info.color } as CSSProperties} aria-hidden="true" />
                  {info.label}{totalsReady && <span>{size(bytes)}</span>}
                </button>;
              })}
            </div>
            {viewError && <div className="tool-empty" role="alert"><p className="error-text">Не удалось загрузить папку</p>
              <p>{viewError}</p><button className="button secondary" type="button"
                onClick={() => useMapRows ? setMapRetry((value) => value + 1) : setViewRetry((value) => value + 1)}>Повторить</button></div>}
            {!reportReady && !viewError && <p className="tool-empty quiet" role="status">Загружаю файлы…</p>}
            {reportReady && <>
            <div className="list-context">
              <div className="list-scope">
                <strong>{filtering ? "Весь отчёт" : "Текущая папка"}</strong>
                {filtering && <>
                  <span>{[category && (categories[category] ?? categories.other).label,
                    searchKey.trim() && `«${searchKey.trim()}»`].filter(Boolean).join(" · ")}</span>
                  <span>Найдено {count(view.matching)}</span>
                  <button type="button" className="text-button" onClick={() => enter(view.folder.id)}>
                    <X size={14} /> Сбросить фильтры
                  </button>
                </>}
              </div>
            </div>
            {marked.length > 0 && <div className="review-bar bulk-actions">
              <strong>Выбрано {marked.length}</strong><button className="text-button" onClick={() => setMarks(new Set())}>Сбросить</button>
              <button className="button secondary" onClick={stageMarked} disabled={queue.busy}><ListPlus size={16}/>В очередь</button>
            </div>}
            <div className="table-scroll">
              <table>
                <thead><tr><th><label className="file-name-field"><input type="checkbox" aria-label="Выбрать доступные на странице"
                  checked={!!eligible.length && marked.length === eligible.length} disabled={!eligible.length}
                  ref={node => { if (node) node.indeterminate = marked.length > 0 && marked.length < eligible.length; }}
                  onChange={e => setMarks(new Set(e.target.checked ? eligible.map(item => item.id) : []))} />Название</label></th><th>Категория</th><th className="numeric" aria-sort="descending">
                  <span>На диске <ArrowDown size={12} /></span></th><th className="open-column"><span className="sr-only">Действие</span></th></tr></thead>
                <tbody>
                  {view.items.map((entry) => {
                    const info = classification(entry.rule);
                    const appOwner = !demo || !desktop ? findOwner(ownership, entry.path) : undefined;
                    const Icon = entry.directory ? Folder : File;
                    return (
                      <tr key={entry.id} onContextMenu={e => context(e, entry)}
                        onClickCapture={e => {
                          if (!(e.target instanceof HTMLInputElement) && (e.ctrlKey || e.metaKey || e.shiftKey)) {
                            e.preventDefault(); e.stopPropagation(); mark(entry, e.shiftKey);
                          }
                        }}
                        className={entry.id === selected?.id || marks.has(entry.id) && selectable(scan, entry) ? "selected" : undefined}>
                        <td><div className="file-name-field">
                          <input type="checkbox" aria-label={"Выбрать " + entry.name} checked={marks.has(entry.id) && selectable(scan, entry)}
                            disabled={!selectable(scan, entry)} onChange={e => mark(entry, (e.nativeEvent as MouseEvent).shiftKey)} />
                          <button className="item-name" type="button" title={entry.path}
                          onClick={() => openEntry(entry)} aria-pressed={entry.directory ? undefined : entry.id === selected?.id}>
                          <Icon size={16} aria-hidden="true" /><span>{entry.name}
                            {filtering && <code className="filtered-path">{entry.path}</code>}</span></button></div></td>
                        <td><span className="table-category" title={appOwner ? `${info.label} · ${appOwner.app.name}` : info.label}>
                          <i style={{ "--category-color": info.color } as CSSProperties} /><span>{info.label}</span>
                          {appOwner && <small>{appOwner.app.name}</small>}</span></td>
                        <td className="numeric">{recycled.has(`${scan.id}:${entry.id}`) ? "В Корзине" : size(entry.bytes)}</td>
                        <td className="open-column">{entry.directory && (
                          <IconButton label={`Сведения о папке ${entry.name}`} onClick={() => selectEntry(entry)}>
                            <Info size={17} aria-hidden="true" /></IconButton>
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
            </>}
          </section>
          </>}
        </main>

        {activeReport && <Inspector className="storage-inspector" label="Сведения об отчёте">
          {!compact && largestFolders}
          <details className="panel category-panel">
            <summary><span>По категориям</span><ChevronDown size={16} aria-hidden="true" /></summary>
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
                    aria-pressed={category === entry.category} onClick={() => toggleCategory(entry.category)}>
                    <span className="category-name"><i style={{ "--category-color": info.color } as CSSProperties} />{info.label}</span>
                    <strong>{size(entry.bytes)}</strong>
                  </button>
                );
              })}
              {totals.length === 0 && <p className="quiet">{demo ? "Данных о файлах пока нет"
                : categoryResult?.report !== scan.id ? "Загружаю категории…" : categoryResult.error ? `Категории недоступны · ${categoryResult.error}` : "Данных о файлах пока нет"}</p>}
            </div>
          </details>

          {!compact && detailsPanel}
        </Inspector>}
        {compact && <ObjectDrawer open={showingDrawer} onClose={() => setDrawerOpen(false)}>{detailsPanel}</ObjectDrawer>}
        </>}
      </div>
      {preview && <Preview {...preview} close={()=>setPreview(null)}/>}
      {menu && <EntryMenu target={menu} close={() => setMenu(null)} commands={menuCommands(menu)} />}
      {isWindows && healthVolume && <DiskHealthDialog volume={healthVolume} drives={drives}
        benchmarkBlocked={finding || busy || application.measuring} onRefreshDrives={loadDrives}
        onClose={() => setHealthVolume(null)} />}
      {desktop && <dialog ref={historyDialog} className="uninstall-dialog" aria-labelledby="history-confirm-heading">
        <div className="dialog-header"><div className="dialog-icon"><Clock3 size={20} aria-hidden="true" /></div></div>
        <h2 id="history-confirm-heading">Очистить историю сканов?</h2>
        <p>Будут удалены все отчёты, включая закреплённые, замеры заполнения и данные для сравнения. Файлы на дисках, защищённые папки и журнал очистки сохранятся.</p>
        <div className="dialog-actions">
          <button type="button" className="button secondary" autoFocus onClick={() => historyDialog.current?.close()}>Отмена</button>
          <button type="button" className="button danger" disabled={!history.length || busy || queue.busy || clearingHistory}
            onClick={() => { historyDialog.current?.close(); void clearHistory(); }}>Очистить историю</button>
        </div>
      </dialog>}
      {cleanupTarget && <FileCleanup {...cleanupTarget}
        onDismiss={() => setCleanupTarget(null)}
        onRecycled={() => {
          movedPaths.current.set(cleanupTarget.scanId+":"+cleanupTarget.entry.id,pathKey(cleanupTarget.entry.path));
          setRecycled((items) => new Set(items).add(`${cleanupTarget.scanId}:${cleanupTarget.entry.id}`));
          const queued = queue.files.filter(({ entry }) => entry.path === cleanupTarget.entry.path);
          const sourceReport = history.find(({ id }) => id === cleanupTarget.scanId);
          const source = queued[0]?.source ?? (sourceReport && reportSource(sourceReport));
          if (queued.length) void queue.unstage(queued);
          setCleanupTarget(null);
          setNotice({ text: `Перемещён в Корзину 1 файл, ${size(cleanupTarget.entry.bytes)} по отчёту. Место освободится после очистки Корзины.`,
            action: source ? { kind: "rescan", path: source } : undefined });
        }} />}
      {desktop && <UpdatePrompt state={updates} blocked={updateBlocked} queued={queue.files.length}
        onOpenCleanup={() => navigate("cleanup")} />}
    </div>
  );
}

if (desktop) {
  document.addEventListener("contextmenu", (event) => event.preventDefault());
}

createRoot(document.getElementById("root")!).render(<App />);
