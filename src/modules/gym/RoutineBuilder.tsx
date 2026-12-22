// The 5-question routine builder (spec).
import { useState } from "react";
import { Button, ErrorText, useAction } from "../../core/ui";
import { gymApi, type Answers, type Experience, type Goal, type GymProfile } from "./api";

function Choice<T extends string | number>({ value, options, onPick }: { value: T; options: { v: T; label: string; sub?: string }[]; onPick: (v: T) => void }) {
  return (
    <div className="grid gap-2 sm:grid-cols-2">
      {options.map((o) => (
        <button
          key={String(o.v)}
          onClick={() => onPick(o.v)}
          className={`rounded-xl p-4 text-left ring-1 ${value === o.v ? "bg-slate-800 ring-brand" : "bg-slate-900 ring-slate-800 hover:bg-slate-800"}`}
        >
          <div className="font-medium">{o.label}</div>
          {o.sub && <div className="text-xs text-slate-400">{o.sub}</div>}
        </button>
      ))}
    </div>
  );
}

export function RoutineBuilder({ profiles, onDone }: { profiles: GymProfile[]; onDone: () => void }) {
  const [step, setStep] = useState(0);
  const [a, setA] = useState<Answers>({
    goal: "general",
    days_per_week: 3,
    minutes: 45,
    gym_profile_id: profiles[0]?.id ?? "",
    experience: "new",
  });
  const { run, error, busy } = useAction();
  const set = (patch: Partial<Answers>) => setA({ ...a, ...patch });

  const steps = [
    {
      q: "What's your main goal?",
      body: (
        <Choice<Goal>
          value={a.goal}
          onPick={(goal) => set({ goal })}
          options={[
            { v: "general", label: "Feel better and get fit", sub: "A bit of everything" },
            { v: "muscle", label: "Build muscle" },
            { v: "strength", label: "Get stronger", sub: "Heavier weight, fewer reps" },
            { v: "fat_loss", label: "Lose fat", sub: "More reps, keep moving" },
          ]}
        />
      ),
    },
    {
      q: "How many days a week?",
      body: (
        <Choice<number>
          value={a.days_per_week}
          onPick={(days_per_week) => set({ days_per_week })}
          options={[
            { v: 2, label: "2 days" },
            { v: 3, label: "3 days", sub: "Best place to start" },
            { v: 4, label: "4 days" },
            { v: 5, label: "5 days" },
          ]}
        />
      ),
    },
    {
      q: "How long per visit?",
      body: (
        <Choice<number>
          value={a.minutes}
          onPick={(minutes) => set({ minutes })}
          options={[
            { v: 30, label: "30 minutes" },
            { v: 45, label: "45 minutes" },
            { v: 60, label: "60 minutes" },
          ]}
        />
      ),
    },
    {
      q: "Which gym do you go to most?",
      body: (
        <Choice<string>
          value={a.gym_profile_id}
          onPick={(gym_profile_id) => set({ gym_profile_id })}
          options={profiles.map((p) => ({ v: p.id, label: p.name, sub: `${p.equipment.length} kinds of equipment` }))}
        />
      ),
    },
    {
      q: "How much have you lifted before?",
      body: (
        <Choice<Experience>
          value={a.experience}
          onPick={(experience) => set({ experience })}
          options={[
            { v: "new", label: "New to it" },
            { v: "some", label: "Some" },
            { v: "experienced", label: "A lot" },
          ]}
        />
      ),
    },
  ];
  const s = steps[step];

  return (
    <div className="space-y-6 rounded-xl bg-slate-950 p-6 ring-1 ring-slate-800">
      <div className="text-xs text-slate-500">
        Question {step + 1} of {steps.length}
      </div>
      <h2 className="text-xl font-semibold">{s.q}</h2>
      {s.body}
      <ErrorText error={error} />
      <div className="flex gap-2">
        {step > 0 && <Button onClick={() => setStep(step - 1)}>Back</Button>}
        {step < steps.length - 1 ? (
          <Button kind="primary" onClick={() => setStep(step + 1)}>
            Next
          </Button>
        ) : (
          <Button
            kind="primary"
            disabled={busy}
            onClick={async () => {
              if (await run(() => gymApi.createPlan(a))) onDone();
            }}
          >
            Build my plan
          </Button>
        )}
      </div>
    </div>
  );
}
