// Bills: each is on the calendar, gets a reminder 5 days out, and is paid with one tap.
import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import {
  Button,
  Drawer,
  ErrorText,
  Field,
  Section,
  ShortList,
  field,
  useAction,
} from "../../core/ui";
import { formatDay } from "../../core/time";
import { moneyApi, type BalanceChange, type Bill, type Repeat } from "./api";
import { centsText, parseCents, usd } from "./money";
import { daysUntil } from "./Overview";

const REPEAT_LABEL: Record<Repeat, string> = {
  once: "One time",
  weekly: "Every week",
  biweekly: "Every 2 weeks",
  monthly: "Every month",
  quarterly: "Every 3 months",
  yearly: "Every year",
};

function dueText(ymd: string) {
  const n = daysUntil(ymd);
  if (n < 0) return `${-n} ${n === -1 ? "day" : "days"} late`;
  if (n === 0) return "due today";
  if (n === 1) return "due tomorrow";
  return `due ${formatDay(ymd)}`;
}

export function BillRow({
  b,
  onChange,
  onEdit,
}: {
  b: Bill;
  onChange?: (c: BalanceChange) => void;
  onEdit?: () => void;
}) {
  const due = b.overdue[0] ?? b.next_due_on;
  const amount = b.amount_cents ?? b.planned_cents;
  const [asking, setAsking] = useState(false);
  const [text, setText] = useState("");
  const { run, error, setError } = useAction();
  const late = b.overdue.length > 0;
  async function pay(cents: number | null) {
    if (!due) return;
    const r = await run(() => moneyApi.markPaid(b.id, due, cents));
    if (r) {
      setAsking(false);
      onChange?.(r);
    }
  }
  return (
    <div
      className={`rounded-lg bg-slate-900 px-4 py-3 ${late ? "ring-1 ring-accent/50" : ""}`}
    >
      <div className="flex items-center gap-3">
        <button
          className="min-w-0 flex-1 text-left"
          onClick={onEdit}
          disabled={!onEdit}
        >
          <div className="truncate">{b.name}</div>
          <div className={`text-xs ${late ? "text-accent" : "text-slate-500"}`}>
            {due ? dueText(due) : "No more due dates"}
            {b.autopay && " · autopay"}
            {b.debt_account_id && b.planned_cents != null && " · plan amount"}
            {b.overdue.length > 1 && ` · ${b.overdue.length} unpaid`}
          </div>
        </button>
        <div className="text-right font-semibold">
          {amount != null ? (
            usd(amount)
          ) : (
            <span className="text-sm text-slate-500">Varies</span>
          )}
        </div>
        {due &&
          (asking ? (
            <div className="flex items-center gap-2">
              <input
                autoFocus
                className={field.replace("w-full", "w-24")}
                inputMode="decimal"
                value={text}
                onChange={(e) => setText(e.target.value)}
              />
              <Button
                kind="primary"
                onClick={() => {
                  const c = parseCents(text);
                  if (c == null || c < 0)
                    return setError("Enter the amount paid.");
                  pay(c);
                }}
              >
                Paid
              </Button>
            </div>
          ) : (
            <Button
              kind={late || daysUntil(due) <= 0 ? "action" : "plain"}
              onClick={() => {
                // Card payments and bills with no set amount ask how much.
                if (b.debt_account_id || amount == null) {
                  setText(centsText(amount));
                  setAsking(true);
                } else pay(null);
              }}
            >
              Mark paid
            </Button>
          ))}
      </div>
      <ErrorText error={error} />
    </div>
  );
}

