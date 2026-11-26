"""Local CI gate for the current P0.4 slice.

Order matters: run_tests writes out/test_status.json, then run_slice reads it.
"""
from __future__ import annotations

import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def run(name: str, args: list[str]) -> None:
    print(f"\n== {name} ==", flush=True)
    result = subprocess.run([sys.executable, *args], cwd=ROOT)
    if result.returncode != 0:
        raise SystemExit(f"{name} failed with exit code {result.returncode}")


def main() -> int:
    run("data", ["tools/build_real_data.py", "--check"])
    run("design_matrix", ["tools/check_design_matrix.py"])
    run("design_cards", ["tools/check_design_cards.py"])
    run("tests", ["tools/run_tests.py"])
    run("calibration", ["tools/calibrate.py"])
    run("slice", ["run_slice.py"])
    run("contracts", ["tools/check_contracts.py"])
    print("\nCI OK: data, design-matrix, design-cards, tests, calibration, slice, contracts")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
