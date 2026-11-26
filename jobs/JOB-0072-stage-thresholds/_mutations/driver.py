"""JOB-0072 mutation driver: do the calibration tests actually fail when the numbers move?

Each round: restore the pristine `society.rs`, apply one edit, run BOTH test suites that pin the
ladder, restore, and verify the file is byte-identical. A round is KILLED when a test fails and
the tree still compiled -- a compile error is not a killed mutant, it is a broken edit, and it is
reported separately so it can never be counted as evidence.
"""

import hashlib
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(r"D:\WorldCreation")
FILE = ROOT / "crates" / "world-sim" / "src" / "society.rs"
OUT = ROOT / ".tmp" / "g5-mutations"
OUT.mkdir(parents=True, exist_ok=True)
TIMEOUT = 1800

PRISTINE = FILE.read_bytes()
PRISTINE_SHA = hashlib.sha256(PRISTINE).hexdigest()

MUTANTS = [
    (
        "M1-empire-back-to-50000",
        "pub const EMPIRE_POPULATION: u32 = 650;",
        "pub const EMPIRE_POPULATION: u32 = 50_000;",
        "the top rung goes back to the number no world could reach",
    ),
    (
        "M2-chiefdom-back-to-500",
        "pub const CHIEFDOM_POPULATION: u32 = 200;",
        "pub const CHIEFDOM_POPULATION: u32 = 500;",
        "the middle rung is raised above State, so the ladder stops rising",
    ),
    (
        "M3-state-back-to-5000",
        "pub const STATE_POPULATION: u32 = 400;",
        "pub const STATE_POPULATION: u32 = 600;",
        "State is pushed above what most worlds can hold",
    ),
    (
        "M4-empire-just-below-the-top",
        "pub const EMPIRE_POPULATION: u32 = 650;",
        "pub const EMPIRE_POPULATION: u32 = 700;",
        "the top rung is moved out of what the measured worlds reach",
    ),
]


def run(command, target):
    environment = dict(**__import__("os").environ)
    environment["CARGO_TARGET_DIR"] = target
    completed = subprocess.run(
        command, cwd=ROOT, capture_output=True, text=True, encoding="utf-8", errors="replace",
        timeout=TIMEOUT, env=environment,
    )
    return completed.returncode, (completed.stdout or "") + (completed.stderr or "")


def classify(code, output):
    if code == 0:
        return "PASSED"
    if "error[E" in output or "could not compile" in output:
        return "BUILD-ERROR"
    return "FAILED"


def failures(output, limit=3):
    lines = []
    for line in output.splitlines():
        stripped = line.strip()
        if stripped.startswith("---- ") and stripped.endswith(" stdout ----"):
            lines.append(stripped[5:-14].strip())
        elif "panicked at" in stripped:
            lines.append(stripped.split("panicked at")[0].strip() or stripped[:120])
        elif stripped.startswith("assertion"):
            lines.append(stripped[:160])
        if len(lines) >= limit * 2:
            break
    return lines[: limit * 2]


def main():
    baseline_code, baseline_output = run(
        ["cargo", "test", "-q", "-p", "world-sim", "--lib", "society::"],
        str(ROOT / ".tmp" / "target-main"),
    )
    (OUT / "baseline.txt").write_text(baseline_output, encoding="utf-8", newline="\n")
    if classify(baseline_code, baseline_output) != "PASSED":
        sys.exit("the pristine tree is not green; refusing to attribute anything")

    summary = [f"pristine society.rs sha256 = {PRISTINE_SHA[:16]}", "baseline: PASSED"]
    killed = 0
    survived = []
    broken = []

    for name, old, new, intent in MUTANTS:
        if old not in PRISTINE.decode("utf-8"):
            sys.exit(f"{name}: the anchor is not in the file: {old}")
        text = PRISTINE.decode("utf-8").replace(old, new, 1)
        FILE.write_text(text, encoding="utf-8", newline="\n")
        try:
            unit_code, unit_output = run(
                ["cargo", "test", "-q", "-p", "world-sim", "--lib", "society::"],
                str(ROOT / ".tmp" / "target-main"),
            )
            gate_code, gate_output = run(
                ["cargo", "test", "-q", "--manifest-path", "tests/population/Cargo.toml",
                 "--test", "stages"],
                str(ROOT / ".tmp" / "target-pop"),
            )
            unit_state = classify(unit_code, unit_output)
            gate_state = classify(gate_code, gate_output)
            transcript = (
                f"mutant: {name}\nintent: {intent}\nreplaced: {old}\n     with: {new}\n\n"
                f"world-sim unit: {unit_state}\n{failures(unit_output)}\n\n"
                f"population stages gate: {gate_state}\n{failures(gate_output)}\n\n"
                + unit_output[-4000:]
                + "\n\n"
                + gate_output[-4000:]
            )
            (OUT / f"{name}.txt").write_text(transcript, encoding="utf-8", newline="\n")
            if "BUILD-ERROR" in (unit_state, gate_state):
                broken.append(name)
                verdict = "BUILD-ERROR"
            elif "FAILED" in (unit_state, gate_state):
                killed += 1
                verdict = "KILLED"
            else:
                survived.append(name)
                verdict = "SURVIVED"
            print(f"{name:34s} {verdict:11s} unit={unit_state} gate={gate_state}", flush=True)
            summary.append(f"{name}: {verdict} (unit={unit_state}, gate={gate_state})")
        finally:
            FILE.write_bytes(PRISTINE)

    restored = FILE.read_bytes() == PRISTINE
    print(f"restore identical: {restored}")
    if not restored:
        sys.exit("the file was not restored; refusing to report")

    post_code, post_output = run(
        ["cargo", "test", "-q", "-p", "world-sim", "--lib", "society::"],
        str(ROOT / ".tmp" / "target-main"),
    )
    post_state = classify(post_code, post_output)
    print(f"post-restore: {post_state}")
    summary.append(f"restored byte-identical: {restored}")
    summary.append(f"post-restore: {post_state}")
    summary.append(f"KILLED={killed} SURVIVED={len(survived)} BUILD-ERROR={len(broken)}")
    if survived:
        summary.append("survived: " + ", ".join(survived))
    (OUT / "summary.txt").write_text("\n".join(summary) + "\n", encoding="utf-8", newline="\n")
    if post_state != "PASSED":
        sys.exit("the tree is not green after restoring")


main()
