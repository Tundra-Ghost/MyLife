// Boards at the top of some modules: meds today, check-in, people to call,
// habits, shopping list, meal plan, rent.
import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Button, ErrorText, field, Section, ShortList, useAction } from "../../core/ui";
import { formatDay } from "../../core/time";
import { usd } from "../money/money";
import { lifeApi, type Away, type LifeItem } from "./api";
import { RentRows } from "./Panels";
import { addDays, clock12, mondayOf, today } from "./life";

export function MedsToday() {
  const meds = useQuery({ queryKey: ["meds"], queryFn: lifeApi.meds });
  const { run, error } = useAction();
  const list = meds.data ?? [];
  if (list.length === 0) return null;
  return (
    <Section title="Meds today">
      <div className="space-y-2">
        {list.map((m) => (
          <div key={m.id} className="flex flex-wrap items-center gap-2 rounded-xl bg-slate-900 p-3">
            <div className="min-w-40 flex-1">
              <div className="font-medium">
                {m.title} {m.dose && <span className="text-slate-400">· {m.dose}</span>}
              </div>
              {m.days_left != null && (
                <div className={`text-xs ${m.refill_soon ? "text-accent" : "text-slate-500"}`}>
                  About {Math.floor(m.days_left)} days left{m.refill_soon && m.pharmacy_phone ? `. Call ${m.pharmacy_phone} to refill.` : m.refill_soon ? ". Time to refill." : ""}
                </div>
              )}
            </div>
            {m.times.map((t) => {
              const taken = m.taken_today.includes(t);
              return (
                <button
                  key={t}
                  onClick={() => run(() => lifeApi.dose(m.id, t, !taken))}
                  className={`rounded-lg px-3 py-1.5 text-sm ${taken ? "bg-brand/20 text-brand" : "bg-slate-800 hover:bg-slate-700"}`}
                >
                  {taken ? "Took " : ""}
                  {clock12(t)}
                </button>
              );
            })}
          </div>
        ))}
      </div>
      <ErrorText error={error} />
    </Section>
  );
}

export function CheckInCard() {
  const q = useQuery({ queryKey: ["checkins"], queryFn: () => lifeApi.checkins(14) });
  const { run, error } = useAction();
  const t = today();
  const day = q.data?.days.find((d) => d.on === t);
  const s = q.data;
  return (
    <Section title="Daily check-in">
      <div className="flex flex-wrap items-center gap-6 rounded-xl bg-slate-900 p-4 text-sm">
        <label className="flex items-center gap-2">
          Sleep last night
          <select
            className={field.replace("w-full", "w-24")}
            value={day?.sleep ?? ""}
            onChange={(e) => run(() => lifeApi.setCheckin(t, "sleep", e.target.value === "" ? null : Number(e.target.value)))}
          >
            <option value="">-</option>
            {[4, 5, 6, 6.5, 7, 7.5, 8, 8.5, 9, 10].map((h) => (
              <option key={h} value={h}>
                {h} h
              </option>
            ))}
          </select>
        </label>
        <div className="flex items-center gap-1">
          Energy
          {[1, 2, 3, 4, 5].map((n) => (
            <button
              key={n}
              onClick={() => run(() => lifeApi.setCheckin(t, "energy", day?.energy === n ? null : n))}
              className={`h-8 w-8 rounded-lg ${day?.energy === n ? "bg-brand text-slate-950" : "bg-slate-800 hover:bg-slate-700"}`}
            >
              {n}
            </button>
          ))}
        </div>
        <div className="flex items-center gap-2">
          Water
          <Button onClick={() => run(() => lifeApi.setCheckin(t, "water", Math.max(0, (day?.water ?? 0) - 1) || null))}>-</Button>
          <span className="w-16 text-center">{day?.water ?? 0} glasses</span>
          <Button onClick={() => run(() => lifeApi.setCheckin(t, "water", (day?.water ?? 0) + 1))}>+</Button>
        </div>
      </div>
      {s && s.energy_rested != null && s.energy_short != null && (
        <p className="text-sm text-slate-400">
          Last 2 weeks: energy {s.energy_rested} after 7+ hours of sleep, {s.energy_short} after less.
        </p>
      )}
      <ErrorText error={error} />
    </Section>
  );
}

export function NudgesCard() {
  const q = useQuery({ queryKey: ["nudges"], queryFn: lifeApi.nudges });
  const { run } = useAction();
  const list = q.data ?? [];
  if (list.length === 0) return null;
  return (
    <Section title="Time to check in">
      <ShortList
        items={list}
        empty=""
        render={(n) => (
          <div key={n.id} className="flex items-center justify-between rounded-xl bg-slate-900 p-3">
            <span>
              {n.title} <span className="text-sm text-slate-500">· {n.days} days</span>
            </span>
            <Button onClick={() => run(() => lifeApi.talked(n.id))}>Talked today</Button>
          </div>
        )}
      />
    </Section>
  );
}

