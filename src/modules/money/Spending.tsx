// Spending: transactions, tags, the 10-minute money check, CSV import,
// budgets, and tag rules.
import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { open } from "@tauri-apps/plugin-dialog";
import {
  Button,
  Drawer,
  ErrorText,
  Field,
  Modal,
  Section,
  field,
  useAction,
} from "../../core/ui";
import { formatDay } from "../../core/time";
import {
  moneyApi,
  type Account,
  type Mapping,
  type Preview,
  type Txn,
} from "./api";
import { parseCents, usd } from "./money";

function thisMonth() {
  const d = new Date();
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}`;
}

function shiftMonth(m: string, by: number) {
  const [y, mo] = m.split("-").map(Number);
  const d = new Date(y, mo - 1 + by, 1);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}`;
}

function TxnRow({
  t,
  selected,
  onSelect,
}: {
  t: Txn;
  selected: boolean;
  onSelect: (on: boolean) => void;
}) {
  const [cat, setCat] = useState(t.category ?? "");
  const [remember, setRemember] = useState(false);
  const { run } = useAction();
  const save = (category: string, rental?: boolean) =>
    run(() =>
      moneyApi.tag([t.id], {
        category: category || null,
        is_rental: rental ?? null,
        remember,
      }),
    );
  return (
    <div className="flex items-center gap-3 rounded-lg bg-slate-900 px-3 py-2">
      <input
        type="checkbox"
        checked={selected}
        onChange={(e) => onSelect(e.target.checked)}
      />
      <div className="min-w-0 flex-1">
        <div className="truncate text-sm">
          {t.merchant || "(no description)"}
        </div>
        <div className="text-xs text-slate-500">
          {formatDay(t.posted_on)} · {t.account_name}
          {t.is_rental && " · rental"}
          {t.note && ` · ${t.note}`}
        </div>
      </div>
      <input
        className={field.replace("w-full", "w-40")}
        list="money-cats"
        placeholder="Tag"
        value={cat}
        onChange={(e) => setCat(e.target.value)}
        onBlur={() => cat !== (t.category ?? "") && save(cat)}
        onKeyDown={(e) =>
          e.key === "Enter" && (e.target as HTMLInputElement).blur()
        }
      />
      <label
        className="flex items-center gap-1 text-xs text-slate-400"
        title="Tag this merchant the same way from now on"
      >
        <input
          type="checkbox"
          checked={remember}
          onChange={(e) => setRemember(e.target.checked)}
        />
        Always
      </label>
      <button
        className={`text-xs ${t.is_rental ? "text-brand" : "text-slate-500"}`}
        onClick={() => save(cat, !t.is_rental)}
        title="Rental money is kept separate for taxes"
      >
        Rental
      </button>
      <div
        className={`w-24 text-right font-semibold ${t.amount_cents > 0 ? "text-brand" : ""}`}
      >
        {usd(t.amount_cents)}
      </div>
    </div>
  );
}