function BillEditor({
  bill,
  onClose,
}: {
  bill: Bill | null;
  onClose: () => void;
}) {
  const accounts =
    useQuery({ queryKey: ["money"], queryFn: moneyApi.overview }).data
      ?.accounts ?? [];
  const cats =
    useQuery({ queryKey: ["money-cats"], queryFn: moneyApi.categories }).data ??
    [];
  const [name, setName] = useState(bill?.name ?? "");
  const [amount, setAmount] = useState(centsText(bill?.amount_cents));
  const [repeat, setRepeat] = useState<Repeat>(bill?.repeat ?? "monthly");
  const [first, setFirst] = useState(
    bill?.next_due_on ?? bill?.first_due_on ?? "",
  );
  const [accountId, setAccountId] = useState(bill?.account_id ?? "");
  const [autopay, setAutopay] = useState(bill?.autopay ?? false);
  const [category, setCategory] = useState(bill?.category ?? "");
  const [rental, setRental] = useState(bill?.is_rental ?? false);
  const [confirm, setConfirm] = useState(false);
  const { run, error, setError, busy } = useAction();
  async function save() {
    const c = amount.trim() ? parseCents(amount) : null;
    if (amount.trim() && (c == null || c < 0))
      return setError(
        "Enter the amount as a number, or leave it blank if it changes.",
      );
    if (!first) return setError("Pick the next due date.");
    const input = {
      name,
      amount_cents: c,
      account_id: accountId || null,
      repeat,
      first_due_on: first,
      autopay,
      category: category || null,
      is_rental: rental,
    };
    const r = await run(() =>
      bill ? moneyApi.updateBill(bill.id, input) : moneyApi.createBill(input),
    );
    if (r) onClose();
  }
  return (
    <Drawer onClose={onClose}>
      <h2 className="text-lg font-semibold">
        {bill ? "Edit bill" : "Add a bill"}
      </h2>
      <div className="grid grid-cols-2 gap-3">
        <Field label="Name" className="col-span-2">
          <input
            className={field}
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder="Rent"
            autoFocus
          />
        </Field>
        <Field label="Amount (blank if it changes)">
          <input
            className={field}
            inputMode="decimal"
            value={amount}
            onChange={(e) => setAmount(e.target.value)}
          />
        </Field>
        <Field label="Repeats">
          <select
            className={field}
            value={repeat}
            onChange={(e) => setRepeat(e.target.value as Repeat)}
          >
            {Object.entries(REPEAT_LABEL).map(([k, v]) => (
              <option key={k} value={k}>
                {v}
              </option>
            ))}
          </select>
        </Field>
        <Field label="Next due date">
          <input
            type="date"
            className={field}
            value={first}
            onChange={(e) => setFirst(e.target.value)}
          />
        </Field>
        <Field label="Paid from">
          <select
            className={field}
            value={accountId}
            onChange={(e) => setAccountId(e.target.value)}
          >
            <option value="">Checking (default)</option>
            {accounts.map((a) => (
              <option key={a.id} value={a.id}>
                {a.name}
              </option>
            ))}
          </select>
        </Field>
        <Field label="Category">
          <input
            className={field}
            list="money-cats"
            value={category}
            onChange={(e) => setCategory(e.target.value)}
          />
          <datalist id="money-cats">
            {cats.map((c) => (
              <option key={c} value={c} />
            ))}
          </datalist>
        </Field>
      </div>
      <label className="flex items-center gap-2 text-sm">
        <input
          type="checkbox"
          checked={autopay}
          onChange={(e) => setAutopay(e.target.checked)}
        />
        Autopay (no reminders, marked paid on the due date)
      </label>
      <label className="flex items-center gap-2 text-sm">
        <input
          type="checkbox"
          checked={rental}
          onChange={(e) => setRental(e.target.checked)}
        />
        Rental expense
      </label>
      <ErrorText error={error} />
      <div className="flex flex-wrap gap-2">
        <Button kind="primary" onClick={save} disabled={busy}>
          Save
        </Button>
        <Button onClick={onClose}>Cancel</Button>
        {bill &&
          (confirm ? (
            <Button
              kind="action"
              onClick={() =>
                run(() => moneyApi.archiveBill(bill.id)).then(onClose)
              }
            >
              Yes, remove it
            </Button>
          ) : (
            <Button onClick={() => setConfirm(true)}>Remove bill</Button>
          ))}
      </div>
    </Drawer>
  );
}

export function BillsTab({
  bills,
  onChange,
}: {
  bills: Bill[];
  onChange: (c: BalanceChange) => void;
}) {
  const [editing, setEditing] = useState<Bill | null | "new">(null);
  const monthly = bills.reduce((sum, b) => {
    const a = b.amount_cents ?? b.planned_cents ?? 0;
    const per = {
      once: 0,
      weekly: 52 / 12,
      biweekly: 26 / 12,
      monthly: 1,
      quarterly: 1 / 3,
      yearly: 1 / 12,
    }[b.repeat];
    return sum + Math.round(a * per);
  }, 0);
  const regular = bills.filter((b) => !b.debt_account_id);
  const cards = bills.filter((b) => b.debt_account_id);
  return (
    <div className="space-y-8">
      <div className="flex items-center justify-between">
        <p className="text-sm text-slate-400">
          About {usd(monthly)} a month in bills. Each one is on your calendar
          with a reminder 5 days before.
        </p>
        <Button kind="primary" onClick={() => setEditing("new")}>
          Add bill
        </Button>
      </div>
      <Section title="Bills">
        <ShortList
          items={regular}
          empty="No bills yet. Add rent, power, phone, insurance."
          render={(b) => (
            <BillRow
              key={b.id}
              b={b}
              onChange={onChange}
              onEdit={() => setEditing(b)}
            />
          )}
        />
      </Section>
      <Section title="Card and loan payments">
        <ShortList
          items={cards}
          empty="Add a card or loan and its payment shows up here."
          render={(b) => <BillRow key={b.id} b={b} onChange={onChange} />}
        />
      </Section>
      {editing && (
        <BillEditor
          bill={editing === "new" ? null : editing}
          onClose={() => setEditing(null)}
        />
      )}
    </div>
  );
}
