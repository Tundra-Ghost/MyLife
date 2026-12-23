// Weekly review: wins, slipped tasks, old tasks, money, the week ahead.
// Guided in short steps. Each step has one job.
import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useQuery } from "@tanstack/react-query";
import { api, type Task } from "./api";
import { aiApi } from "./ai";
import { Button, ErrorText, Modal, useAction } from "./ui";
import { formatDay, formatTime } from "./time";
import { usd } from "../modules/money/money";
import { localDate } from "./capture/parse";

interface Weekly {
  from: string;
  to: string;
  wins: {
    tasks: number;
    chores: number;
    workouts: number;
    upkeep: number;
    habits: number;
    xp: number;
    task_titles: string[];
  };
  slipped: Task[];
  catch_up: number;
  money_in_cents: number;
  money_out_cents: number;
  ahead: { when: string; title: string; kind: string }[];
  last_done: string | null;
  stale: Task[];
}

export const weeklyApi = {
  get: () => invoke<Weekly>("weekly_get"),
  done: () => invoke<void>("weekly_done"),
  due: () => invoke<boolean>("weekly_due"),
  keep: (taskId: string) => invoke<void>("weekly_keep", { taskId }),
};

const STEPS = [
  "Wins",
  "Slipped",
  "Old tasks",
  "Money",
  "Week ahead",
  "Wrap up",
];

/** Next Monday as YYYY-MM-DD, for "Next week". */
function nextMonday(): string {
  const d = new Date();
  d.setDate(d.getDate() + ((8 - d.getDay()) % 7 || 7));
  return localDate(d);
}

