// Upkeep jobs: rows, the "done" dialog, and the job editor.
import { useState } from "react";
import { Button, Drawer, ErrorText, Field, field, Modal, ShortList, useAction } from "../../core/ui";
import { formatDay } from "../../core/time";
import { parseCents, usd } from "../money/money";
import { lifeApi, type Template, type Upkeep, type UpkeepInput } from "./api";
import { MONTHS, num, parseNum, statusTone, today, upkeepDue } from "./life";

export function UpkeepRow({ u, showItem = true, meterUnit }: { u: Upkeep; showItem?: boolean; meterUnit?: string | null }) {
  const { run, error } = useAction();
  const [details, setDetails] = useState(false);
  const [editing, setEditing] = useState(false);
  const [showSource, setShowSource] = useState(false);
  return (
    <div className="rounded-xl bg-slate-900 p-3">
      <div className="flex items-start gap-3">
        <div className="min-w-0 flex-1">
          <div className="font-medium">
            {u.title}
            {showItem && u.item_title && <span className="text-slate-400"> · {u.item_title}</span>}
          </div>
          <div className="text-xs text-slate-500">
            {u.schedule}
            {u.last_done_on && ` · Last done ${formatDay(u.last_done_on)}`}
            {u.last_done_meter != null && u.meter_unit && (u.last_done_on ? ` at ${num(u.last_done_meter)} ${u.meter_unit}` : ` · Counting from ${num(u.last_done_meter)} ${u.meter_unit}`)}
          </div>
          <div className={`text-sm ${statusTone(u.status)}`}>{upkeepDue(u)}</div>
          {u.notes && <div className="text-xs text-slate-400">{u.notes}</div>}
          {u.needs_confirm && (
            <div className="mt-1 text-xs text-amber-300">
              These dates come from the law. Confirm them for this year.{" "}
              <button className="underline" onClick={() => setShowSource((s) => !s)}>
                {showSource ? "Hide source" : "Show source"}
              </button>
              {showSource && u.source && <div className="mt-1 text-slate-400">{u.source}</div>}
              <button className="ml-2 underline" onClick={() => run(() => lifeApi.confirmUpkeep(u.id))}>
                Dates are right
              </button>
            </div>
          )}
        </div>
        <div className="flex shrink-0 gap-1">
          <Button kind={u.status === "due" || u.status === "overdue" ? "action" : "plain"} onClick={() => run(() => lifeApi.done(u.id))} title="Done today">
            Done
          </Button>
          <Button onClick={() => setDetails(true)} title="Log a date, cost, or reading">
            Log
          </Button>
          <Button onClick={() => setEditing(true)}>Edit</Button>
        </div>
      </div>
      <ErrorText error={error} />
      {details && <DoneDialog u={u} onClose={() => setDetails(false)} />}
      {editing && <UpkeepEditor module={u.module} itemId={u.item_id} meterUnit={meterUnit ?? u.meter_unit} upkeep={u} onClose={() => setEditing(false)} />}
    </div>
  );
}

export function UpkeepList({ list, showItem = true, empty, meterUnit }: { list: Upkeep[]; showItem?: boolean; empty: string; meterUnit?: string | null }) {
  return <ShortList items={list} empty={empty} render={(u) => <UpkeepRow key={u.id} u={u} showItem={showItem} meterUnit={meterUnit} />} />;
}

