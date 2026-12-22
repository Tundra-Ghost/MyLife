import { describe, expect, it } from "vitest";
import { centsText, parseApr, parseCents, pct, usd } from "./money";

describe("money text", () => {
  it("parses to cents without floats", () => {
    expect(parseCents("$1,234.56")).toBe(123456);
    expect(parseCents("0.1")).toBe(10);
    expect(parseCents(".99")).toBe(99);
    expect(parseCents("-12")).toBe(-1200);
    expect(parseCents("1.234")).toBeNull();
    expect(parseCents("abc")).toBeNull();
    expect(parseCents("")).toBeNull();
    // 0.1 + 0.2 style float bugs can't happen.
    expect(parseCents("19.99")).toBe(1999);
  });
  it("formats", () => {
    expect(usd(123456)).toBe("$1,234.56");
    expect(usd(-5)).toBe("-$0.05");
    expect(centsText(123450)).toBe("1234.50");
    expect(parseApr("24.99")).toBe(2499);
    expect(pct(2499)).toBe("24.99%");
    expect(pct(2400)).toBe("24%");
  });
});