export function WeeklyReview({ onClose }: { onClose: () => void }) {
  const w = useQuery({ queryKey: ["weekly"], queryFn: weeklyApi.get });
  const ai = useQuery({ queryKey: ["ai"], queryFn: aiApi.get });
  const [step, setStep] = useState(0);
  const [note, setNote] = useState("");
  const { run, error, busy } = useAction();
  const d = w.data;
  if (!d) return null;

  const winBits = [
    [d.wins.tasks, "task"],
    [d.wins.chores, "chore"],
    [d.wins.workouts, "workout"],
    [d.wins.upkeep, "upkeep job"],
    [d.wins.habits, "habit check"],
  ]
    .filter(([n]) => Number(n) > 0)
    .map(([n, w]) => `${n} ${w}${n === 1 ? "" : "s"}`);

  async function finish() {
    await run(weeklyApi.done);
    onClose();
  }

  return (
    <Modal onClose={onClose} title={`Weekly review: ${STEPS[step]}`}>
      <div className="flex gap-1">
        {STEPS.map((s, i) => (
          <div
            key={s}
            className={`h-1 flex-1 rounded-full ${i <= step ? "bg-brand" : "bg-slate-800"}`}
          />
        ))}
      </div>

      {step === 0 && (
        <div className="space-y-2">
          {winBits.length ? (
            <p className="text-lg">You did {winBits.join(", ")} this week.</p>
          ) : (
            <p>A quiet week. That's allowed.</p>
          )}
          {d.wins.xp > 0 && (
            <p className="text-sm text-slate-400">{d.wins.xp} XP earned.</p>
          )}
          <ul className="list-disc space-y-0.5 pl-5 text-sm text-slate-300">
            {d.wins.task_titles.map((t, i) => (
              <li key={i}>{t}</li>
            ))}
          </ul>
        </div>
      )}

      {step === 1 && (
        <div className="space-y-2">
          {d.slipped.length === 0 ? (
            <p>Nothing slipped. Nice.</p>
          ) : (
            <>
              <p className="text-sm text-slate-400">
                These passed their due date. Pick a new home for each.
              </p>
              {d.slipped.slice(0, 7).map((t) => (
                <div
                  key={t.id}
                  className="flex items-center gap-2 rounded-lg bg-slate-900 px-3 py-2 text-sm"
                >
                  <span className="flex-1 truncate">{t.title}</span>
                  <button
                    className="text-slate-400 hover:text-slate-100"
                    onClick={() =>
                      run(() => api.updateTask(t.id, { due_on: nextMonday() }))
                    }
                  >
                    Next week
                  </button>
                  <button
                    className="text-slate-400 hover:text-slate-100"
                    onClick={() =>
                      run(() => api.updateTask(t.id, { due_on: null }))
                    }
                  >
                    Someday
                  </button>
                  <button
                    className="text-slate-400 hover:text-slate-100"
                    onClick={() => run(() => api.archiveTask(t.id))}
                  >
                    Drop
                  </button>
                </div>
              ))}
              {d.slipped.length > 7 && (
                <p className="text-xs text-slate-500">
                  {d.slipped.length - 7} more after these.
                </p>
              )}
            </>
          )}
        </div>
      )}

      {step === 2 && (
        <div className="space-y-2">
          {d.stale.length === 0 ? (
            <p>No old tasks. The pile is clear.</p>
          ) : (
            <>
              <p className="text-sm text-slate-400">
                Untouched for 30+ days. Still want them? Archived tasks are
                kept, just hidden.
              </p>
              {d.stale.slice(0, 7).map((t) => (
                <div
                  key={t.id}
                  className="flex items-center gap-2 rounded-lg bg-slate-900 px-3 py-2 text-sm"
                >
                  <span className="flex-1 truncate">{t.title}</span>
                  <button
                    className="text-slate-400 hover:text-slate-100"
                    onClick={() => run(() => weeklyApi.keep(t.id))}
                  >
                    Keep
                  </button>
                  <button
                    className="text-slate-400 hover:text-slate-100"
                    onClick={() => run(() => api.archiveTask(t.id))}
                  >
                    Archive
                  </button>
                </div>
              ))}
              <Button
                onClick={() =>
                  run(async () =>
                    Promise.all(
                      d.stale.slice(0, 7).map((t) => api.archiveTask(t.id)),
                    ),
                  )
                }
              >
                Archive all shown
              </Button>
            </>
          )}
        </div>
      )}

      {step === 3 && (
        <div className="space-y-1">
          <p>
            In: <b>{usd(d.money_in_cents)}</b>. Out:{" "}
            <b>{usd(d.money_out_cents)}</b>.
          </p>
          <p className="text-sm text-slate-400">
            Last 7 days. Transfers and card payments don't count. See Money for
            the details.
          </p>
        </div>
      )}

      {step === 4 && (
        <div className="space-y-1 text-sm">
          {d.ahead.length === 0 && (
            <p>Nothing on the books for the next 7 days.</p>
          )}
          {d.ahead.slice(0, 12).map((a, i) => (
            <p key={i}>
              <span className="text-slate-500">
                {a.when.length > 10
                  ? `${formatDay(a.when.slice(0, 10))} ${formatTime(a.when)}`
                  : formatDay(a.when)}
              </span>{" "}
              {a.title}
            </p>
          ))}
          {d.ahead.length > 12 && (
            <p className="text-xs text-slate-500">
              {d.ahead.length - 12} more.
            </p>
          )}
        </div>
      )}

      {step === 5 && (
        <div className="space-y-3">
          <p>That's the week. Pick your top 3 on Today when you're ready.</p>
          {ai.data?.on &&
            (note ? (
              <p className="rounded-lg bg-slate-900 p-3 text-sm">{note}</p>
            ) : (
              <Button
                onClick={async () =>
                  setNote((await run(aiApi.weeklyNote)) ?? "")
                }
                disabled={busy}
              >
                {busy ? "Writing..." : "Write me a short note"}
              </Button>
            ))}
        </div>
      )}

      <ErrorText error={error} />
      <div className="flex gap-2">
        {step > 0 && <Button onClick={() => setStep(step - 1)}>Back</Button>}
        <div className="flex-1" />
        {step < STEPS.length - 1 ? (
          <Button kind="primary" onClick={() => setStep(step + 1)}>
            Next
          </Button>
        ) : (
          <Button kind="primary" onClick={finish}>
            Done
          </Button>
        )}
      </div>
    </Modal>
  );
}
