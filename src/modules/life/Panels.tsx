// Extra tools on an item page, by kind: fuel and recalls for a car,
// refills for a med, "talked today" for a person, and so on.
import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import {
  Button,
  ErrorText,
  Field,
  field,
  Tile,
  useAction,
} from "../../core/ui";
import { formatDay } from "../../core/time";
import { parseCents, usd } from "../money/money";
import { lifeApi, type LifeItem, type Recall, type RentRow } from "./api";
import { AccountPanel } from "../vault/VaultView";
import { daysText, num, parseMilli, parseNum, str, today } from "./life";

const small = field.replace("w-full", "w-28");

export function VehiclePanel({ item }: { item: LifeItem }) {
  const stats = useQuery({
    queryKey: ["vehicle", item.id],
    queryFn: () => lifeApi.vehicleStats(item.id),
  });
  const [on, setOn] = useState(today());
  const [odo, setOdo] = useState("");
  const [gal, setGal] = useState("");
  const [cost, setCost] = useState("");
  const [full, setFull] = useState(true);
  const [recalls, setRecalls] = useState<Recall[] | null>(null);
  const [msg, setMsg] = useState("");
  const { run, error, setError, busy } = useAction();
  const s = stats.data;

  async function addFuel() {
    const g = parseMilli(gal);
    if (!g) return setError("Gallons: use a number like 12.5");
    const c = cost.trim() ? parseCents(cost) : null;
    if (cost.trim() && c == null)
      return setError("Cost: use an amount like 45.10");
    const o = odo.trim() ? parseNum(odo) : null;
    const r = await run(() =>
      lifeApi.addFuel(item.id, {
        filled_on: on,
        odometer: o,
        gallons_milli: g,
        cost_cents: c,
        full_tank: full,
      }),
    );
    if (r) {
      setOdo("");
      setGal("");
      setCost("");
    }
  }

  async function decode() {
    const d = await run(() => lifeApi.vinDecode(str(item.data, "vin")));
    if (!d) return;
    // Fill in only what's empty, so nothing you typed is replaced.
    const fills: [string, string | null][] = [
      ["year", d.year],
      ["make", d.make],
      ["model", d.model],
    ];
    for (const [k, v] of fills) {
      if (v && !item.data[k])
        await run(() =>
          lifeApi.setField(item.id, k, k === "year" ? Number(v) : v),
        );
    }
    setMsg(
      `NHTSA says: ${[d.year, d.make, d.model, d.trim, d.engine, d.drive, d.fuel].filter(Boolean).join(", ")}`,
    );
  }

  async function lookupRecalls() {
    const r = await run(() =>
      lifeApi.recalls(
        str(item.data, "make"),
        str(item.data, "model"),
        str(item.data, "year"),
      ),
    );
    if (r) setRecalls(r);
  }

  return (
    <div className="space-y-3">
      <div className="grid grid-cols-4 gap-2">
        <Tile label="Avg MPG" value={s?.avg_mpg ?? "-"} />
        <Tile
          label="Fuel, 12 mo"
          value={s ? usd(s.fuel_cents_year).replace(/\.\d\d$/, "") : "-"}
        />
        <Tile
          label="Service total"
          value={s ? usd(s.service_cents_total).replace(/\.\d\d$/, "") : "-"}
        />
        <Tile label="Miles a day" value={s?.miles_per_day ?? "-"} />
      </div>
      <div className="flex flex-wrap items-end gap-2">
        <Field label="Filled on">
          <input
            type="date"
            className={field.replace("w-full", "w-40")}
            value={on}
            max={today()}
            onChange={(e) => setOn(e.target.value)}
          />
        </Field>
        <Field label="Odometer">
          <input
            className={small}
            inputMode="numeric"
            value={odo}
            onChange={(e) => setOdo(e.target.value)}
          />
        </Field>
        <Field label="Gallons">
          <input
            className={small}
            inputMode="decimal"
            value={gal}
            onChange={(e) => setGal(e.target.value)}
          />
        </Field>
        <Field label="Cost">
          <input
            className={small}
            inputMode="decimal"
            value={cost}
            onChange={(e) => setCost(e.target.value)}
          />
        </Field>
        <label className="flex items-center gap-1 pb-2 text-xs text-slate-400">
          <input
            type="checkbox"
            checked={full}
            onChange={(e) => setFull(e.target.checked)}
          />{" "}
          Full tank
        </label>
        <Button onClick={addFuel} disabled={busy}>
          Add fill-up
        </Button>
      </div>
      {s && s.fills.length > 0 && (
        <div className="space-y-1 text-sm">
          {s.fills.slice(0, 5).map((f) => (
            <div
              key={f.id}
              className="flex justify-between gap-2 text-slate-300"
            >
              <span>
                {formatDay(f.filled_on)} ·{" "}
                {(f.gallons_milli / 1000).toFixed(3).replace(/\.?0+$/, "")} gal
                {f.odometer != null && ` · ${num(f.odometer)} mi`}
                {f.mpg != null && (
                  <span className="text-brand"> · {f.mpg} mpg</span>
                )}
              </span>
              <span className="flex gap-3">
                {f.cost_cents != null && usd(f.cost_cents)}
                <button
                  className="text-xs text-slate-500 hover:text-slate-300"
                  onClick={() => run(() => lifeApi.deleteFuel(f.id))}
                >
                  Remove
                </button>
              </span>
            </div>
          ))}
        </div>
      )}
      <div className="flex flex-wrap gap-2">
        {str(item.data, "vin") && (
          <Button
            onClick={decode}
            disabled={busy}
            title="Asks the free NHTSA service. Only the VIN is sent."
          >
            Look up VIN
          </Button>
        )}
        <Button
          onClick={lookupRecalls}
          disabled={busy}
          title="Asks the free NHTSA service. Only year, make, and model are sent."
        >
          Check recalls
        </Button>
      </div>
      <ErrorText error={error} />
      {msg && <p className="text-sm text-slate-400">{msg}</p>}
      {recalls && (
        <div className="space-y-2">
          {recalls.length === 0 && (
            <p className="text-sm text-slate-400">
              No recalls found for this year, make, and model.
            </p>
          )}
          {recalls.map((r) => (
            <details
              key={r.campaign}
              className="rounded-lg bg-slate-900 p-3 text-sm"
            >
              <summary className="cursor-pointer">
                {r.component}{" "}
                <span className="text-slate-500">({r.campaign})</span>
              </summary>
              <p className="mt-2 text-slate-300">{r.summary}</p>
              <p className="mt-2 text-slate-400">Fix: {r.remedy}</p>
            </details>
          ))}
        </div>
      )}
    </div>
  );
}

