"""用 Python 标准库 datetime 生成公历锚点，供 Rust 侧逐条比对。

生成物：crates/world-domain/tests/data/civil_anchors.json
参照：Python 3 的 datetime.date（Gregorian 前推历），纪元 1978-01-01。

用法（仓库根）：
    python jobs/r33-real-calendar/compare_with_python.py
"""

from __future__ import annotations

import datetime as dt
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "crates" / "world-domain" / "tests" / "data" / "civil_anchors.json"
EPOCH = dt.date(1978, 1, 1)


def row(day: dt.date) -> dict:
    iso = day.isoweekday()  # 1=周一 … 7=周日
    return {
        "date": day.isoformat(),
        "days": (day - EPOCH).days,
        "weekday": iso,
        "day_of_year": day.timetuple().tm_yday,
        "leap": day.year % 4 == 0 and (day.year % 100 != 0 or day.year % 400 == 0),
    }


def main() -> None:
    rows = []
    for year in range(1978, 2027):
        rows.append(row(dt.date(year, 1, 1)))
        rows.append(row(dt.date(year, 12, 31)))
        if year % 4 == 0 and (year % 100 != 0 or year % 400 == 0):
            rows.append(row(dt.date(year, 2, 29)))
    # 百年不闰的边界必须显式出现，哪怕 2100 不在 1978–2026 的模拟窗口里。
    rows.append(row(dt.date(2100, 2, 28)))
    rows.append(row(dt.date(2100, 3, 1)))
    payload = {
        "epoch": EPOCH.isoformat(),
        "reference": "Python 3 datetime.date (proleptic Gregorian)",
        "rows": rows,
    }
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(payload, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"wrote {OUT.relative_to(ROOT)}: {len(rows)} anchors, 1978-01-01 … 2026-12-31")


if __name__ == "__main__":
    main()
