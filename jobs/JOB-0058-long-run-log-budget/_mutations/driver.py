"""Mutation probe for JOB-0058: the budget tests must die when the budget is removed.

Two mutations, each applied to a pristine copy and undone in a `finally`:

M1  the prune call is commented out          -> the log is unbounded again
M2  the prune runs every tick instead of daily -> the peak gap collapses to one tick

M2 is the one that matters conceptually: it is the "obvious improvement" someone would make
after reading the loop, and it is the one that quietly turns the census quadratic.
"""

import hashlib
import pathlib
import shutil
import subprocess
import sys

ROOT = pathlib.Path(r"D:\WorldCreation")
CENSUS = ROOT / "tools" / "dev" / "worldctl" / "src" / "census.rs"
BACKUP = ROOT / ".tmp" / "census-0058-pristine.rs"
EVIDENCE = ROOT / ".tmp" / "budget-mutations"
TARGET = str(ROOT / ".tmp" / "target-population")

PRUNE_CALL = "world_sim::retention::prune(&mut state, world_sim::retention::DERIVED_KEEP);"
DAILY_GATE = "if state.meta.tick.get().is_multiple_of(prune_every) {"

MUTATIONS = [
    ("M1", PRUNE_CALL, "// " + PRUNE_CALL),
    ("M2", DAILY_GATE, "if true {"),
]


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()[:16]


def run_tests():
    env = dict(__import__("os").environ)
    env["CARGO_TARGET_DIR"] = TARGET
    out = subprocess.run(
        ["cargo", "test", "--manifest-path", "tests/population/Cargo.toml", "--test", "budget"],
        cwd=str(ROOT), capture_output=True, text=True, encoding="utf-8", errors="replace", env=env,
    )
    return out.returncode, out.stdout + out.stderr


def classify(code, output):
    if "error[E" in output or "error: could not compile" in output:
        return "BUILD ERROR"
    if code == 0:
        return "SURVIVED"
    return "KILLED"


def main():
    EVIDENCE.mkdir(exist_ok=True)
    shutil.copyfile(CENSUS, BACKUP)
    before = digest(CENSUS)
    print(f"pristine census.rs sha256[:16] = {before}")

    code, output = run_tests()
    (EVIDENCE / "baseline.txt").write_text(output, encoding="utf-8", newline="\n")
    print(f"baseline: exit {code} ({classify(code, output)})")
    if code != 0:
        print("the baseline is red; refusing to attribute anything")
        return

    verdicts = []
    try:
        for name, old, new in MUTATIONS:
            text = BACKUP.read_text(encoding="utf-8")
            if text.count(old) != 1:
                print(f"{name}: the anchor appears {text.count(old)} times, not once")
                sys.exit(1)
            CENSUS.write_text(text.replace(old, new), encoding="utf-8", newline="\n")
            code, output = run_tests()
            verdict = classify(code, output)
            verdicts.append((name, verdict))
            (EVIDENCE / f"{name}.txt").write_text(output, encoding="utf-8", newline="\n")
            failing = [line.strip() for line in output.splitlines()
                       if line.strip().startswith("test ") and "FAILED" in line]
            print(f"{name}: {verdict}" + (f"  ({failing[0]})" if failing else ""))
    finally:
        shutil.copyfile(BACKUP, CENSUS)

    after = digest(CENSUS)
    print(f"restored census.rs sha256[:16] = {after} byte-identical: {after == before}")
    code, output = run_tests()
    (EVIDENCE / "post-restore.txt").write_text(output, encoding="utf-8", newline="\n")
    print(f"post-restore: exit {code}")
    (EVIDENCE / "summary.txt").write_text(
        "\n".join(f"{name}: {verdict}" for name, verdict in verdicts)
        + f"\npristine={before} restored={after} identical={after == before}\n",
        encoding="utf-8", newline="\n")


main()