export function MedPanel({ item }: { item: LifeItem }) {
  const meds = useQuery({ queryKey: ["meds"], queryFn: lifeApi.meds });
  const m = meds.data?.find((x) => x.id === item.id);
  const [added, setAdded] = useState("");
  const { run, error, setError } = useAction();
  return (
    <div className="space-y-2">
      <div className="grid grid-cols-2 gap-2">
        <Tile
          label="Pills left"
          value={m?.pills_now != null ? Math.floor(m.pills_now) : "-"}
          sub="Counts down each day"
        />
        <Tile
          label="Days left"
          value={m?.days_left != null ? Math.floor(m.days_left) : "-"}
          sub={m?.refill_soon ? "Refill soon" : undefined}
        />
      </div>
      <div className="flex items-end gap-2">
        <Field label="Got a refill (pills)">
          <input
            className={small}
            inputMode="numeric"
            value={added}
            onChange={(e) => setAdded(e.target.value)}
          />
        </Field>
        <Button
          onClick={async () => {
            const n = parseNum(added);
            if (!n || n <= 0) return setError("How many pills?");
            if (await run(() => lifeApi.refilled(item.id, n))) setAdded("");
          }}
        >
          Add refill
        </Button>
      </div>
      <ErrorText error={error} />
    </div>
  );
}

export function PersonPanel({ item }: { item: LifeItem }) {
  const { run, error } = useAction();
  const last = str(item.data, "last_contact_on");
  const days = last
    ? Math.round((Date.parse(today()) - Date.parse(last)) / 86400000)
    : null;
  return (
    <div className="flex items-center gap-3">
      <Button kind="primary" onClick={() => run(() => lifeApi.talked(item.id))}>
        Talked today
      </Button>
      <span className="text-sm text-slate-400">
        {days == null
          ? "No last talk saved."
          : `Last talked ${daysText(-days)}.`}
      </span>
      <ErrorText error={error} />
    </div>
  );
}

export function PantryPanel({ item }: { item: LifeItem }) {
  const { run, error } = useAction();
  const qty = Number(item.data.qty ?? 0);
  return (
    <div className="flex items-center gap-3">
      <Button onClick={() => run(() => lifeApi.pantryAdjust(item.id, -1))}>
        Used one
      </Button>
      <span className="text-lg font-semibold">
        {qty} {str(item.data, "unit")}
      </span>
      <Button onClick={() => run(() => lifeApi.pantryAdjust(item.id, 1))}>
        Bought one
      </Button>
      {item.data.low_at != null && (
        <span className="text-xs text-slate-500">
          Goes on the list at {String(item.data.low_at)}
        </span>
      )}
      <ErrorText error={error} />
    </div>
  );
}

export function RecipePanel({ item }: { item: LifeItem }) {
  const { run, error } = useAction();
  const [msg, setMsg] = useState("");
  return (
    <div className="flex items-center gap-3">
      <Button
        onClick={async () => {
          const n = await run(() => lifeApi.recipeToList(item.id));
          if (n != null)
            setMsg(
              n === 0
                ? "Everything is already on the list."
                : `Added ${n} to the shopping list.`,
            );
        }}
      >
        Add ingredients to shopping list
      </Button>
      {msg && <span className="text-sm text-slate-400">{msg}</span>}
      <ErrorText error={error} />
    </div>
  );
}

