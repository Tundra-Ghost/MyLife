// Add or edit one chore.
import { useState } from "react";
import { Button, Drawer, ErrorText, Field, WEEKDAYS, field, useAction } from "../../core/ui";
import { choresApi, type Chore, type Frequency } from "./api";

export function ChoreEditor({ chore, zones, onClose }: { chore: Chore | null; zones: string[]; onClose: () => void }) {
  const [title, setTitle] = useState(chore?.title ?? "");
  const [freq, setFreq] = useState<Frequency>(chore?.data.frequency ?? "weekly");
  const [zone, setZone] = useState(chore?.data.zone ?? "");
  const [mins, setMins] = useState(chore?.est_minutes?.toString() ?? "");
  const [weekday, setWeekday] = useState(chore?.data.weekday?.toString() ?? "");
  const [monthDay, setMonthDay] = useState(chore?.data.month_day?.toString() ?? "");
  const [deep, setDeep] = useState(chore?.data.deep ?? false);
  const [shared, setShared] = useState(chore?.data.shared ?? false);
  const { run, error } = useAction();

  async function save() {
    const input = {
      title,
      est_minutes: mins.trim() ? Number(mins) : null,
      frequency: freq,
      zone,
      weekday: weekday === "" ? null : Number(weekday),
      month_day: monthDay === "" ? null : Number(monthDay),
      deep,
      shared,
    };
    const ok = await run(() => (chore ? choresApi.update(chore.id, input) : choresApi.create(input)));
    if (ok) onClose();
  }

  async function remove() {
    if (!chore || !window.confirm(`Remove "${chore.title}"? Its history is kept.`)) return;
    await run(() => choresApi.archive(chore.id));
    onClose();
  }

  return (
    <Drawer onClose={onClose}>
      <h2 className="text-lg font-semibold">{chore ? "Edit chore" : "New chore"}</h2>
      <input autoFocus className={`${field} text-lg`} placeholder="What needs doing?" value={title} onChange={(e) => setTitle(e.target.value)} />
      <div className="grid grid-cols-2 gap-3">
        <Field label="How often">
          <select className={field} value={freq} onChange={(e) => setFreq(e.target.value as Frequency)}>
            <option value="daily">Every day</option>
            <option value="weekly">Every week</option>
            <option value="monthly">Every month</option>
          </select>
        </Field>
        <Field label="Minutes">
          <input className={field} inputMode="numeric" placeholder="5" value={mins} onChange={(e) => setMins(e.target.value)} />
        </Field>
        <Field label="Room or zone">
          <input className={field} list="chore-zones" placeholder="Kitchen" value={zone} onChange={(e) => setZone(e.target.value)} />
          <datalist id="chore-zones">
            {zones.map((z) => (
              <option key={z} value={z} />
            ))}
          </datalist>
        </Field>
        {freq === "weekly" && (
          <Field label="Day">
            <select className={field} value={weekday} onChange={(e) => setWeekday(e.target.value)}>
              <option value="">Any day</option>
              {WEEKDAYS.map((d, i) => (
                <option key={d} value={i}>
                  {d}
                </option>
              ))}
            </select>
          </Field>
        )}
        {freq === "monthly" && (
          <Field label="Day of month">
            <input className={field} inputMode="numeric" placeholder="Any day" value={monthDay} onChange={(e) => setMonthDay(e.target.value)} />
          </Field>
        )}
      </div>
      <label className="flex items-center gap-2 text-sm">
        <input type="checkbox" checked={deep} onChange={(e) => setDeep(e.target.checked)} />
        Deep clean only (shows when it's this zone's week)
      </label>
      <label className="flex items-center gap-2 text-sm">
        <input type="checkbox" checked={shared} onChange={(e) => setShared(e.target.checked)} />
        Shared area (goes on the printable chart for renters)
      </label>
      <ErrorText error={error} />
      <div className="flex gap-2">
        <Button kind="primary" onClick={save} disabled={!title.trim()}>
          Save
        </Button>
        <Button onClick={onClose}>Cancel</Button>
        {chore && (
          <div className="ml-auto">
            <Button onClick={remove}>Remove</Button>
          </div>
        )}
      </div>
    </Drawer>
  );
}
