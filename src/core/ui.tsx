// Shared small UI pieces.
import { useEffect, useState, type ReactNode } from "react";
import { useQueryClient } from "@tanstack/react-query";
import type { Energy } from "./api";

/** Spec: no more than 7 items visible in any list by default. */
export const LIST_LIMIT = 7;

/** Refetch everything after a change. Data is local, so this is cheap. */
export function useRefresh() {
  const qc = useQueryClient();
  return () => qc.invalidateQueries();
}

export function Button({
  children,
  onClick,
  kind = "plain",
  type = "button",
  disabled,
  title,
}: {
  children: ReactNode;
  onClick?: () => void;
  kind?: "plain" | "primary" | "action";
  type?: "button" | "submit";
  disabled?: boolean;
  title?: string;
}) {
  const styles = {
    plain: "bg-slate-800 hover:bg-slate-700 text-slate-100",
    primary: "bg-brand hover:brightness-110 text-slate-950 font-semibold",
    // The single "needs action" accent.
    action: "bg-accent hover:brightness-110 text-slate-950 font-semibold",
  }[kind];
  return (
    <button
      type={type}
      title={title}
      disabled={disabled}
      onClick={onClick}
      className={`min-h-10 rounded-lg px-4 py-2 text-sm disabled:opacity-50 ${styles}`}
    >
      {children}
    </button>
  );
}

/** Renders up to 7 items, with a "Show more" link for the rest. */
export function ShortList<T>({
  items,
  render,
  empty,
  extra = 0,
}: {
  items: T[];
  render: (item: T) => ReactNode;
  empty: ReactNode;
  /** Items the backend already left out (it also caps at 7). */
  extra?: number;
}) {
  const [all, setAll] = useState(false);
  if (items.length === 0) return <p className="text-sm text-slate-500">{empty}</p>;
  const shown = all ? items : items.slice(0, LIST_LIMIT);
  const hidden = items.length - shown.length;
  return (
    <div className="space-y-2">
      {shown.map(render)}
      {hidden > 0 && (
        <button className="text-sm text-slate-400 hover:text-slate-200" onClick={() => setAll(true)}>
          Show {hidden} more
        </button>
      )}
      {extra > 0 && <p className="text-sm text-slate-500">And {extra} more.</p>}
    </div>
  );
}

export function EnergyTag({ energy }: { energy: Energy | null }) {
  if (!energy) return null;
  const label = { low: "Low energy", medium: "Medium energy", high: "High energy" }[energy];
  return <span className="rounded bg-slate-800 px-2 py-0.5 text-xs text-slate-300">{label}</span>;
}

export function Section({ title, children, right }: { title: string; children: ReactNode; right?: ReactNode }) {
  return (
    <section className="space-y-3">
      <div className="flex items-center justify-between">
        <h2 className="text-sm font-semibold uppercase tracking-wide text-slate-400">{title}</h2>
        {right}
      </div>
      {children}
    </section>
  );
}

/** Calls `onClose` when Esc is pressed. For modals and side panels. */
export function useEscape(onClose: () => void) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);
}

/** Input style used across forms. */
export const field = "w-full rounded-lg bg-slate-900 px-3 py-2 text-sm outline-none ring-1 ring-slate-700 focus:ring-brand";

/** A labeled form field. */
export function Field({ label, children, className = "" }: { label: string; children: ReactNode; className?: string }) {
  return (
    <label className={`block space-y-1 text-xs text-slate-400 ${className}`}>
      <span className="block">{label}</span>
      {children}
    </label>
  );
}

/** Side panel that slides over the right of the screen. Esc or a click outside closes it. */
export function Drawer({ onClose, children, wide = false }: { onClose: () => void; children: ReactNode; wide?: boolean }) {
  useEscape(onClose);
  return (
    <div className="fixed inset-0 z-10 flex justify-end bg-black/50" onClick={onClose}>
      <div
        className={`h-full w-full ${wide ? "max-w-2xl" : "max-w-md"} space-y-4 overflow-y-auto bg-slate-950 p-6`}
        onClick={(e) => e.stopPropagation()}
      >
        {children}
      </div>
    </div>
  );
}

/** Centered dialog. */
export function Modal({ onClose, children, title }: { onClose: () => void; children: ReactNode; title?: string }) {
  useEscape(onClose);
  return (
    <div className="fixed inset-0 z-20 flex items-center justify-center bg-black/60 p-6" onClick={onClose}>
      <div className="max-h-full w-full max-w-lg space-y-4 overflow-y-auto rounded-xl bg-slate-950 p-6 ring-1 ring-slate-800" onClick={(e) => e.stopPropagation()}>
        {title && <h2 className="text-lg font-semibold">{title}</h2>}
        {children}
      </div>
    </div>
  );
}

/**
 * Runs an async action, refreshes data after, and keeps the error text.
 * Usage: const { run, error } = useAction(); run(() => api.x());
 */
export function useAction() {
  const refresh = useRefresh();
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  async function run<T>(f: () => Promise<T>): Promise<T | undefined> {
    setError("");
    setBusy(true);
    try {
      const r = await f();
      refresh();
      return r;
    } catch (e) {
      setError(typeof e === "string" ? e : e instanceof Error ? e.message : "Something went wrong.");
      return undefined;
    } finally {
      setBusy(false);
    }
  }
  return { run, error, setError, busy };
}

export function ErrorText({ error }: { error: string }) {
  return error ? <p className="text-sm text-accent">{error}</p> : null;
}

/** A small stat tile. */
export function Tile({ label, value, sub, onClick }: { label: string; value: ReactNode; sub?: ReactNode; onClick?: () => void }) {
  const Tag = onClick ? "button" : "div";
  return (
    <Tag onClick={onClick} className={`rounded-xl bg-slate-900 p-4 text-left ${onClick ? "hover:bg-slate-800" : ""}`}>
      <div className="text-xs uppercase tracking-wide text-slate-500">{label}</div>
      <div className="mt-1 text-2xl font-semibold">{value}</div>
      {sub && <div className="mt-1 text-xs text-slate-400">{sub}</div>}
    </Tag>
  );
}

/** Re-renders every `ms` so clocks and countdowns stay current. */
export function useNow(ms = 1000) {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), ms);
    return () => clearInterval(t);
  }, [ms]);
  return now;
}

/** "4:05" from milliseconds. */
export function clock(ms: number): string {
  const s = Math.max(0, Math.ceil(ms / 1000));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = String(s % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${sec}` : `${m}:${sec}`;
}

export const WEEKDAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