export function SkillPanel({ item }: { item: LifeItem }) {
  const study = useQuery({ queryKey: ["study"], queryFn: lifeApi.study });
  const s = study.data?.find((x) => x.id === item.id);
  const [mins, setMins] = useState("20");
  const { run, error, setError } = useAction();
  return (
    <div className="space-y-2">
      <div className="grid grid-cols-3 gap-2">
        <Tile
          label="This week"
          value={`${s?.minutes_week ?? 0} min`}
          sub={s?.goal_minutes_week ? `Goal ${s.goal_minutes_week}` : undefined}
        />
        <Tile label="Streak" value={`${s?.streak ?? 0} days`} />
        <Tile
          label="All time"
          value={`${Math.round((s?.minutes_total ?? 0) / 60)} h`}
        />
      </div>
      <div className="flex items-end gap-2">
        <Field label="Minutes today">
          <input
            className={small}
            inputMode="numeric"
            value={mins}
            onChange={(e) => setMins(e.target.value)}
          />
        </Field>
        <Button
          onClick={() => {
            const n = parseNum(mins);
            if (!n || n < 1) return setError("How many minutes?");
            run(() => lifeApi.logStudy(item.id, Math.round(n), today()));
          }}
        >
          Log study
        </Button>
      </div>
      <ErrorText error={error} />
    </div>
  );
}

export function RentRows({
  rows,
  showTenant = true,
}: {
  rows: RentRow[];
  showTenant?: boolean;
}) {
  const { run, error } = useAction();
  const [notice, setNotice] = useState<string | null>(null);
  if (rows.length === 0)
    return (
      <p className="text-sm text-slate-500">
        No rent rows yet. Set rent and the due day on the tenant.
      </p>
    );
  return (
    <div className="space-y-1">
      {rows.map((r) => (
        <div
          key={r.id}
          className="flex items-center justify-between gap-2 rounded-lg bg-slate-900 px-3 py-2 text-sm"
        >
          <span>
            {showTenant && <span className="font-medium">{r.tenant} · </span>}
            Due {formatDay(r.due_on)} · {usd(r.amount_cents)}
            {r.paid_on ? (
              <span className="text-brand"> · Paid {formatDay(r.paid_on)}</span>
            ) : r.days_late > 0 ? (
              <span className="text-accent"> · {r.days_late} days late</span>
            ) : null}
          </span>
          <span className="flex gap-2">
            {r.paid_on ? (
              <Button
                onClick={() => run(() => lifeApi.rentPaid(r.id, null, null))}
              >
                Undo
              </Button>
            ) : (
              <>
                <Button
                  kind={r.days_late > 0 ? "action" : "plain"}
                  onClick={() =>
                    run(() => lifeApi.rentPaid(r.id, today(), r.amount_cents))
                  }
                >
                  Paid
                </Button>
                {r.days_late >= 3 && (
                  <Button
                    onClick={async () =>
                      setNotice(await lifeApi.rentNotice(r.id))
                    }
                  >
                    Late notice
                  </Button>
                )}
              </>
            )}
          </span>
        </div>
      ))}
      <ErrorText error={error} />
      {notice && (
        <div className="space-y-2 rounded-xl bg-slate-900 p-3">
          <p className="text-xs text-slate-400">
            A draft for you to edit and send yourself. MyLife never sends it.
          </p>
          <textarea className={field} rows={7} defaultValue={notice} />
          <div className="flex gap-2">
            <Button onClick={() => navigator.clipboard.writeText(notice)}>
              Copy
            </Button>
            <Button onClick={() => setNotice(null)}>Close</Button>
          </div>
        </div>
      )}
    </div>
  );
}

export function TenantPanel({ item }: { item: LifeItem }) {
  const rows = useQuery({
    queryKey: ["rent", item.id],
    queryFn: () => lifeApi.rentLedger(item.id),
  });
  return <RentRows rows={(rows.data ?? []).slice(0, 6)} showTenant={false} />;
}

/** Which extra panel an item gets. */
export function panelFor(item: LifeItem) {
  switch (`${item.module}/${item.type}`) {
    case "vehicles/vehicle":
      return <VehiclePanel item={item} />;
    case "health/med":
      return <MedPanel item={item} />;
    case "people/person":
      return <PersonPanel item={item} />;
    case "meals/pantry":
      return <PantryPanel item={item} />;
    case "meals/recipe":
      return <RecipePanel item={item} />;
    case "career/skill":
      return <SkillPanel item={item} />;
    case "accounts/account":
      return <AccountPanel accountId={item.id} />;
    case "rentals/tenant":
      return <TenantPanel item={item} />;
    default:
      return null;
  }
}
