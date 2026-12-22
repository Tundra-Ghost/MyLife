// Change gym days and time, swap exercises, and edit gym equipment.
import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Button, Drawer, ErrorText, Field, Section, WEEKDAYS, field, useAction } from "../../core/ui";
import { EQUIPMENT, gymApi, type GymProfile, type Plan, type Template } from "./api";

function Schedule({ plan }: { plan: Plan }) {
  const [days, setDays] = useState(plan.data.weekdays);
  const [time, setTime] = useState(plan.data.time);
  const [drive, setDrive] = useState(String(plan.data.drive_minutes));
  const { run, error } = useAction();
  const toggle = (d: number) => setDays(days.includes(d) ? days.filter((x) => x !== d) : [...days, d].sort());
  return (
    <Section title="Gym days">
      <div className="flex flex-wrap gap-2">
        {WEEKDAYS.map((d, i) => (
          <button
            key={d}
            onClick={() => toggle(i)}
            className={`rounded-lg px-3 py-2 text-sm ${days.includes(i) ? "bg-brand text-slate-950" : "bg-slate-800 text-slate-300"}`}
          >
            {d.slice(0, 3)}
          </button>
        ))}
      </div>
      <div className="grid grid-cols-2 gap-3">
        <Field label="Start time">
          <input type="time" className={field} value={time} onChange={(e) => setTime(e.target.value)} />
        </Field>
        <Field label="Drive time (minutes)">
          <input className={field} inputMode="numeric" value={drive} onChange={(e) => setDrive(e.target.value)} />
        </Field>
      </div>
      <p className="text-xs text-slate-500">Gym blocks go on your calendar. You get a "leave in 15 minutes" alert (plus drive time) and a bag check at 8 PM the night before.</p>
      <ErrorText error={error} />
      <Button kind="primary" onClick={() => run(() => gymApi.setSchedule({ weekdays: days, time, drive_minutes: Number(drive) || 0 }))}>
        Save schedule
      </Button>
    </Section>
  );
}

function TemplateEdit({ t, profiles }: { t: Template; profiles: GymProfile[] }) {
  const lib = useQuery({ queryKey: ["gym-library"], queryFn: gymApi.library, staleTime: Infinity });
  const { run, error } = useAction();
  const main = profiles[0]?.equipment ?? [];
  return (
    <div className="space-y-2">
      <h3 className="text-sm font-semibold">{t.name}</h3>
      {t.slots.map((s, i) => {
        const options = (lib.data ?? []).filter((e) => e.pattern === s.pattern);
        // What you'd get at your first gym without a swap.
        const auto = options.find((e) => e.equipment.every((q) => main.includes(q)));
        return (
          <div key={i} className="flex items-center gap-2">
            <span className="w-16 shrink-0 text-xs text-slate-500">
              {s.sets} × {s.reps}
            </span>
            <select
              className={field}
              value={s.exercise_id ?? ""}
              onChange={(e) => run(() => gymApi.swap(t.id, i, e.target.value || null))}
            >
              <option value="">Auto: best fit for each gym{auto ? ` (${auto.name})` : ""}</option>
              {options.map((e) => (
                <option key={e.id} value={e.id}>
                  {e.name}
                </option>
              ))}
            </select>
          </div>
        );
      })}
      <ErrorText error={error} />
    </div>
  );
}

function ProfileEdit({ p }: { p: GymProfile | null }) {
  const [name, setName] = useState(p?.name ?? "");
  const [eq, setEq] = useState<string[]>(p?.equipment ?? []);
  const { run, error } = useAction();
  return (
    <div className="space-y-2 rounded-lg bg-slate-900 p-3">
      <input className={field} placeholder="Gym name" value={name} onChange={(e) => setName(e.target.value)} />
      <div className="flex flex-wrap gap-3">
        {EQUIPMENT.map((e) => (
          <label key={e.id} className="flex items-center gap-1 text-sm">
            <input type="checkbox" checked={eq.includes(e.id)} onChange={(x) => setEq(x.target.checked ? [...eq, e.id] : eq.filter((q) => q !== e.id))} />
            {e.label}
          </label>
        ))}
      </div>
      <ErrorText error={error} />
      <Button onClick={() => run(() => gymApi.saveProfile(p?.id ?? null, name, eq))} disabled={!name.trim()}>
        {p ? "Save gym" : "Add gym"}
      </Button>
    </div>
  );
}

export function PlanEditor({ plan, profiles, onClose, onRebuild }: { plan: Plan; profiles: GymProfile[]; onClose: () => void; onRebuild: () => void }) {
  return (
    <Drawer onClose={onClose} wide>
      <h2 className="text-lg font-semibold">Gym plan</h2>
      <Schedule plan={plan} />
      <Section title="Workouts">
        <p className="text-xs text-slate-500">Each slot picks the best exercise your gym has. Swap one if you like.</p>
        {[...plan.data.templates, plan.data.minimum].map((t) => (
          <TemplateEdit key={t.id} t={t} profiles={profiles} />
        ))}
      </Section>
      <Section title="Gyms">
        {profiles.map((p) => (
          <ProfileEdit key={p.id} p={p} />
        ))}
        <ProfileEdit p={null} />
      </Section>
      <Section title="Start over">
        <p className="text-sm text-slate-400">Answer the 5 questions again for a new plan. Your history stays.</p>
        <Button onClick={onRebuild}>Rebuild my plan</Button>
      </Section>
    </Drawer>
  );
}