function DoneDialog({ u, onClose }: { u: Upkeep; onClose: () => void }) {
  const [on, setOn] = useState(today());
  const [meter, setMeter] = useState("");
  const [cost, setCost] = useState("");
  const [note, setNote] = useState("");
  const [log, setLog] = useState<{ id: string; done_on: string; meter: number | null; cost_cents: number | null; note: string | null }[] | null>(null);
  const { run, error, setError, busy } = useAction();

  async function save() {
    const c = cost.trim() ? parseCents(cost) : null;
    if (cost.trim() && (c == null || c < 0)) return setError("Cost: use an amount like 49.99");
    const m = meter.trim() ? parseNum(meter) : null;
    if (meter.trim() && m == null) return setError("Use a number for the reading.");
    const r = await run(() => lifeApi.done(u.id, { on, meter: m, cost_cents: c, note: note || null }));
    if (r) onClose();
  }

  return (
    <Modal onClose={onClose} title={u.title}>
      <div className="grid grid-cols-2 gap-3">
        <Field label="Done on">
          <input type="date" className={field} value={on} max={today()} onChange={(e) => setOn(e.target.value)} />
        </Field>
        {u.meter_unit && (
          <Field label={`Reading (${u.meter_unit})`}>
            <input className={field} inputMode="decimal" value={meter} onChange={(e) => setMeter(e.target.value)} />
          </Field>
        )}
        <Field label="Cost">
          <input className={field} inputMode="decimal" placeholder="0.00" value={cost} onChange={(e) => setCost(e.target.value)} />
        </Field>
        <Field label="Note" className="col-span-2">
          <input className={field} placeholder="Shop, parts, anything to remember" value={note} onChange={(e) => setNote(e.target.value)} />
        </Field>
      </div>
      <ErrorText error={error} />
      <div className="flex gap-2">
        <Button kind="primary" onClick={save} disabled={busy}>
          Save
        </Button>
        <Button onClick={onClose}>Cancel</Button>
        <Button onClick={async () => setLog(await lifeApi.upkeepLog(u.id))}>Past times</Button>
      </div>
      {log && (
        <div className="space-y-1 text-sm">
          {log.length === 0 && <p className="text-slate-500">Not logged yet.</p>}
          {log.map((l) => (
            <div key={l.id} className="flex justify-between gap-2 text-slate-300">
              <span>
                {formatDay(l.done_on)}, {l.done_on.slice(0, 4)}
                {l.meter != null && ` at ${num(l.meter)} ${u.meter_unit ?? ""}`}
                {l.note && ` · ${l.note}`}
              </span>
              {l.cost_cents != null && <span>{usd(l.cost_cents)}</span>}
            </div>
          ))}
        </div>
      )}
    </Modal>
  );
}

type How = "days" | "meter" | "both" | "yearly" | "once";

function howOf(u?: Upkeep): How {
  if (!u) return "days";
  if (u.every_days && u.every_meter) return "both";
  if (u.every_meter) return "meter";
  if (u.month) return "yearly";
  if (u.every_days) return "days";
  return "once";
}

