import { Monitor } from "lucide-react";
import { useEffect, useLayoutEffect, useState, type ReactNode } from "react";

const themes = [
  { id: "graphite", label: "Графит", description: "Тёмные тона, янтарный акцент" },
  { id: "midnight", label: "Полночь", description: "Холодные тона, голубой акцент" },
  { id: "paper", label: "Бумага", description: "Светлый фон, медный акцент" },
  { id: "system", label: "Как в системе", description: "Следует за светлым и тёмным режимом" },
] as const;

type Theme = typeof themes[number]["id"];
type Palette = Exclude<Theme, "system">;

const storageKey = "disk-inspector.theme";
const darkMode = window.matchMedia("(prefers-color-scheme: dark)");

function savedTheme(): Theme {
  try {
    const saved = localStorage.getItem(storageKey);
    return themes.find(({ id }) => id === saved)?.id ?? "graphite";
  } catch {
    return "graphite";
  }
}

export function useAppearance() {
  const [theme, setTheme] = useState(savedTheme);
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

  function chooseTheme(next: Theme) {
    setTheme(next);
    try { localStorage.setItem(storageKey, next); }
    catch { /* The theme can still change if storage is unavailable. */ }
  }

  return { theme, systemPalette, chooseTheme };
}

export function Appearance({ theme, systemPalette, chooseTheme, children }: ReturnType<typeof useAppearance> & { children?: ReactNode }) {
  return (
    <main className="main settings-main">
      <div className="page-heading"><h1>Настройки</h1></div>
      <fieldset className="theme-picker" aria-describedby="theme-hint">
        <legend>Оформление</legend>
        <p id="theme-hint" className="theme-hint">Тема применяется сразу ко всему приложению.</p>
        <div className="theme-grid">
          {themes.map(({ id, label, description }) => (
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
      {children}
    </main>
  );
}
