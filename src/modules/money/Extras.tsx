// Subscriptions, savings goals, the 72-hour wish list, and the rental report.
import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { save } from "@tauri-apps/plugin-dialog";
import {
  Button,
  ErrorText,
  Field,
  Modal,
  Section,
  ShortList,
  useNow,
  field,
  useAction,
} from "../../core/ui";
import { formatDay } from "../../core/time";
import { moneyApi, type SavingsGoal } from "./api";
import { centsText, parseCents, usd } from "./money";

const CADENCE = {
  weekly: "week",
  biweekly: "2 weeks",
  monthly: "month",
  quarterly: "3 months",
  yearly: "year",
};

export function SubscriptionsTab() {
  const subs =
    useQuery({ queryKey: ["subs"], queryFn: moneyApi.subs }).data ?? [];
  const [showHidden, setShowHidden] = useState(false);
  const { run } = useAction();
  const active = subs.filter((s) => s.status === "active");
  const hidden = subs.filter((s) => s.status !== "active");
  const yearly = active.reduce((s, x) => s + x.yearly_cents, 0);
  return (
    <div className="space-y-6">
      <p className="text-sm text-slate-400">
        Found from repeat charges in your transactions.{" "}
        {active.length
          ? `About ${usd(yearly)} a year.`
          : "Import a few months of transactions to find them."}
      </p>
      <div className="space-y-2">
        {active.map((s) => (
          <div
            key={s.key}
            className={`flex items-center gap-3 rounded-lg bg-slate-900 px-4 py-3 ${s.price_went_up ? "ring-1 ring-accent/50" : ""}`}
          >
            <div className="min-w-0 flex-1">
              <div className="truncate">{s.name}</div>
              <div className="text-xs text-slate-500">
                {usd(s.amount_cents)} every {CADENCE[s.cadence]} · next{" "}
                {formatDay(s.next_on)} · {usd(s.yearly_cents)} a year
                {s.price_went_up && (
                  <span className="text-accent">
                    {" "}
                    · went up from {usd(s.previous_cents)}
                  </span>
                )}
              </div>
            </div>
            <Button
              onClick={() =>
                run(() => moneyApi.setSubStatus(s.key, "cancelled"))
              }
            >
              I cancelled it
            </Button>
            <Button
              onClick={() => run(() => moneyApi.setSubStatus(s.key, "ignored"))}
            >
              Not a subscription
            </Button>
          </div>
        ))}
      </div>
      {hidden.length > 0 && (
        <button
          className="text-sm text-slate-400"
          onClick={() => setShowHidden(!showHidden)}
        >
          {showHidden ? "Hide" : "Show"} {hidden.length} cancelled or hidden
        </button>
      )}
      {showHidden &&
        hidden.map((s) => (
          <div
            key={s.key}
            className="flex items-center justify-between rounded-lg bg-slate-900 px-4 py-2 text-sm text-slate-400"
          >
            <span>
              {s.name} ({s.status})
            </span>
            <button
              className="text-brand"
              onClick={() => run(() => moneyApi.setSubStatus(s.key, "active"))}
            >
              Watch again
            </button>
          </div>
        ))}
    </div>
  );
}

function GoalEditor({
  goal,
  onClose,
}: {
  goal: SavingsGoal | null;
  onClose: () => void;
}) {
  const [name, setName] = useState(goal?.name ?? "");
  const [target, setTarget] = useState(centsText(goal?.target_cents));
  const [saved, setSaved] = useState(centsText(goal?.saved_cents ?? 0));
  const [contrib, setContrib] = useState(
    centsText(goal?.contribution_cents ?? 0),
  );
  const [day, setDay] = useState(String(goal?.contribution_day ?? ""));
  const [by, setBy] = useState(goal?.target_on ?? "");
  const { run, error, setError } = useAction();
  return (
    <Modal title={goal ? "Edit goal" : "New savings goal"} onClose={onClose}>
      <div className="grid grid-cols-2 gap-3">
        <Field label="Name" className="col-span-2">
          <input
            className={field}
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder="Emergency fund"
            autoFocus
          />
        </Field>
        <Field label="Target">
          <input
            className={field}
            inputMode="decimal"
            value={target}
            onChange={(e) => setTarget(e.target.value)}
          />
        </Field>
        <Field label="Saved so far">
          <input
            className={field}
            inputMode="decimal"
            value={saved}
            onChange={(e) => setSaved(e.target.value)}
          />
        </Field>
        <Field label="Set aside each month">
          <input
            className={field}
            inputMode="decimal"
            value={contrib}
            onChange={(e) => setContrib(e.target.value)}
          />
        </Field>
        <Field label="On day">
          <input
            className={field}
            inputMode="numeric"
            value={day}
            onChange={(e) => setDay(e.target.value.replace(/\D/g, ""))}
            placeholder="1 to 31"
          />
        </Field>
        <Field label="Want it by (optional)">
          <input
            type="date"
            className={field}
            value={by}
            onChange={(e) => setBy(e.target.value)}
          />
        </Field>
      </div>
      <p className="text-xs text-slate-500">
        The monthly amount comes out of safe-to-spend when it's due before
        payday.
      </p>
      <ErrorText error={error} />
      <div className="flex gap-2">
        <Button
          kind="primary"
          onClick={async () => {
            const t = parseCents(target);
            const s = parseCents(saved || "0");
            const c = parseCents(contrib || "0");
            if (t == null || s == null || c == null)
              return setError("Enter the amounts as numbers.");
            const r = await run(() =>
              moneyApi.saveGoal(goal?.id ?? null, {
                name,
                target_cents: t,
                saved_cents: s,
                contribution_cents: c,
                contribution_day: day ? Number(day) : null,
                target_on: by || null,
              }),
            );
            if (r) onClose();
          }}
        >
          Save
        </Button>
        <Button onClick={onClose}>Cancel</Button>
        {goal && (
          <Button
            onClick={() =>
              run(() => moneyApi.archiveGoal(goal.id)).then(onClose)
            }
          >
            Remove
          </Button>
        )}
      </div>
    </Modal>
  );
}

