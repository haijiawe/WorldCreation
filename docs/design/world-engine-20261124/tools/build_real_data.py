"""Rebuild the derived calibration files from the raw Alptal / Studibach data.

This is intentionally separate from worldsim/calibration.py:
- build: raw XLSX / CSV -> derived CSV / JSON
- calibration.py: derived files -> summary statistics

Usage:
  python3 tools/build_real_data.py --check   # compare, do not write
  python3 tools/build_real_data.py --write   # regenerate derived files
"""
from __future__ import annotations

import argparse
import csv
import json
from pathlib import Path

import pandas as pd

ROOT = Path(__file__).resolve().parent.parent
DATA = ROOT / "data" / "real"
AREA_KM2 = 0.73
AREA_SOURCE = "Alptal Erlenbach daily 1968-2025 (EnviDat 10.16904/envidat.380)"


def read_alptal() -> tuple[pd.DataFrame, pd.DataFrame]:
    """Read daily rain, then daily runoff; keep valid -999-filtered days."""
    met = pd.read_excel(DATA / "alptal_met.xlsx", sheet_name="Meteo Alptal", header=14).iloc[2:].copy()
    met["date"] = pd.to_datetime(met.iloc[:, 0], errors="coerce").dt.normalize()
    met["rain_mm"] = pd.to_numeric(met["Precipitation"], errors="coerce")
    met = met.dropna(subset=["date"])
    met = met[(met["rain_mm"] != -999) & met["rain_mm"].notna()]

    runoff = pd.read_excel(DATA / "alptal_runoff.xlsx", sheet_name="Erlenbach", header=6).copy()
    runoff["date"] = pd.to_datetime(runoff.iloc[:, 0], errors="coerce").dt.normalize()
    upper = pd.to_numeric(runoff["Runoff, upper station"], errors="coerce")
    lower = pd.to_numeric(runoff["Runoff, lower station"], errors="coerce")
    runoff["q_lps"] = upper.where(upper.notna() & (upper != -999), lower)
    runoff = runoff.dropna(subset=["date"])
    runoff = runoff[(runoff["q_lps"] != -999) & runoff["q_lps"].notna()]
    return met[["date", "rain_mm"]], runoff[["date", "q_lps"]]


def annual_rows() -> list[dict]:
    met, runoff = read_alptal()
    rows: list[dict] = []
    for year in range(1978, 2026):
        rain = met[met["date"].dt.year == year]["rain_mm"]
        q = runoff[runoff["date"].dt.year == year]["q_lps"]
        if len(rain) < 300 or len(q) < 300:
            continue
        rain_mm = float(rain.sum())
        runoff_mm = float(q.sum() * 86400 / (AREA_KM2 * 1_000_000))
        rows.append(
            {
                "year": year,
                "rain_mm": round(rain_mm, 1),
                "runoff_mm": round(runoff_mm, 1),
                "days": int(len(q)),
                "runoff_coeff": round(runoff_mm / rain_mm, 4),
                "area_km2": AREA_KM2,
                "source": AREA_SOURCE,
            }
        )
    return rows


def event_a() -> dict:
    # The raw file is latin-1 and has 7 comment/header lines before data.
    df = pd.read_csv(
        DATA / "qp_eventa.csv",
        sep=r"\s+",
        skiprows=8,
        header=None,
        names=["date", "time", "q_mm_h", "p_mm_h"],
        encoding="latin-1",
        na_values=["NA"],
    )
    df["datetime"] = pd.to_datetime(df["date"] + " " + df["time"], format="%Y-%m-%d %H:%M:%S")
    for col in ("q_mm_h", "p_mm_h"):
        df[col] = pd.to_numeric(df[col], errors="coerce")

    # Baseflow: median of the first 60 minutes (12 five-minute samples).
    baseflow = float(df["q_mm_h"].head(12).median())
    direct_mm = float(((df["q_mm_h"] - baseflow).clip(lower=0) * 5 / 60).sum())
    rain_mm = float(df["p_mm_h"].sum() * 5 / 60)
    return {
        "event": "A",
        "datetime_start": df["datetime"].min().isoformat(),
        "datetime_end": df["datetime"].max().isoformat(),
        "rain_mm": round(rain_mm, 1),
        "baseflow_mm_h": round(baseflow, 3),
        "direct_runoff_mm": round(direct_mm, 2),
        "runoff_coeff": round(direct_mm / rain_mm, 4),
        "peak_mm_h": round(float(df["q_mm_h"].max()), 3),
        "source": "EnviDat 10.16904/envidat.310",
    }


def write_csv(rows: list[dict]) -> None:
    fields = ["year", "rain_mm", "runoff_mm", "days", "runoff_coeff", "area_km2", "source"]
    with (DATA / "alptal_annual.csv").open("w", newline="", encoding="utf-8") as f:
        writer = csv.DictWriter(f, fieldnames=fields)
        writer.writeheader()
        writer.writerows(rows)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--write", action="store_true", help="write derived files")
    parser.add_argument("--check", action="store_true", help="compare only (default)")
    args = parser.parse_args()

    rows = annual_rows()
    event = event_a()
    existing_rows = list(csv.DictReader((DATA / "alptal_annual.csv").open(encoding="utf-8")))
    existing_event = json.loads((DATA / "studibach_event_a.json").read_text(encoding="utf-8"))

    print(f"annual: {len(rows)} rows, {rows[0]['year']}–{rows[-1]['year']}")
    print(f"event A: rain={event['rain_mm']} mm, direct={event['direct_runoff_mm']} mm, coeff={event['runoff_coeff']}")

    if args.write:
        write_csv(rows)
        (DATA / "studibach_event_a.json").write_text(
            json.dumps(event, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
        )
        print("wrote data/real/alptal_annual.csv and data/real/studibach_event_a.json")
        return 0

    # check mode: show differences, fail if materially different.
    old_by_year = {int(r["year"]): r for r in existing_rows}
    diffs = 0
    for r in rows:
        old = old_by_year.get(r["year"])
        if old is None:
            diffs += 1
            print(f"missing year {r['year']}")
            continue
        for key in ("rain_mm", "runoff_mm", "days", "runoff_coeff"):
            if abs(float(old[key]) - float(r[key])) > (0.05 if key in {"rain_mm", "runoff_mm"} else 0.0001):
                diffs += 1
                print(f"{r['year']} {key}: existing={old[key]} rebuilt={r[key]}")
    for key in ("rain_mm", "direct_runoff_mm", "runoff_coeff", "baseflow_mm_h", "peak_mm_h"):
        if abs(float(existing_event[key]) - float(event[key])) > 0.01:
            diffs += 1
            print(f"event {key}: existing={existing_event[key]} rebuilt={event[key]}")
    if diffs:
        print(f"check: {diffs} difference(s); run with --write to regenerate")
        return 1
    print("check: derived files match raw data")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