export function HabitsBoard() {
  const q = useQuery({ queryKey: ["habits"], queryFn: lifeApi.habits });
  const { run, error } = useAction();
  const list = q.data ?? [];
  if (list.length === 0) return null;
  return (
    <Section title="Habits">
      <div className="space-y-2">
        {list.map((h) => (
          <div key={h.id} className="flex flex-wrap items-center gap-3 rounded-xl bg-slate-900 p-3">
            <div className="min-w-40 flex-1">
              <div className="font-medium">{h.title}</div>
              <div className="text-xs text-slate-500">
                {h.days} · {h.streak} {h.days === "3 times a week" ? "week" : "day"} streak{h.streak === 1 ? "" : "s"}
                {h.goal && ` · ${h.goal}`}
              </div>
            </div>
            <div className="flex gap-1">
              {h.week.map((d) => (
                <button
                  key={d.on}
                  title={formatDay(d.on)}
                  onClick={() => run(() => lifeApi.habitCheck(h.id, d.on, !d.done))}
                  className={`h-8 w-8 rounded-lg text-xs ${d.done ? "bg-brand text-slate-950" : d.scheduled ? "bg-slate-800 hover:bg-slate-700" : "bg-slate-900 text-slate-700 ring-1 ring-slate-800"}`}
                >
                  {formatDay(d.on).slice(0, 2)}
                </button>
              ))}
            </div>
          </div>
        ))}
      </div>
      <ErrorText error={error} />
    </Section>
  );
}

export function ShoppingCard() {
  const q = useQuery({ queryKey: ["shopping"], queryFn: lifeApi.shopping });
  const [name, setName] = useState("");
  const [store, setStore] = useState("");
  const { run, error } = useAction();
  const list = q.data ?? [];
  const stores = Array.from(new Set(list.map((s) => s.store ?? ""))).sort();
  const done = list.filter((s) => s.done).length;
  return (
    <Section title={`Shopping list (${list.length - done})`} right={done > 0 ? <Button onClick={() => run(() => lifeApi.shopClearDone())}>Clear checked</Button> : undefined}>
      <form
        className="flex gap-2"
        onSubmit={async (e) => {
          e.preventDefault();
          if ((await run(() => lifeApi.shopAdd(name, null, store || null).then(() => true))) === true) setName("");
        }}
      >
        <input className={field} placeholder="Add an item" value={name} onChange={(e) => setName(e.target.value)} />
        <input className={field.replace("w-full", "w-36")} placeholder="Store" list="life-stores" value={store} onChange={(e) => setStore(e.target.value)} />
        <datalist id="life-stores">
          {stores.filter(Boolean).map((s) => (
            <option key={s} value={s} />
          ))}
        </datalist>
        <Button type="submit">Add</Button>
      </form>
      {list.length === 0 && <p className="text-sm text-slate-500">The list is empty.</p>}
      {stores.map((st) => (
        <div key={st} className="space-y-1">
          {stores.length > 1 && <div className="text-xs uppercase tracking-wide text-slate-500">{st || "Anywhere"}</div>}
          {list
            .filter((s) => (s.store ?? "") === st)
            .map((s) => (
              <label key={s.id} className="group flex items-center gap-2 text-sm">
                <input type="checkbox" checked={s.done} onChange={() => run(() => lifeApi.shopDone(s.id, !s.done))} />
                <span className={s.done ? "text-slate-500 line-through" : ""}>
                  {s.name}
                  {s.qty && <span className="text-slate-500"> · {s.qty}</span>}
                </span>
                <button type="button" className="invisible text-xs text-slate-600 group-hover:visible" onClick={() => run(() => lifeApi.shopRemove(s.id))}>
                  Remove
                </button>
              </label>
            ))}
        </div>
      ))}
      <ErrorText error={error} />
    </Section>
  );
}

const SLOTS = ["breakfast", "lunch", "dinner"] as const;

