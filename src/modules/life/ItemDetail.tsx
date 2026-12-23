// One item's page: fields, dates, upkeep jobs, meter, checklist, files, history.
import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { open } from "@tauri-apps/plugin-dialog";
import { Button, Drawer, ErrorText, Field, field, Section, useAction } from "../../core/ui";
import { formatDay } from "../../core/time";
import { usd } from "../money/money";
import { isImage, lifeApi, type FileText, type Catalog, type ItemDetail as Detail, type TypeDef } from "./api";
import { fieldText, ItemEditor } from "./Fields";
import { panelFor } from "./Panels";
import { TemplatePicker, UpkeepEditor, UpkeepList } from "./Upkeep";
import { daysText, num, parseNum, today } from "./life";

export function ItemDetail({ id, catalog, onClose }: { id: string; catalog: Catalog; onClose: () => void }) {
  const q = useQuery({ queryKey: ["life-item", id], queryFn: () => lifeApi.item(id) });
  const [editing, setEditing] = useState(false);
  const [addJob, setAddJob] = useState(false);
  const { run, error } = useAction();
  const d = q.data;
  const mod = catalog.modules.find((m) => m.id === d?.item.module);
  const type = mod?.types.find((t) => t.id === d?.item.type);

  return (
    <Drawer onClose={onClose} wide>
      {!d || !type || !mod ? (
        <p className="text-sm text-slate-500">{q.error ? String(q.error) : "Loading..."}</p>
      ) : (
        <>
          <div className="flex items-start justify-between gap-3">
            <div>
              <div className="text-xs uppercase tracking-wide text-slate-500">
                {mod.name} · {type.name}
              </div>
              <h2 className="text-xl font-semibold">{d.item.title}</h2>
            </div>
            <div className="flex gap-2">
              <Button onClick={() => setEditing(true)}>Edit</Button>
              {d.item.status === "archived" ? (
                <Button onClick={() => run(() => lifeApi.restore(d.item.id))}>Restore</Button>
              ) : (
                <Button
                  title="Hides it and stops its reminders. Nothing is deleted."
                  onClick={async () => {
                    if (await run(() => lifeApi.archive(d.item.id).then(() => true))) onClose();
                  }}
                >
                  Archive
                </Button>
              )}
            </div>
          </div>
          <ErrorText error={error} />

          {d.item.dates.length > 0 && (
            <div className="flex flex-wrap gap-2">
              {d.item.dates.map((x) => (
                <span key={x.key} className={`rounded-lg px-3 py-1 text-sm ${x.days_left < 0 || x.soon ? "bg-accent/15 text-accent" : "bg-slate-900 text-slate-300"}`}>
                  {x.label}: {formatDay(x.on)} ({daysText(x.days_left)})
                </span>
              ))}
            </div>
          )}

          {panelFor(d.item)}

          <Fields d={d} type={type} />

          {type.meter && <Meter d={d} unit={type.meter} />}

          <Section title="Upkeep" right={<Button onClick={() => setAddJob(true)}>+ Job</Button>}>
            <UpkeepList list={d.upkeep} showItem={false} meterUnit={type.meter} empty="No repeating jobs yet." />
            <TemplatePicker
              templates={type.templates.map((id) => catalog.templates.find((t) => t.id === id)).filter((t) => t !== undefined)}
              itemId={d.item.id}
              onList={d.upkeep.map((u) => u.template_id ?? "")}
            />
            {d.spent_cents > 0 && <p className="text-sm text-slate-400">Spent on upkeep so far: {usd(d.spent_cents)}</p>}
          </Section>

          <Checklist d={d} catalog={catalog} />
          <Files d={d} />
          <History d={d} />

          {editing && <ItemEditor module={mod.id} type={type} item={d.item} onClose={() => setEditing(false)} />}
          {addJob && <UpkeepEditor module={mod.id} itemId={d.item.id} meterUnit={type.meter} onClose={() => setAddJob(false)} />}
        </>
      )}
    </Drawer>
  );
}

function Fields({ d, type }: { d: Detail; type: TypeDef }) {
  const filled = type.fields.filter((f) => d.item.data[f.key] != null && d.item.data[f.key] !== "");
  if (filled.length === 0) return <p className="text-sm text-slate-500">No details yet. Click Edit to add some.</p>;
  return (
    <dl className="grid grid-cols-2 gap-x-6 gap-y-2 text-sm">
      {filled.map((f) => {
        const text = fieldText(f, d.item.data[f.key]);
        return (
          <div key={f.key} className={f.kind === "longtext" ? "col-span-2" : ""}>
            <dt className="text-xs text-slate-500">{f.label}</dt>
            <dd className="whitespace-pre-wrap text-slate-200">
              {f.kind === "url" ? (
                <a className="text-brand underline" href={text} target="_blank" rel="noreferrer">
                  {text}
                </a>
              ) : (
                text
              )}
              {(f.copy || f.kind === "phone") && (
                <button className="ml-2 text-xs text-slate-500 hover:text-slate-300" onClick={() => navigator.clipboard.writeText(text)}>
                  Copy
                </button>
              )}
            </dd>
          </div>
        );
      })}
    </dl>
  );
}

