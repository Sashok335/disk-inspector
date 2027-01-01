import { useCallback, useEffect, useRef, useState } from "react";
import {
  appApi, demoApps, demoMeasurements,
  type Remaining, type AppSize, type Catalog, type InstalledApp, type MeasureUpdate,
} from "./applications-data";
import { desktop } from "./data";

export type Notice = {
  text: string;
  error?: boolean;
  action?: { kind: "queue" } | { kind: "rescan"; path: string };
} | null;

const sizesKey = "disk-inspector.app-sizes";
const appSignature = (app: InstalledApp) => JSON.stringify([app.version,
  app.locations.map(({ path, role, shared }) => JSON.stringify([path, role, shared])).sort()]);

function savedMeasurements(): Record<string, AppSize> {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(sizesKey) ?? "{}");
    if (!saved || typeof saved !== "object") return {};
    return Object.fromEntries(Object.entries(saved).filter(([id, value]) => value?.id === id
      && typeof value.signature === "string" && Number.isFinite(value.measuredAt)
      && Array.isArray(value.locations)));
  } catch { return {}; }
}

export function useApplications(notify: (notice: Notice) => void, storageReady: boolean, visible: boolean) {
  const [catalog, setCatalog] = useState<Catalog>(desktop ? { apps: [], warning: null } : demoApps);
  const [measurements, setMeasurements] = useState<Record<string, AppSize>>(() => desktop ? savedMeasurements() : demoMeasurements);
  const [loading, setLoading] = useState(desktop);
  const [measuring, setMeasuring] = useState(false);
  const [stopping, setStopping] = useState(false);
  const [progress, setProgress] = useState<MeasureUpdate | null>(null);
  const [uninstalling, setUninstalling] = useState<string | null>(null);
  const [review, setReview] = useState<{ app: InstalledApp; result?: Remaining; error?: string } | null>(null);
  const loadingRef = useRef(false);
  const loaded = useRef(false);
  const knownApps = useRef<Catalog>(catalog);
  const measuringRef = useRef(false);
  const removingRef = useRef(false);

  const refresh = useCallback(async () => {
    if (!desktop || loadingRef.current || measuringRef.current) return;
    loadingRef.current = true;
    setLoading(true);
    try {
      const next = await appApi.catalog();
      knownApps.current = next;
      loaded.current = true;
      setCatalog(next);
      setMeasurements((previous) => Object.fromEntries(next.apps.flatMap((app) => {
        const measure = previous[app.id];
        return measure?.signature === appSignature(app) ? [[app.id, measure]] : [];
      })));
      return true;
    } catch (error) {
      notify({ text: String(error), error: true });
      return false;
    } finally {
      loadingRef.current = false;
      setLoading(false);
    }
  }, [notify]);

  useEffect(() => {
    if (!desktop || loaded.current) return;
    if (visible) { void refresh(); return; }
    if (!storageReady) return;
    const task = window.requestIdleCallback(() => void refresh(), { timeout: 650 });
    return () => window.cancelIdleCallback(task);
  }, [refresh, storageReady, visible]);

  useEffect(() => {
    if (!desktop || measuring) return;
    try { localStorage.setItem(sizesKey, JSON.stringify(measurements)); }
    catch { /* The current session still has the measurements. */ }
  }, [measurements, measuring]);

  function remember(results: AppSize[]) {
    const time = Date.now();
    const apps = knownApps.current.apps;
    const entries = results.flatMap((result) => {
      const app = apps.find(({ id }) => id === result.id);
      return app ? [[result.id, { ...result, measuredAt: time, signature: appSignature(app) }] as const] : [];
    });
    if (entries.length) setMeasurements((previous) => ({ ...previous, ...Object.fromEntries(entries) }));
  }

  async function measure(appId: string | null) {
    if (!desktop) {
      notify({ text: "В демо уже показаны примерные результаты замера." });
      return;
    }
    if (measuringRef.current || loadingRef.current || removingRef.current) return;
    measuringRef.current = true;
    setMeasuring(true);
    setProgress(null);
    notify(null);
    try {
      const results = await appApi.measure(appId, (update) => {
        setProgress(update);
        if (update.result) remember([update.result]);
      });
      remember(results);
    } catch (error) {
      notify({ text: String(error), error: true });
    } finally {
      measuringRef.current = false;
      setMeasuring(false);
      setStopping(false);
    }
  }

  async function stopMeasurement() {
    setStopping(true);
    try {
      await appApi.cancelMeasure();
    } catch (error) {
      setStopping(false);
      notify({ text: String(error), error: true });
    }
  }

  async function checkRemaining(app: InstalledApp) {
    setReview({ app });
    try {
      if (!await refresh()) throw new Error("Список приложений не обновлён. Повтори проверку позже.");
      const result = await appApi.remaining(app.id);
      setReview(current => current?.app === app ? { app, result } : current);
    } catch (error) {
      setReview(current => current?.app === app ? { app, error: String(error) } : current);
    }
  }

  async function uninstall(app: InstalledApp) {
    if (!desktop) {
      notify({ text: "Это демонстрация. Деинсталлятор запускается на Windows." });
      return;
    }
    if (removingRef.current || measuringRef.current || loadingRef.current) return;
    removingRef.current = true;
    setUninstalling(app.id);
    notify(null);
    try {
      const result = await appApi.uninstall(app.id);
      notify({ text: result.message });
      if (result.status === "removed" || result.status === "pending") await checkRemaining(app);
      else await refresh();
    } catch (error) {
      notify({ text: String(error), error: true });
    } finally {
      removingRef.current = false;
      setUninstalling(null);
    }
  }

  return { catalog, measurements, loading, measuring, stopping, progress, uninstalling,
    review, checkRemaining, dismissReview: () => setReview(null), refresh, measure, stopMeasurement, uninstall };
}

export type ApplicationState = ReturnType<typeof useApplications>;
