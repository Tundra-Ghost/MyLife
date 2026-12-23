// Life dashboard: one tile per module with a calm health line.
// Turn modules on or off here. Spec: Key screens, Life dashboard.
import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { useUi } from "../../core/store";
import { Button, ErrorText, Section, useAction } from "../../core/ui";
import { lifeApi } from "./api";
import { AwayBanner } from "./Sections";
import { UpkeepList } from "./Upkeep";

export function LifeDashboard() {
  const q = useQuery({ queryKey: ["life-dashboard"], queryFn: lifeApi.dashboard });
  const due = useQuery({ queryKey: ["upkeep", "all"], queryFn: () => lifeApi.upkeep() });
  const { setScreen } = useUi();
  const [manage, setManage] = useState(false);
  const { run, error } = useAction();
  const d = q.data;
  const tiles = (d?.tiles ?? []).filter((t) => manage || t.on);
  const soon = (due.data ?? []).filter((u) => u.status !== "ok");

  return (
    <div className="mx-auto max-w-5xl space-y-8">
      <div className="flex items-end justify-between gap-4">
        <div>
          <h1 className="text-2xl font-semibold">Life</h1>
          <p className="text-sm text-slate-400">Everything that needs looking after, in one place.</p>
        </div>
        <div className="flex shrink-0 gap-2">
          <Button onClick={() => setScreen("library")}>Reminder library</Button>
          <Button onClick={() => setManage((m) => !m)}>{manage ? "Done" : "Show or hide sections"}</Button>
        </div>
      </div>
      <AwayBanner away={d?.away} />

      <div className="grid grid-cols-1 gap-3 md:grid-cols-2 xl:grid-cols-3">
        {tiles.map((t) => (
          <div key={t.id} className={`rounded-xl bg-slate-900 p-4 ${t.on ? "" : "opacity-50"}`}>
            <button className="block w-full text-left" onClick={() => t.on && setScreen(t.id)} disabled={!t.on}>
              <div className="flex items-center justify-between">
                <span className="font-medium">{t.name}</span>
                <span className={`text-sm ${t.overdue > 0 ? "text-accent" : t.soon > 0 ? "text-amber-300" : "text-slate-500"}`}>{t.line}</span>
              </div>
              <div className="text-xs text-slate-500">{t.blurb}</div>
              {t.notes.length > 0 && <div className="mt-1 text-xs text-slate-300">{t.notes.join(" · ")}</div>}
            </button>
            {manage && (
              <label className="mt-2 flex items-center gap-2 text-xs text-slate-400">
                <input type="checkbox" checked={t.on} onChange={(e) => run(() => lifeApi.setModule(t.id, e.target.checked))} />
                Show this section and its reminders
              </label>
            )}
          </div>
        ))}
      </div>
      <ErrorText error={error} />

      <Section title="Due across your life">
        <UpkeepList list={soon} empty="Nothing due. Nice." />
      </Section>
    </div>
  );
}