function AddTxn({
  accounts,
  onClose,
}: {
  accounts: Account[];
  onClose: () => void;
}) {
  const [accountId, setAccountId] = useState(accounts[0]?.id ?? "");
  const [date, setDate] = useState(new Date().toLocaleDateString("en-CA"));
  const [amount, setAmount] = useState("");
  const [isIn, setIsIn] = useState(false);
  const [merchant, setMerchant] = useState("");
  const [category, setCategory] = useState("");
  const { run, error, setError } = useAction();
  return (
    <Modal title="Add a transaction" onClose={onClose}>
      <div className="grid grid-cols-2 gap-3">
        <Field label="Account">
          <select
            className={field}
            value={accountId}
            onChange={(e) => setAccountId(e.target.value)}
          >
            {accounts.map((a) => (
              <option key={a.id} value={a.id}>
                {a.name}
              </option>
            ))}
          </select>
        </Field>
        <Field label="Date">
          <input
            type="date"
            className={field}
            value={date}
            onChange={(e) => setDate(e.target.value)}
          />
        </Field>
        <Field label="Amount">
          <input
            className={field}
            inputMode="decimal"
            value={amount}
            onChange={(e) => setAmount(e.target.value)}
            autoFocus
          />
        </Field>
        <Field label="Money">
          <select
            className={field}
            value={isIn ? "in" : "out"}
            onChange={(e) => setIsIn(e.target.value === "in")}
          >
            <option value="out">Out (spent)</option>
            <option value="in">In (paid or refund)</option>
          </select>
        </Field>
        <Field label="Where">
          <input
            className={field}
            value={merchant}
            onChange={(e) => setMerchant(e.target.value)}
          />
        </Field>
        <Field label="Tag">
          <input
            className={field}
            list="money-cats"
            value={category}
            onChange={(e) => setCategory(e.target.value)}
          />
        </Field>
      </div>
      <ErrorText error={error} />
      <div className="flex gap-2">
        <Button
          kind="primary"
          onClick={async () => {
            const c = parseCents(amount);
            if (c == null || c <= 0)
              return setError("Enter the amount as a positive number.");
            const r = await run(() =>
              moneyApi.addTxn({
                account_id: accountId,
                posted_on: date,
                amount_cents: isIn ? c : -c,
                merchant: merchant || null,
                category: category || null,
                is_rental: false,
                note: null,
              }),
            );
            if (r) onClose();
          }}
        >
          Add
        </Button>
        <Button onClick={onClose}>Cancel</Button>
      </div>
    </Modal>
  );
}

const COL_FIELDS: [keyof Mapping, string][] = [
  ["date_col", "Date"],
  ["desc_col", "Description"],
  ["amount_col", "Amount"],
  ["debit_col", "Money out"],
  ["credit_col", "Money in"],
  ["category_col", "Bank's category"],
];

