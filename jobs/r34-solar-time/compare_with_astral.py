"""用 Python `astral` 生成 15 个参照城市 × 16 个日期的日出/日落锚点。

生成物：crates/world-sim/tests/data/solar_anchors.json
参照：astral 3.x（NOAA 算法实现），固定 UTC 偏移（不用夏令时，避免锚点随 tzdata 版本漂移）。

不用 `astral.sun.sunrise`：它在“日出落在当地日期之外”（高纬 + 大时区偏移，例如拉萨春分）
会抛 `ValueError`，容易被误判成极昼。这里改为对 `astral.sun.elevation` 在当天 0–24 点
按 5 分钟采样、再二分到 0.1 分钟，阈值 -0.833°（与 NOAA 的 90.833° 天顶角一致）。

用法（仓库根）：
    python jobs/r34-solar-time/compare_with_astral.py
"""

from __future__ import annotations

import json
from datetime import date, datetime, timedelta, timezone
from pathlib import Path

from astral import Observer
from astral.sun import elevation

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "crates" / "world-sim" / "tests" / "data" / "solar_anchors.json"

# (气候码, 城市, 纬度, 经度, UTC 偏移分钟)
CITIES = [
    (0, "马瑙斯", -3.10, -60.02, -240),
    (1, "孟买", 19.08, 72.88, 330),
    (2, "达累斯萨拉姆", -6.79, 39.28, 180),
    (3, "利雅得", 24.71, 46.68, 180),
    (4, "乌鲁木齐", 43.83, 87.62, 480),
    (5, "乌兰巴托", 47.89, 106.91, 480),
    (6, "巴塞罗那", 41.39, 2.17, 60),
    (7, "宿州", 33.63, 116.98, 480),
    (8, "伦敦", 51.51, -0.13, 0),
    (9, "芝加哥", 41.88, -87.63, -360),
    (10, "丹佛", 39.74, -104.99, -420),
    (11, "雅库茨克", 62.03, 129.68, 540),
    (12, "诺里尔斯克", 69.35, 88.20, 420),
    (13, "伊卢利萨特", 69.22, -51.10, -180),
    (14, "拉萨", 29.65, 91.14, 480),
]

DATES = [
    *[date(2026, month, 1) for month in range(1, 13)],
    date(2026, 3, 20),  # 春分
    date(2026, 6, 21),  # 夏至
    date(2026, 9, 23),  # 秋分
    date(2026, 12, 21),  # 冬至
]

# 与 NOAA 的 90.833° 天顶角一致：太阳中心高度 -0.833° 时算日出/日落。
HORIZON_DEG = -0.833
STEP_MINUTES = 5
BISECT_STEPS = 12


def minutes_from(start: datetime, moment: datetime) -> int:
    return round((moment - start).total_seconds() / 60.0)


def crossing(observer: Observer, start: datetime, rising: bool) -> int | None:
    """在 start 起的 24 小时内找 -0.833° 穿越，返回距 start 的分钟；找不到返回 None。"""
    previous_t = start
    previous_e = elevation(observer, previous_t)
    for step in range(STEP_MINUTES, 1441, STEP_MINUTES):
        moment = start + timedelta(minutes=step)
        current_e = elevation(observer, moment)
        if rising and previous_e < HORIZON_DEG <= current_e:
            return bisect(observer, start, previous_t, moment, rising)
        if not rising and previous_e >= HORIZON_DEG > current_e:
            return bisect(observer, start, previous_t, moment, rising)
        previous_t, previous_e = moment, current_e
    return None


def bisect(
    observer: Observer, day_start: datetime, low: datetime, high: datetime, rising: bool
) -> int:
    for _ in range(BISECT_STEPS):
        middle = low + (high - low) / 2
        above = elevation(observer, middle) >= HORIZON_DEG
        if above == rising:
            high = middle
        else:
            low = middle
    return minutes_from(day_start, low + (high - low) / 2)


def main() -> None:
    rows = []
    for code, name, lat, lon, tz_minutes in CITIES:
        tz = timezone(timedelta(minutes=tz_minutes))
        observer = Observer(latitude=lat, longitude=lon, elevation=0.0)
        for day in DATES:
            start = datetime(day.year, day.month, day.day, tzinfo=tz)
            samples = [
                elevation(observer, start + timedelta(minutes=m))
                for m in range(0, 1441, STEP_MINUTES)
            ]
            row = {
                "climate": code,
                "city": name,
                "latitude": lat,
                "longitude": lon,
                "tz_minutes": tz_minutes,
                "date": day.isoformat(),
                "polar": "normal",
                "edge": False,
                "sunrise_minute": None,
                "sunset_minute": None,
                "solar_noon_minute": None,
                "day_length_minutes": None,
            }
            if min(samples) > HORIZON_DEG:
                row["polar"] = "day"
            elif max(samples) < HORIZON_DEG:
                row["polar"] = "night"
            else:
                # 太阳午夜/正午高度离阈值不到 2° 的日期是“极昼边缘”：日出/日落对折射
                # 与算法误差极敏感，分钟级比对没有意义，Rust 侧只判 polar。
                row["edge"] = (
                    min(abs(min(samples) - HORIZON_DEG), abs(max(samples) - HORIZON_DEG)) < 2.0
                )
                rise = crossing(observer, start, rising=True)
                settle = crossing(observer, start, rising=False)
                if rise is None or settle is None:
                    raise RuntimeError(f"{name} {day}: 采样判定为普通日，但找不到穿越")
                row["sunrise_minute"] = rise
                row["sunset_minute"] = settle
                row["solar_noon_minute"] = (rise + settle) // 2
                row["day_length_minutes"] = settle - rise
            rows.append(row)

    payload = {
        "reference": "astral 3.x elevation() sampled at 5 min + bisection, threshold -0.833 deg",
        "generated_by": "jobs/r34-solar-time/compare_with_astral.py",
        "rows": rows,
    }
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(payload, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    normal = sum(1 for row in rows if row["polar"] == "normal")
    print(
        f"wrote {OUT.relative_to(ROOT)}: {len(rows)} anchors "
        f"({normal} normal, {len(rows) - normal} polar), {len(CITIES)} cities x {len(DATES)} dates"
    )


if __name__ == "__main__":
    main()
