import { useCallback, useEffect, useRef, useState } from "react";
import {
  appApi, demoApps, demoMeasurements,
  type AppSize, type Catalog, type InstalledApp, type MeasureUpdate,
} from "./applications-data";
import { desktop } from "./data";

export type Notice = {
  text: string;
  error?: boolean;
  action?: { kind: "queue" } | { kind: "rescan"; path: string };
} | null;

export function useApplications(notify: (notice: Notice) => void) {
  const [catalog, setCatalog] = useState<Catalog>(desktop ? { apps: [], warning: null } : demoApps);
  const [measurements, setMeasurements] = useState<Record<string, AppSize>>(desktop ? {} : demoMeasurements);
  const [loading, setLoading] = useState(desktop);
  const [measuring, setMeasuring] = useState(false);
  const [stopping, setStopping] = useState(false);
  const [progress, setProgress] = useState<MeasureUpdate | null>(null);
  const [uninstalling, setUninstalling] = useState<string | null>(null);
  const loadingRef = useRef(false);
  const knownApps = useRef<Catalog>(catalog);
  const measuringRef = useRef(false);
  const removingRef = useRef(false);

  const refresh = useCallback(async () => {
    if (!desktop || loadingRef.current) return;
    loadingRef.current = true;
    setLoading(true);
    try {
      const next = await appApi.catalog();
      const old = knownApps.current;
      knownApps.current = next;
      setCatalog(next);
      setMeasurements((previous) => Object.fromEntries(next.apps.flatMap((app) => {
        const measure = previous[app.id];
        const oldApp = old.apps.find((item) => item.id === app.id);
        return measure && oldApp?.version === app.version && app.locations.length === measure.locations.length
          && app.locations.every((location) => measure.locations.some((item) => item.path === location.path))
          ? [[app.id, measure]] : [];
      })));
    } catch (error) {
      notify({ text: String(error), error: true });
    } finally {
      loadingRef.current = false;
      setLoading(false);
    }
  }, [notify]);

  useEffect(() => { void refresh(); }, [refresh]);

  function remember(result: AppSize) {
    setMeasurements((previous) => ({ ...previous, [result.id]: result }));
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
        if (update.result) remember(update.result);
      });
      if (results.length) {
        setMeasurements((previous) => ({ ...previous, ...Object.fromEntries(results.map((item) => [item.id, item])) }));
      }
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
      await refresh();
    } catch (error) {
      notify({ text: String(error), error: true });
    } finally {
      removingRef.current = false;
      setUninstalling(null);
    }
  }

  return { catalog, measurements, loading, measuring, stopping, progress, uninstalling,
    refresh, measure, stopMeasurement, uninstall };
}

export type ApplicationState = ReturnType<typeof useApplications>;