export function UpkeepEditor({
  module,
  itemId,
  meterUnit,
  upkeep,
  onClose,
}: {
  module: string;
  itemId: string | null;
  meterUnit?: string | null;
  upkeep?: Upkeep;
  onClose: () => void;
}) {
  const [title, setTitle] = useState(upkeep?.title ?? "");
  const [how, setHow] = useState<How>(howOf(upkeep));
  const [days, setDays] = useState(String(upkeep?.every_days ?? 90));
  const [meter, setMeter] = useState(String(upkeep?.every_meter ?? 5000));
  const [month, setMonth] = useState(upkeep?.month ?? 9);
  const [day, setDay] = useState(String(upkeep?.day ?? 15));
  const [once, setOnce] = useState(upkeep?.first_due_on ?? today());
  const [lastDone, setLastDone] = useState(upkeep?.last_done_on ?? "");
  const [lastMeter, setLastMeter] = useState(upkeep?.last_done_meter != null ? String(upkeep.last_done_meter) : "");
  const [lead, setLead] = useState(String(upkeep?.lead_days ?? 0));
  const [ladder, setLadder] = useState(upkeep?.max_ladder ?? 2);
  const [notes, setNotes] = useState(upkeep?.notes ?? "");
  const { run, error, setError, busy } = useAction();

  async function save() {
    const n = (s: string) => (s.trim() === "" ? null : parseNum(s));
    const input: UpkeepInput = {
      item_id: itemId,
      module,
      title,
      every_days: how === "days" || how === "both" ? n(days) : null,
      every_meter: how === "meter" || how === "both" ? n(meter) : null,
      month: how === "yearly" ? month : null,
      day: how === "yearly" ? n(day) : null,
      first_due_on: how === "once" ? once : (upkeep?.first_due_on ?? null),
      lead_days: n(lead) ?? 0,
      last_done_on: lastDone || null,
      last_done_meter: n(lastMeter),
      max_ladder: ladder,
      est_minutes: upkeep?.est_minutes ?? null,
      notes: notes || null,
    };
    if ((how === "days" || how === "both") && !input.every_days) return setError("How many days?");
    const r = await run(() => lifeApi.saveUpkeep(upkeep?.id ?? null, input));
    if (r) onClose();
  }

  const hows: { id: How; label: string }[] = [
    { id: "days", label: "Every so many days" },
    ...(meterUnit
      ? [
          { id: "meter" as How, label: `Every so many ${meterUnit}` },
          { id: "both" as How, label: `Days or ${meterUnit}, whichever first` },
        ]
      : []),
    { id: "yearly", label: "Once a year on a date" },
    { id: "once", label: "One time" },
  ];

  return (
    <Drawer onClose={onClose}>
      <h2 className="text-lg font-semibold">{upkeep ? "Edit job" : "New upkeep job"}</h2>
      <Field label="What needs doing">
        <input autoFocus className={field} value={title} placeholder="Change furnace filter" onChange={(e) => setTitle(e.target.value)} />
      </Field>
      <Field label="How often">
        <select className={field} value={how} onChange={(e) => setHow(e.target.value as How)}>
          {hows.map((h) => (
            <option key={h.id} value={h.id}>
              {h.label}
            </option>
          ))}
        </select>
      </Field>
      <div className="grid grid-cols-2 gap-3">
        {(how === "days" || how === "both") && (
          <Field label="Every (days)">
            <input className={field} inputMode="numeric" value={days} onChange={(e) => setDays(e.target.value)} />
          </Field>
        )}
        {(how === "meter" || how === "both") && (
          <Field label={`Every (${meterUnit})`}>
            <input className={field} inputMode="numeric" value={meter} onChange={(e) => setMeter(e.target.value)} />
          </Field>
        )}
        {how === "yearly" && (
          <>
            <Field label="Month">
              <select className={field} value={month} onChange={(e) => setMonth(Number(e.target.value))}>
                {MONTHS.map((m, i) => (
                  <option key={m} value={i + 1}>
                    {m}
                  </option>
                ))}
              </select>
            </Field>
            <Field label="Day">
              <input className={field} inputMode="numeric" value={day} onChange={(e) => setDay(e.target.value)} />
            </Field>
          </>
        )}
        {how === "once" && (
          <Field label="On">
            <input type="date" className={field} value={once} onChange={(e) => setOnce(e.target.value)} />
          </Field>
        )}
        {how !== "once" && (
          <Field label="Last done (if you know)">
            <input type="date" className={field} value={lastDone} max={today()} onChange={(e) => setLastDone(e.target.value)} />
          </Field>
        )}
        {(how === "meter" || how === "both") && (
          <Field label={`Last done at (${meterUnit})`}>
            <input className={field} inputMode="numeric" value={lastMeter} placeholder="Today's reading" onChange={(e) => setLastMeter(e.target.value)} />
          </Field>
        )}
        <Field label="Remind days early">
          <input className={field} inputMode="numeric" value={lead} onChange={(e) => setLead(e.target.value)} />
        </Field>
        <Field label="How hard to remind">
          <select className={field} value={ladder} onChange={(e) => setLadder(Number(e.target.value))}>
            <option value={1}>Quiet: Today view only</option>
            <option value={2}>Nudge: one notification</option>
            <option value={3}>Persistent: keeps reminding</option>
          </select>
        </Field>
        <Field label="Notes" className="col-span-2">
          <input className={field} value={notes} onChange={(e) => setNotes(e.target.value)} />
        </Field>
      </div>
      <ErrorText error={error} />
      <div className="flex flex-wrap gap-2">
        <Button kind="primary" onClick={save} disabled={busy}>
          Save
        </Button>
        <Button onClick={onClose}>Cancel</Button>
        {upkeep && (
          <Button
            onClick={async () => {
              if (await run(() => lifeApi.archiveUpkeep(upkeep.id).then(() => true))) onClose();
            }}
            title="Stops the reminders. Past times are kept."
          >
            Stop this job
          </Button>
        )}
      </div>
    </Drawer>
  );
}

/** Library jobs that fit an item, with one-click add. */
export function TemplatePicker({ templates, itemId, onList }: { templates: Template[]; itemId: string; onList: string[] }) {
  const { run, error } = useAction();
  const [lastDone, setLastDone] = useState("");
  const left = templates.filter((t) => !onList.includes(t.id));
  if (left.length === 0) return null;
  return (
    <div className="space-y-2 rounded-xl border border-dashed border-slate-800 p-3">
      <div className="flex flex-wrap items-end justify-between gap-2">
        <div className="text-sm text-slate-400">Suggested jobs. Click to add.</div>
        <Field label="Last done (optional)">
          <input type="date" className={field.replace("w-full", "w-40")} value={lastDone} max={today()} onChange={(e) => setLastDone(e.target.value)} />
        </Field>
      </div>
      <div className="flex flex-wrap gap-2">
        {left.map((t) => (
          <button
            key={t.id}
            className="rounded-lg bg-slate-800 px-3 py-1.5 text-sm hover:bg-slate-700"
            onClick={() => run(() => lifeApi.enable(t.id, itemId, lastDone || null))}
          >
            + {t.title}
          </button>
        ))}
      </div>
      <ErrorText error={error} />
    </div>
  );
}
