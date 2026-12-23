import { describe, expect, it } from "vitest";
import { addDays, clock12, dateTimeText, daysText, mondayOf, parseMilli } from "./life";

describe("life helpers", () => {
  it("adds days across months", () => {
    expect(addDays("2027-02-27", 3)).toBe("2027-03-02");
    expect(addDays("2027-01-01", -1)).toBe("2026-12-31");
  });
  it("finds Monday", () => {
    expect(mondayOf("2027-03-10")).toBe("2027-03-08");
    expect(mondayOf("2027-03-14")).toBe("2027-03-08");
    expect(mondayOf("2027-03-08")).toBe("2027-03-08");
  });
  it("says days plainly", () => {
    expect(daysText(0)).toBe("today");
    expect(daysText(5)).toBe("in 5 days");
    expect(daysText(-3)).toBe("3 days ago");
    expect(daysText(270)).toBe("in 9 months");
  });
  it("parses gallons exactly", () => {
    expect(parseMilli("12.345")).toBe(12345);
    expect(parseMilli("9.5")).toBe(9500);
    expect(parseMilli("abc")).toBeNull();
  });
  it("formats times", () => {
    expect(clock12("20:05")).toBe("8:05 PM");
    expect(clock12("00:30")).toBe("12:30 AM");
    expect(dateTimeText("2027-03-11T18:30")).toBe("Thu, Mar 11, 6:30 PM");
  });
});
