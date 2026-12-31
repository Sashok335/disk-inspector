import { ChartPie } from "lucide-react";
import { useEffect, useMemo, useState, type CSSProperties } from "react";
import { api, demoReportFolder, size, type Entry, type MapBranch } from "./data";

const center = 180;
const circle = Math.PI * 2;
const ring = 36;
const hole = 54;
const percent = new Intl.NumberFormat("ru-RU", { style: "percent", maximumFractionDigits: 1 });
const colors = ["#edad72", "#78c1c7", "#b2a1dd", "#9dbe83", "#ed8e9f", "#e4c465", "#8eace8", "#cf9cbe"];
type Sector = { entry: Entry | null; bytes: number; depth: number; start: number; end: number; key: string; color?: string };

function layout(branches: MapBranch[], total: number) {
  const sectors: Sector[] = [];
  function add(items: MapBranch[], bytes: number, start: number, end: number, depth: number, key: string, parentColor?: string) {
    if (!items.length || bytes <= 0) return;
    const weight = Math.max(bytes, items.reduce((sum, { entry }) => sum + entry.bytes, 0));
    const span = end - start;
    let angle = start;
    for (const [index, { entry, children }] of items.entries()) {
      const next = angle + span * entry.bytes / weight;
      if (next - angle > 0.007) {
        const color = parentColor ?? colors[index % colors.length];
        sectors.push({ entry, bytes: entry.bytes, depth, start: angle, end: next, key: String(entry.id), color });
        add(children, entry.bytes, angle, next, depth + 1, String(entry.id), color);
      }
      angle = next;
    }
    if (end - angle > 0.007) sectors.push({
      entry: null, depth, start: angle, end,
      bytes: Math.max(0, Math.round((end - angle) / span * weight)), key: `rest:${key}`,
    });
  }
  add(branches, total, -Math.PI / 2, circle - Math.PI / 2, 0, "root");
  return sectors;
}

function sectorPath({ depth, start, end }: Sector) {
  const inner = hole + depth * ring;
  const outer = inner + ring - 1.5;
  const pad = Math.min(0.008, (end - start) * 0.14);
  const from = start + pad;
  const to = end - pad;
  const point = (angle: number, radius: number) =>
    `${center + Math.cos(angle) * radius} ${center + Math.sin(angle) * radius}`;
  const large = to - from > Math.PI ? 1 : 0;
  return `M ${point(from, outer)} A ${outer} ${outer} 0 ${large} 1 ${point(to, outer)}
    L ${point(to, inner)} A ${inner} ${inner} 0 ${large} 0 ${point(from, inner)} Z`;
}

