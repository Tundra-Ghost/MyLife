// The fast workout log. Last session's numbers show next to each exercise,
// and one tap logs a set with today's suggested weight and reps.
import { useState } from "react";
import { Button, ErrorText, clock, useAction, useNow } from "../../core/ui";
import { formatDay } from "../../core/time";
import { gymApi, type SetRow, type Workout, type WorkoutExercise } from "./api";

const num = "w-20 rounded-lg bg-slate-950 px-2 py-2 text-center text-sm outline-none ring-1 ring-slate-700 focus:ring-brand";

function setsText(sets: SetRow[]) {
  return sets.map((s) => (s.weight_lb != null ? `${s.weight_lb}×${s.reps ?? 0}` : `${s.reps ?? 0}`)).join(", ");
}

function ExerciseCard({ w, ex }: { w: Workout; ex: WorkoutExercise }) {
  const lastLogged = ex.logged[ex.logged.length - 1];
  const startWeight = lastLogged?.weight_lb ?? ex.suggested_weight;
  const [weight, setWeight] = useState(startWeight != null ? String(startWeight) : "");
  // A plank is timed in seconds, so start at 30.
  const [reps, setReps] = useState(String(ex.exercise.id === "plank" ? Math.max(30, ex.reps) : ex.reps));
  const [howto, setHowto] = useState(false);
  const { run, error } = useAction();
  const bodyweight = ex.exercise.equipment.length === 0;
  const done = ex.logged.length >= ex.sets;

  return (
    <div className={`space-y-3 rounded-xl p-4 ${done ? "bg-slate-900/50" : "bg-slate-900"}`}>
      <div className="flex items-start justify-between gap-2">
        <div>
          <div className="font-semibold">{ex.exercise.name}</div>
          <div className="text-xs text-slate-400">
            {ex.sets} × {ex.reps}
            {ex.suggested_weight != null && ` at ${ex.suggested_weight} lb`}
            {ex.went_up && <span className="ml-2 text-brand">Up from last time</span>}
          </div>
          {ex.last && (
            <div className="text-xs text-slate-500">
              Last time ({formatDay(ex.last.date)}): {setsText(ex.last.sets)}
            </div>
          )}
        </div>
        <button className="text-xs text-slate-500 hover:text-slate-300" onClick={() => setHowto(!howto)}>
          {howto ? "Hide how-to" : "How to"}
        </button>
      </div>
      {howto && (
        <p className="text-sm text-slate-300">
          {ex.exercise.howto} <span className="text-slate-500">Works: {ex.exercise.muscles.join(", ")}.</span>
        </p>
      )}
      <div className="flex flex-wrap gap-2">
        {ex.logged.map((s) => (
          <button
            key={s.id}
            title="Remove this set"
            onClick={() => run(() => gymApi.deleteSet(w.id, s.id))}
            className="rounded-lg bg-slate-800 px-3 py-1 text-sm hover:bg-slate-700"
          >
            Set {s.set_no}: {s.weight_lb != null ? `${s.weight_lb} lb × ` : ""}
            {s.reps}
          </button>
        ))}
      </div>
      <div className="flex items-center gap-2">
        {!bodyweight && (
          <label className="flex items-center gap-1 text-xs text-slate-400">
            <input className={num} inputMode="decimal" value={weight} onChange={(e) => setWeight(e.target.value)} />
            lb
          </label>
        )}
        <label className="flex items-center gap-1 text-xs text-slate-400">
          <input className={num} inputMode="numeric" value={reps} onChange={(e) => setReps(e.target.value)} />
          {ex.exercise.pattern === "cardio" ? "min" : ex.exercise.id === "plank" ? "sec" : "reps"}
        </label>
        <Button
          kind={done ? "plain" : "primary"}
          onClick={() => run(() => gymApi.logSet(w.id, ex.exercise.id, !bodyweight && weight.trim() ? Number(weight) : null, reps.trim() ? Number(reps) : null))}
        >
          {done ? "+ Extra set" : `Log set ${ex.logged.length + 1}`}
        </Button>
      </div>
      <ErrorText error={error} />
    </div>
  );
}

export function WorkoutLog({ w }: { w: Workout }) {
  const now = useNow(1000);
  const { run, error } = useAction();
  const total = w.exercises.reduce((n, e) => n + e.logged.length, 0);
  return (
    <div className="space-y-4">
      <div className="flex items-center justify-between">
        <div>
          <h2 className="text-xl font-semibold">{w.template_name}</h2>
          <p className="text-sm text-slate-400">
            {w.gym_name} · {clock(now - Date.parse(w.started_at))}
            {w.is_minimum && " · Minimum still counts"}
          </p>
        </div>
        <div className="flex gap-2">
          {total === 0 && <Button onClick={() => run(() => gymApi.discard(w.id))}>Cancel</Button>}
          <Button kind="primary" onClick={() => run(() => gymApi.finish(w.id))}>
            Finish
          </Button>
        </div>
      </div>
      <ErrorText error={error} />
      {w.exercises.map((ex) => (
        <ExerciseCard key={ex.exercise.id + ex.slot_index} w={w} ex={ex} />
      ))}
    </div>
  );
}
