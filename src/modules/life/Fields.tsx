// Forms for life items. The catalog says which fields each kind has.
import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Button, Drawer, ErrorText, Field, field, useAction } from "../../core/ui";
import { formatDay } from "../../core/time";
import { centsText, parseCents, usd } from "../money/money";
import { lifeApi, type Catalog, type Data, type FieldDef, type LifeItem, type TypeDef } from "./api";
import { dateTimeText, parseNum } from "./life";

/** The catalog never changes while the app runs. */
export function useCatalog(): Catalog | undefined {
  return useQuery({ queryKey: ["life-catalog"], queryFn: lifeApi.catalog, staleTime: Infinity }).data;
}

type FormValue = string | boolean;

function toForm(f: FieldDef, v: unknown): FormValue {
  if (f.kind === "bool") return v === true;
  if (v == null) return "";
  if (f.kind === "money") return centsText(Number(v));
  return String(v);
}

/** Turns form text back into the value the backend wants. Throws plain text. */
function fromForm(f: FieldDef, v: FormValue): unknown {
  if (f.kind === "bool") return v === true;
  const s = String(v).trim();
  if (s === "") return null;
  if (f.kind === "money") {
    const c = parseCents(s);
    if (c == null || c < 0) throw `${f.label}: use an amount like 12.50`;
    return c;
  }
  if (f.kind === "number") {
    const n = parseNum(s);
    if (n == null || n < 0) throw `${f.label}: use a number`;
    return n;
  }
  return s;
}

/** Plain-language note under a field that reminds. */
function remindHint(f: FieldDef): string | null {
  if (f.remind_days != null) {
    const d = f.remind_days;
    const when = d >= 60 && d % 30 === 0 ? `${d / 30} months` : `${d} day${d === 1 ? "" : "s"}`;
    return `${f.yearly ? "Every year. " : ""}Reminds ${when} before.`;
  }
  if (f.remind_hours != null) return `Reminds ${f.remind_hours} hours before.`;
  if (f.yearly) return "Every year.";
  return null;
}

export function FieldInput({ f, value, onChange }: { f: FieldDef; value: FormValue; onChange: (v: FormValue) => void }) {
  const hint = remindHint(f);
  if (f.kind === "bool") {
    return (
      <label className="col-span-2 flex items-center gap-2 text-sm text-slate-300">
        <input type="checkbox" checked={value === true} onChange={(e) => onChange(e.target.checked)} />
        {f.label}
      </label>
    );
  }
  const common = { value: String(value), onChange: (e: { target: { value: string } }) => onChange(e.target.value), className: field, placeholder: f.placeholder ?? undefined };
  let input;
  switch (f.kind) {
    case "longtext":
      input = <textarea rows={3} {...common} />;
      break;
    case "date":
      input = <input type="date" {...common} />;
      break;
    case "datetime":
      input = <input type="datetime-local" {...common} />;
      break;
    case "select":
      input = (
        <select {...common}>
          <option value="">Pick one</option>
          {f.options.map((o) => (
            <option key={o}>{o}</option>
          ))}
        </select>
      );
      break;
    case "money":
      input = <input inputMode="decimal" {...common} placeholder={f.placeholder ?? "0.00"} />;
      break;
    case "number":
      input = <input inputMode="decimal" {...common} />;
      break;
    case "phone":
      input = <input type="tel" {...common} />;
      break;
    case "email":
      input = <input type="email" {...common} />;
      break;
    default:
      input = <input {...common} />;
  }
  return (
    <Field label={f.label} className={f.kind === "longtext" ? "col-span-2" : ""}>
      {input}
      {hint && <span className="block text-[11px] text-slate-500">{hint}</span>}
    </Field>
  );
}

/** A field value as text, for the detail page. */
export function fieldText(f: FieldDef, v: unknown): string {
  if (v == null || v === "") return "";
  switch (f.kind) {
    case "money":
      return usd(Number(v));
    case "date":
      return formatDay(String(v)) + `, ${String(v).slice(0, 4)}`;
    case "datetime":
      return dateTimeText(String(v));
    case "number":
      // No commas: years and counts read better plain.
      return String(v);
    case "bool":
      return v === true ? "Yes" : "No";
    default:
      return String(v);
  }
}

export function ItemEditor({
  module,
  type,
  item,
  onClose,
  onSaved,
}: {
  module: string;
  type: TypeDef;
  item?: LifeItem;
  onClose: () => void;
  onSaved?: (item: LifeItem) => void;
}) {
  const [title, setTitle] = useState(item?.title ?? "");
  const [form, setForm] = useState<Record<string, FormValue>>(() =>
    Object.fromEntries(type.fields.map((f) => [f.key, toForm(f, item?.data[f.key])])),
  );
  const { run, error, setError, busy } = useAction();
  const editable = type.fields.filter((f) => !f.derived);

  async function save() {
    const data: Data = {};
    try {
      for (const f of editable) data[f.key] = fromForm(f, form[f.key]);
    } catch (e) {
      setError(String(e));
      return;
    }
    const saved = await run(() => lifeApi.save(item?.id ?? null, { module, type: type.id, title, data }));
    if (saved) {
      onSaved?.(saved);
      onClose();
    }
  }

  return (
    <Drawer onClose={onClose} wide>
      <h2 className="text-lg font-semibold">{item ? `Edit ${item.title}` : `New ${type.name.toLowerCase()}`}</h2>
      {type.hint && !item && <p className="text-sm text-slate-400">{type.hint}</p>}
      <form
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault();
          save();
        }}
      >
        <Field label="Name">
          <input autoFocus className={field} value={title} onChange={(e) => setTitle(e.target.value)} />
        </Field>
        <div className="grid grid-cols-2 gap-3">
          {editable.map((f) => (
            <FieldInput key={f.key} f={f} value={form[f.key]} onChange={(v) => setForm((s) => ({ ...s, [f.key]: v }))} />
          ))}
        </div>
        <ErrorText error={error} />
        <div className="flex gap-2">
          <Button kind="primary" type="submit" disabled={busy}>
            Save
          </Button>
          <Button onClick={onClose}>Cancel</Button>
        </div>
      </form>
    </Drawer>
  );
}