export function Sunburst({ branches, folder, selected, onOpen, onMenu, empty }: {
  branches: MapBranch[];
  folder: Entry;
  selected: number | undefined;
  onMenu: import("./EntryMenu").OpenMenu;
  onOpen: (entry: Entry) => void;
  empty: string;
}) {
  const sectors = useMemo(() => layout(branches, folder.bytes), [branches, folder.bytes]);
  const [preview, setPreview] = useState<Sector | null>(null);
  const shown = preview ?? sectors.find(({ entry }) => entry?.id === selected);
  const title = shown ? shown.entry?.name ?? "Остальные" : folder.name;
  if (!sectors.length) return <div className="treemap">
    <div className="map-empty"><ChartPie size={24} aria-hidden="true" /><span>{empty}</span></div>
  </div>;
  return (
    <div className="sunburst">
      <div className="sunburst-figure">
        <svg viewBox="0 0 360 360" role="group" aria-label="Круговая карта вложенных папок">
          {sectors.map((sector) => {
            const { entry, depth, bytes, key } = sector;
            const label = `${entry?.name ?? "Остальные"} · ${size(bytes)}`;
            const activate = () => { if (entry) onOpen(entry); };
            return <path key={key} d={sectorPath(sector)} data-depth={depth}
              className={entry ? `sunburst-slice${entry.id === selected ? " selected" : ""}` : "sunburst-remainder"}
              style={entry ? { "--sector-color": sector.color } as CSSProperties : undefined}
              role={entry ? "button" : "img"} tabIndex={entry ? depth === 0 ? 0 : -1 : undefined} aria-label={label}
              aria-pressed={entry && !entry.directory ? entry.id === selected : undefined}
              onPointerEnter={() => setPreview(sector)} onPointerLeave={() => setPreview(null)}
              onFocus={() => setPreview(sector)} onBlur={() => setPreview(null)}
              onContextMenu={e => entry && onMenu(e, entry)} onClick={activate} onKeyDown={(event) => {
                if (entry && (event.key === "Enter" || event.key === " ")) { event.preventDefault(); activate(); }
              }}><title>{label}</title></path>;
          })}
        </svg>
        <div className="sunburst-center" aria-hidden="true">
          <strong>{size(shown?.bytes ?? folder.bytes)}</strong>
          <span>{shown && folder.bytes > 0 ? percent.format(shown.bytes / folder.bytes) : "в папке"}</span>
        </div>
      </div>
      <div className="sunburst-details">
        <div className="sunburst-key" title={shown?.entry?.path ?? title}>
          <strong>{title}</strong>
          <span>{shown ? shown.entry ? shown.entry.directory ? "Папка" : "Файл" : "Остальные объекты" : "Текущая папка"}</span>
        </div>
        <ul className="sunburst-legend" aria-label="Крупнейшие объекты папки">
          {sectors.filter(({ entry, depth }) => entry && depth === 0).slice(0, 6).map((sector) => (
            <li key={sector.key}><button type="button" className={preview?.key === sector.key ? "preview" : undefined}
              onContextMenu={e => onMenu(e, sector.entry!)} title={sector.entry!.name} onClick={() => onOpen(sector.entry!)}
              onPointerEnter={() => setPreview(sector)} onPointerLeave={() => setPreview(null)}
              onFocus={() => setPreview(sector)} onBlur={() => setPreview(null)}>
              <i style={{ backgroundColor: sector.color }} aria-hidden="true" />
              <span>{sector.entry!.name}</span><small>{size(sector.bytes)}</small>
            </button></li>
          ))}
        </ul>
      </div>
    </div>
  );
}

export function SunburstMap({ scanId, folder, demo, selected, onOpen, onMenu }: {
  scanId: number;
  folder: Entry;
  demo: boolean;
  selected: number | undefined;
  onMenu: import("./EntryMenu").OpenMenu;
  onOpen: (entry: Entry) => void;
}) {
  const [branches, setBranches] = useState<MapBranch[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const folderId = folder.id;
  useEffect(() => {
    if (demo) {
      function children(id: number, caps: number[]): MapBranch[] {
        const [limit, ...rest] = caps;
        if (limit == null) return [];
        return demoReportFolder(scanId, id, "", null, limit).items
          .filter(({ bytes }) => bytes > 0).map((entry) => ({
            entry, children: entry.directory ? children(entry.id, rest) : [],
          }));
      }
      setBranches(children(folderId, [14, 6, 3]));
      return;
    }
    let active = true;
    void api.mapBranches(scanId, folderId).then((value) => {
      if (active) setBranches(value);
    }).catch((failure: unknown) => { if (active) setError(String(failure)); });
    return () => { active = false; };
  }, [demo, scanId, folderId, attempt]);
  if (error) return <div className="tool-empty">
    <p className="error-text" role="alert">{error}</p>
    <button className="button secondary" type="button" onClick={() => { setError(null); setAttempt(attempt + 1); }}>Повторить</button>
  </div>;
  if (!branches) return <p className="tool-empty quiet" role="status">Загружаю уровни карты…</p>;
  return <Sunburst branches={branches} folder={folder} selected={selected} onMenu={onMenu} onOpen={onOpen} empty="Здесь нет объектов с ненулевым размером" />;
}
