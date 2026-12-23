// The reminder library: ready-made jobs, one click to turn on.
// Spec: Creative reminder library. Seasonal dates are editable after.
import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { ErrorText, Section, ShortList, useAction } from "../../core/ui";
import { lifeApi, type LibraryGroup, type Template } from "./api";
import { MONTHS, num } from "./life";

function when(t: Template): string {
  if (t.dates.length) return `Every year on ${t.dates.map(([m, d]) => `${MONTHS[m - 1]} ${d}`).join(", ")}`;
  if (t.month && t.day) return `Every year on ${MONTHS[t.month - 1]} ${t.day}`;
  const bits: string[] = [];
  if (t.every_meter) bits.push(`${num(t.every_meter)} ${t.meter_unit}`);
  if (t.every_days) {
    const d = t.every_days;
    bits.push(d === 30 ? "month" : d === 365 ? "year" : d === 91 ? "3 months" : d === 182 ? "6 months" : d === 3650 ? "10 years" : `${d} days`);
  }
  return `Every ${bits.join(" or ")}`;
}

function Entry({ e, vehicles }: { e: LibraryGroup["entries"][number]; vehicles: { id: string; title: string }[] }) {
  const t = e.template;
  const { run, error } = useAction();
  const [src, setSrc] = useState(false);
  const general = e.on.filter((u) => !u.item_id);
  return (
    <div className="flex flex-wrap items-start justify-between gap-3 rounded-xl bg-slate-900 p-3">
      <div className="min-w-0 flex-1">
        <div className="font-medium">{t.title}</div>
        <div className="text-xs text-slate-500">
          {when(t)}
          {t.lead_days ? `, reminds ${t.lead_days} days early` : ""}
          {t.note && ` · ${t.note}`}
        </div>
        {t.source && (
          <button className="text-xs text-amber-300 underline" onClick={() => setSrc((s) => !s)}>
            {src ? "Hide source" : "Depends on law. Show source"}
          </button>
        )}
        {src && <div className="mt-1 text-xs text-slate-400">{t.source}</div>}
        <ErrorText error={error} />
      </div>
      {t.needs_type ? (
        <div className="flex flex-wrap gap-1">
          {vehicles.length === 0 && <span className="text-xs text-slate-500">Add a vehicle first.</span>}
          {vehicles.map((v) => {
            const on = e.on.some((u) => u.item_id === v.id);
            return (
              <button
                key={v.id}
                onClick={() => run(async () => (on ? lifeApi.disable(t.id, v.id) : void (await lifeApi.enable(t.id, v.id, null))))}
                className={`rounded-lg px-3 py-1.5 text-sm ${on ? "bg-brand/20 text-brand" : "bg-slate-800 hover:bg-slate-700"}`}
              >
                {on ? "On" : "Add"}: {v.title}
              </button>
            );
          })}
        </div>
      ) : (
        <button
          onClick={() => run(async () => (general.length ? lifeApi.disable(t.id, null) : void (await lifeApi.enable(t.id, null, null))))}
          className={`min-h-10 shrink-0 rounded-lg px-4 py-2 text-sm ${general.length ? "bg-brand/20 text-brand hover:bg-brand/30" : "bg-slate-800 hover:bg-slate-700"}`}
          title={general.length ? "Click to turn off. Past times are kept." : undefined}
        >
          {general.length ? "On" : "Turn on"}
        </button>
      )}
    </div>
  );
}

export function LibraryView() {
  const q = useQuery({ queryKey: ["library"], queryFn: lifeApi.library });
  const cars = useQuery({ queryKey: ["life-items", "vehicles", "vehicle"], queryFn: () => lifeApi.items("vehicles", "vehicle") });
  const vehicles = (cars.data ?? []).map((c) => ({ id: c.id, title: c.title }));
  return (
    <div className="mx-auto max-w-4xl space-y-8">
      <div>
        <h1 className="text-2xl font-semibold">Reminder library</h1>
        <p className="text-sm text-slate-400">
          Ready-made jobs. Turn on what fits your life. New jobs come due in about a week unless you set when they were last done. Edit any of them from its section.
        </p>
      </div>
      {(q.data ?? []).map((g) => (
        <Section key={g.group} title={g.group}>
          <ShortList items={g.entries} empty="" render={(e) => <Entry key={e.template.id} e={e} vehicles={vehicles} />} />
        </Section>
      ))}
    </div>
  );
}
