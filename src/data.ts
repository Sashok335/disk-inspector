import { Channel, invoke, isTauri } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";

export type Drive = { path: string; label: string; total: number; free: number };
export type Progress = {
  files: number;
  folders: number;
  bytes: number;
  skipped: number;
  currentPath: string;
};
export type Scan = Omit<Progress, "currentPath"> & {
  id: number;
  rootId: number;
  root: string;
  createdAt: number;
  logicalBytes: number;
  estimatedFiles: number;
  durationMs: number;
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
export type FolderView = { folder: Entry; breadcrumbs: Entry[]; items: Entry[]; matching: number };

export const desktop = isTauri();
export const api = {
  drives: () => invoke<Drive[]>("list_drives"),
  history: () => invoke<Scan[]>("scan_history"),
  categories: (scanId: number) => invoke<CategoryTotal[]>("scan_categories", { scanId }),
  folder: (scanId: number, folderId: number, search: string, category: string | null, limit: number) =>
    invoke<FolderView>("folder_view", { scanId, folderId, search, category, limit }),
  scan: (path: string, update: (progress: Progress) => void) => {
    const progress = new Channel<Progress>(update);
    return invoke<Scan | null>("scan_folder", { path, progress });
  },
  cancel: () => invoke("cancel_scan"),
  reveal: (scanId: number, entryId: number) => invoke("reveal_entry", { scanId, entryId }),
  pickFolder: () => open({ directory: true, multiple: false, title: "Папка для сканирования" }),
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
  games: { label: "Игры", color: "#8f81f1" },
  apps: { label: "Программы", color: "#629cf1" },
  system: { label: "Система", color: "#798be4" },
  media: { label: "Медиа", color: "#50bdab" },
  development: { label: "Разработка", color: "#d0a474" },
  documents: { label: "Документы", color: "#86a2cc" },
  cache: { label: "Кэш", color: "#d29079" },
  installers: { label: "Установщики", color: "#df9dac" },
  archives: { label: "Архивы", color: "#ba9dcf" },
  virtual: { label: "Виртуальные диски", color: "#c780be" },
  cloud: { label: "Облачные файлы", color: "#9bb6cb" },
  other: { label: "Другое", color: "#8b94ad" },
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
const sampleEntries = [
  root, games, users, windows, programs, dev, archive, cache,
  sample(20, games, "Установленные игры", 109.9, "steam"),
  sample(21, games, "shadercache", 2.5, "cache"),
  sample(30, users, "Видео", 34.8, "video"),
  sample(31, users, "Документы", 24.7, "documents"),
  sample(32, users, "AppData", 14.7, "app-data"),
  sample(40, windows, "Системные компоненты", 38.2, "windows"),
  sample(41, windows, "Обновления", 13.6, "windows"),
  sample(50, programs, "Инструменты разработки", 24.1, "program-files"),
  sample(51, programs, "Прочие приложения", 18.5, "program-files"),
  sample(60, dev, "node_modules", 12.6, "dependencies"),
  sample(61, dev, ".next", 5.2, "build"),
  sample(62, dev, "Сборки", 3.5, "build"),
  sample(70, archive, "backup.7z", 10.1, "archive", false),
  sample(71, archive, "Windows.iso", 3.6, "archive", false),
  sample(80, cache, "Кэш браузеров", 6.1, "cache"),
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
  return { folder, breadcrumbs, matching: items.length, items: items.slice(0, limit) };
}

export function demoFolderAt(path: string) {
  return sampleEntries.find((item) => item.directory && item.path.toLowerCase() === path.toLowerCase())?.id;
}
