// Money overview: safe-to-spend, accounts with a 10-second balance update,
// bills due soon, and the net worth trend.
import { useState } from "react";
import {
  CartesianGrid,
  Line,
  LineChart,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from "recharts";
import {
  Button,
  ErrorText,
  Field,
  Section,
  ShortList,
  field,
  useAction,
} from "../../core/ui";
import { formatDay } from "../../core/time";
import {
  moneyApi,
  type Account,
  type BalanceChange,
  type Overview as O,
  type PayRepeat,
} from "./api";
import {
  KIND_LABEL,
  centsText,
  isDebt,
  parseCents,
  pct,
  usd,
  usd0,
} from "./money";
import { BillRow } from "./Bills";
import { PlaidSettings } from "./PlaidSettings";

export function SafeCard({ s, big = true }: { s: O["safe"]; big?: boolean }) {
  const [open, setOpen] = useState(false);
  if (!s.ready) {
    return (
      <div className="rounded-xl bg-slate-900 p-4">
        <div className="text-xs uppercase tracking-wide text-slate-500">
          Safe to spend
        </div>
        <p className="mt-1 text-sm text-slate-400">{s.missing.join(" ")}</p>
      </div>
    );
  }
  return (
    <div
      className={`rounded-xl bg-slate-900 p-4 ${s.tight ? "ring-1 ring-accent/50" : ""}`}
    >
      <div className="text-xs uppercase tracking-wide text-slate-500">
        Safe to spend until payday
      </div>
      <div
        className={`mt-1 font-semibold ${big ? "text-4xl" : "text-2xl"} ${s.tight ? "text-accent" : ""}`}
      >
        {s.text}
      </div>
      <div className="mt-1 text-xs text-slate-400">
        Next payday {s.next_payday ? formatDay(s.next_payday) : "?"}. Balance as
        of {s.as_of ? formatDay(s.as_of) : "?"}.
      </div>
      <button
        className="mt-2 text-xs text-brand"
        onClick={(e) => {
          e.stopPropagation();
          setOpen(!open);
        }}
      >
        {open ? "Hide the math" : "Show the math"}
      </button>
      {open && (
        <div className="mt-2 space-y-1 text-sm">
          <Row label="Checking" v={s.checking_cents} />
          {s.bills.map((b) => (
            <Row
              key={b.name + b.on}
              label={`${b.name}, ${formatDay(b.on)}`}
              v={-b.cents}
            />
          ))}
          {s.goals.map((g) => (
            <Row
              key={g.name + g.on}
              label={`Save for ${g.name}`}
              v={-g.cents}
            />
          ))}
          <Row label="Buffer" v={-s.buffer_cents} />
          {s.unknown_amounts.length > 0 && (
            <p className="text-xs text-slate-500">
              No amount set: {s.unknown_amounts.join(", ")}. Counted as $0.
            </p>
          )}
        </div>
      )}
    </div>
  );
}

function Row({ label, v }: { label: string; v: number }) {
  return (
    <div className="flex justify-between gap-4">
      <span className="text-slate-400">{label}</span>
      <span>{usd(v)}</span>
    </div>
  );
}

function PaydayForm({ current }: { current: O["payday"] }) {
  const [repeat, setRepeat] = useState<PayRepeat>(current[0] ?? "biweekly");
  const [recent, setRecent] = useState(current[1] ?? "");
  const [buffer, setBuffer] = useState(centsText(current[2]));
  const { run, error, setError } = useAction();
  return (
    <div className="space-y-3 rounded-xl bg-slate-900 p-4">
      <div className="grid grid-cols-2 gap-3">
        <Field label="I get paid" className="col-span-2">
          <select
            className={field}
            value={repeat}
            onChange={(e) => setRepeat(e.target.value as PayRepeat)}
          >
            <option value="weekly">Every week</option>
            <option value="biweekly">Every 2 weeks</option>
            <option value="semimonthly">1st and 15th</option>
            <option value="monthly">Once a month</option>
          </select>
        </Field>
        <Field label="A recent payday">
          <input
            type="date"
            className={field}
            value={recent}
            onChange={(e) => setRecent(e.target.value)}
          />
        </Field>
        <Field label="Buffer">
          <input
            className={field}
            inputMode="decimal"
            value={buffer}
            onChange={(e) => setBuffer(e.target.value)}
          />
        </Field>
      </div>
      <ErrorText error={error} />
      <Button
        kind="primary"
        onClick={() => {
          const b = parseCents(buffer || "100");
          if (!recent) return setError("Pick a recent payday.");
          if (b == null || b < 0)
            return setError("Enter the buffer as a number.");
          run(() => moneyApi.setPayday(repeat, recent, b));
        }}
      >
        Save payday
      </Button>
    </div>
  );
}

function AccountRow({
  a,
  onEdit,
  onChange,
}: {
  a: Account;
  onEdit: () => void;
  onChange: (c: BalanceChange) => void;
}) {
  const [editing, setEditing] = useState(false);
  const [text, setText] = useState("");
  const { run, error, setError } = useAction();
  const save = async () => {
    const c = parseCents(text);
    if (c == null) return setError("Enter a number.");
    const r = await run(() => moneyApi.setBalance(a.id, c));
    if (r) {
      setEditing(false);
      onChange(r);
    }
  };
  return (
    <div className="rounded-lg bg-slate-900 px-4 py-3">
      <div className="flex items-center gap-3">
        <button className="min-w-0 flex-1 text-left" onClick={onEdit}>
          <div className="truncate">
            {a.name}{" "}
            {a.last4 && (
              <span className="text-xs text-slate-500">...{a.last4}</span>
            )}
          </div>
          <div className="text-xs text-slate-500">
            {KIND_LABEL[a.kind]}
            {a.debt &&
              ` · ${pct(a.debt.apr_bp)} APR · due the ${a.debt.due_day}`}
            {a.utilization_bp != null && (
              <span className={a.utilization_bp > 3000 ? "text-accent" : ""}>
                {" "}
                · {Math.round(a.utilization_bp / 100)}% used
              </span>
            )}
            {a.balance_as_of && ` · as of ${formatDay(a.balance_as_of)}`}
          </div>
        </button>
        {editing ? (
          <div className="flex items-center gap-2">
            <input
              autoFocus
              className={field.replace("w-full", "w-28")}
              inputMode="decimal"
              value={text}
              onChange={(e) => setText(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && save()}
            />
            <Button kind="primary" onClick={save}>
              Save
            </Button>
          </div>
        ) : (
          <button
            className="text-right"
            title="Update the balance"
            onClick={() => {
              setText(centsText(a.balance_cents));
              setEditing(true);
            }}
          >
            <div
              className={`font-semibold ${isDebt(a.kind) && a.balance_cents > 0 ? "text-slate-200" : ""}`}
            >
              {usd(a.balance_cents)}
            </div>
            <div className="text-xs text-brand">Update</div>
          </button>
        )}
      </div>
      {a.needs_reconnect && (
        <p className="mt-1 text-xs text-accent">
          The bank link broke. Reconnect it, or update by hand.
        </p>
      )}
      <ErrorText error={error} />
    </div>
  );
}

export function Celebrate({
  change,
  onClose,
}: {
  change: BalanceChange;
  onClose: () => void;
}) {
  if (!change.paid_off && !change.setback_weeks) return null;
  return (
    <div
      className={`flex items-center justify-between gap-3 rounded-xl p-4 ${change.paid_off ? "bg-brand/20 ring-1 ring-brand" : "bg-slate-900 ring-1 ring-accent/40"}`}
    >
      <div>
        {change.paid_off ? (
          <>
            <div className="text-lg font-semibold">
              Paid off. That one is at $0!
            </div>
            <div className="text-sm text-slate-300">
              +50 XP. Its minimum now rolls to the next debt.
            </div>
          </>
        ) : (
          <div className="text-sm">
            New charges moved your debt-free date +{change.setback_weeks}{" "}
            {change.setback_weeks === 1 ? "week" : "weeks"}.
          </div>
        )}
      </div>
      <Button onClick={onClose}>OK</Button>
    </div>
  );
}

export function OverviewTab({
  o,
  onEdit,
  goTo,
}: {
  o: O;
  onEdit: (a: Account | null) => void;
  goTo: (tab: string) => void;
}) {
  const [change, setChange] = useState<BalanceChange | null>(null);
  const [payday, setPayday] = useState(false);
  const cash = o.accounts.filter((a) => !isDebt(a.kind));
  const debts = o.accounts.filter((a) => isDebt(a.kind));
  const soon = o.bills.filter(
    (b) =>
      b.overdue.length > 0 || (b.next_due_on && daysUntil(b.next_due_on) <= 14),
  );
  const nw = o.net_worth.map((p) => ({ ...p, label: p.on.slice(0, 7) }));
  return (
    <div className="space-y-8">
      {change && <Celebrate change={change} onClose={() => setChange(null)} />}
      <div className="grid gap-4 md:grid-cols-2">
        <SafeCard s={o.safe} />
        <div className="space-y-2">
          {(!o.payday[0] || payday) && <PaydayForm current={o.payday} />}
          {o.payday[0] && !payday && (
            <button
              className="text-sm text-slate-400 hover:text-slate-200"
              onClick={() => setPayday(true)}
            >
              Change payday or buffer
            </button>
          )}
          {o.untagged > 0 && (
            <Button onClick={() => goTo("spending")}>
              {o.untagged} {o.untagged === 1 ? "transaction" : "transactions"}{" "}
              to tag
            </Button>
          )}
          {o.saved_by_pause > 0 && (
            <p className="text-sm text-slate-400">
              The 72-hour pause has saved you {usd(o.saved_by_pause)}.
            </p>
          )}
        </div>
      </div>

      <Section
        title="Bills coming up"
        right={
          <button className="text-sm text-brand" onClick={() => goTo("bills")}>
            All bills
          </button>
        }
      >
        <ShortList
          items={soon}
          empty="Nothing due in the next 2 weeks."
          render={(b) => <BillRow key={b.id} b={b} onChange={setChange} />}
        />
      </Section>

      <Section
        title="Cash"
        right={
          <button className="text-sm text-brand" onClick={() => onEdit(null)}>
            Add account
          </button>
        }
      >
        <ShortList
          items={cash}
          empty="Add your checking account to see safe-to-spend."
          render={(a) => (
            <AccountRow
              key={a.id}
              a={a}
              onEdit={() => onEdit(a)}
              onChange={setChange}
            />
          )}
        />
      </Section>
      <Section title="Cards and loans">
        <ShortList
          items={debts}
          empty="No cards or loans yet."
          render={(a) => (
            <AccountRow
              key={a.id}
              a={a}
              onEdit={() => onEdit(a)}
              onChange={setChange}
            />
          )}
        />
      </Section>

      <PlaidSettings />

      {nw.length > 1 && (
        <Section title="Net worth">
          <div className="h-56 rounded-xl bg-slate-900 p-4">
            <ResponsiveContainer>
              <LineChart data={nw}>
                <CartesianGrid stroke="#1e293b" vertical={false} />
                <XAxis dataKey="label" stroke="#64748b" fontSize={12} />
                <YAxis
                  stroke="#64748b"
                  fontSize={12}
                  tickFormatter={(v) => usd0(v)}
                  width={70}
                />
                <Tooltip
                  formatter={(v) => usd(Number(v))}
                  contentStyle={{ background: "#0f172a", border: "none" }}
                />
                <Line
                  type="monotone"
                  dataKey="net_cents"
                  name="Net worth"
                  stroke="#14b8a6"
                  strokeWidth={2}
                  dot={false}
                />
              </LineChart>
            </ResponsiveContainer>
          </div>
        </Section>
      )}
    </div>
  );
}

export function daysUntil(ymd: string): number {
  const [y, m, d] = ymd.split("-").map(Number);
  const t = new Date();
  const today = new Date(t.getFullYear(), t.getMonth(), t.getDate());
  return Math.round(
    (new Date(y, m - 1, d).getTime() - today.getTime()) / 86_400_000,
  );
}
