// Gym: routine builder, start a workout at either gym, the fast log,
// streaks, check-ins, and progress charts.
import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Button, ErrorText, Section, ShortList, Tile, WEEKDAYS, field, useAction } from "../../core/ui";
import { formatDay } from "../../core/time";
import { gymApi } from "./api";
import { RoutineBuilder } from "./RoutineBuilder";
import { WorkoutLog } from "./WorkoutLog";
import { PlanEditor } from "./PlanEditor";
import { GymCharts } from "./GymCharts";

/** "17:30" to "5:30 PM". */
export function timeLabel(hhmm: string) {
  const [h, m] = hhmm.split(":").map(Number);
  return `${h % 12 || 12}:${String(m).padStart(2, "0")} ${h < 12 ? "AM" : "PM"}`;
}

const REASONS = ["Too tired", "No time", "Forgot", "Sick or hurt", "Didn't feel like it", "Something else"];

function MissedAsk({ missed, onReschedule }: { missed: number; onReschedule: () => void }) {
  const { run } = useAction();
  return (
    <div className="space-y-3 rounded-xl bg-slate-900 p-4 ring-1 ring-accent/40">
      <div className="font-semibold">You've missed {missed} gym days in a row. That's OK.</div>
      <p className="text-sm text-slate-400">What got in the way? This helps you plan, nothing else.</p>
      <div className="flex flex-wrap gap-2">
        {REASONS.map((r) => (
          <Button key={r} onClick={() => run(() => gymApi.answerMissed(r))}>
            {r}
          </Button>
        ))}
      </div>
      <button className="text-sm text-brand" onClick={onReschedule}>
        Change my gym days instead
      </button>
    </div>
  );
}

function CheckIn() {
  const [good, setGood] = useState("");
  const [bad, setBad] = useState("");
  const { run, error } = useAction();
  return (
    <div className="space-y-3 rounded-xl bg-slate-900 p-4 ring-1 ring-brand/40">
      <div className="font-semibold">4-week check-in</div>
      <textarea className={field} rows={2} placeholder="What felt good?" value={good} onChange={(e) => setGood(e.target.value)} />
      <textarea className={field} rows={2} placeholder="What felt bad or boring?" value={bad} onChange={(e) => setBad(e.target.value)} />
      <p className="text-xs text-slate-500">After saving, open "Plan" to swap any exercise that felt bad, or change your days.</p>
      <ErrorText error={error} />
      <Button kind="primary" onClick={() => run(() => gymApi.checkin(good, bad))}>
        Save check-in
      </Button>
    </div>
  );
}

export function GymView() {
  const board = useQuery({ queryKey: ["gym"], queryFn: gymApi.board });
  const [editing, setEditing] = useState(false);
  const [rebuild, setRebuild] = useState(false);
  const { run, error } = useAction();
  if (!board.data) return null;
  const b = board.data;

  if (!b.plan || rebuild) {
    return (
      <div className="mx-auto max-w-2xl space-y-6">
        <div>
          <h1 className="text-2xl font-semibold">Gym</h1>
          <p className="text-sm text-slate-400">No routine yet? Answer 5 quick questions and MyLife builds one with you.</p>
        </div>
        <RoutineBuilder
          profiles={b.profiles}
          onDone={() => {
            setRebuild(false);
          }}
        />
        {rebuild && <Button onClick={() => setRebuild(false)}>Cancel</Button>}
      </div>
    );
  }

  const plan = b.plan;
  if (b.active) {
    return (
      <div className="mx-auto max-w-2xl">
        <WorkoutLog w={b.active} />
      </div>
    );
  }

  const days = plan.data.weekdays.map((d) => WEEKDAYS[d].slice(0, 3)).join(", ");
  return (
    <div className="mx-auto max-w-2xl space-y-8">
      <div className="flex items-center justify-between">
        <div>
          <h1 className="text-2xl font-semibold">Gym</h1>
          <p className="text-sm text-slate-500">
            {days} at {timeLabel(plan.data.time)}
          </p>
        </div>
        <Button onClick={() => setEditing(true)}>Plan</Button>
      </div>

      {b.phase0 && (
        <div className="rounded-xl bg-slate-900 p-4">
          <div className="font-semibold">Phase 0: just show up</div>
          <p className="text-sm text-slate-400">Until {formatDay(plan.data.phase0_until)}, the only goal is getting to the gym on your days. Any workout counts.</p>
        </div>
      )}

      {b.ask_missed && <MissedAsk missed={b.missed} onReschedule={() => setEditing(true)} />}
      {b.checkin_due && <CheckIn />}

      <div className="grid grid-cols-2 gap-3">
        <Tile label="Streak" value={`${b.streak} ${b.streak === 1 ? "visit" : "visits"}`} sub="Gym days in a row. Minimum workouts count." />
        <Tile label="Today" value={b.worked_out_today ? "Done" : b.today_is_gym_day ? "Gym day" : "Rest day"} sub={b.next_template ? `Next: ${b.next_template.name}` : undefined} />
      </div>

      <Section title="Start a workout">
        {b.profiles.map((g) => (
          <div key={g.id} className="flex flex-wrap items-center gap-2 rounded-xl bg-slate-900 p-3">
            <span className="flex-1 font-medium">{g.name}</span>
            {b.phase0 && <Button onClick={() => run(() => gymApi.start(g.id, "check_in"))}>I went</Button>}
            <Button onClick={() => run(() => gymApi.start(g.id, "minimum"))}>10-minute version</Button>
            <Button kind="primary" onClick={() => run(() => gymApi.start(g.id, "full"))}>
              Start {b.next_template?.name ?? "workout"}
            </Button>
          </div>
        ))}
        <ErrorText error={error} />
      </Section>

      <Section title="Recent">
        <ShortList
          items={b.recent}
          empty="No workouts yet."
          render={(w) => (
            <div key={w.id} className="flex justify-between rounded-lg bg-slate-900 px-3 py-2 text-sm">
              <span>
                {w.name}
                {w.is_minimum && <span className="text-slate-500"> (minimum)</span>}
              </span>
              <span className="text-slate-500">
                {formatDay(w.date)} · {w.gym_name} · {w.sets} sets
              </span>
            </div>
          )}
        />
      </Section>

      <GymCharts />

      {editing && (
        <PlanEditor
          plan={plan}
          profiles={b.profiles}
          onClose={() => setEditing(false)}
          onRebuild={() => {
            setEditing(false);
            setRebuild(true);
          }}
        />
      )}
    </div>
  );
}
