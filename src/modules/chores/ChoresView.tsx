// Chores: what's due today, the 10-minute reset, roulette, zone of the
// week, timers, and every chore by how often it repeats.
import { useEffect, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Button, ErrorText, Modal, Section, ShortList, WEEKDAYS, clock, field, useAction, useNow } from "../../core/ui";
import { choresApi, type Chore, type Frequency } from "./api";
import { ChoreEditor } from "./ChoreEditor";
import { Timers } from "./Timers";

export function ChoreRow({ c, onEdit }: { c: Chore; onEdit?: (c: Chore) => void }) {
  const { run } = useAction();
  return (
    <div className="flex items-center gap-3 rounded-lg bg-slate-900 px-3 py-2">
      <input
        type="checkbox"
        className="h-5 w-5 accent-teal-500"
        checked={c.done}
        onChange={(e) => run(() => choresApi.setDone(c.id, e.target.checked))}
        aria-label={`Done: ${c.title}`}
      />
      <button className="min-w-0 flex-1 text-left" onClick={() => onEdit?.(c)}>
        <div className={`truncate ${c.done ? "text-slate-500 line-through" : ""}`}>{c.title}</div>
        <div className="text-xs text-slate-500">
          {[c.data.zone, c.est_minutes ? `${c.est_minutes} min` : null, c.data.deep ? "Deep clean" : null].filter(Boolean).join(" · ")}
        </div>
      </button>
    </div>
  );
}

/** The 10-minute reset: picked chores and a countdown. */
function ResetRun({ onClose }: { onClose: () => void }) {
  const pick = useQuery({ queryKey: ["chores-reset"], queryFn: () => choresApi.resetPick(), staleTime: Infinity });
  const [endsAt] = useState(Date.now() + 10 * 60 * 1000);
  const now = useNow(1000);
  const board = useQuery({ queryKey: ["chores"], queryFn: choresApi.board });
  const left = endsAt - now;
  // Show live done state from the board for the picked chores.
  const live = (pick.data ?? []).map((p) => board.data?.chores.find((c) => c.id === p.id) ?? p);
  return (
    <Modal onClose={onClose} title="10-minute reset">
      <div className={`text-center font-mono text-5xl ${left <= 0 ? "text-accent" : "text-brand"}`}>{left > 0 ? clock(left) : "Time!"}</div>
      {live.length === 0 ? (
        <p className="text-sm text-slate-400">Nothing due. Enjoy the break.</p>
      ) : (
        <div className="space-y-2">
          {live.map((c) => (
            <ChoreRow key={c.id} c={c} />
          ))}
        </div>
      )}
      <p className="text-xs text-slate-500">Stop when the timer ends, even if the list isn't done. That still counts.</p>
      <Button kind="primary" onClick={onClose}>
        Done
      </Button>
    </Modal>
  );
}

function Roulette({ onClose }: { onClose: () => void }) {
  const [pick, setPick] = useState<Chore | null | undefined>(undefined);
  const { run } = useAction();
  async function spin() {
    setPick(await choresApi.roulette());
  }
  useEffect(() => {
    void spin();
  }, []);
  return (
    <Modal onClose={onClose} title="Chore roulette">
      {pick === null && <p className="text-slate-400">No chores yet.</p>}
      {pick && (
        <div className="space-y-1 text-center">
          <div className="text-2xl font-semibold">{pick.title}</div>
          <div className="text-sm text-slate-400">{[pick.data.zone, pick.est_minutes ? `${pick.est_minutes} min` : null].filter(Boolean).join(" · ")}</div>
        </div>
      )}
      <div className="flex justify-center gap-2">
        {pick && (
          <Button
            kind="primary"
            onClick={async () => {
              await run(() => choresApi.setDone(pick.id, true));
              onClose();
            }}
          >
            Did it
          </Button>
        )}
        <Button onClick={spin}>Spin again</Button>
      </div>
    </Modal>
  );
}

