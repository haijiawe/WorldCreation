"""把运力常量临时调大，测一次，回答「tundra 改善变小是因为我的改动坏了它，还是因为运力成了瓶颈」。

这是取证实验，不是调参：跑完立刻还原，结果写进 verification。
"""
import io
import json
import os
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(r"D:\WorldCreation")
TARGET = ROOT / ".tmp" / "target-population"
PATH = ROOT / "crates" / "world-sim" / "src" / "systems" / "trade_system.rs"

original = io.open(PATH, encoding="utf-8", newline="").read()
anchor = "pub const MAX_SHIPMENT_PER_ROUTE: Grams = Grams::new(120);"
if anchor not in original:
    print("MISS capacity constant")
    sys.exit(1)

env = dict(os.environ)
env["CARGO_TARGET_DIR"] = str(TARGET)

results = {}
try:
    for capacity in (120, 240, 480):
        mutated = original.replace(
            anchor, f"pub const MAX_SHIPMENT_PER_ROUTE: Grams = Grams::new({capacity});", 1
        )
        PATH.write_text(mutated, encoding="utf-8", newline="\n")
        proc = subprocess.run(
            [
                "cargo", "run", "-q", "-p", "worldctl", "--bin", "census", "--",
                "--seed", "1", "--beings", "1000", "--ticks", "1000",
                "--archetype", "realistic_earth", "--spawn", "even",
                "--trade", "on", "--movement", "off", "--forage", "off",
            ],
            cwd=ROOT, capture_output=True, text=True, env=env,
        )
        if proc.returncode != 0:
            print(f"MISS capacity {capacity}: {proc.stderr[-600:]}")
            sys.exit(1)
        report = json.loads(proc.stdout)
        deaths = report["deaths_by_location"]
        ice = sum(v for k, v in deaths.items() if k.startswith("ice_cap"))
        tundra = sum(v for k, v in deaths.items() if k.startswith("tundra"))
        results[capacity] = {
            "alive": report["alive"],
            "deaths": report["deaths"],
            "ice_cap": ice,
            "tundra": tundra,
            "frontier": ice + tundra
            + sum(v for k, v in deaths.items() if k.startswith("continental_dry")),
        }
        print(
            f"capacity={capacity}: alive={report['alive']} deaths={report['deaths']} "
            f"ice_cap={ice} tundra={tundra} frontier={results[capacity]['frontier']}"
        )
finally:
    PATH.write_text(original, encoding="utf-8", newline="\n")
    print("restored:", io.open(PATH, encoding="utf-8", newline="").read() == original)

io.open(ROOT / ".tmp" / "capacity-probe.json", "w", encoding="utf-8", newline="\n").write(
    json.dumps(results, ensure_ascii=False, indent=2) + "\n"
)
