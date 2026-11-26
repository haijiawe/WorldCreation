"""Validate that every non-NA design cell has a card."""
from __future__ import annotations

import csv
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MATRIX = ROOT / "设计矩阵.csv"
CARDS = ROOT / "设计卡片.csv"


def main() -> int:
    matrix = list(csv.DictReader(MATRIX.open(encoding="utf-8")))
    cards = list(csv.DictReader(CARDS.open(encoding="utf-8")))
    expected = {(r["scale_id"], r["system_id"]) for r in matrix if r["status_code"] in {"D", "P"}}
    actual = {(r["scale_id"], r["system_id"]) for r in cards}
    assert len(cards) == 100, len(cards)
    assert actual == expected, (len(actual), len(expected))
    counts = Counter(r["level"] for r in cards)
    assert counts == {"D1": 60, "D2": 40}, counts
    assert sum(1 for r in cards if r["level"] == "D2" and r["state_fields"]) == 40
    print("design cards OK: 100 cards, 60 D1 / 40 D2, covers every non-NA cell")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
