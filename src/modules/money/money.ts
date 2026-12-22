// Money text helpers. Parsing goes straight from text to cents, no floats,
// to match the Rust side (spec: money is integer cents).

/** "$1,234.56". Negative shows as "-$12.00". */
export function usd(cents: number): string {
  const neg = cents < 0;
  const c = Math.abs(Math.trunc(cents));
  const whole = Math.floor(c / 100).toLocaleString("en-US");
  return `${neg ? "-" : ""}$${whole}.${String(c % 100).padStart(2, "0")}`;
}

/** "$1,235" for big round numbers on charts and tiles. */
export function usd0(cents: number): string {
  const neg = cents < 0;
  return `${neg ? "-" : ""}$${Math.round(Math.abs(cents) / 100).toLocaleString("en-US")}`;
}

/** Text to cents: "1,234.5" -> 123450. Returns null if it isn't money. */
export function parseCents(text: string): number | null {
  let t = text.trim().replace(/[$,\s]/g, "");
  if (!t) return null;
  let neg = false;
  if (t.startsWith("-")) {
    neg = true;
    t = t.slice(1);
  }
  const m = /^(\d*)(?:\.(\d{0,2}))?$/.exec(t);
  if (!m || (m[1] === "" && (m[2] ?? "") === "")) return null;
  const whole = m[1] === "" ? 0 : Number(m[1]);
  const frac = Number((m[2] ?? "").padEnd(2, "0") || "0");
  const c = whole * 100 + frac;
  if (!Number.isSafeInteger(c)) return null;
  return neg ? -c : c;
}

/** Cents to the text a person would type: 123450 -> "1234.50". */
export function centsText(cents: number | null | undefined): string {
  if (cents == null) return "";
  const neg = cents < 0;
  const c = Math.abs(cents);
  return `${neg ? "-" : ""}${Math.floor(c / 100)}.${String(c % 100).padStart(2, "0")}`;
}

/** "24.99" -> 2499 basis points. */
export function parseApr(text: string): number | null {
  const c = parseCents(text);
  return c == null || c < 0 ? null : c;
}

/** 2499 -> "24.99%". */
export function pct(bp: number): string {
  return `${(bp / 100).toFixed(2).replace(/\.00$/, "")}%`;
}

/** "2027-03-01" -> "March 2027". */
export function monthYear(iso: string): string {
  const [y, m] = iso.split("-").map(Number);
  return new Date(y, m - 1, 1).toLocaleDateString("en-US", { month: "long", year: "numeric" });
}

export const KIND_LABEL: Record<string, string> = {
  checking: "Checking",
  savings: "Savings",
  credit_card: "Credit card",
  loan: "Loan",
  mortgage: "Mortgage",
};

export const isDebt = (kind: string) => kind === "credit_card" || kind === "loan" || kind === "mortgage";
