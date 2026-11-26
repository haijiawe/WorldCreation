"""Validate the current 144-cell design matrix."""
from __future__ import annotations

import csv
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MATRIX = ROOT / "设计矩阵.csv"


def main() -> int:
    rows = list(csv.DictReader(MATRIX.open(encoding="utf-8")))
    assert len(rows) == 144, f"expected 144 rows, got {len(rows)}"
    assert len({r["scale_id"] for r in rows}) == 8
    assert len({r["system_id"] for r in rows}) == 18
    counts = Counter(r["status_code"] for r in rows)
    assert counts == {"D": 60, "P": 40, "N/A": 44}, counts
    print("design matrix OK: 144 rows, 60 D / 40 P / 44 N/A")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
