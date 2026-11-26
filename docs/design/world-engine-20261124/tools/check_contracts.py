"""Validate the generated artifacts against the JSON contracts.

Usage:
    python3 tools/check_contracts.py

This is deliberately dependency-light: it uses jsonschema, which is already
available in the workspace. If artifacts are missing, run `python3 run_slice.py`
first.
"""
from __future__ import annotations

import json
from pathlib import Path

from jsonschema import validate

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "out"
CONTRACTS = ROOT / "contracts"


def load(path: Path) -> dict:
    return json.loads(path.read_text(encoding="utf-8"))


def main() -> int:
    manifest = load(CONTRACTS / "manifest.json")
    state_schema = load(CONTRACTS / "world_state.schema.json")
    report_schema = load(CONTRACTS / "run_report.schema.json")
    state = load(OUT / "state_day365.json")
    report = load(OUT / "p0_report.json")

    validate(instance=state, schema=state_schema)
    validate(instance=report, schema=report_schema)

    assert state["schema_version"] == "worldsim-p0/1"
    assert state["day"] == 365
    assert len(state["grid"]["cells"]) == 25
    assert len(state["npcs"]) == 5
    assert len(state["events"]) >= 1
    assert state["events"][0]["type"] == "world_initialized"

    assert report["determinism"]["same_seed_same_digest"] is True
    assert report["determinism"]["same_seed_same_metrics"] is True
    assert report["tests"]["status"] == "pass"
    assert report["tests"]["count"] == manifest["tests"]["count"]
    assert abs(report["watershed"]["water_balance_error_mm"]) <= 0.01
    assert report["watershed"]["cells"] == 1000
    assert abs(report["watershed"]["area_km2"] - 10.0) < 1e-9

    for name in ("normal", "drought", "epidemic"):
        scenario = report["p0"][name]
        assert scenario["metrics"]["alive"] == 5, name
        assert scenario["metrics"]["deaths"] == 0, name
        for resource, error in scenario["ledger"]["conservation"].items():
            if resource != "money":
                assert abs(error) < 1e-6, (name, resource, error)

    print("contracts OK")
    print("tests:", report["tests"]["count"], "digest:", report["determinism"]["digest"])
    print("watershed:", report["watershed"]["runoff_m3"], "m3", "balance", report["watershed"]["water_balance_error_mm"], "mm")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
