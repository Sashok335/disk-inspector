import { Channel, invoke, isTauri } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";

export type Drive = { path: string; label: string; total: number | null; free: number | null };
export type TestSettings = { random:boolean; passes:number; sizeMib:number };
export type BenchmarkProgress = { pass:number; speed:number; phase: "writing" | "reading" | null; completedBytes: number; totalBytes: number };
export type Benchmark = { random:boolean; passes:number; bytes: number; writeMbPerSecond: number; readMbPerSecond: number };
export type BenchmarkRun = Benchmark & { historySaved: boolean };
export type BenchmarkRecord = Benchmark & { id: number; measuredAt: number };
export type UpdateStatus = { current: string; latest: string; available: boolean; downloadAvailable: boolean; ready: boolean };
export type UpdateProgress = { received: number; total: number };
export type ExeNameRepair = { current: string; expected: string };
export type DiskHealth = {
  number: number;
  model: string | null;
  bus: string;
  bytes: number | null;
  volumes: string[];
  status: "healthy" | "warning" | "unhealthy" | "unknown";
  counterAccessDenied: boolean;
  temperature: number | null;
  wear: number | null;
  powerOnHours: number | null;
  readErrors: number | null;
  writeErrors: number | null;
  history?: {stamp:number;status:DiskHealth["status"];temperature:number|null;wear:number|null}[];
  historyError?: boolean;
  maxTemperature?:number|null; correctedReads?:number|null; correctedWrites?:number|null;
  maxReadLatency?:number|null; maxWriteLatency?:number|null; cycles?:number|null;
};
export type ScanIssue = { reason: string; total: number; paths: string[] };
export type Progress = {
  files: number;
  folders: number;
  bytes: number;
  skipped: number;
  currentPath: string;
  elapsedMs: number;
  parallel: boolean;
  saving: boolean;
  largest?: Entry[];
};
export type Scan = Pick<Progress, "files" | "folders" | "bytes" | "skipped"> & {
  id: number;
  rootId: number;
  root: string;
  source?: string | null;
  createdAt: number;
  logicalBytes: number;
  estimatedFiles: number;
  durationMs: number;
  freeBytes?: number | null;
  pinned?: boolean;
  reused?: boolean;
  timings?: { parallel?: boolean; pausedMs?: number; indexMs: number; commitMs: number; reusedFolders?: number; usnAvailable?: boolean };
};
export type Entry = {
  id: number;
  parentId: number | null;
  name: string;
  path: string;
  directory: boolean;
  bytes: number;
  logicalBytes: number;
  rule: string;
  estimated: boolean;
  shared: boolean;
};
export type CategoryTotal = { category: string; bytes: number };
export type FolderView = { folder: Entry; breadcrumbs: Entry[]; largestFolders: Entry[]; items: Entry[]; matching: number };
export type MapBranch = { entry: Entry; children: MapBranch[] };
export type EntryChange = { before: Entry | null; after: Entry | null };
export type Comparison = { changes: EntryChange[]; hasMore: boolean };
export type Filters = { drive: string; extension: string; minBytes: number | null; maxBytes: number | null; fromMs: number | null; untilMs: number | null };
export type Selection = { entry: Entry; keep?: number; hash?: string };
export type Candidates = { count: number; bytes: number; files: Entry[] };
export type Review = { cache: Candidates; temporary: Candidates; installers: Candidates; system: number;
  leftovers: [string, Entry][]; catalogIncomplete: boolean; datesMissing: boolean };
