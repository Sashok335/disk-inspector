import { useEffect, useRef, useState } from "react";
import { appApi, type InstalledApp } from "./applications-data";
import { desktop } from "./data";

// Share the visible row's request with the inspector and the full card.
const icons = new Map<string, Promise<string>>();
const waiting: (() => void)[] = [];
let available = 3;

async function loadIcon(id: string) {
  if (available) available--;
  else await new Promise<void>(resolve => waiting.push(resolve));
  try {
    const data = await appApi.icon(id);
    if (data.byteLength !== 4096) return "";
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 32;
    const context = canvas.getContext("2d");
    if (!context) return "";
    context.putImageData(new ImageData(new Uint8ClampedArray(data), 32, 32), 0, 0);
    return canvas.toDataURL();
  } catch { return ""; }
  finally {
    const next = waiting.shift();
    if (next) next();
    else available++;
  }
}

export function AppGlyph({ app, large = false }: { app: InstalledApp; large?: boolean }) {
  const ref = useRef<HTMLSpanElement>(null);
  const [image, setImage] = useState("");
  useEffect(() => {
    setImage("");
    if (!desktop || !ref.current) return;
    let active = true;
    const observer = new IntersectionObserver(entries => {
      if (!active || !entries.some(entry => entry.isIntersecting)) return;
      observer.disconnect();
      const key = JSON.stringify([app.id, app.version]);
      let icon = icons.get(key);
      if (!icon) {
        if (icons.size >= 256) icons.delete(icons.keys().next().value!);
        icon = loadIcon(app.id);
        icons.set(key, icon);
      }
      void icon.then(src => { if (active) setImage(src); });
    });
    observer.observe(ref.current);
    return () => { active = false; observer.disconnect(); };
  }, [app.id, app.version]);
  return <span ref={ref} aria-hidden="true" className={"app-glyph " + app.source + (large ? " large" : "")}>
    {image ? <img src={image} alt="" /> : Array.from(app.name.trim())[0]?.toUpperCase() ?? "·"}
  </span>;
}
