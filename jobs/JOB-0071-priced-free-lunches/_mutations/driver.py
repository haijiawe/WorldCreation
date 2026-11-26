"""JOB-0071 mutation driver: two priced free lunches, two mutants.

Each round restores pristine sources, applies one mutant, runs the two suites that are supposed to
catch it, then restores and verifies the bytes. A mutant that survives means the pricing is not
pinned by anything, which is the defect this driver exists to find.
"""

import hashlib
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(r"D:\WorldCreation")
NATURE = ROOT / "crates" / "world-sim" / "src" / "systems" / "nature_world_system.rs"
NEEDS = ROOT / "crates" / "world-sim" / "src" / "systems" / "needs_system.rs"
EVIDENCE = ROOT / ".tmp" / "wave-0071-evidence"
EVIDENCE.mkdir(parents=True, exist_ok=True)

ENV = dict(
    __import__("os").environ, CARGO_TARGET_DIR=r"D:\WorldCreation\.tmp\target-main"
)

MUTANTS = [
    (
        "M1-natural-layer-stocks-the-wilderness-again",
        NATURE,
        "        if ceiling.get() < location.food_stock.get() {",
        "        if ceiling.get() > location.food_stock.get() {",
        "the ceiling clamp reverted to a floor",
    ),
    (
        "M2-resting-relieves-hunger-again",
        NEEDS,
        "pub const REST_HUNGER_RELIEF: BasisPoints = BasisPoints::new(0);",
        "pub const REST_HUNGER_RELIEF: BasisPoints = BasisPoints::new(50);",
        "resting made hunger flat again",
    ),
]

COMMAND = [
    "cargo",
    "test",
    "-p",
    "world-sim",
    "--test",
    "nature",
]
LIB_COMMAND = [
    "cargo",
    "test",
    "-p",
    "world-sim",
    "--lib",
    "needs_system",
    "--",
    "--test-threads=1",
]


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()[:16]


def run(command):
    result = subprocess.run(
        command, cwd=ROOT, capture_output=True, text=True, encoding="utf-8", errors="replace", env=ENV
    )
    output = (result.stdout or "") + (result.stderr or "")
    compiled = "error[E" not in output and "could not compile" not in output
    return result.returncode, output, compiled


pristine = {path: path.read_bytes() for path in (NATURE, NEEDS)}
print("pristine " + ", ".join(f"{p.name}={digest(p)}" for p in pristine))

exit_code, baseline_output, baseline_compiled = run(COMMAND)
baseline_exit2, baseline_output2, baseline_compiled2 = run(LIB_COMMAND)
(EVIDENCE / "baseline.txt").write_text(baseline_output + baseline_output2, encoding="utf-8", newline="\n")
if exit_code != 0 or baseline_exit2 != 0 or not baseline_compiled or not baseline_compiled2:
    sys.exit("the pristine tree is not green — refusing to attribute anything")

killed = 0
for name, path, old, new, note in MUTANTS:
    text = pristine[path].decode("utf-8")
    if text.count(old) != 1:
        (EVIDENCE / f"{name}.txt").write_text(f"BUILD ERROR: anchor count {text.count(old)}", encoding="utf-8")
        print(f"{name}: BUILD ERROR (anchor count {text.count(old)})")
        continue
    path.write_text(text.replace(old, new), encoding="utf-8", newline="\n")
    try:
        code1, output1, compiled1 = run(COMMAND)
        code2, output2, compiled2 = run(LIB_COMMAND)
        verdict = "KILLED" if (code1 != 0 or code2 != 0) else "SURVIVED"
        if not (compiled1 and compiled2):
            verdict = "BUILD ERROR"
        if verdict == "KILLED":
            killed += 1
        failures = [
            line.strip()
            for line in (output1 + output2).splitlines()
            if line.strip().startswith("test ") and "FAILED" in line
        ]
        body = f"{name}: {verdict} ({note})\n\n" + "\n".join(failures) + "\n\n" + output1 + output2
        (EVIDENCE / f"{name}.txt").write_text(body, encoding="utf-8", newline="\n")
        print(f"{name}: {verdict} — {failures or 'no failing test named'}")
    finally:
        for restore_path, content in pristine.items():
            restore_path.write_bytes(content)
        identical = all(p.read_bytes() == c for p, c in pristine.items())
        print(f"  restore identical: {identical}")

print(f"\nKILLED {killed}/{len(MUTANTS)}")