export function MealPlanCard({ recipes }: { recipes: LifeItem[] }) {
  const [start, setStart] = useState(mondayOf(today()));
  const q = useQuery({ queryKey: ["meal-plan", start], queryFn: () => lifeApi.mealPlan(start) });
  const { run, error, setError } = useAction();
  const [msg, setMsg] = useState("");
  const [typing, setTyping] = useState<{ on: string; slot: string; text: string } | null>(null);
  const days = Array.from({ length: 7 }, (_, i) => addDays(start, i));

  function cell(on: string, slot: string) {
    const p = q.data?.find((x) => x.on === on && x.slot === slot);
    const value = p?.recipe_id ? `r:${p.recipe_id}` : p?.text ? `t:${p.text}` : "";
    if (typing && typing.on === on && typing.slot === slot) {
      return (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            run(() => lifeApi.setMeal(on, slot, null, typing.text));
            setTyping(null);
          }}
        >
          <input
            autoFocus
            className="w-full rounded bg-slate-900 px-1 py-1 text-xs outline-none ring-1 ring-brand"
            value={typing.text}
            onChange={(e) => setTyping({ on, slot, text: e.target.value })}
            onBlur={() => setTyping(null)}
            onKeyDown={(e) => e.key === "Escape" && setTyping(null)}
          />
        </form>
      );
    }
    return (
      <select
        className="w-full rounded bg-slate-900 px-1 py-1 text-xs outline-none ring-1 ring-slate-800 focus:ring-brand"
        value={value}
        onChange={(e) => {
          const v = e.target.value;
          if (v === "__text") {
            setTyping({ on, slot, text: p?.text ?? "" });
            return;
          }
          run(() => lifeApi.setMeal(on, slot, v.startsWith("r:") ? v.slice(2) : null, v.startsWith("t:") ? v.slice(2) : null));
        }}
      >
        <option value="">-</option>
        {recipes.map((r) => (
          <option key={r.id} value={`r:${r.id}`}>
            {r.title}
          </option>
        ))}
        {p?.text && <option value={`t:${p.text}`}>{p.text}</option>}
        <option value="__text">Type something...</option>
      </select>
    );
  }

  return (
    <Section
      title="Meal plan"
      right={
        <div className="flex gap-2">
          <Button onClick={() => setStart(addDays(start, -7))}>Back</Button>
          <Button onClick={() => setStart(mondayOf(today()))}>This week</Button>
          <Button onClick={() => setStart(addDays(start, 7))}>Next</Button>
        </div>
      }
    >
      <div className="grid grid-cols-[5rem_repeat(7,minmax(0,1fr))] gap-1 text-xs">
        <div />
        {days.map((d) => (
          <div key={d} className={`text-center ${d === today() ? "text-brand" : "text-slate-400"}`}>
            {formatDay(d)}
          </div>
        ))}
        {SLOTS.map((s) => (
          <div key={s} className="contents">
            <div className="self-center capitalize text-slate-500">{s}</div>
            {days.map((d) => (
              <div key={d}>{cell(d, s)}</div>
            ))}
          </div>
        ))}
      </div>
      <div className="flex items-center gap-3">
        <Button
          onClick={async () => {
            setError("");
            const n = await run(() => lifeApi.planToList(start));
            if (n != null) setMsg(n === 0 ? "Nothing new to add." : `Added ${n} to the shopping list.`);
          }}
        >
          Add this week to the shopping list
        </Button>
        {msg && <span className="text-sm text-slate-400">{msg}</span>}
      </div>
      {recipes.length === 0 && <p className="text-sm text-slate-500">Add recipes below to pick them here.</p>}
      <ErrorText error={error} />
    </Section>
  );
}

export function RentBoard() {
  const rows = useQuery({ queryKey: ["rent"], queryFn: () => lifeApi.rentLedger() });
  const years = useQuery({ queryKey: ["rent-years"], queryFn: lifeApi.rentYears });
  const list = rows.data ?? [];
  const t = today();
  // Unpaid first, then the last 2 months.
  const shown = [...list.filter((r) => !r.paid_on && r.due_on <= addDays(t, 31)), ...list.filter((r) => r.paid_on).slice(0, 6)];
  return (
    <Section title="Rent">
      <RentRows rows={shown} />
      {years.data && years.data.length > 0 && (
        <div className="text-sm text-slate-400">
          {years.data.slice(0, 3).map((y) => (
            <div key={y.year}>
              {y.year}: {usd(y.received_cents)} received ({y.by_tenant.map(([n, c]) => `${n} ${usd(c)}`).join(", ")})
            </div>
          ))}
          <div className="text-xs text-slate-500">Rental expenses and the tax-year export are on Money, Rental.</div>
        </div>
      )}
    </Section>
  );
}

export function AwayBanner({ away }: { away: Away | null | undefined }) {
  if (!away) return null;
  return (
    <div className="rounded-xl bg-brand/10 p-3 text-sm text-brand">
      Away mode is on for {away.title}, until {formatDay(away.back_on)}. Chores and gym are paused. Home jobs wait until you're back.
    </div>
  );
}
