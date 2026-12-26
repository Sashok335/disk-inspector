import { hierarchy, treemap, treemapSquarify } from "d3-hierarchy";
import { File, Folder, LayoutGrid } from "lucide-react";
import { useEffect, useRef, useState, type CSSProperties } from "react";
import { classification, size, type Entry } from "./data";

type Node = { entry?: Entry; children?: Node[] };
const percentage = new Intl.NumberFormat("ru-RU", { style: "percent", maximumFractionDigits: 1 });

export function Treemap({ items, selected, onOpen, totalBytes, empty }: {
  items: Entry[];
  selected: number | undefined;
  onOpen: (entry: Entry) => void;
  totalBytes: number;
  empty: string;
}) {
  const container = useRef<HTMLDivElement>(null);
  const [dimensions, setDimensions] = useState({ width: 0, height: 0 });

  useEffect(() => {
    const element = container.current;
    if (!element) return;
    const observer = new ResizeObserver(([measurement]) => {
      setDimensions({ width: measurement.contentRect.width, height: measurement.contentRect.height });
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  const largest = items.filter((item) => item.bytes > 0).slice(0, 15);
  const nodes = largest.length && dimensions.width > 0 && dimensions.height > 0
    ? treemap<Node>()
      .tile(treemapSquarify.ratio(1.34))
      .size([dimensions.width, dimensions.height])
      .paddingInner(5)
      .round(true)(
        hierarchy<Node>({ children: largest.map((entry) => ({ entry })) })
          .sum((node) => node.entry?.bytes ?? 0),
      ).leaves()
    : [];

  return (
    <div className="treemap" ref={container} aria-label="Карта занимаемого места">
      {largest.length === 0 && (
        <div className="map-empty"><LayoutGrid size={24} /><span>{empty}</span></div>
      )}
      {nodes.map(({ data, x0, x1, y0, y1 }) => {
        const entry = data.entry!;
        const width = x1 - x0;
        const height = y1 - y0;
        if (width < 2 || height < 2) return null;
        const info = classification(entry.rule);
        const Icon = entry.directory ? Folder : File;
        return (
          <button
            type="button" key={entry.id}
            className={entry.id === selected ? "map-tile selected" : "map-tile"}
            style={{
              left: x0, top: y0, width, height,
              "--tile-color": info.color,
            } as CSSProperties}
            aria-label={`${entry.name} · ${size(entry.bytes)}`}
            title={`${entry.name} · ${size(entry.bytes)}`}
            onClick={() => onOpen(entry)}
          >
            {width > 54 && height > 34 && (
              <span className="tile-label">
                {width > 120 && height > 84 && <Icon size={16} aria-hidden="true" />}
                <strong>{entry.name}</strong>
                {height > 56 && <span>{size(entry.bytes)}</span>}
              </span>
            )}
            {width > 144 && height > 108 && totalBytes > 0 && (
              <span className="tile-share" aria-hidden="true">{percentage.format(entry.bytes / totalBytes)}</span>
            )}
          </button>
        );
      })}
    </div>
  );
}