export type Duplicates = { groups: { hash: string; files: Entry[] }[]; checked: number; skipped: number; truncated: boolean };
export type QueuedFile = { keeper?: string; token: string; scanId: number; entry: Entry };
export type Staged = { files: QueuedFile[]; alreadyQueued: number; skipped: number; firstError: string | null };
export type BatchItem = { token: string; recycled: boolean; locked: boolean; error: string | null };
export type SearchHit = { scanId: number; entry: Entry };
export type Sample = { stamp: number; bytes: number; used: number | null };
export type Project = { entry: Entry; kind: string };
export type ShaderCache = SearchHit & { kind: string };
export type LibraryGame = {
  id: string; name: string; path: string;
  launcher: "steam" | "epic" | "minecraft" | "hoyo" | "riot" | "battle-net" | "gog" | "ea" | "xbox" | "rockstar" | "ubisoft" | "kuro";
  reportedBytes: number | null;
  report: { scanId: number; folderId: number; bytes: number; estimated: boolean } | null;
};
export type JournalEntry = { id: number; createdAt: number; path: string; bytes: number;
  canRestore?: boolean; status: "restored" | "recycled" | "locked" | "protected" | "failed" | "pending"; detail: string | null };

export const desktop = isTauri();
export const reportSource = (scan: Scan) => scan.source ?? scan.root;

