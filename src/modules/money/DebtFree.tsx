// The debt-free tracker: one screen, one question. "When will I be debt free?"
import { useEffect, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import {
  Area,
  AreaChart,
  CartesianGrid,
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
  Tile,
  field,
  useAction,
} from "../../core/ui";
import { formatDay } from "../../core/time";
import { moneyApi, type Projection, type Strategy } from "./api";
import { centsText, monthYear, parseCents, pct, usd, usd0 } from "./money";

const STRATEGY: Record<Strategy, { name: string; what: string }> = {
  avalanche: {
    name: "Avalanche",
    what: "Highest APR first. Saves the most interest.",
  },
  snowball: { name: "Snowball", what: "Smallest balance first. Faster wins." },
  custom: {
    name: "Your order",
    what: "Set the order on each card (Payoff order).",
  },
};

function monthsText(n: number | null) {
  if (n == null) return "";
  const y = Math.floor(n / 12);
  const m = n % 12;
  return (
    [
      y ? `${y} ${y === 1 ? "year" : "years"}` : "",
      m ? `${m} ${m === 1 ? "month" : "months"}` : "",
    ]
      .filter(Boolean)
      .join(" ") || "this month"
  );
}

function WhatIf({ base }: { base: Projection }) {
  const [extra, setExtra] = useState(0);
  const [lumpName, setLumpName] = useState("PFD");
  const [lumpAmt, setLumpAmt] = useState("");
  const [lumpDate, setLumpDate] = useState("");
  const [lumpDebt, setLumpDebt] = useState("");
  const [result, setResult] = useState<Projection | null>(null);
  const accounts =
    useQuery({ queryKey: ["debt"], queryFn: moneyApi.debtBoard }).data
      ?.accounts ?? [];
  const { run, error, setError } = useAction();

  const lump = () => {
    const c = parseCents(lumpAmt);
    return c && c > 0 && lumpDate
      ? {
          name: lumpName,
          amount_cents: c,
          expected_on: lumpDate,
          account_id: lumpDebt || null,
        }
      : null;
  };
  useEffect(() => {
    let live = true;
    moneyApi
      .whatIf({ extra_monthly_cents: extra * 100, lump: lump() })
      .then((p) => live && setResult(p))
      .catch(() => {});
    return () => {
      live = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [extra, lumpAmt, lumpDate, lumpDebt]);

  const saved =
    result && base.months != null && result.months != null
      ? base.total_interest_cents - result.total_interest_cents
      : 0;
  const sooner =
    result && base.months != null && result.months != null
      ? base.months - result.months
      : 0;
  return (
    <div className="space-y-4 rounded-xl bg-slate-900 p-4">
      <div>
        <div className="flex justify-between text-sm">
          <span>Add each month</span>
          <span className="font-semibold">${extra}</span>
        </div>
        <input
          type="range"
          min={0}
          max={1000}
          step={25}
          value={extra}
          onChange={(e) => setExtra(Number(e.target.value))}
          className="w-full accent-teal-500"
        />
      </div>
      <div className="grid grid-cols-4 gap-2">
        <Field label="One-time money">
          <input
            className={field}
            value={lumpName}
            onChange={(e) => setLumpName(e.target.value)}
          />
        </Field>
        <Field label="Amount">
          <input
            className={field}
            inputMode="decimal"
            value={lumpAmt}
            onChange={(e) => setLumpAmt(e.target.value)}
            placeholder="800"
          />
        </Field>
        <Field label="When">
          <input
            type="date"
            className={field}
            value={lumpDate}
            onChange={(e) => setLumpDate(e.target.value)}
          />
        </Field>
        <Field label="Put it on">
          <select
            className={field}
            value={lumpDebt}
            onChange={(e) => setLumpDebt(e.target.value)}
          >
            <option value="">The plan's target</option>
            {accounts
              .filter((a) => a.include_in_debt_free && a.balance_cents > 0)
              .map((a) => (
                <option key={a.id} value={a.id}>
                  {a.name}
                </option>
              ))}
          </select>
        </Field>
      </div>
      {result && (extra > 0 || lump()) && (
        <p className="text-sm">
          {result.debt_free_month ? (
            <>
              Debt free in <b>{monthYear(result.debt_free_month)}</b>
              {sooner > 0 && `, ${monthsText(sooner)} sooner`}
              {saved > 0 && `, saving ${usd(saved)} in interest`}.
            </>
          ) : (
            result.warning
          )}
        </p>
      )}
      <ErrorText error={error} />
      {lump() && (
        <Button
          onClick={() => {
            const l = lump();
            if (!l) return setError("Enter an amount and a date.");
            run(() => moneyApi.addWindfall(l)).then(() => {
              setLumpAmt("");
              setLumpDate("");
            });
          }}
        >
          Add {lumpName || "it"} to my plan
        </Button>
      )}
    </div>
  );
}

export function DebtFreeTab() {
  const b = useQuery({ queryKey: ["debt"], queryFn: moneyApi.debtBoard }).data;
  const [budget, setBudget] = useState("");
  const { run, error, setError } = useAction();
  useEffect(() => {
    if (b) setBudget(centsText(b.budget_cents));
  }, [b?.budget_cents]); // eslint-disable-line react-hooks/exhaustive-deps
  if (!b) return null;
  const p = b.projection;
  const names = Object.fromEntries(b.accounts.map((a) => [a.id, a.name]));
  if (b.accounts.length === 0) {
    return (
      <p className="text-sm text-slate-400">
        Add your cards and loans on the Overview tab (Add account). Then this
        screen shows your debt-free date.
      </p>
    );
  }
  const paidPct =
    b.start_cents > 0 ? Math.round((b.paid_cents / b.start_cents) * 100) : 0;
  const chart = p.rows.map((r) => ({
    label: r.month.slice(0, 7),
    owed: r.balance_cents,
  }));
  return (
    <div className="space-y-8">
      <div className="rounded-xl bg-slate-900 p-6 text-center">
        <div className="text-xs uppercase tracking-wide text-slate-500">
          Debt free
        </div>
        {p.debt_free_month ? (
          <>
            <div className="mt-1 text-4xl font-semibold text-brand">
              {monthYear(p.debt_free_month)}
            </div>
            <div className="mt-1 text-sm text-slate-400">
              {monthsText(p.months)} from now. Total interest{" "}
              {usd(p.total_interest_cents)}.
            </div>
          </>
        ) : (
          <div className="mt-2 text-accent">
            {p.warning ?? "No debt in the plan. Nice."}
          </div>
        )}
        <p className="mt-3 text-xs text-slate-500">
          Estimate. Card companies figure interest daily, so real numbers can be
          off by a few dollars.
        </p>
      </div>

      <div className="grid gap-4 md:grid-cols-3">
        <Tile
          label="Paid off so far"
          value={usd0(b.paid_cents)}
          sub={`${paidPct}% of ${usd0(b.start_cents)}`}
        />
        <Tile label="Still owed" value={usd0(b.owed_cents)} sub="In the plan" />
        <Tile
          label="Card use"
          value={
            b.utilization_bp != null
              ? `${Math.round(b.utilization_bp / 100)}%`
              : "?"
          }
          sub={
            b.over_30.length
              ? `Over 30%: ${b.over_30.join(", ")}`
              : "All cards under 30%"
          }
        />
      </div>
      <div className="h-3 rounded bg-slate-800">
        <div
          className="h-3 rounded bg-brand"
          style={{ width: `${paidPct}%` }}
        />
      </div>

      <Section title="Your plan">
        <div className="flex flex-wrap items-end gap-3">
          <Field label="I can put this on debt each month">
            <input
              className={field.replace("w-full", "w-36")}
              inputMode="decimal"
              value={budget}
              onChange={(e) => setBudget(e.target.value)}
            />
          </Field>
          <Button
            kind="primary"
            onClick={() => {
              const c = parseCents(budget);
              if (c == null || c < 0) return setError("Enter a number.");
              run(() => moneyApi.setPlan(c, b.strategy));
            }}
          >
            Save
          </Button>
          <span className="text-xs text-slate-500">
            Minimums add up to {usd(b.min_sum_cents)}.
          </span>
        </div>
        <ErrorText error={error} />
        <div className="grid gap-3 md:grid-cols-3">
          {b.compare.map((c) => (
            <button
              key={c.strategy}
              onClick={() =>
                run(() => moneyApi.setPlan(b.budget_cents, c.strategy))
              }
              className={`rounded-xl p-4 text-left ${b.strategy === c.strategy ? "bg-brand/15 ring-1 ring-brand" : "bg-slate-900 hover:bg-slate-800"}`}
            >
              <div className="font-semibold">{STRATEGY[c.strategy].name}</div>
              <div className="text-xs text-slate-400">
                {STRATEGY[c.strategy].what}
              </div>
              <div className="mt-2 text-sm">
                {c.debt_free_month ? monthYear(c.debt_free_month) : "No date"}
              </div>
              <div className="text-xs text-slate-500">
                Interest {usd(c.total_interest_cents)}
              </div>
            </button>
          ))}
        </div>
      </Section>

      {p.first_month.length > 0 && (
        <Section title="Pay this month">
          <div className="space-y-1">
            {p.first_month.map((x) => {
              const a = b.accounts.find((a) => a.id === x.debt_id);
              return (
                <div
                  key={x.debt_id}
                  className="flex justify-between rounded-lg bg-slate-900 px-4 py-2 text-sm"
                >
                  <span>
                    {names[x.debt_id]}
                    {a?.debt && (
                      <span className="text-xs text-slate-500">
                        {" "}
                        · {pct(a.debt.apr_bp)} · due the {a.debt.due_day}
                      </span>
                    )}
                  </span>
                  <span className="font-semibold">{usd(x.amount_cents)}</span>
                </div>
              );
            })}
          </div>
        </Section>
      )}

      <Section title="What if">
        <WhatIf base={p} />
        {b.windfalls.length > 0 && (
          <div className="space-y-1">
            {b.windfalls.map((w) => (
              <div
                key={w.id}
                className="flex justify-between rounded-lg bg-slate-900 px-4 py-2 text-sm"
              >
                <span>
                  {w.name}: {usd(w.amount_cents)} on {formatDay(w.expected_on)}
                  {w.account_id && ` to ${names[w.account_id] ?? "a card"}`}
                </span>
                <button
                  className="text-xs text-slate-500 hover:text-slate-300"
                  onClick={() => run(() => moneyApi.deleteWindfall(w.id!))}
                >
                  Remove
                </button>
              </div>
            ))}
          </div>
        )}
      </Section>

      {b.promos.length > 0 && (
        <Section title="Promo rates">
          {b.promos.map((x) => (
            <div
              key={x.account_id}
              className={`rounded-lg bg-slate-900 px-4 py-2 text-sm ${x.days_left <= 60 ? "ring-1 ring-accent/50" : ""}`}
            >
              {x.name}: {pct(x.promo_apr_bp)} ends {formatDay(x.ends_on)} (
              {x.days_left} days).
            </div>
          ))}
        </Section>
      )}

      {p.paid_off.length > 0 && (
        <Section title="Payoff order">
          <div className="space-y-1 text-sm">
            {p.paid_off.map((x, i) => (
              <div
                key={x.debt_id}
                className="flex justify-between rounded-lg bg-slate-900 px-4 py-2"
              >
                <span>
                  {i + 1}. {names[x.debt_id]}
                </span>
                <span className="text-slate-400">{monthYear(x.month)}</span>
              </div>
            ))}
          </div>
        </Section>
      )}

      {chart.length > 1 && (
        <div className="h-56 rounded-xl bg-slate-900 p-4">
          <ResponsiveContainer>
            <AreaChart data={chart}>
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
              <Area
                type="monotone"
                dataKey="owed"
                name="Owed"
                stroke="#14b8a6"
                fill="#14b8a633"
              />
            </AreaChart>
          </ResponsiveContainer>
        </div>
      )}
    </div>
  );
}
