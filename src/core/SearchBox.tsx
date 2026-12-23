// Global search (Ctrl+K). One box for every section.
// Never searches the password vault.
import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useQuery } from "@tanstack/react-query";
import { field, useEscape } from "./ui";
import { useUi } from "./store";
import { useCatalog } from "../modules/life/Fields";

interface Hit {
  kind: string;
  id: string;
  module: string;
  title: string;
  snippet: string;
}

/** Bold the [matched] words in a snippet. */
function Snippet({ text }: { text: string }) {
  const parts = text.split(/(\[[^\]]*\])/);
  return (
    <span>
      {parts.map((p, i) =>
        p.startsWith("[") ? (
          <b key={i} className="text-slate-100">
            {p.slice(1, -1)}
          </b>
        ) : (
          <span key={i}>{p}</span>
        ),
      )}
    </span>
  );
}

export function SearchBox() {
  const { searchOpen, setSearchOpen, setScreen, setOpenItem } = useUi();
  const [text, setText] = useState("");
  const [q, setQ] = useState("");
  const [sel, setSel] = useState(0);
  const catalog = useCatalog();
  const ready = useQuery({
    queryKey: ["search-ready", searchOpen],
    queryFn: () => invoke<number>("search_prepare"),
    enabled: searchOpen,
    gcTime: 0,
  });
  const hits = useQuery({
    queryKey: ["search", q, ready.dataUpdatedAt],
    queryFn: () => invoke<Hit[]>("search", { text: q }),
    enabled: searchOpen && ready.isSuccess && q.trim().length > 0,
  });
  const close = () => {
    setSearchOpen(false);
    setText("");
    setQ("");
  };
  useEscape(close);

  // Wait for a short pause in typing before searching.
  useEffect(() => {
    const t = setTimeout(() => {
      setQ(text);
      setSel(0);
    }, 150);
    return () => clearTimeout(t);
  }, [text]);

  if (!searchOpen) return null;
  const list = hits.data ?? [];
  const name = (m: string) =>
    catalog?.modules.find((x) => x.id === m)?.name ??
    {
      tasks: "Tasks",
      chores: "Chores",
      calendar: "Calendar",
      money: "Money",
      gym: "Gym",
    }[m] ??
    m;

  function go(h: Hit) {
    const life = catalog?.modules.some((m) => m.id === h.module);
    setScreen(
      h.module === "tasks" ||
        h.module === "chores" ||
        h.module === "calendar" ||
        h.module === "money" ||
        h.module === "gym" ||
        life
        ? h.module
        : "today",
    );
    if (life && h.kind === "item") setOpenItem(h.id);
    close();
  }

  return (
    <div
      className="fixed inset-0 z-30 flex items-start justify-center bg-black/60 p-6 pt-24"
      onClick={close}
    >
      <div
        className="w-full max-w-xl space-y-2 rounded-xl bg-slate-950 p-4 ring-1 ring-slate-800"
        onClick={(e) => e.stopPropagation()}
      >
        <input
          autoFocus
          className={field}
          placeholder="Search everything"
          value={text}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown")
              setSel((s) => Math.min(s + 1, list.length - 1));
            if (e.key === "ArrowUp") setSel((s) => Math.max(s - 1, 0));
            if (e.key === "Enter" && list[sel]) go(list[sel]);
          }}
        />
        {q.trim() && hits.isSuccess && list.length === 0 && (
          <p className="px-2 py-3 text-sm text-slate-500">Nothing found.</p>
        )}
        <ul className="max-h-96 overflow-y-auto">
          {list.map((h, i) => (
            <li key={`${h.kind}:${h.id}`}>
              <button
                onMouseEnter={() => setSel(i)}
                onClick={() => go(h)}
                className={`w-full rounded-lg px-3 py-2 text-left ${i === sel ? "bg-slate-800" : ""}`}
              >
                <div className="flex items-baseline gap-2">
                  <span className="font-medium">{h.title}</span>
                  <span className="ml-auto text-xs text-slate-500">
                    {name(h.module)}
                  </span>
                </div>
                {h.snippet && h.snippet.includes("[") && (
                  <div className="truncate text-xs text-slate-400">
                    <Snippet text={h.snippet} />
                  </div>
                )}
              </button>
            </li>
          ))}
        </ul>
        <p className="px-1 text-xs text-slate-600">
          Passwords are never searched.
        </p>
      </div>
    </div>
  );
}