function Meter({ d, unit }: { d: Detail; unit: string }) {
  const [value, setValue] = useState("");
  const [on, setOn] = useState(today());
  const { run, error, setError } = useAction();
  return (
    <Section title={unit === "mi" ? "Mileage" : "Hours"}>
      <div className="flex flex-wrap items-end gap-2">
        <Field label={`Reading (${unit})`}>
          <input className={field.replace("w-full", "w-32")} inputMode="numeric" value={value} onChange={(e) => setValue(e.target.value)} placeholder={d.item.meter ? num(d.item.meter.value) : ""} />
        </Field>
        <Field label="On">
          <input type="date" className={field.replace("w-full", "w-40")} value={on} max={today()} onChange={(e) => setOn(e.target.value)} />
        </Field>
        <Button
          onClick={async () => {
            const n = parseNum(value);
            if (n == null) return setError("Use a number.");
            if (await run(() => lifeApi.addReading(d.item.id, n, on))) setValue("");
          }}
        >
          Save reading
        </Button>
      </div>
      <ErrorText error={error} />
      {d.readings.length > 0 && (
        <div className="text-sm text-slate-400">
          {d.readings.slice(0, 4).map((r) => (
            <span key={r.id} className="mr-4">
              {num(r.value)} {r.unit} on {formatDay(r.on)}
              <button className="ml-1 text-xs text-slate-600 hover:text-slate-300" onClick={() => run(() => lifeApi.deleteReading(r.id))} title="Remove this reading">
                x
              </button>
            </span>
          ))}
        </div>
      )}
    </Section>
  );
}

function Checklist({ d, catalog }: { d: Detail; catalog: Catalog }) {
  const [text, setText] = useState("");
  const [pick, setPick] = useState("");
  const { run, error } = useAction();
  const id = d.item.id;
  const name = typeof d.item.data.checklist_name === "string" ? d.item.data.checklist_name : "Checklist";
  const done = d.checklist.filter((s) => s.done).length;
  return (
    <Section title={d.checklist.length ? `${name} (${done} of ${d.checklist.length})` : "Checklist"}>
      <div className="space-y-1">
        {d.checklist.map((s, i) => (
          <div key={i} className="group flex items-center gap-2 text-sm">
            <input type="checkbox" checked={s.done} onChange={() => run(() => lifeApi.checklistEdit(id, "toggle", i))} />
            <span className={s.done ? "text-slate-500 line-through" : ""}>{s.text}</span>
            <button className="invisible text-xs text-slate-600 group-hover:visible" onClick={() => run(() => lifeApi.checklistEdit(id, "remove", i))}>
              Remove
            </button>
          </div>
        ))}
      </div>
      <div className="flex flex-wrap gap-2">
        <form
          className="flex gap-2"
          onSubmit={async (e) => {
            e.preventDefault();
            if (await run(() => lifeApi.checklistEdit(id, "add", undefined, text))) setText("");
          }}
        >
          <input className={field.replace("w-full", "w-56")} placeholder="Add a step" value={text} onChange={(e) => setText(e.target.value)} />
          <Button type="submit">Add</Button>
        </form>
        <select className={field.replace("w-full", "w-48")} value={pick} onChange={(e) => setPick(e.target.value)}>
          <option value="">Start from a list...</option>
          {catalog.checklists.map((c) => (
            <option key={c.id} value={c.id}>
              {c.name}
            </option>
          ))}
        </select>
        {pick && (
          <Button
            onClick={async () => {
              if (await run(() => lifeApi.checklistStart(id, pick))) setPick("");
            }}
          >
            Start
          </Button>
        )}
        {done > 0 && <Button onClick={() => run(() => lifeApi.checklistEdit(id, "reset"))}>Uncheck all</Button>}
      </div>
      <ErrorText error={error} />
    </Section>
  );
}

