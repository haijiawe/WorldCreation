"""从 Alptal 原始 XLSX 派生日降雨统计，供 R11b 标定默认日雨。

依赖：pandas + openpyxl（只在本机临时环境安装，不进仓）。
用法：
  python jobs/r11b-rain-calibration/derive_daily_stats.py --write crates/world-sim/tests/data/alptal_daily_stats.json
"""

from __future__ import annotations

import argparse
import json
from collections import Counter
from pathlib import Path

import pandas as pd

ROOT = Path(__file__).resolve().parents[2]
DATA = ROOT / "docs" / "design" / "world-engine-20261124" / "data" / "real"
AREA_KM2 = 0.73
YEARS = range(1978, 2026)


def read_daily_rain() -> pd.DataFrame:
    met = pd.read_excel(
        DATA / "alptal_met.xlsx", sheet_name="Meteo Alptal", header=14
    ).iloc[2:].copy()
    met["date"] = pd.to_datetime(met.iloc[:, 0], errors="coerce").dt.normalize()
    met["rain_mm"] = pd.to_numeric(met["Precipitation"], errors="coerce")
    met = met.dropna(subset=["date"])
    met = met[(met["rain_mm"] != -999) & met["rain_mm"].notna()]
    daily = met.groupby("date", as_index=False)["rain_mm"].sum()
    return daily[daily["date"].dt.year.isin(YEARS)].copy()