function GoalRow({ g, onEdit }: { g: SavingsGoal; onEdit: () => void }) {
  const [add, setAdd] = useState("");
  const { run, error, setError } = useAction();
  const p = Math.min(100, Math.round((g.saved_cents / g.target_cents) * 100));
  return (
    <div className="space-y-2 rounded-xl bg-slate-900 p-4">
      <div className="flex items-center justify-between">
        <button className="text-left" onClick={onEdit}>
          <div className="font-semibold">{g.name}</div>
          <div className="text-xs text-slate-500">
            {usd(g.saved_cents)} of {usd(g.target_cents)}
            {g.contribution_cents > 0 &&
              ` · ${usd(g.contribution_cents)} a month`}
            {g.months_left != null &&
              g.months_left > 0 &&
              ` · about ${g.months_left} months to go`}
            {g.target_on && ` · by ${formatDay(g.target_on)}`}
          </div>
        </button>
        <div className="flex items-center gap-2">
          <input
            className={field.replace("w-full", "w-24")}
            inputMode="decimal"
            placeholder="Add"
            value={add}
            onChange={(e) => setAdd(e.target.value)}
          />
          <Button
            onClick={async () => {
              const c = parseCents(add);
              if (c == null) return setError("Enter an amount.");
              if ((await run(() => moneyApi.addToGoal(g.id, c))) !== undefined)
                setAdd("");
            }}
          >
            Add
          </Button>
        </div>
      </div>
      <div className="h-2 rounded bg-slate-800">
        <div className="h-2 rounded bg-brand" style={{ width: `${p}%` }} />
      </div>
      {p >= 100 && <div className="text-sm text-brand">Goal reached!</div>}
      <ErrorText error={error} />
    </div>
  );
}

function hoursLeft(askAt: string, now: number) {
  const ms = new Date(askAt).getTime() - now;
  const h = Math.ceil(ms / 3_600_000);
  return h > 24 ? `${Math.ceil(h / 24)} days` : `${h} hours`;
}

