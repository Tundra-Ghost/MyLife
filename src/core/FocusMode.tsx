// Focus mode: a timer that hides the rest of the app.
// Work blocks with short breaks, optional brown noise, and a hyperfocus
// guard that checks in after a long stretch.
import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { api } from "./api";
import { useUi } from "./store";
import { Button, clock, field, useNow, useRefresh } from "./ui";

const BLOCKS = [15, 25, 45, 60];
const BREAK_MIN = 5;
/** Small UI preferences, not personal data. */
const GUARD_KEY = "mylife.hyperfocus_min";

const notify = (text: string) =>
  invoke("notify_now", { text }).catch(() => undefined);

/** Soft brown noise from the Web Audio API. No sound files needed. */
function useNoise(on: boolean) {
  const ctx = useRef<AudioContext | null>(null);
  useEffect(() => {
    if (!on) return;
    const ac = new AudioContext();
    ctx.current = ac;
    const len = ac.sampleRate * 4;
    const buf = ac.createBuffer(1, len, ac.sampleRate);
    const d = buf.getChannelData(0);
    let last = 0;
    for (let i = 0; i < len; i++) {
      last = (last + 0.02 * (Math.random() * 2 - 1)) / 1.02;
      d[i] = last * 3.5;
    }
    const src = ac.createBufferSource();
    src.buffer = buf;
    src.loop = true;
    const gain = ac.createGain();
    gain.gain.value = 0.25;
    src.connect(gain).connect(ac.destination);
    src.start();
    return () => {
      src.stop();
      void ac.close();
    };
  }, [on]);
}

export function FocusMode() {
  const { focus, setFocus, focusTask } = useUi();
  const refresh = useRefresh();
  const now = useNow(1000);
  const [minutes, setMinutes] = useState(25);
  const [phase, setPhase] = useState<"setup" | "work" | "break">("setup");
  const [endsAt, setEndsAt] = useState(0);
  const [startedAt, setStartedAt] = useState(0);
  const [worked, setWorked] = useState(0); // ms of work in finished blocks
  const [noise, setNoise] = useState(false);
  const [guard, setGuard] = useState(() =>
    Number(localStorage.getItem(GUARD_KEY) ?? 90),
  );
  const [warned, setWarned] = useState(false);
  useNoise(focus && noise && phase === "work");

  // Phase changes when the clock runs out.
  useEffect(() => {
    if (phase === "setup" || now < endsAt) return;
    if (phase === "work") {
      setWorked((w) => w + minutes * 60_000);
      void notify(`Focus block done. Take ${BREAK_MIN}.`);
      setPhase("break");
      setEndsAt(Date.now() + BREAK_MIN * 60_000);
    } else {
      void notify("Break's over. Ready for another block?");
      setPhase("setup");
    }
  }, [now, endsAt, phase, minutes]);

  // Hyperfocus guard: one check-in after a long stretch.
  useEffect(() => {
    if (!guard || warned || phase === "setup" || !startedAt) return;
    if (now - startedAt >= guard * 60_000) {
      setWarned(true);
      void notify(
        `You've been focused for ${guard} minutes. Eat, drink, stretch, and check the time.`,
      );
    }
  }, [now, startedAt, guard, warned, phase]);

  if (!focus) return null;

  function start() {
    if (!startedAt) setStartedAt(Date.now());
    setPhase("work");
    setEndsAt(Date.now() + minutes * 60_000);
  }

  async function stop() {
    // Time on this task goes into "actual minutes", so estimates get better.
    const inBlock =
      phase === "work"
        ? minutes * 60_000 - Math.max(0, endsAt - Date.now())
        : 0;
    const total = Math.round((worked + inBlock) / 60_000);
    if (focusTask && total > 0) {
      await api
        .updateTask(focusTask.id, {
          actual_minutes: (focusTask.actual_minutes ?? 0) + total,
        })
        .catch(() => undefined);
      refresh();
    }
    setPhase("setup");
    setStartedAt(0);
    setWorked(0);
    setWarned(false);
    setFocus(false);
  }

  const left = Math.max(0, endsAt - now);
  const total = phase === "break" ? BREAK_MIN * 60_000 : minutes * 60_000;
  const pct = phase === "setup" ? 0 : 100 - (left / total) * 100;

  return (
    <div className="fixed inset-0 z-40 flex flex-col items-center justify-center gap-8 bg-slate-950 p-8 text-center">
      <p className="text-sm uppercase tracking-wide text-slate-500">
        {phase === "break" ? "Break" : "Focus"}
      </p>
      <h1 className="max-w-xl text-2xl font-semibold">
        {focusTask?.title ?? "One thing at a time"}
      </h1>
      {phase === "setup" ? (
        <div className="space-y-4">
          <div className="flex justify-center gap-2">
            {BLOCKS.map((m) => (
              <button
                key={m}
                onClick={() => setMinutes(m)}
                className={`rounded-lg px-4 py-2 text-sm ${m === minutes ? "bg-brand text-slate-950" : "bg-slate-800"}`}
              >
                {m} min
              </button>
            ))}
          </div>
          <label className="flex items-center justify-center gap-2 whitespace-nowrap text-sm text-slate-400">
            Check in after
            <input
              className={field.replace("w-full", "w-20")}
              type="number"
              min={0}
              value={guard}
              onChange={(e) => {
                setGuard(Number(e.target.value));
                localStorage.setItem(GUARD_KEY, e.target.value);
              }}
            />
            min (0 = off)
          </label>
          <Button kind="primary" onClick={start}>
            Start
          </Button>
        </div>
      ) : (
        <>
          <p className="font-mono text-7xl tabular-nums">{clock(left)}</p>
          <div className="h-2 w-80 overflow-hidden rounded-full bg-slate-800">
            <div
              className="h-full bg-brand transition-all"
              style={{ width: `${pct}%` }}
            />
          </div>
        </>
      )}
      <div className="flex gap-2">
        <Button onClick={() => setNoise(!noise)}>
          {noise ? "Sound off" : "Brown noise"}
        </Button>
        {phase === "break" && <Button onClick={start}>Skip break</Button>}
        <Button onClick={stop}>End focus</Button>
      </div>
      {warned && (
        <p className="text-sm text-accent">
          Long stretch. Take a real break soon.
        </p>
      )}
    </div>
  );
}
