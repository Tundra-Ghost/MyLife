// Add or edit an account. Debts (cards, loans, mortgage) get APR, minimum,
// due day, and promo fields. Everything works by hand; bank links come later.
import { useState } from "react";
import {
  Button,
  Drawer,
  ErrorText,
  Field,
  field,
  useAction,
} from "../../core/ui";
import {
  moneyApi,
  type Account,
  type AccountInput,
  type BalanceChange,
  type Kind,
} from "./api";
import { KIND_LABEL, centsText, isDebt, parseApr, parseCents } from "./money";

export function AccountEditor({
  account,
  onClose,
  onChange,
}: {
  account: Account | null;
  onClose: () => void;
  onChange?: (c: BalanceChange) => void;
}) {
  const d = account?.debt;
  const [kind, setKind] = useState<Kind>(account?.kind ?? "checking");
  const [name, setName] = useState(account?.name ?? "");
  const [institution, setInstitution] = useState(account?.institution ?? "");
  const [last4, setLast4] = useState(account?.last4 ?? "");
  const [balance, setBalance] = useState(
    centsText(account?.balance_cents ?? null),
  );
  const [limit, setLimit] = useState(
    centsText(account?.credit_limit_cents ?? null),
  );
  const [apr, setApr] = useState(d ? centsText(d.apr_bp) : "");
  const [min, setMin] = useState(centsText(d?.min_payment_cents ?? null));
  const [due, setDue] = useState(String(d?.due_day ?? ""));
  const [promoApr, setPromoApr] = useState(
    d?.promo_apr_bp != null ? centsText(d.promo_apr_bp) : "",
  );
  const [promoEnds, setPromoEnds] = useState(d?.promo_ends_on ?? "");
  const [statement, setStatement] = useState(
    String(account?.statement_day ?? ""),
  );
  const [include, setInclude] = useState<boolean | null>(
    account ? account.include_in_debt_free : null,
  );
  const [order, setOrder] = useState(String(account?.payoff_order ?? ""));
  const [confirmArchive, setConfirmArchive] = useState(false);
  const { run, error, setError, busy } = useAction();
  const debt = isDebt(kind);

  async function save() {
    const bal = parseCents(balance || "0");
    if (bal == null)
      return setError("Enter the balance as a number, like 1250.00.");
    const input: AccountInput = {
      name,
      kind,
      institution: institution || null,
      last4: last4 || null,
      balance_cents: bal,
      credit_limit_cents:
        kind === "credit_card" && limit ? parseCents(limit) : null,
      include_in_debt_free: include,
      statement_day: statement ? Number(statement) : null,
      payoff_order: order ? Number(order) : null,
    };
    if (debt) {
      const a = parseApr(apr || "0");
      const m = parseCents(min || "0");
      if (a == null) return setError("Enter the APR like 24.99.");
      if (m == null) return setError("Enter the minimum payment as a number.");
      input.apr_bp = a;
      input.min_payment_cents = m;
      input.due_day = due ? Number(due) : null;
      input.promo_apr_bp = promoApr ? parseApr(promoApr) : null;
      input.promo_ends_on = promoEnds || null;
    }
    const r = await run(async () => {
      if (account) {
        const before = account.balance_cents;
        await moneyApi.updateAccount(account.id, input);
        return before !== bal
          ? { paid_off: debt && before > 0 && bal === 0, setback_weeks: null }
          : null;
      }
      await moneyApi.createAccount(input);
      return null;
    });
    if (r !== undefined) {
      if (r) onChange?.(r);
      onClose();
    }
  }

  const days = Array.from({ length: 31 }, (_, i) => i + 1);
  return (
    <Drawer onClose={onClose}>
      <h2 className="text-lg font-semibold">
        {account ? "Edit account" : "Add an account"}
      </h2>
      <div className="grid grid-cols-2 gap-3">
        <Field label="Type">
          <select
            className={field}
            value={kind}
            disabled={!!account}
            onChange={(e) => setKind(e.target.value as Kind)}
          >
            {Object.entries(KIND_LABEL).map(([k, v]) => (
              <option key={k} value={k}>
                {v}
              </option>
            ))}
          </select>
        </Field>
        <Field label="Name">
          <input
            className={field}
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder={debt ? "Chase Sapphire" : "Checking"}
            autoFocus
          />
        </Field>
        <Field label="Bank (optional)">
          <input
            className={field}
            value={institution}
            onChange={(e) => setInstitution(e.target.value)}
          />
        </Field>
        <Field label="Last 4 (optional)">
          <input
            className={field}
            value={last4}
            maxLength={4}
            onChange={(e) => setLast4(e.target.value.replace(/\D/g, ""))}
          />
        </Field>
        <Field label={debt ? "You owe" : "Balance"}>
          <input
            className={field}
            inputMode="decimal"
            value={balance}
            onChange={(e) => setBalance(e.target.value)}
            placeholder="0.00"
          />
        </Field>
        {kind === "credit_card" && (
          <Field label="Credit limit">
            <input
              className={field}
              inputMode="decimal"
              value={limit}
              onChange={(e) => setLimit(e.target.value)}
            />
          </Field>
        )}
        {debt && (
          <>
            <Field label="APR %">
              <input
                className={field}
                inputMode="decimal"
                value={apr}
                onChange={(e) => setApr(e.target.value)}
                placeholder="24.99"
              />
            </Field>
            <Field label="Minimum payment">
              <input
                className={field}
                inputMode="decimal"
                value={min}
                onChange={(e) => setMin(e.target.value)}
              />
            </Field>
            <Field label="Due day">
              <select
                className={field}
                value={due}
                onChange={(e) => setDue(e.target.value)}
              >
                <option value="">Pick a day</option>
                {days.map((n) => (
                  <option key={n} value={n}>
                    {n}
                  </option>
                ))}
              </select>
            </Field>
            <Field label="Payoff order (custom plan)">
              <input
                className={field}
                inputMode="numeric"
                value={order}
                onChange={(e) => setOrder(e.target.value.replace(/\D/g, ""))}
                placeholder="1 = first"
              />
            </Field>
            <Field label="Promo APR % (optional)">
              <input
                className={field}
                inputMode="decimal"
                value={promoApr}
                onChange={(e) => setPromoApr(e.target.value)}
                placeholder="0"
              />
            </Field>
            <Field label="Promo ends">
              <input
                type="date"
                className={field}
                value={promoEnds}
                onChange={(e) => setPromoEnds(e.target.value)}
              />
            </Field>
          </>
        )}
        <Field label="Statement day (balance reminder)">
          <select
            className={field}
            value={statement}
            onChange={(e) => setStatement(e.target.value)}
          >
            <option value="">No reminder</option>
            {days.map((n) => (
              <option key={n} value={n}>
                {n}
              </option>
            ))}
          </select>
        </Field>
      </div>
      {debt && (
        <label className="flex items-center gap-2 text-sm">
          <input
            type="checkbox"
            checked={include ?? kind !== "mortgage"}
            onChange={(e) => setInclude(e.target.checked)}
          />
          Count this in my debt-free date
        </label>
      )}
      {debt && (
        <p className="text-xs text-slate-500">
          APR and minimum are on your statement. A card payment shows up on the
          calendar each month.
        </p>
      )}
      <ErrorText error={error} />
      <div className="flex flex-wrap gap-2">
        <Button kind="primary" onClick={save} disabled={busy}>
          Save
        </Button>
        <Button onClick={onClose}>Cancel</Button>
        {account &&
          (confirmArchive ? (
            <Button
              kind="action"
              onClick={() =>
                run(() => moneyApi.archiveAccount(account.id)).then(onClose)
              }
            >
              Yes, remove it
            </Button>
          ) : (
            <Button onClick={() => setConfirmArchive(true)}>
              Remove account
            </Button>
          ))}
      </div>
      {confirmArchive && (
        <p className="text-xs text-slate-500">
          Its history and transactions are kept. Its payment bill is removed.
        </p>
      )}
    </Drawer>
  );
}