function ImportCsv({
  accounts,
  onClose,
}: {
  accounts: Account[];
  onClose: () => void;
}) {
  const [path, setPath] = useState("");
  const [preview, setPreview] = useState<Preview | null>(null);
  const [mapping, setMapping] = useState<Mapping | null>(null);
  const [accountId, setAccountId] = useState(accounts[0]?.id ?? "");
  const [result, setResult] = useState("");
  const { run, error } = useAction();
  async function pick() {
    const p = await open({
      multiple: false,
      filters: [{ name: "CSV", extensions: ["csv", "txt"] }],
    });
    if (typeof p !== "string") return;
    setPath(p);
    const r = await run(() => moneyApi.csvPreview(p, null));
    if (r) {
      setPreview(r);
      setMapping(r.mapping);
    }
  }
  async function remap(m: Mapping) {
    setMapping(m);
    const r = await run(() => moneyApi.csvPreview(path, m));
    if (r) setPreview(r);
  }
  const cols = preview ? Math.max(...preview.rows.map((r) => r.length)) : 0;
  return (
    <Drawer onClose={onClose} wide>
      <h2 className="text-lg font-semibold">Import a bank CSV</h2>
      <p className="text-sm text-slate-400">
        Download a CSV from your bank's website, then pick it here. Importing
        the same file twice adds nothing new.
      </p>
      <div className="flex flex-wrap items-end gap-3">
        <Field label="Into account">
          <select
            className={field}
            value={accountId}
            onChange={(e) => setAccountId(e.target.value)}
          >
            {accounts.map((a) => (
              <option key={a.id} value={a.id}>
                {a.name}
              </option>
            ))}
          </select>
        </Field>
        <Button onClick={pick}>
          {path ? "Pick another file" : "Pick a file"}
        </Button>
      </div>
      {preview && mapping && (
        <>
          <div className="overflow-x-auto rounded-lg bg-slate-900 p-2 text-xs">
            <table>
              <tbody>
                {preview.rows.map((r, i) => (
                  <tr
                    key={i}
                    className={
                      i === 0 && mapping.has_header ? "text-slate-500" : ""
                    }
                  >
                    {Array.from({ length: cols }, (_, c) => (
                      <td key={c} className="max-w-48 truncate px-2 py-1">
                        {r[c] ?? ""}
                      </td>
                    ))}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <div className="grid grid-cols-3 gap-3">
            {COL_FIELDS.map(([k, label]) => (
              <Field key={k} label={label}>
                <select
                  className={field}
                  value={(mapping[k] as number | null) ?? ""}
                  onChange={(e) =>
                    remap({
                      ...mapping,
                      [k]:
                        e.target.value === "" ? null : Number(e.target.value),
                    })
                  }
                >
                  <option value="">None</option>
                  {Array.from({ length: cols }, (_, c) => (
                    <option key={c} value={c}>
                      Column {c + 1}
                      {mapping.has_header && preview.rows[0]?.[c]
                        ? `: ${preview.rows[0][c]}`
                        : ""}
                    </option>
                  ))}
                </select>
              </Field>
            ))}
            <label className="flex items-center gap-2 text-sm">
              <input
                type="checkbox"
                checked={mapping.has_header}
                onChange={(e) =>
                  remap({ ...mapping, has_header: e.target.checked })
                }
              />
              First row is headings
            </label>
            <label className="flex items-center gap-2 text-sm">
              <input
                type="checkbox"
                checked={mapping.flip}
                onChange={(e) => remap({ ...mapping, flip: e.target.checked })}
              />
              Flip signs (purchases show as positive)
            </label>
          </div>
          <Section title="Check the first rows">
            <div className="space-y-1 text-sm">
              {preview.parsed.map((p, i) => (
                <div key={i} className="flex justify-between gap-4">
                  <span className="text-slate-400">
                    {formatDay(p.posted_on)}
                  </span>
                  <span className="flex-1 truncate">{p.merchant}</span>
                  {p.category && (
                    <span className="text-xs text-slate-500">{p.category}</span>
                  )}
                  <span className={p.amount_cents > 0 ? "text-brand" : ""}>
                    {usd(p.amount_cents)}
                  </span>
                </div>
              ))}
              <p className="text-xs text-slate-500">
                Spending should be negative. {preview.total_rows} rows in the
                file
                {preview.bad_rows
                  ? `, ${preview.bad_rows} can't be read and will be skipped`
                  : ""}
                .
              </p>
            </div>
          </Section>
          <div className="flex gap-2">
            <Button
              kind="primary"
              onClick={async () => {
                const r = await run(() =>
                  moneyApi.csvImport(path, accountId, mapping),
                );
                if (r)
                  setResult(
                    `Added ${r.added}. Already had ${r.duplicates}. Tagged ${r.tagged}.${r.bad_rows ? ` Skipped ${r.bad_rows}.` : ""}`,
                  );
              }}
            >
              Import
            </Button>
            <Button onClick={onClose}>{result ? "Done" : "Cancel"}</Button>
          </div>
        </>
      )}
      {result && <p className="text-sm text-brand">{result}</p>}
      <ErrorText error={error} />
      {!preview && <Button onClick={onClose}>Cancel</Button>}
    </Drawer>
  );
}

function Budgets({ month }: { month: string }) {
  const b = useQuery({
    queryKey: ["budget", month],
    queryFn: () => moneyApi.budget(month),
  }).data;
  const [cat, setCat] = useState("");
  const [amt, setAmt] = useState("");
  const { run, error, setError } = useAction();
  if (!b) return null;
  return (
    <Section title="Budget">
      <div className="space-y-2">
        {b.lines.map((l) => {
          const pctUsed = l.monthly_cents
            ? Math.min(100, Math.round((l.spent_cents / l.monthly_cents) * 100))
            : 0;
          const over = l.spent_cents > l.monthly_cents;
          return (
            <div key={l.category} className="rounded-lg bg-slate-900 px-4 py-2">
              <div className="flex justify-between text-sm">
                <span>{l.category}</span>
                <span className={over ? "text-accent" : "text-slate-400"}>
                  {usd(l.spent_cents)} of {usd(l.monthly_cents)}
                  <button
                    className="ml-3 text-xs text-slate-500 hover:text-slate-300"
                    onClick={() =>
                      run(() => moneyApi.setBudget(l.category, null))
                    }
                  >
                    Remove
                  </button>
                </span>
              </div>
              <div className="mt-1 h-2 rounded bg-slate-800">
                <div
                  className={`h-2 rounded ${over ? "bg-accent" : "bg-brand"}`}
                  style={{ width: `${pctUsed}%` }}
                />
              </div>
            </div>
          );
        })}
        <p className="text-xs text-slate-500">
          Other spending: {usd(b.other_cents)}. Income: {usd(b.income_cents)}.
          {b.untagged_count ? ` ${b.untagged_count} untagged.` : ""}
        </p>
        <div className="flex items-end gap-2">
          <Field label="Category">
            <input
              className={field}
              list="money-cats"
              value={cat}
              onChange={(e) => setCat(e.target.value)}
            />
          </Field>
          <Field label="Per month">
            <input
              className={field.replace("w-full", "w-28")}
              inputMode="decimal"
              value={amt}
              onChange={(e) => setAmt(e.target.value)}
            />
          </Field>
          <Button
            onClick={async () => {
              const c = parseCents(amt);
              if (!cat || c == null || c < 0)
                return setError("Pick a category and an amount.");
              const r = await run(() => moneyApi.setBudget(cat, c));
              if (r !== undefined) {
                setCat("");
                setAmt("");
              }
            }}
          >
            Set
          </Button>
        </div>
        <ErrorText error={error} />
      </div>
    </Section>
  );
}

function Rules({ onClose }: { onClose: () => void }) {
  const rules =
    useQuery({ queryKey: ["tag-rules"], queryFn: moneyApi.rules }).data ?? [];
  const [pattern, setPattern] = useState("");
  const [cat, setCat] = useState("");
  const [rental, setRental] = useState(false);
  const { run, error } = useAction();
  return (
    <Drawer onClose={onClose}>
      <h2 className="text-lg font-semibold">Auto-tag rules</h2>
      <p className="text-sm text-slate-400">
        If the description has this text, tag it. New rules also tag what's
        already untagged.
      </p>
      {rules.map((r) => (
        <div
          key={r.id}
          className="flex items-center justify-between rounded-lg bg-slate-900 px-3 py-2 text-sm"
        >
          <span>
            "{r.pattern}" to {r.category ?? "no tag"}
            {r.is_rental && ", rental"}
          </span>
          <button
            className="text-xs text-slate-500 hover:text-slate-300"
            onClick={() => run(() => moneyApi.deleteRule(r.id))}
          >
            Remove
          </button>
        </div>
      ))}
      <div className="grid grid-cols-2 gap-2">
        <Field label="Text">
          <input
            className={field}
            value={pattern}
            onChange={(e) => setPattern(e.target.value)}
            placeholder="fred meyer"
          />
        </Field>
        <Field label="Tag">
          <input
            className={field}
            list="money-cats"
            value={cat}
            onChange={(e) => setCat(e.target.value)}
          />
        </Field>
      </div>
      <label className="flex items-center gap-2 text-sm">
        <input
          type="checkbox"
          checked={rental}
          onChange={(e) => setRental(e.target.checked)}
        />
        Rental
      </label>
      <ErrorText error={error} />
      <div className="flex gap-2">
        <Button
          kind="primary"
          onClick={() =>
            run(() => moneyApi.addRule(pattern, cat || null, rental)).then(
              (n) => n !== undefined && setPattern(""),
            )
          }
        >
          Add rule
        </Button>
        <Button onClick={onClose}>Done</Button>
      </div>
    </Drawer>
  );
}

export function SpendingTab({ accounts }: { accounts: Account[] }) {
  const [month, setMonth] = useState(thisMonth());
  const [accountId, setAccountId] = useState("");
  const [untagged, setUntagged] = useState(false);
  const [search, setSearch] = useState("");
  const [selected, setSelected] = useState<string[]>([]);
  const [bulkCat, setBulkCat] = useState("");
  const [modal, setModal] = useState<"" | "add" | "import" | "rules">("");
  const cats =
    useQuery({ queryKey: ["money-cats"], queryFn: moneyApi.categories }).data ??
    [];
  const filter = {
    month: untagged ? null : month,
    account_id: accountId || null,
    untagged,
    search: search || null,
    limit: 500,
  };
  const txns =
    useQuery({
      queryKey: ["txns", filter],
      queryFn: () => moneyApi.txns(filter),
    }).data ?? [];
  const { run } = useAction();
  const out = txns
    .filter((t) => t.amount_cents < 0)
    .reduce((s, t) => s - t.amount_cents, 0);
  const inn = txns
    .filter((t) => t.amount_cents > 0)
    .reduce((s, t) => s + t.amount_cents, 0);
  return (
    <div className="space-y-8">
      <datalist id="money-cats">
        {cats.map((c) => (
          <option key={c} value={c} />
        ))}
      </datalist>
      <div className="flex flex-wrap items-center gap-2">
        {!untagged && (
          <div className="flex items-center gap-1">
            <Button onClick={() => setMonth(shiftMonth(month, -1))}>‹</Button>
            <input
              type="month"
              className={field.replace("w-full", "w-40")}
              value={month}
              onChange={(e) => setMonth(e.target.value || thisMonth())}
            />
            <Button onClick={() => setMonth(shiftMonth(month, 1))}>›</Button>
          </div>
        )}
        <select
          className={field.replace("w-full", "w-44")}
          value={accountId}
          onChange={(e) => setAccountId(e.target.value)}
        >
          <option value="">All accounts</option>
          {accounts.map((a) => (
            <option key={a.id} value={a.id}>
              {a.name}
            </option>
          ))}
        </select>
        <input
          className={field.replace("w-full", "w-44")}
          placeholder="Search"
          value={search}
          onChange={(e) => setSearch(e.target.value)}
        />
        <Button
          kind={untagged ? "primary" : "plain"}
          onClick={() => setUntagged(!untagged)}
        >
          Money check: untagged
        </Button>
        <div className="flex-1" />
        <Button onClick={() => setModal("rules")}>Rules</Button>
        <Button onClick={() => setModal("add")} disabled={!accounts.length}>
          Add
        </Button>
        <Button
          kind="primary"
          onClick={() => setModal("import")}
          disabled={!accounts.length}
        >
          Import CSV
        </Button>
      </div>
      {!accounts.length && (
        <p className="text-sm text-slate-400">
          Add an account first (Overview, Add account).
        </p>
      )}
      {untagged && (
        <p className="text-sm text-slate-400">
          The 10-minute money check: tag each one, then you're done. Tick
          "Always" to never tag that merchant again.
        </p>
      )}

      {selected.length > 0 && (
        <div className="flex items-center gap-2 rounded-lg bg-slate-900 p-3 text-sm">
          {selected.length} selected. Tag all as
          <input
            className={field.replace("w-full", "w-40")}
            list="money-cats"
            value={bulkCat}
            onChange={(e) => setBulkCat(e.target.value)}
          />
          <Button
            kind="primary"
            onClick={() =>
              run(() =>
                moneyApi.tag(selected, { category: bulkCat || null }),
              ).then(() => setSelected([]))
            }
          >
            Tag
          </Button>
          <Button onClick={() => setSelected([])}>Clear</Button>
        </div>
      )}

      <Section
        title={untagged ? "Untagged" : "Transactions"}
        right={
          <span className="text-sm text-slate-400">
            Out {usd(out)} · In {usd(inn)}
          </span>
        }
      >
        <div className="space-y-1">
          {txns.length === 0 && (
            <p className="text-sm text-slate-500">
              {untagged ? "All tagged. Nice." : "No transactions this month."}
            </p>
          )}
          {txns.map((t) => (
            <TxnRow
              key={t.id + (t.category ?? "")}
              t={t}
              selected={selected.includes(t.id)}
              onSelect={(on) =>
                setSelected(
                  on ? [...selected, t.id] : selected.filter((x) => x !== t.id),
                )
              }
            />
          ))}
        </div>
      </Section>

      {!untagged && <Budgets month={month} />}
      {modal === "add" && (
        <AddTxn accounts={accounts} onClose={() => setModal("")} />
      )}
      {modal === "import" && (
        <ImportCsv accounts={accounts} onClose={() => setModal("")} />
      )}
      {modal === "rules" && <Rules onClose={() => setModal("")} />}
    </div>
  );
}
