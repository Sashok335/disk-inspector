import { Channel, invoke } from "@tauri-apps/api/core";

export type AppLocation = {
  path: string;
  role: "install" | "data" | "cache";
  evidence: string;
  shared: boolean;
};
export type InstalledApp = {
  id: string;
  name: string;
  publisher: string;
  version: string;
  source: "desktop" | "store";
  reportedBytes: number | null;
  locations: AppLocation[];
  action: "uninstall" | "settings" | "protected";
};
export type Catalog = { apps: InstalledApp[]; warning: string | null };
export type LocationSize = { path: string; bytes: number | null; partial: boolean };
export type AppSize = { id: string; bytes: number | null; partial: boolean; locations: LocationSize[]; measuredAt?: number; signature?: string };
export type MeasureUpdate = { current: string; completed: number; total: number; result: AppSize | null };
export type Remaining = { folders: AppLocation[]; skipped: number };
export type Removal = { status: "removed" | "pending" | "restart" | "cancelled"; message: string };
export type Owner = { app: InstalledApp; location: AppLocation; key: string };

export const appApi = {
  icon: (appId: string) => invoke<ArrayBuffer>("app_icon", { appId }),
  remaining: (appId: string) => invoke<Remaining>("remaining_folders", { appId }),
  catalog: () => invoke<Catalog>("installed_apps"),
  measure: (appId: string | null, update: (progress: MeasureUpdate) => void) =>
    invoke<AppSize[]>("measure_apps", { appId, progress: new Channel<MeasureUpdate>(update) }),
  cancelMeasure: () => invoke("cancel_measurement"),
  uninstall: (appId: string) => invoke<Removal>("uninstall_app", { appId }),
  settings: () => invoke("open_apps_settings"),
  folder: (appId: string, location: number, scanId: number) =>
    invoke<number | null>("app_folder", { appId, location, scanId }),
  reveal: (appId: string, location: number) => invoke("reveal_app_folder", { appId, location }),
};

function pathKey(value: string) {
  const slashes = value.replace(/\//g, "\\").replace(/[\\]+$/, "");
  const path = slashes.startsWith("\\\\?\\") ? slashes.slice(4) : slashes;
  return path.toLowerCase();
}

export function ownerIndex(apps: InstalledApp[]) {
  return apps.flatMap((app) => app.locations.map((location) => ({ app, location, key: pathKey(location.path) })))
    .sort((a, b) => b.key.length - a.key.length);
}

export function findOwner(index: Owner[], path: string): Owner | undefined {
  const needle = pathKey(path);
  const match = index.find((owner) => needle === owner.key || needle.startsWith(owner.key + "\\"));
  return match && !match.location.shared ? match : undefined;
}

export const roleLabel = {
  install: "Файлы программы",
  data: "Данные и настройки",
  cache: "Локальные данные и кэш",
};

export const evidenceLabel: Record<string, string> = {
  registry: "Папка установки из реестра Windows",
  "installer-path": "Путь значка совпадает с папкой деинсталлятора",
  package: "Путь из сведений о пакете Windows",
  profile: "Известная папка данных этой программы",
};

const gib = 1024 ** 3;
const location = (path: string, role: AppLocation["role"] = "install", evidence = "registry"): AppLocation =>
  ({ path, role, evidence, shared: false });

export const demoApps: Catalog = {
  warning: null,
  apps: [
    { id: "steam", name: "Steam", publisher: "Valve", version: "2.10", source: "desktop",
      reportedBytes: 2.4 * gib, locations: [location("C:\\SteamLibrary")], action: "uninstall" },
    { id: "visual-studio", name: "Visual Studio Community", publisher: "Microsoft", version: "17.14",
      source: "desktop", reportedBytes: 18.6 * gib, action: "settings",
      locations: [location("C:\\Program Files\\Инструменты разработки")] },
    { id: "discord", name: "Discord", publisher: "Discord Inc.", version: "1.0", source: "desktop",
      reportedBytes: 1.1 * gib, action: "uninstall",
      locations: [location("C:\\Users\\Demo\\AppData\\Local\\Discord"), location("C:\\Users\\Demo\\AppData\\Roaming\\discord", "data", "profile")] },
    { id: "docker", name: "Docker Desktop", publisher: "Docker Inc.", version: "4.52", source: "desktop",
      reportedBytes: 2.3 * gib, action: "uninstall",
      locations: [location("C:\\Program Files\\Docker"), location("C:\\Users\\Demo\\AppData\\Local\\Docker", "data", "profile")] },
    { id: "obs", name: "OBS Studio", publisher: "OBS Project", version: "32.0", source: "desktop",
      reportedBytes: 0.62 * gib, locations: [location("C:\\Program Files\\OBS Studio")], action: "uninstall" },
    { id: "spotify", name: "Spotify", publisher: "Spotify AB", version: "1.2", source: "store",
      reportedBytes: null, locations: [location("C:\\Users\\Demo\\AppData\\Local\\Packages\\Spotify", "data", "package")], action: "uninstall" },
    { id: "photos", name: "Фотографии", publisher: "Microsoft", version: "2025.11", source: "store",
      reportedBytes: null, locations: [], action: "protected" },
    { id: "browser", name: "Google Chrome", publisher: "Google LLC", version: "143.0", source: "desktop",
      reportedBytes: 0.9 * gib, locations: [location("C:\\Program Files\\Google\\Chrome"),
        location("C:\\Users\\Demo\\AppData\\Local\\Google\\Chrome\\User Data", "data", "profile")], action: "uninstall" },
  ],
};

const demoBytes: Record<string, number[]> = {
  steam: [112.4], "visual-studio": [24.1], discord: [1.2, 0.8], docker: [2.4, 9.8],
  obs: [0.65], spotify: [0.8], browser: [1.0, 3.4],
};
export const demoMeasurements = Object.fromEntries(demoApps.apps.flatMap((app) => {
  const amounts = demoBytes[app.id];
  if (!amounts) return [];
  return [[app.id, { id: app.id, bytes: amounts.reduce((sum, value) => sum + value, 0) * gib,
    partial: false, locations: app.locations.map((item, index) => ({
      path: item.path, bytes: amounts[index] * gib, partial: false,
    })) } satisfies AppSize]];
})) as Record<string, AppSize>;
