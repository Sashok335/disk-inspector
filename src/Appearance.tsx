import { ChartPie, Gauge, LayoutGrid, Monitor, Palette as PaletteIcon, X } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";

const themeGroups = { classic: "Классика", neon: "Неон", contrast: "Контраст" } as const;
type ThemeGroup = keyof typeof themeGroups;

const themes = [
  { id: "graphite", group: "classic", label: "Графит", description: "Тёмные тона, янтарный акцент" },
  { id: "midnight", group: "classic", label: "Полночь", description: "Холодные тона, голубой акцент" },
  { id: "paper", group: "classic", label: "Бумага", description: "Светлый фон, медный акцент" },
  { id: "jade", group: "classic", label: "Нефрит", description: "Глубокий зелёный, диагональная фактура" },
  { id: "dusk", group: "classic", label: "Сумерки", description: "Сливовый фон, лавандовый акцент и точки" },
  { id: "blueprint", group: "classic", label: "Чертёж", description: "Светлая сталь, синий акцент и двойная сетка" },
  { id: "clay", group: "classic", label: "Терракота", description: "Тёплый светлый фон, глиняный акцент и штриховка" },
  { id: "system", group: "classic", label: "Как в системе", description: "Следует за светлым и тёмным режимом" },
  { id: "red-neon", group: "neon", label: "Красный неон", description: "Яркий алый на почти чёрном фоне" },
  { id: "ion", group: "neon", label: "Ион", description: "Бирюзовый акцент и холодная сетка" },
  { id: "ultraviolet", group: "neon", label: "Ультрафиолет", description: "Сиреневый акцент и точечная фактура" },
  { id: "obsidian", group: "contrast", label: "Обсидиан", description: "Угольный фон и приглушённый красный" },
  { id: "monochrome", group: "contrast", label: "Монохром", description: "Чёрный фон, белый акцент и чёткие границы" },
] as const;

type Theme = typeof themes[number]["id"];
type Palette = Exclude<Theme, "system">;

const storageKey = "disk-inspector.theme";
const effectsKey = "disk-inspector.effects";
const chartKey = "disk-inspector.chart";
const loadKey = "disk-inspector.scan-load";
const incrementalKey = "disk-inspector.scan-usn";
const darkMode = window.matchMedia("(prefers-color-scheme: dark)");
type ChartStyle = "treemap" | "sunburst";
type ScanLoad = "normal" | "gentle";

function readPreference(key: string) {
  try { return localStorage.getItem(key); }
  catch { return null; }
}

function persist(key: string, value: string) {
  try { localStorage.setItem(key, value); }
  catch { /* The preference still applies for this session. */ }
}

function savedTheme(): Theme {
  try {
    const saved = localStorage.getItem(storageKey);
    return themes.find(({ id }) => id === saved)?.id ?? "graphite";
  } catch {
    return "graphite";
  }
}

function savedEffects() {
  try { return localStorage.getItem(effectsKey) !== "off"; }
  catch { return true; }
}

export function useAppearance() {
  const [theme, setTheme] = useState(savedTheme);
  const [effects, setEffects] = useState(savedEffects);
  const [chart, setChart] = useState<ChartStyle>(() => readPreference(chartKey) === "sunburst" ? "sunburst" : "treemap");
  const [scanLoad, setScanLoad] = useState<ScanLoad>(() => readPreference(loadKey) === "gentle" ? "gentle" : "normal");
  const [incremental, setIncremental] = useState(() => readPreference(incrementalKey) === "on");
  const [systemDark, setSystemDark] = useState(darkMode.matches);
  const systemPalette: Palette = systemDark ? "graphite" : "paper";

  useEffect(() => {
    const synchronize = () => setSystemDark(darkMode.matches);
    darkMode.addEventListener("change", synchronize);
    synchronize();
    return () => darkMode.removeEventListener("change", synchronize);
  }, []);

  useLayoutEffect(() => {
    document.documentElement.dataset.palette = theme === "system" ? systemPalette : theme;
  }, [theme, systemPalette]);

  useLayoutEffect(() => {
    document.documentElement.dataset.effects = effects ? "on" : "off";
  }, [effects]);

  function chooseTheme(next: Theme) {
    setTheme(next);
    try { localStorage.setItem(storageKey, next); }
    catch { /* The theme can still change if storage is unavailable. */ }
  }

  function chooseEffects(enabled: boolean) {
    setEffects(enabled);
    try { localStorage.setItem(effectsKey, enabled ? "on" : "off"); }
    catch { /* The preference still applies for this session. */ }
  }

  function chooseChart(next: ChartStyle) {
    setChart(next);
    persist(chartKey, next);
  }

  function chooseScanLoad(next: ScanLoad) {
    setScanLoad(next);
    persist(loadKey, next);
  }

  function chooseIncremental(enabled: boolean) {
    setIncremental(enabled);
    persist(incrementalKey, enabled ? "on" : "off");
  }

  return { theme, systemPalette, chooseTheme, effects, chooseEffects, chart, chooseChart, scanLoad, chooseScanLoad,
    incremental, chooseIncremental };
}

