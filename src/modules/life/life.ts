// Small pure helpers for the life modules.
import { localDate } from "../../core/capture/parse";
import type { Data, FieldDef, LifeItem, Upkeep } from "./api";

export const today = () => localDate(new Date());

/** Adds days to a YYYY-MM-DD date. */
export function addDays(ymd: string, n: number): string {
  const [y, m, d] = ymd.split("-").map(Number);
  const t = new Date(Date.UTC(y, m - 1, d + n, 12));
  return t.toISOString().slice(0, 10);
}

/** The Monday on or before a date. */
export function mondayOf(ymd: string): string {
  const [y, m, d] = ymd.split("-").map(Number);
  const wd = new Date(Date.UTC(y, m - 1, d, 12)).getUTCDay();
  return addDays(ymd, -((wd + 6) % 7));
}

/** "today", "tomorrow", "in 5 days", "3 days ago". */
export function daysText(n: number): string {
  if (n === 0) return "today";
  if (n === 1) return "tomorrow";
  if (n === -1) return "yesterday";
  if (n > 0) return n >= 60 ? `in ${Math.round(n / 30)} months` : `in ${n} days`;
  return -n >= 60 ? `${Math.round(-n / 30)} months ago` : `${-n} days ago`;
}

/** "12,345". */
export function num(n: number): string {
  return Math.round(n).toLocaleString("en-US");
}

/** "12.5" gallons -> 12500 thousandths. Returns null if it isn't a number. */
export function parseMilli(text: string): number | null {
  const t = text.trim().replace(/,/g, "");
  if (!/^\d*(\.\d{0,3})?$/.test(t) || t === "" || t === ".") return null;
  const [w, f = ""] = t.split(".");
  return Number(w || "0") * 1000 + Number(f.padEnd(3, "0"));
}

/** Text to a number, or null. */
export function parseNum(text: string): number | null {
  const t = text.trim().replace(/,/g, "");
  if (t === "") return null;
  const n = Number(t);
  return Number.isFinite(n) ? n : null;
}

/** Color for a due status. Only "needs action" gets the accent. */
export function statusTone(status: string): string {
  if (status === "overdue" || status === "due") return "text-accent";
  if (status === "soon") return "text-amber-300";
  return "text-slate-500";
}

/** "Due today", "Due in 5 days", "Due at 65,000 mi (1,200 to go)". */
export function upkeepDue(u: Upkeep): string {
  const parts: string[] = [];
  if (u.days_left != null) {
    parts.push(u.days_left < 0 ? `Overdue ${daysText(u.days_left).replace(" ago", "")}` : `Due ${daysText(u.days_left)}`);
  }
  if (u.meter_due_at != null && u.meter_left != null) {
    parts.push(u.meter_left <= 0 ? `${num(-u.meter_left)} ${u.meter_unit} over` : `${num(u.meter_left)} ${u.meter_unit} to go`);
  }
  return parts.join(", ") || "No date yet";
}

/** One-line summary under an item's name, from its first few filled fields. */
export function subtitle(item: LifeItem, fields: FieldDef[]): string {
  const bits: string[] = [];
  for (const f of fields) {
    if (bits.length >= 2) break;
    if (["longtext", "date", "datetime", "bool", "money", "url"].includes(f.kind) || f.derived) continue;
    const v = item.data[f.key];
    if (v == null || v === "") continue;
    bits.push(String(v));
  }
  return bits.join(" · ");
}

/** A field value as the user should read it. */
export function str(data: Data, key: string): string {
  const v = data[key];
  return v == null ? "" : String(v);
}

/** "2027-03-11T18:30" -> "Thu, Mar 11, 6:30 PM". */
export function dateTimeText(v: string): string {
  const [d, t] = v.split("T");
  if (!t) return v;
  const [h, m] = t.split(":").map(Number);
  const hh = ((h + 11) % 12) + 1;
  const [y, mo, da] = d.split("-").map(Number);
  const day = new Intl.DateTimeFormat("en-US", { timeZone: "UTC", weekday: "short", month: "short", day: "numeric" }).format(new Date(Date.UTC(y, mo - 1, da, 12)));
  return `${day}, ${hh}:${String(m).padStart(2, "0")} ${h < 12 ? "AM" : "PM"}`;
}

/** "08:00" -> "8:00 AM". */
export function clock12(hhmm: string): string {
  const [h, m] = hhmm.split(":").map(Number);
  return `${((h + 11) % 12) + 1}:${String(m).padStart(2, "0")} ${h < 12 ? "AM" : "PM"}`;
}

export const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