export function GoalsTab() {
  const goals =
    useQuery({ queryKey: ["goals"], queryFn: moneyApi.goals }).data ?? [];
  const wishes =
    useQuery({ queryKey: ["wishes"], queryFn: moneyApi.wishes }).data ?? [];
  const [editing, setEditing] = useState<SavingsGoal | null | "new">(null);
  const [title, setTitle] = useState("");
  const [price, setPrice] = useState("");
  const [url, setUrl] = useState("");
  const now = useNow(60_000);
  const { run, error, setError } = useAction();
  return (
    <div className="space-y-8">
      <Section
        title="Savings goals"
        right={
          <button
            className="text-sm text-brand"
            onClick={() => setEditing("new")}
          >
            New goal
          </button>
        }
      >
        <ShortList
          items={goals}
          empty="No goals yet. An emergency fund is a good first one."
          render={(g) => (
            <GoalRow key={g.id} g={g} onEdit={() => setEditing(g)} />
          )}
        />
      </Section>

      <Section title="72-hour wish list">
        <p className="text-sm text-slate-400">
          Want to buy something on impulse? Put it here. In 3 days MyLife asks
          if you still want it.
        </p>
        <div className="flex flex-wrap items-end gap-2">
          <Field label="What">
            <input
              className={field}
              value={title}
              onChange={(e) => setTitle(e.target.value)}
            />
          </Field>
          <Field label="Price">
            <input
              className={field.replace("w-full", "w-28")}
              inputMode="decimal"
              value={price}
              onChange={(e) => setPrice(e.target.value)}
            />
          </Field>
          <Field label="Link (optional)">
            <input
              className={field}
              value={url}
              onChange={(e) => setUrl(e.target.value)}
            />
          </Field>
          <Button
            kind="primary"
            onClick={async () => {
              const p = price ? parseCents(price) : null;
              if (price && p == null)
                return setError("Enter the price as a number.");
              const r = await run(() =>
                moneyApi.addWish(title, { price_cents: p, url: url || null }),
              );
              if (r) {
                setTitle("");
                setPrice("");
                setUrl("");
              }
            }}
          >
            Add
          </Button>
        </div>
        <ErrorText error={error} />
        <div className="space-y-2">
          {wishes.map((w) => (
            <div
              key={w.id}
              className={`flex items-center gap-3 rounded-lg bg-slate-900 px-4 py-3 ${w.ready ? "ring-1 ring-brand/50" : ""}`}
            >
              <div className="min-w-0 flex-1">
                <div className="truncate">
                  {w.title}{" "}
                  {w.data.price_cents != null && (
                    <span className="text-slate-400">
                      {usd(w.data.price_cents)}
                    </span>
                  )}
                </div>
                <div className="text-xs text-slate-500">
                  {w.ready
                    ? "Still want it?"
                    : `Wait ${hoursLeft(w.ask_at, now)} more`}
                </div>
              </div>
              {w.ready ? (
                <>
                  <Button
                    onClick={() => run(() => moneyApi.decideWish(w.id, true))}
                  >
                    Yes, I bought it
                  </Button>
                  <Button
                    kind="primary"
                    onClick={() => run(() => moneyApi.decideWish(w.id, false))}
                  >
                    No, skip it
                  </Button>
                </>
              ) : (
                <button
                  className="text-xs text-slate-500 hover:text-slate-300"
                  onClick={() => run(() => moneyApi.decideWish(w.id, false))}
                >
                  Changed my mind
                </button>
              )}
            </div>
          ))}
        </div>
      </Section>
      {editing && (
        <GoalEditor
          goal={editing === "new" ? null : editing}
          onClose={() => setEditing(null)}
        />
      )}
    </div>
  );
}

export function RentalTab() {
  const [year, setYear] = useState(new Date().getFullYear());
  const r = useQuery({
    queryKey: ["rental", year],
    queryFn: () => moneyApi.rental(year),
  }).data;
  const [msg, setMsg] = useState("");
  const { run, error } = useAction();
  if (!r) return null;
  return (
    <div className="space-y-6">
      <div className="flex items-center gap-2">
        <Button onClick={() => setYear(year - 1)}>‹</Button>
        <div className="text-lg font-semibold">{year}</div>
        <Button onClick={() => setYear(year + 1)}>›</Button>
        <div className="flex-1" />
        <Button
          kind="primary"
          onClick={async () => {
            const path = await save({
              defaultPath: `MyLife rental ${year}.csv`,
              filters: [{ name: "CSV", extensions: ["csv"] }],
            });
            if (!path) return;
            const n = await run(() => moneyApi.rentalExport(year, path));
            if (n !== undefined) setMsg(`Saved ${n} rows.`);
          }}
        >
          Export for taxes
        </Button>
      </div>
      <p className="text-sm text-slate-400">
        Room rent and rental costs, kept apart from your own money. Mark any
        transaction "Rental" to add it here.
      </p>
      <div className="grid grid-cols-3 gap-3">
        <div className="rounded-xl bg-slate-900 p-4">
          <div className="text-xs text-slate-500">Rent in</div>
          <div className="text-2xl font-semibold text-brand">
            {usd(r.income_cents)}
          </div>
        </div>
        <div className="rounded-xl bg-slate-900 p-4">
          <div className="text-xs text-slate-500">Costs</div>
          <div className="text-2xl font-semibold">{usd(r.expenses_cents)}</div>
        </div>
        <div className="rounded-xl bg-slate-900 p-4">
          <div className="text-xs text-slate-500">Net</div>
          <div className="text-2xl font-semibold">
            {usd(r.income_cents - r.expenses_cents)}
          </div>
        </div>
      </div>
      {r.by_category.length > 0 && (
        <Section title="Costs by tag">
          {r.by_category.map(([c, v]) => (
            <div
              key={c}
              className="flex justify-between rounded-lg bg-slate-900 px-4 py-2 text-sm"
            >
              <span>{c}</span>
              <span>{usd(v)}</span>
            </div>
          ))}
        </Section>
      )}
      {msg && <p className="text-sm text-brand">{msg}</p>}
      <ErrorText error={error} />
    </div>
  );
}
