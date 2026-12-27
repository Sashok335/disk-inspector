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

export function ObjectDrawer({ open, onClose, children }: {
  open: boolean;
  onClose: () => void;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDialogElement>(null);

  useLayoutEffect(() => {
    const dialog = ref.current;
    if (!dialog || !open) return;
    dialog.showModal();
    dialog.scrollTop = 0;
    return () => { if (dialog.open) dialog.close(); };
  }, [open]);

  return <dialog ref={ref} className="object-drawer" aria-labelledby="selected-object-heading"
    onCancel={(event) => { event.preventDefault(); onClose(); }}>
    {children}
  </dialog>;
}
