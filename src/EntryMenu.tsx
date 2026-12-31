import { useLayoutEffect, useRef, type MouseEvent, type ReactNode } from "react";
import type { Entry, Scan } from "./data";

export type EntryMenuTarget = { entry: Entry; report: Scan; x: number; y: number; origin: Element };
export type OpenMenu = (event: MouseEvent, entry: Entry) => void;

export function EntryMenu({ target, close, commands }: {
  target: EntryMenuTarget;
  close: () => void;
  commands: { name: string; icon: ReactNode; disabled?: boolean; run: () => unknown }[];
}) {
  const panel = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = panel.current!;
    const rect = target.origin.getBoundingClientRect();
    const x = target.x || rect.left + 12;
    const y = target.y || rect.bottom;
    el.style.left = Math.max(6, Math.min(x, innerWidth - el.offsetWidth - 8)) + "px";
    el.style.top = Math.max(6, Math.min(y, innerHeight - el.offsetHeight - 8)) + "px";
    el.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus({ preventScroll: true });
    const outside = (e: Event) => { if (!el.contains(e.target as Node)) close(); };
    window.addEventListener("pointerdown", outside, true);
    window.addEventListener("scroll", outside, true);
    window.addEventListener("resize", outside);
    window.addEventListener("blur", outside);
    return () => {
      window.removeEventListener("pointerdown", outside, true);
      window.removeEventListener("scroll", outside, true);
      window.removeEventListener("resize", outside);
      window.removeEventListener("blur", outside);
    };
  }, [target]);
  return <div ref={panel} role="menu" className="entry-menu" aria-label={target.entry.name} onKeyDown={event => {
    const items = [...event.currentTarget.querySelectorAll<HTMLButtonElement>("button:not(:disabled)")];
    const i = items.indexOf(document.activeElement as HTMLButtonElement);
    if (event.key === "Escape" || event.key === "Tab") {
      event.preventDefault();
      (target.origin.matches("button,path") ? target.origin as HTMLElement : target.origin.querySelector<HTMLElement>("button"))?.focus();
      close();
    } else if (["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) {
      event.preventDefault();
      items[event.key === "Home" ? 0 : event.key === "End" ? items.length - 1 : (i + (event.key === "ArrowDown" ? 1 : -1) + items.length) % items.length]?.focus();
    }
  }}>
    <strong title={target.entry.path}>{target.entry.name}</strong>
    {commands.map(item => <button key={item.name} role="menuitem" type="button" disabled={item.disabled}
      onClick={() => { close(); item.run(); }}>{item.icon}{item.name}</button>)}
  </div>;
}
