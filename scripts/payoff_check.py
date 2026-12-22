"""Independent check of the debt payoff projection (spec: test against a spreadsheet).

Written separately from the Rust code, with Decimal math the way a spreadsheet
would do it: ROUND(balance * apr / 12, 2) each month. Writes one row per month
to docs/money/payoff-check.csv so the numbers can be opened in Excel.

Run: python3 scripts/payoff_check.py
"""
from decimal import Decimal, ROUND_HALF_UP
import csv, pathlib

DEBTS = [  # name, balance, APR %, minimum
    ("chase", "4500.00", "24.99", "135.00"),
    ("wells", "2100.00", "20.24", "63.00"),
    ("capone", "980.00", "28.99", "35.00"),
    ("star", "1600.00", "10.49", "48.00"),
    ("creditone", "520.00", "29.49", "30.00"),
]
BUDGET = Decimal("600.00")
CENT = Decimal("0.01")


def run(strategy):
    bal = {n: Decimal(b) for n, b, _, _ in DEBTS}
    apr = {n: Decimal(a) for n, _, a, _ in DEBTS}
    mins = {n: Decimal(m) for n, _, _, m in DEBTS}
    if strategy == "avalanche":
        order = sorted(bal, key=lambda n: (-apr[n], bal[n]))
    else:
        order = sorted(bal, key=lambda n: (bal[n], -apr[n]))
    rows, total_int = [], Decimal(0)
    for month in range(1, 601):
        interest = Decimal(0)
        for n in bal:
            if bal[n] > 0:
                i = (bal[n] * apr[n] / 100 / 12).quantize(CENT, ROUND_HALF_UP)
                bal[n] += i
                interest += i
        left = BUDGET
        for n in bal:
            if bal[n] > 0:
                p = min(mins[n], bal[n])
                bal[n] -= p
                left -= p
        for n in order:
            if bal[n] > 0 and left > 0:
                p = min(left, bal[n])
                bal[n] -= p
                left -= p
        total_int += interest
        rows.append([month, str(interest)] + [str(bal[n]) for n, *_ in DEBTS])
        if all(b == 0 for b in bal.values()):
            return month, total_int, rows
    return None, total_int, rows


out = pathlib.Path(__file__).resolve().parent.parent / "docs" / "money" / "payoff-check.csv"
with out.open("w", newline="") as f:
    w = csv.writer(f)
    for s in ("avalanche", "snowball"):
        months, total, rows = run(s)
        print(f"{s}: {months} months, interest {total}")
        w.writerow([f"{s}: debt free in month {months}, total interest {total}, budget {BUDGET}"])
        w.writerow(["month", "interest"] + [n for n, *_ in DEBTS])
        w.writerows(rows)
        w.writerow([])