def summarize() -> dict:
    daily = read_daily_rain()
    daily["year"] = daily["date"].dt.year
    counts = daily.groupby("year")["rain_mm"].size()
    valid_years = [int(year) for year, n in counts.items() if n >= 300]
    daily = daily[daily["year"].isin(valid_years)].copy()

    annual = daily.groupby("year")["rain_mm"].sum()
    wet = daily[daily["rain_mm"] > 0.0]
    dry = daily[daily["rain_mm"] <= 0.0]

    def q(series: pd.Series, p: float) -> float:
        return float(series.quantile(p, interpolation="linear"))

    wet_amounts = wet["rain_mm"]
    mean_wet = float(wet_amounts.mean())
    annual_mean = float(annual.mean())

    def per_mille(count: int, total: int) -> int:
        return round(count / total * 1000) if total else 0

    # 现有模型：p 的抓阄 + 1..max 均匀雨量；解出与 48 年均值和湿润日频率最接近的整数。
    uniform_max = round(2.0 * mean_wet - 1.0)
    chance = round(annual_mean / (365.0 * ((1.0 + uniform_max) / 2.0)) * 1000.0)
    model_annual = chance / 1000.0 * 365.0 * ((1.0 + uniform_max) / 2.0)

    monthly = {}
    monthly_transitions = {
        month: {"wet_to_wet": 0, "wet_to_dry": 0, "dry_to_wet": 0, "dry_to_dry": 0}
        for month in range(1, 13)
    }
    previous_date = None
    previous_wet = False
    for date, rain in zip(daily["date"], daily["rain_mm"]):
        current_wet = bool(rain > 0)
        if previous_date is not None and (date - previous_date).days == 1:
            month = previous_date.month
            if previous_wet and current_wet:
                monthly_transitions[month]["wet_to_wet"] += 1
            elif previous_wet and not current_wet:
                monthly_transitions[month]["wet_to_dry"] += 1
            elif not previous_wet and current_wet:
                monthly_transitions[month]["dry_to_wet"] += 1
            else:
                monthly_transitions[month]["dry_to_dry"] += 1
        previous_date = date
        previous_wet = current_wet

    for month in range(1, 13):
        rows = daily[daily["date"].dt.month == month]
        wet_rows = rows[rows["rain_mm"] > 0]
        counts_m = monthly_transitions[month]
        monthly[str(month)] = {
            "rain_mm_mean": round(float(rows["rain_mm"].mean()), 2),
            "wet_fraction": round(float((rows["rain_mm"] > 0).mean()), 4),
            "wet_day_rain_mm_mean": round(float(wet_rows["rain_mm"].mean()), 4),
            "initial_wet_per_mille": round(
                float((rows["rain_mm"] > 0).mean()) * 1000.0
            ),
            "transitions_per_mille": {
                "wet_to_wet": per_mille(
                    counts_m["wet_to_wet"], counts_m["wet_to_wet"] + counts_m["wet_to_dry"]
                ),
                "dry_to_wet": per_mille(
                    counts_m["dry_to_wet"], counts_m["dry_to_wet"] + counts_m["dry_to_dry"]
                ),
            },
        }

    runs = []
    current = 0
    for rain in daily["rain_mm"]:
        if rain <= 0:
            current += 1
        elif current:
            runs.append(current)
            current = 0
    if current:
        runs.append(current)
    runs.sort()
    dry_run_counts = Counter(runs)
    dry_run_max = max(runs) if runs else 0
    dry_tail_start = 15
    dry_run_hazard = []
    for length in range(dry_tail_start, dry_run_max + 1):
        reached = sum(
            count for run_length, count in dry_run_counts.items() if run_length >= length
        )
        dry_run_hazard.append(per_mille(dry_run_counts.get(length, 0), reached))

    wet_runs: list[int] = []
    current = 0
    previous_date = None
    for date, rain in zip(daily["date"], daily["rain_mm"]):
        if previous_date is not None and (date - previous_date).days != 1 and current:
            wet_runs.append(current)
            current = 0
        if rain > 0:
            current += 1
        elif current:
            wet_runs.append(current)
            current = 0
        previous_date = date
    if current:
        wet_runs.append(current)
    wet_runs.sort()

    wet_to_wet = wet_to_dry = dry_to_wet = dry_to_dry = 0
    previous_date = None
    previous_wet = False
    for date, rain in zip(daily["date"], daily["rain_mm"]):
        is_wet = bool(rain > 0)
        if previous_date is not None and (date - previous_date).days == 1:
            if previous_wet and is_wet:
                wet_to_wet += 1
            elif previous_wet and not is_wet:
                wet_to_dry += 1
            elif not previous_wet and is_wet:
                dry_to_wet += 1
            else:
                dry_to_dry += 1
        previous_date = date
        previous_wet = is_wet

    bins = {
        "0": int((daily["rain_mm"] <= 0).sum()),
        "0-1": int(((daily["rain_mm"] > 0) & (daily["rain_mm"] < 1)).sum()),
        "1-5": int(((daily["rain_mm"] >= 1) & (daily["rain_mm"] < 5)).sum()),
        "5-10": int(((daily["rain_mm"] >= 5) & (daily["rain_mm"] < 10)).sum()),
        "10-20": int(((daily["rain_mm"] >= 10) & (daily["rain_mm"] < 20)).sum()),
        "20-30": int(((daily["rain_mm"] >= 20) & (daily["rain_mm"] < 30)).sum()),
        "30-40": int(((daily["rain_mm"] >= 30) & (daily["rain_mm"] < 40)).sum()),
        "40+": int((daily["rain_mm"] >= 40).sum()),
    }

    histogram = [0] * 160
    for value in wet_amounts:
        bucket = max(1, min(160, int(round(float(value)))))
        histogram[bucket - 1] += 1
    histogram_total = sum(histogram)
    histogram_mean = (
        sum((index + 1) * count for index, count in enumerate(histogram)) / histogram_total
        if histogram_total
        else 0.0
    )

    return {
        "source": "EnviDat 10.16904/envidat.380, Meteo Alptal daily precipitation",
        "years": [min(valid_years), max(valid_years)],
        "n_years": len(valid_years),
        "n_days": len(daily),
        "wet_threshold_mm": 0.0,
        "wet_days": len(wet),
        "dry_days": len(dry),
        "wet_fraction": round(len(wet) / len(daily), 6),
        "annual_rain_mm_mean": round(annual_mean, 2),
        "annual_rain_mm_min": round(float(annual.min()), 2),
        "annual_rain_mm_max": round(float(annual.max()), 2),
        "wet_day_rain_mm_mean": round(mean_wet, 4),
        "wet_day_rain_mm_median": round(float(wet_amounts.median()), 4),
        "wet_day_rain_mm_p90": round(q(wet_amounts, 0.90), 4),
        "wet_day_rain_mm_p99": round(q(wet_amounts, 0.99), 4),
        "wet_day_rain_mm_max": round(float(wet_amounts.max()), 4),
        "model_uniform": {
            "chance_per_mille": chance,
            "max_daily_rain_mm": uniform_max,
            "annual_rain_mm": round(model_annual, 2),
            "annual_error_percent": round((model_annual / annual_mean - 1.0) * 100.0, 3),
            "wet_fraction_error_points": round(
                (chance / 1000.0 - len(wet) / len(daily)) * 100.0, 3
            ),
        },
        "monthly": monthly,
        "consecutive_dry_days": {
            "mean": round(sum(runs) / len(runs), 2) if runs else 0.0,
            "max": dry_run_max,
            "p90": round(q(pd.Series(runs), 0.90), 2) if runs else 0.0,
        },
        "dry_run_hazard_per_mille": {
            "tail_start": dry_tail_start,
            "max_run": dry_run_max,
            "per_mille": dry_run_hazard,
        },
        "consecutive_wet_days": {
            "mean": round(sum(wet_runs) / len(wet_runs), 2) if wet_runs else 0.0,
            "max": max(wet_runs) if wet_runs else 0,
            "p90": round(q(pd.Series(wet_runs), 0.90), 2) if wet_runs else 0.0,
        },
        "transitions_per_mille": {
            "wet_to_wet": per_mille(wet_to_wet, wet_to_wet + wet_to_dry),
            "dry_to_wet": per_mille(dry_to_wet, dry_to_wet + dry_to_dry),
            "wet_to_dry": per_mille(wet_to_dry, wet_to_wet + wet_to_dry),
            "dry_to_dry": per_mille(dry_to_dry, dry_to_wet + dry_to_dry),
        },
        "rain_bins": bins,
        "rain_histogram_mm": {
            "min_mm": 1,
            "max_mm": 160,
            "counts": histogram,
            "total_days": histogram_total,
            "mean_mm": round(histogram_mean, 4),
        },
        "area_km2": AREA_KM2,
    }


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--write", type=Path)
    args = parser.parse_args()
    stats = summarize()
    text = json.dumps(stats, ensure_ascii=False, indent=2) + "\n"
    if args.write:
        args.write.parent.mkdir(parents=True, exist_ok=True)
        args.write.write_text(text, encoding="utf-8")
        print(f"wrote {args.write}")
    else:
        print(text)


if __name__ == "__main__":
    main()