/** Printable chart of shared chores for renters (spec, optional). */
function PrintChart({ chores }: { chores: Chore[] }) {
  const shared = chores.filter((c) => c.data.shared);
  return (
    <div id="print-area" className="hidden print:block">
      <h1 style={{ fontSize: 20, marginBottom: 8 }}>Shared chores</h1>
      <table style={{ borderCollapse: "collapse", width: "100%", fontSize: 12 }}>
        <thead>
          <tr>
            <th style={{ border: "1px solid #000", padding: 4, textAlign: "left" }}>Chore</th>
            <th style={{ border: "1px solid #000", padding: 4 }}>How often</th>
            {WEEKDAYS.map((d) => (
              <th key={d} style={{ border: "1px solid #000", padding: 4 }}>
                {d.slice(0, 3)}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {shared.map((c) => (
            <tr key={c.id}>
              <td style={{ border: "1px solid #000", padding: 4 }}>{c.title}</td>
              <td style={{ border: "1px solid #000", padding: 4 }}>{c.data.frequency}</td>
              {WEEKDAYS.map((d) => (
                <td key={d} style={{ border: "1px solid #000", padding: 4, height: 24 }} />
              ))}
            </tr>
          ))}
        </tbody>
      </table>
      <p style={{ fontSize: 10, marginTop: 8 }}>Initial the day you did it.</p>
    </div>
  );
}

const GROUPS: { id: Frequency; label: string }[] = [
  { id: "daily", label: "Daily" },
  { id: "weekly", label: "Weekly" },
  { id: "monthly", label: "Monthly" },
];

export function ChoresView() {
  const board = useQuery({ queryKey: ["chores"], queryFn: choresApi.board });
  const [editing, setEditing] = useState<Chore | "new" | null>(null);
  const [mode, setMode] = useState<"reset" | "roulette" | null>(null);
  const [showAll, setShowAll] = useState(false);
  const { run, error } = useAction();

  if (!board.data) return null;
  const b = board.data;
  // Daily first, then weekly, then monthly.
  const rank = { daily: 0, weekly: 1, monthly: 2 };
  const due = b.chores.filter((c) => c.due).sort((x, y) => rank[x.data.frequency ?? "weekly"] - rank[y.data.frequency ?? "weekly"]);
  const doneToday = b.chores.filter((c) => c.done && c.data.frequency === "daily").length;

  return (
    <div className="mx-auto max-w-2xl space-y-8">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-2xl font-semibold">Chores</h1>
          <p className="text-sm text-slate-500">
            {due.length === 0 ? "All caught up." : `${due.length} to do.`} {doneToday > 0 && `${doneToday} done today.`}
          </p>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button kind="primary" onClick={() => setMode("reset")}>
            10-minute reset
          </Button>
          <Button onClick={() => setMode("roulette")}>Roulette</Button>
          <Button onClick={() => setEditing("new")}>+ Chore</Button>
        </div>
      </div>

      {b.chores.length === 0 && (
        <div className="space-y-3 rounded-xl bg-slate-900 p-4">
          <p>No chores yet. Start with a common list and change it to fit your place.</p>
          <Button kind="primary" onClick={() => run(choresApi.seedStarters)}>
            Add starter chores
          </Button>
        </div>
      )}

      {b.chores.length > 0 && (
        <Section title="To do now">
          <ShortList items={due} empty="Nothing due. Nice." render={(c) => <ChoreRow key={c.id} c={c} onEdit={setEditing} />} />
        </Section>
      )}

      {b.zone_of_week.zone && (
        <Section title={`Zone of the week: ${b.zone_of_week.zone}`}>
          <p className="text-sm text-slate-400">This week, give the {b.zone_of_week.zone.toLowerCase()} a deeper clean. Next week moves to the next zone.</p>
          <ShortList items={b.zone_of_week.chores} empty="No chores in this zone yet." render={(c) => <ChoreRow key={c.id} c={c} onEdit={setEditing} />} />
        </Section>
      )}

      <Timers />

      {b.chores.length > 0 && (
        <Section
          title="All chores"
          right={
            <button className="text-xs text-slate-500 hover:text-slate-300" onClick={() => setShowAll(!showAll)}>
              {showAll ? "Hide" : "Show"}
            </button>
          }
        >
          {showAll &&
            GROUPS.map((g) => {
              const list = b.chores.filter((c) => (c.data.frequency ?? "weekly") === g.id);
              return (
                <div key={g.id} className="space-y-2">
                  <h3 className="text-xs text-slate-500">{g.label}</h3>
                  <ShortList items={list} empty="None." render={(c) => <ChoreRow key={c.id} c={c} onEdit={setEditing} />} />
                </div>
              );
            })}
        </Section>
      )}

      <Section title="Trash night">
        <div className="flex items-center gap-3">
          <span className="text-sm text-slate-400">Pickup day</span>
          <select
            className={`${field.replace("w-full", "")} w-48`}
            value={b.trash_day ?? ""}
            onChange={(e) => run(() => choresApi.setTrashDay(e.target.value === "" ? null : Number(e.target.value)))}
          >
            <option value="">No reminder</option>
            {WEEKDAYS.map((d, i) => (
              <option key={d} value={i}>
                {d}
              </option>
            ))}
          </select>
        </div>
        {b.trash_day !== null && <p className="text-xs text-slate-500">Reminder at 7 PM on {WEEKDAYS[(b.trash_day + 6) % 7]}.</p>}
      </Section>

      {b.chores.some((c) => c.data.shared) && (
        <Section title="Shared chore chart">
          <p className="text-sm text-slate-400">A printable weekly chart of shared-area chores for renters.</p>
          <Button onClick={() => window.print()}>Print chart</Button>
        </Section>
      )}

      <ErrorText error={error} />
      <PrintChart chores={b.chores} />
      {editing && <ChoreEditor chore={editing === "new" ? null : editing} zones={b.zones} onClose={() => setEditing(null)} />}
      {mode === "reset" && <ResetRun onClose={() => setMode(null)} />}
      {mode === "roulette" && <Roulette onClose={() => setMode(null)} />}
    </div>
  );
}
