// Laundry and dishwasher timers (spec). Start one with a tap; a reminder
// rings when it's done, even in quiet hours.
import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Button, ErrorText, Section, clock, field, useAction, useNow } from "../../core/ui";
import { choresApi } from "./api";

const PRESETS = [
  { title: "Move laundry to the dryer", minutes: 45, label: "Washer" },
  { title: "Take laundry out of the dryer", minutes: 60, label: "Dryer" },
  { title: "Empty the dishwasher", minutes: 120, label: "Dishwasher" },
];

export function Timers() {
  const timers = useQuery({ queryKey: ["timers"], queryFn: choresApi.timers });
  const now = useNow(1000);
  const { run, error } = useAction();
  const [custom, setCustom] = useState("");
  const [mins, setMins] = useState("30");

  return (
    <Section title="Timers">
      <div className="flex flex-wrap gap-2">
        {PRESETS.map((p) => (
          <Button key={p.label} onClick={() => run(() => choresApi.startTimer(p.title, p.minutes))} title={`${p.minutes} minutes`}>
            {p.label} ({p.minutes} min)
          </Button>
        ))}
      </div>
      <div className="flex gap-2">
        <input className={field} placeholder="Other timer, like 'Take bread out'" value={custom} onChange={(e) => setCustom(e.target.value)} />
        <input className={`${field.replace("w-full", "")} w-20`} inputMode="numeric" value={mins} onChange={(e) => setMins(e.target.value)} />
        <Button
          disabled={!custom.trim()}
          onClick={async () => {
            await run(() => choresApi.startTimer(custom, Number(mins)));
            setCustom("");
          }}
        >
          Start
        </Button>
      </div>
      <ErrorText error={error} />
      {(timers.data ?? []).map((t) => (
        <div key={t.id} className="flex items-center gap-3 rounded-lg bg-slate-900 px-3 py-2">
          <span className="w-20 font-mono text-lg text-brand">{clock(Date.parse(t.fire_at) - now)}</span>
          <span className="flex-1 truncate text-sm">{t.title}</span>
          <Button onClick={() => run(() => choresApi.cancelTimer(t.id))}>Cancel</Button>
        </div>
      ))}
    </Section>
  );
}