function Files({ d }: { d: Detail }) {
  const { run, error } = useAction();
  const [reading, setReading] = useState<string | null>(null);
  const [shown, setShown] = useState<string | null>(null);
  const [guess, setGuess] = useState<FileText["receipt"] | null>(null);
  const isReceipt = d.item.type === "receipt";

  async function read(fileId: string) {
    setReading(fileId);
    await run(async () => {
      const r = await lifeApi.readFile(fileId);
      setShown(fileId);
      if (isReceipt) setGuess(r.receipt);
    });
    setReading(null);
  }
  async function attach() {
    const p = await open({ multiple: false, directory: false });
    if (typeof p !== "string") return;
    const f = await run(() => lifeApi.attach(d.item.id, p));
    // Photos and scans are read right away, so search finds their text.
    if (f && isImage(p)) await read(f.id);
  }
  async function fill() {
    if (!guess) return;
    const data = d.item.data as Record<string, unknown>;
    await run(async () => {
      if (guess.store && !data.store) await lifeApi.setField(d.item.id, "store", guess.store);
      if (guess.total_cents != null && data.price_cents == null) await lifeApi.setField(d.item.id, "price_cents", guess.total_cents);
      if (guess.bought_on && !data.bought_on) await lifeApi.setField(d.item.id, "bought_on", guess.bought_on);
    });
    setGuess(null);
  }

  return (
    <Section title="Files" right={<Button onClick={attach}>+ Link a file</Button>}>
      {d.files.length === 0 ? (
        <p className="text-sm text-slate-500">
          Link scans, photos, manuals, or receipts. The file stays where it is. Text in photos is read on this PC so search can find it.
        </p>
      ) : (
        <div className="space-y-1">
          {d.files.map((f) => (
            <div key={f.id} className="text-sm">
              <div className="flex items-center justify-between gap-2">
                <button className="truncate text-left text-brand hover:underline" onClick={() => run(() => lifeApi.openFile(f.id))} title={f.path}>
                  {f.name}
                </button>
                <div className="flex shrink-0 gap-3 text-xs text-slate-500">
                  {f.text ? (
                    <button className="hover:text-slate-300" onClick={() => setShown(shown === f.id ? null : f.id)}>
                      {shown === f.id ? "Hide text" : "Show text"}
                    </button>
                  ) : (
                    isImage(f.path) && (
                      <button className="hover:text-slate-300" onClick={() => read(f.id)} disabled={reading !== null}>
                        {reading === f.id ? "Reading..." : "Read text"}
                      </button>
                    )
                  )}
                  {f.text && isReceipt && (
                    <button className="hover:text-slate-300" onClick={() => read(f.id)} disabled={reading !== null}>
                      Fill from receipt
                    </button>
                  )}
                  <button className="hover:text-slate-300" onClick={() => run(() => lifeApi.detach(f.id))} title="Removes the link only. The file is not touched.">
                    Unlink
                  </button>
                </div>
              </div>
              {shown === f.id && f.text && (
                <pre className="mt-1 max-h-48 overflow-auto whitespace-pre-wrap rounded bg-slate-950 p-2 text-xs text-slate-400">{f.text}</pre>
              )}
            </div>
          ))}
        </div>
      )}
      {guess && (guess.store || guess.total_cents != null || guess.bought_on) && (
        <div className="mt-2 rounded-lg border border-slate-700 p-2 text-sm">
          <p className="text-slate-300">
            The receipt seems to say:
            {guess.store && <> {guess.store}.</>}
            {guess.total_cents != null && <> Total {usd(guess.total_cents)}.</>}
            {guess.bought_on && <> Bought {formatDay(guess.bought_on)}, {guess.bought_on.slice(0, 4)}.</>}
          </p>
          <p className="text-xs text-slate-500">Only empty fields are filled. Check them after.</p>
          <div className="mt-2 flex gap-2">
            <Button onClick={fill}>Fill them in</Button>
            <Button onClick={() => setGuess(null)}>No thanks</Button>
          </div>
        </div>
      )}
      <ErrorText error={error} />
    </Section>
  );
}

function History({ d }: { d: Detail }) {
  const [all, setAll] = useState(false);
  if (d.history.length === 0) return null;
  const shown = all ? d.history : d.history.slice(0, 7);
  return (
    <Section title="History">
      <div className="space-y-1 text-sm">
        {shown.map((h, i) => (
          <div key={i} className="flex justify-between gap-2 text-slate-300">
            <span>
              <span className="text-slate-500">{formatDay(h.on)}, {h.on.slice(0, 4)}</span> · {h.text}
            </span>
            {h.cost_cents != null && <span>{usd(h.cost_cents)}</span>}
          </div>
        ))}
      </div>
      {!all && d.history.length > 7 && (
        <button className="text-sm text-slate-400 hover:text-slate-200" onClick={() => setAll(true)}>
          Show {d.history.length - 7} more
        </button>
      )}
    </Section>
  );
}