export function pathKey(value: string) {
  if (!value) return "";
  const windowsPath = /^[A-Za-z]:|^\\\\/.test(value);
  if (!windowsPath) return value.replace(/\/+$/, "") || "/";
  return value.replace(/\//g, "\\").replace(/^\\\\\?\\UNC\\/i, "\\\\").replace(/^\\\\\?\\/, "")
    .replace(/\\/g, "/").replace(/\/+$/, "").toLowerCase();
}

export function recentReport(history: Scan[], source: string) {
  const target = pathKey(source);
  return history.find((scan) => pathKey(reportSource(scan)) === target) ?? null;
}

export function protectedBy(path: string, folders: string[]) {
  const key = pathKey(path);
  return folders.find((folder) => {
    const root = pathKey(folder);
    return key === root || key.startsWith(root === "/" ? root : `${root}/`);
  });
}

export function driveLabel(path: string) {
  return /^[A-Z]:/i.exec(path)?.[0].toUpperCase() ?? (path.startsWith("\\\\") ? "Сетевой путь" : "—");
}
export const api = {
  drives: () => invoke<Drive[]>("list_drives"),
  diskHealth: () => invoke<DiskHealth[]>("disk_health"),
  benchmark: (drive: string, folder: string | null, options:TestSettings, onProgress: (progress: BenchmarkProgress) => void) =>
    invoke<BenchmarkRun | null>("run_disk_benchmark", { drive, folder, options, progress: new Channel(onProgress) }),
  benchmarkHistory: (drive: string) => invoke<BenchmarkRecord[]>("disk_benchmark_history", { drive }),
  updateStatus: () => invoke<UpdateStatus>("check_for_updates"),
  downloadUpdate: (onProgress: (progress: UpdateProgress) => void) =>
    invoke<void>("download_update", { progress: new Channel(onProgress) }),
  installUpdate: () => invoke<void>("install_update"),
  exeNameRepair: () => invoke<ExeNameRepair | null>("update_exe_name_repair"),
  repairExeName: () => invoke<void>("repair_update_exe_name"),
  updateInstallError: () => invoke<string | null>("update_install_error"),
  openUpdateDownload: () => invoke<void>("open_update_download"),
  cancelBenchmark: () => invoke<void>("cancel_disk_benchmark"),
  history: () => invoke<Scan[]>("scan_history"),
  issues: (scanId: number) => invoke<ScanIssue[]>("scan_issues", {scanId}),
  clearHistory: () => invoke<number>("clear_scan_history"),
  search: (requestId: string, search: string, filters: Filters, append: (hits: SearchHit[]) => void) =>
    invoke<void>("stream_search_reports", { requestId, search, filters, results: new Channel(append) }),
  review: (scanId: number) => invoke<Review>("review_scan", { scanId }),
  duplicates: (scanId: number, scope: number | null, minimum: number, onProgress: (done: number) => void) =>
    invoke<Duplicates | null>("find_duplicates", { scanId, scope, minimum, progress: new Channel(onProgress) }),
  cancelDuplicates: () => invoke<void>("cancel_duplicates"),
  preview: (scanId: number, entryId: number) => invoke<ArrayBuffer>("preview_duplicate", { scanId, entryId }),
  properties: (scanId: number, entryId: number) => invoke<void>("entry_properties", { scanId, entryId }),
  stageSelection: (scanId: number, items: Selection[]) => invoke<Staged>("stage_selection", { scanId,
    selection: items.map(({ entry, keep, hash }) => ({ id: entry.id, keep, hash })) }),
  cancelSearch: (requestId: string) => invoke<void>("cancel_report_search", { requestId }),
  builtin: () => invoke<string[]>("builtin_protection"),
  restore: (id:number) => invoke<void>("restore_file",{id}),
  protected: () => invoke<string[]>("protected_folders"),
  protect: (path: string, enabled: boolean) => invoke<string[]>("set_protected_folder", { path, enabled }),
  journal: (before: number | null) => invoke<JournalEntry[]>("cleanup_journal", { before }),
  projects: (scanId: number) => invoke<Project[]>("developer_items", { scanId }),
  samples: (scanId: number) => invoke<Sample[]>("usage_history", { scanId }),
  pin: (scanId: number, pinned: boolean) => invoke<Scan[]>("pin_report", { scanId, pinned }),
  text: (scanId: number, entryId: number) => invoke<{ text: string; truncated: boolean }>("preview_text", { scanId, entryId }),
  parts: (id: string) => invoke<Project[]>("game_details", { id }),
  storage: (id: string) => invoke<void>("game_storage", { id }),
  games: () => invoke<{games: LibraryGame[]; caches: ShaderCache[]}>("game_library"),
  openGame: (id: string, launcher: boolean) => invoke<void>("open_library_game", { id, launcher }),
  categories: (scanId: number) => invoke<CategoryTotal[]>("scan_categories", { scanId }),
  folder: (scanId: number, folderId: number, search: string, category: string | null, limit: number) =>
    invoke<FolderView>("folder_view", { scanId, folderId, search, category, limit }),
  mapBranches: (scanId: number, folderId: number) =>
    invoke<MapBranch[]>("map_branches", { scanId, folderId }),
  compare: (beforeId: number, afterId: number, folderPath: string | null, limit: number) =>
    invoke<Comparison>("compare_scans", { beforeId, afterId, folderPath, limit }),
  stage: (scanId: number, entryId: number) => invoke<Staged>("stage_cleanup", { scanId, entryId }),
  unstage: (tokens: string[]) => invoke<void>("unstage_cleanup", { tokens }),
  recycleQueue: (tokens: string[], update: (completed: number) => void) =>
    invoke<BatchItem[]>("recycle_cleanup", { tokens, progress: new Channel(update) }),
  scan: (path: string, requestId: number, update: (progress: Progress) => void, gentle = false, incremental = false, adaptive = false, excluded: string[] = []) => {
    const progress = new Channel<Progress>(update);
    return invoke<Scan | null>("scan_folder", { path, requestId, progress, gentle, incremental, adaptive, excluded });
  },
  pause: (requestId: number, paused: boolean) => invoke<boolean>("pause_scan", {requestId, paused}),
  cancel: (requestId: number) => invoke<void>("cancel_scan", {requestId}),
  reveal: (scanId: number, entryId: number) => invoke("reveal_entry", { scanId, entryId }),
  revealFolder: (path: string) => invoke<void>("reveal_folder", { path }),
  pickFolders: () => open({ directory: true, multiple: true, title: "Выбери папки для сканирования" }),
  pickFolder: (title = "Папка для сканирования") => open({ directory: true, multiple: false, title }),
};

const units = new Intl.NumberFormat("ru-RU", { maximumFractionDigits: 1 });
export const count = new Intl.NumberFormat("ru-RU").format;

export function size(bytes: number) {
  const index = bytes > 0 ? Math.min(4, Math.floor(Math.log(bytes) / Math.log(1024))) : 0;
  return `${units.format(bytes / 1024 ** index)} ${["Б", "КиБ", "МиБ", "ГиБ", "ТиБ"][index]}`;
}

export function scanDate(time: number) {
  return new Intl.DateTimeFormat("ru-RU", {
    day: "numeric", month: "short", hour: "2-digit", minute: "2-digit",
  }).format(time);
}

export const categories: Record<string, { label: string; color: string }> = {
  games: { label: "Игры", color: "#c6a47b" },
  apps: { label: "Программы", color: "#86a4b4" },
  system: { label: "Система", color: "#a09f95" },
  media: { label: "Медиа", color: "#86ad9a" },
  development: { label: "Разработка", color: "#b1a675" },
  documents: { label: "Документы", color: "#909fbc" },
  cache: { label: "Кэш", color: "#bc8e7c" },
  installers: { label: "Установщики", color: "#c59b92" },
  archives: { label: "Архивы", color: "#ad9aa8" },
  virtual: { label: "Виртуальные диски", color: "#b292b1" },
  cloud: { label: "Облачные файлы", color: "#a0b6bf" },
  other: { label: "Другое", color: "#9b9891" },
};

const rules: Record<string, [string, string]> = {
  steam: ["games", "Папка игр в библиотеке Steam · steamapps\\common"],
  "game-library": ["games", "Путь совпадает с известной папкой игрового лаунчера"],
  "steam-library": ["apps", "Служебная папка библиотеки Steam"],
  "program-files": ["apps", "Папка установленных программ Windows"],
  "app-data": ["apps", "Локальные данные приложений"],
  windows: ["system", "Системная папка Windows"],
  "system-file": ["system", "Системный файл Windows"],
  media: ["media", "Расширение фото или аудиофайла"],
  video: ["media", "Расширение видеофайла"],
  dependencies: ["development", "Папка установленных зависимостей проекта"],
  build: ["development", "Распознан каталог сборки или разработки"],
  documents: ["documents", "Путь или расширение характерно для документов"],
  cache: ["cache", "Имя папки указывает на кэш или временные файлы"],
  recycle: ["cache", "Корзина файловой системы"],
  installer: ["installers", "Расширение или имя характерно для установщика"],
  archive: ["archives", "Расширение архива или образа диска"],
  "virtual-disk": ["virtual", "Расширение виртуального диска"],
  cloud: ["cloud", "Windows пометила файл как облачный или офлайн"],
  other: ["other", "Подходящее правило по пути и расширению не найдено"],
};

export function classification(rule: string) {
  const [category, detail] = rules[rule] ?? rules.other;
  return { category, detail, ...categories[category] };
}

const gib = 1024 ** 3;
const rootPath = "C:\\";
const root: Entry = {
  id: 1, parentId: null, name: rootPath, path: rootPath, directory: true,
  bytes: 322.1 * gib, logicalBytes: 322.1 * gib, rule: "other", estimated: false, shared: false,
};
function sample(id: number, parent: Entry, name: string, gigs: number, rule: string, directory = true): Entry {
  return {
    id, parentId: parent.id, name, path: `${parent.path.replace(/\\$/, "")}\\${name}`,
    directory, bytes: gigs * gib, logicalBytes: gigs * gib, rule, estimated: false, shared: false,
  };
}
const games = sample(2, root, "SteamLibrary", 112.4, "steam");
const users = sample(3, root, "Users", 74.2, "documents");
const windows = sample(4, root, "Windows", 51.8, "windows");
const programs = sample(5, root, "Program Files", 42.6, "program-files");
const dev = sample(6, root, "Development", 21.3, "dependencies");
const archive = sample(7, root, "Архивы", 13.7, "archive");
const cache = sample(8, root, "Временные файлы", 6.1, "cache");
const videos = sample(30, users, "Видео", 34.8, "video");
const installedGames = sample(20, games, "Установленные игры", 109.9, "steam");
const exampleGame = sample(22, installedGames, "Baldur’s Gate 3", 92.4, "steam");
const extraGame = sample(23, installedGames, "Stardew Valley", 17.5, "steam");
const appData = sample(32, users, "AppData", 14.7, "app-data");
const local = sample(85, appData, "Local", 9.2, "app-data");
const gpu = sample(86, local, "NVIDIA", 2.8, "cache");
const dx = sample(87, gpu, "DXCache", 2.8, "cache");
const directX = sample(88, local, "D3DSCache", .35, "cache");
export const demoCaches: ShaderCache[] = [
  { scanId: 0, entry: dx, kind: "NVIDIA" }, { scanId: 0, entry: directX, kind: "DirectX" },
];
const sampleEntries = [
  root, games, users, windows, programs, dev, archive, cache,
  installedGames,
  exampleGame,
  sample(21, games, "shadercache", 2.5, "cache"),
  videos,
  sample(31, users, "Документы", 24.7, "documents"),
  appData, local, gpu, dx, directX, extraGame,
  sample(89, extraGame, "Mods", 14.2, "steam"),
  sample(90, exampleGame, "DLC", 5.3, "steam"),
  sample(91, exampleGame, "Textures", 9.5, "steam"),
  sample(33, videos, "demo-export.mp4", 2.4, "video", false),
  sample(40, windows, "Системные компоненты", 38.2, "windows"),
  sample(41, windows, "Обновления", 13.6, "windows"),
  sample(50, programs, "Инструменты разработки", 24.1, "program-files"),
  sample(51, programs, "Прочие приложения", 18.5, "program-files"),
  sample(60, dev, "node_modules", 12.6, "dependencies"),
  sample(61, dev, "target", 5.2, "build"),
  sample(62, dev, "obj", 1.5, "build"),
  sample(63, dev, "docker_data.vhdx", 2, "virtual-disk",false),
  sample(64, exampleGame, "Mods", 4.1, "steam"),
  sample(65, exampleGame, "Saves", 1.8, "steam"),
  sample(66, exampleGame, "ShaderCache", .63, "cache"),
  sample(70, archive, "backup.7z", 10.1, "archive", false),
  sample(71, archive, "Windows.iso", 3.6, "archive", false),
  sample(80, cache, "Кэш браузеров", 6.1, "cache"),
  sample(81, cache, "media-cache.bin", 1.4, "cache", false),
  sample(82, cache, "temp-export.tmp", 0.62, "cache", false),
  sample(83, users, "Setup-2025.exe", 0.89, "installer", false),
  sample(84, archive, "export-backup.mp4", 2.4, "video", false),
];

export const demoDrive: Drive = { path: rootPath, label: "Локальный диск C", total: 512 * gib, free: 189.9 * gib };
export const demoScan: Scan = {
  id: 0, rootId: root.id, root: root.path, createdAt: 0, files: 148026, folders: 12382,
  bytes: root.bytes, logicalBytes: root.logicalBytes, skipped: 0, estimatedFiles: 0, durationMs: 29840,
};
export const demoCategories: CategoryTotal[] = [
  ["games", 109.9], ["apps", 57.3], ["system", 51.8], ["media", 34.8], ["documents", 24.7],
  ["development", 21.3], ["archives", 13.7], ["cache", 8.6],
].map(([category, bytes]) => ({ category: String(category), bytes: Number(bytes) * gib }));

export function demoFolder(folderId: number, search: string, category: string | null, limit: number): FolderView {
  const folder = sampleEntries.find((item) => item.id === folderId) ?? root;
  const breadcrumbs: Entry[] = [];
  let parent = sampleEntries.find((item) => item.id === folder.parentId);
  while (parent) {
    breadcrumbs.unshift(parent);
    const id = parent.parentId;
    parent = sampleEntries.find((item) => item.id === id);
  }
  const key = search.trim().toLowerCase();
  const items = sampleEntries.filter((item) => {
    if (!key && !category) return item.parentId === folder.id;
    return item.parentId !== null && item.name.toLowerCase().includes(key)
      && (!category || classification(item.rule).category === category);
  }).sort((a, b) => b.bytes - a.bytes);
  const largestFolders = key || category ? [] : items.filter((item) => item.directory && item.bytes > 0).slice(0, 3);
  return { folder, breadcrumbs, largestFolders, matching: items.length, items: items.slice(0, limit) };
}

export function demoFolderAt(path: string) {
  return sampleEntries.find((item) => item.directory && item.path.toLowerCase() === path.toLowerCase())?.id;
}

const demoChangeSizes: Record<number, number> = { 1: 9.5, 2: 8.6, 3: 2.4, 7: -1.5, 20: 8.6, 30: 2.4, 33: 2.4, 70: -1.5 };
const exampleTime = Date.now();
export const demoHistory: Scan[] = [
  { ...demoScan, createdAt: exampleTime, freeBytes: demoDrive.free },
  { ...demoScan, id: -1, createdAt: exampleTime - 1000 * 60 * 60 * 24 * 5,
    bytes: demoScan.bytes - 9.5 * gib, logicalBytes: demoScan.logicalBytes - 9.5 * gib,
    freeBytes: 199.4 * gib },
];

export function demoSearch(search: string, limit: number): SearchHit[] {
  const query = search.trim().toLowerCase();
  return sampleEntries.filter((entry) => entry.parentId !== null && entry.name.toLowerCase().includes(query))
    .sort((a, b) => b.bytes - a.bytes).slice(0, limit + 1).map((entry) => ({ scanId: 0, entry }));
}

export const demoLibrary: LibraryGame[] = [
  { id: "index:demo", name: extraGame.name, launcher: "steam", path: extraGame.path, reportedBytes: null,
    report: { scanId: 0, folderId: extraGame.id, bytes: extraGame.bytes, estimated: false } },
  { id: "steam:demo", name: exampleGame.name, launcher: "steam", path: exampleGame.path, reportedBytes: exampleGame.bytes,
    report: { scanId: 0, folderId: exampleGame.id, bytes: exampleGame.bytes, estimated: false } },
  { id: "epic:demo", name: "Fortnite", launcher: "epic", path: "D:\\Epic Games\\Fortnite", reportedBytes: 71.2 * gib, report: null },
];

function demoEarlier(entry: Entry): Entry | null {
  const difference = demoChangeSizes[entry.id] ?? 0;
  if (entry.id === 33) return null;
  return { ...entry, bytes: entry.bytes - difference * gib, logicalBytes: entry.logicalBytes - difference * gib };
}

export function demoReportFolder(scanId: number, folderId: number, search: string, category: string | null, limit: number): FolderView {
  const view = demoFolder(folderId, search, category, limit);
  if (scanId !== -1) return view;
  const items = view.items.flatMap((entry) => demoEarlier(entry) ?? []);
  return { ...view, folder: demoEarlier(view.folder) ?? view.folder, items,
    largestFolders: view.largestFolders.flatMap((entry) => demoEarlier(entry) ?? []).sort((a, b) => b.bytes - a.bytes),
    matching: view.matching - (items.length < view.items.length ? 1 : 0) };
}

export function demoCompare(folderPath: string | null, limit: number): Comparison {
  const parent = folderPath ? demoFolderAt(folderPath) : root.id;
  const changes = sampleEntries.filter((entry) => entry.parentId === parent && demoChangeSizes[entry.id])
    .map((after) => ({ before: demoEarlier(after), after }))
    .sort((a, b) => Math.abs(b.after.bytes - (b.before?.bytes ?? 0)) - Math.abs(a.after.bytes - (a.before?.bytes ?? 0)));
  return { changes: changes.slice(0, limit), hasMore: changes.length > limit };
}

export function demoStage(entry: Entry, scanId: number, queue: QueuedFile[]): Staged {
  const prefix = `${entry.path.replace(/\\$/, "")}\\`;
  const candidates = entry.directory ? sampleEntries.filter((item) => !item.directory && item.path.startsWith(prefix)) : [entry];
  const visible = scanId === -1 ? candidates.flatMap((item) => demoEarlier(item) ?? []) : candidates;
  const files = visible.filter((item) => !queue.some((file) => file.entry.path === item.path))
    .map((item) => ({ token: `demo-${item.id}`, scanId, entry: item }));
  return { files, alreadyQueued: visible.length - files.length, skipped: 0,
    firstError: visible.length === 0 ? "В этой папке нет файлов для добавления." : null };
}
