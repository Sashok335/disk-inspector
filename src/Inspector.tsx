import { useLayoutEffect, useRef, type ReactNode } from "react";

export function Inspector({ label, className = "", children }: {
  label: string;
  className?: string;
  children: ReactNode;
}) {
  const ref = useRef<HTMLElement>(null);

  useLayoutEffect(() => {
    const pane = ref.current;
    if (!pane) return;
    const measure = () => pane.style.setProperty("--inspector-height", `${pane.offsetHeight}px`);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(pane);
    return () => observer.disconnect();
  }, []);

  return <aside ref={ref} className={className ? `inspector ${className}` : "inspector"} aria-label={label}>{children}</aside>;
}
