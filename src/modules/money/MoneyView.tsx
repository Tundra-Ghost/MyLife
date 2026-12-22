// Money: one screen with tabs. Overview first, since safe-to-spend is the number that matters day to day.
import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Button } from "../../core/ui";
import { moneyApi, type Account, type BalanceChange } from "./api";
import { AccountEditor } from "./AccountEditor";
import { BillsTab } from "./Bills";
import { Celebrate, OverviewTab } from "./Overview";
import { DebtFreeTab } from "./DebtFree";
import { SpendingTab } from "./Spending";
import { GoalsTab, RentalTab, SubscriptionsTab } from "./Extras";

const TABS = [
  ["overview", "Overview"],
  ["bills", "Bills"],
  ["spending", "Spending"],
  ["debt", "Debt-free"],
  ["subs", "Subscriptions"],
  ["goals", "Goals and wish list"],
  ["rental", "Rental"],
] as const;

export function MoneyView() {
  const o = useQuery({ queryKey: ["money"], queryFn: moneyApi.overview }).data;
  const [tab, setTab] = useState<string>("overview");
  const [editing, setEditing] = useState<Account | null | "new">(null);
  const [change, setChange] = useState<BalanceChange | null>(null);
  if (!o) return null;
  return (
    <div className="mx-auto max-w-4xl space-y-6">
      <div className="flex items-center justify-between">
        <h1 className="text-2xl font-semibold">Money</h1>
        <Button onClick={() => setEditing("new")}>Add account</Button>
      </div>
      <div className="flex flex-wrap gap-1 border-b border-slate-800">
        {TABS.map(([id, label]) => (
          <button
            key={id}
            onClick={() => setTab(id)}
            className={`-mb-px border-b-2 px-3 py-2 text-sm ${tab === id ? "border-brand text-slate-100" : "border-transparent text-slate-400 hover:text-slate-200"}`}
          >
            {label}
          </button>
        ))}
      </div>
      {change && tab !== "overview" && (
        <Celebrate change={change} onClose={() => setChange(null)} />
      )}
      {tab === "overview" && (
        <OverviewTab
          o={o}
          onEdit={(a) => setEditing(a ?? "new")}
          goTo={setTab}
        />
      )}
      {tab === "bills" && <BillsTab bills={o.bills} onChange={setChange} />}
      {tab === "spending" && <SpendingTab accounts={o.accounts} />}
      {tab === "debt" && <DebtFreeTab />}
      {tab === "subs" && <SubscriptionsTab />}
      {tab === "goals" && <GoalsTab />}
      {tab === "rental" && <RentalTab />}
      {editing && (
        <AccountEditor
          account={editing === "new" ? null : editing}
          onClose={() => setEditing(null)}
          onChange={setChange}
        />
      )}
    </div>
  );
}