function ThemePicker({ theme, systemPalette, chooseTheme }: Pick<ReturnType<typeof useAppearance>, "theme" | "systemPalette" | "chooseTheme">) {
  const dialog = useRef<HTMLDialogElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const selected = themes.find(({ id }) => id === theme) ?? themes[0];
  const [group, setGroup] = useState<ThemeGroup>(selected.group);
  const palette = theme === "system" ? systemPalette : theme;

  return <>
    <section className="panel theme-settings" aria-labelledby="theme-settings-title">
      <span className="theme-settings-icon" aria-hidden="true"><PaletteIcon size={20} /></span>
      <div>
        <h2 id="theme-settings-title">Оформление</h2>
        <p>{selected.label}</p>
      </div>
      <button ref={trigger} className="button secondary" type="button" aria-haspopup="dialog" onClick={() => {
        setGroup(selected.group);
        dialog.current?.showModal();
      }}>Выбрать тему</button>
    </section>
    <dialog ref={dialog} className="uninstall-dialog theme-dialog" aria-labelledby="theme-dialog-title"
      onClose={() => trigger.current?.focus({ preventScroll: true })}>
      <header className="theme-dialog-heading">
        <h2 id="theme-dialog-title">Оформление</h2>
        <button type="button" className="icon-button" aria-label="Закрыть окно оформления"
          onClick={() => dialog.current?.close()}><X size={20} aria-hidden="true" /></button>
      </header>
      <div className="theme-toolbar">
        <div className="theme-groups" role="group" aria-label="Категории тем">
          {(Object.keys(themeGroups) as ThemeGroup[]).map((key) => (
            <button type="button" key={key} aria-pressed={group === key} onClick={() => setGroup(key)}>
              {themeGroups[key]}
            </button>
          ))}
        </div>
        <span className="theme-current" role="status"><i data-palette={palette} aria-hidden="true" />{selected.label}</span>
      </div>
      <fieldset className="theme-picker">
        <legend className="sr-only">{themeGroups[group]}</legend>
        <div className="theme-grid">
          {themes.filter((item) => item.group === group).map(({ id, label, description }) => (
            <label key={id} className="theme-option">
              <span className="theme-preview" data-palette={id === "system" ? systemPalette : id} aria-hidden="true">
                <span className="preview-sidebar"><i /><i /><i /></span>
                <span className="preview-chart"><i /><i /><i /><i /></span>
                {id === "system" && <span className="preview-system"><Monitor size={14} /></span>}
              </span>
              <span className="theme-option-heading">
                <span id={`theme-${id}`}>{label}</span>
                <input type="radio" name="theme" value={id} checked={theme === id}
                  aria-labelledby={`theme-${id}`} aria-describedby={`theme-description-${id}`}
                  onChange={() => chooseTheme(id)} />
              </span>
              <span className="theme-description" id={`theme-description-${id}`}>{description}</span>
            </label>
          ))}
        </div>
      </fieldset>
    </dialog>
  </>;
}

export function Appearance({ theme, systemPalette, chooseTheme, effects, chooseEffects, chart, chooseChart,
  scanLoad, chooseScanLoad, incremental, chooseIncremental, updatesPanel, children }: ReturnType<typeof useAppearance> & {
  updatesPanel?: ReactNode; children?: ReactNode;
}) {
  return (
    <main className="main settings-main">
      <div className="page-heading"><h1>Настройки</h1></div>
      {updatesPanel}
      <ThemePicker theme={theme} systemPalette={systemPalette} chooseTheme={chooseTheme} />
      <label className="panel appearance-effects">
        <span><strong id="effects-label">Анимация интерфейса</strong>
          <span id="effects-hint">Плавная подсветка карты и открытие панели сведений</span>
          <span className="motion-system-note">Системная настройка ограничивает движение.</span>
        </span>
        <input className="appearance-switch" type="checkbox" role="switch" checked={effects}
          aria-labelledby="effects-label" aria-describedby="effects-hint" onChange={(event) => chooseEffects(event.target.checked)} />
      </label>
      <div className="settings-options">
        <fieldset className="panel settings-choice">
          <legend>Диаграмма хранилища</legend>
          <div className="settings-choice-row">
            <label><LayoutGrid size={17} aria-hidden="true" />
              <span><strong>Блоки</strong><small>Площадь по объёму</small></span>
              <input type="radio" name="chart" value="treemap" checked={chart === "treemap"} onChange={() => chooseChart("treemap")} />
            </label>
            <label><ChartPie size={17} aria-hidden="true" />
              <span><strong>Круговая</strong><small>Кольца вложенности</small></span>
              <input type="radio" name="chart" value="sunburst" checked={chart === "sunburst"} onChange={() => chooseChart("sunburst")} />
            </label>
          </div>
        </fieldset>
        <fieldset className="panel settings-choice">
          <legend>Нагрузка сканирования</legend>
          <div className="settings-choice-row">
            <label><Gauge size={17} aria-hidden="true" />
              <span><strong>Обычная</strong><small>Параллельная запись при полном обходе</small></span>
              <input type="radio" name="scan-load" value="normal" checked={scanLoad === "normal"} onChange={() => chooseScanLoad("normal")} />
            </label>
            <label><Gauge size={17} aria-hidden="true" />
              <span><strong>Бережная</strong><small>Один поток с пониженным приоритетом</small></span>
              <input type="radio" name="scan-load" value="gentle" checked={scanLoad === "gentle"} onChange={() => chooseScanLoad("gentle")} />
            </label>
          </div>
        </fieldset>
      </div>
      <label className="panel appearance-effects">
        <span><strong id="usn-label">Частичный перескан NTFS</strong>
          <span id="usn-hint">Переиспользует неизменившиеся папки, если Windows даёт доступ к журналу USN. Первый скан готовит индекс.</span>
        </span>
        <input className="appearance-switch" type="checkbox" role="switch" checked={incremental}
          aria-labelledby="usn-label" aria-describedby="usn-hint" onChange={(event) => chooseIncremental(event.target.checked)} />
      </label>
      {children}
    </main>
  );
}
