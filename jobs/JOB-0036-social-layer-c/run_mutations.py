"""Mutation driver for JOB-0036 (social layer C: CAP-061 / CAP-063 / CAP-064).

Each mutation is a single literal edit to shipped source. The driver:

1. reads the target file and records its SHA-256;
2. applies exactly one exact-string replacement (asserted to apply once);
3. records the mutated SHA-256 (it must differ) and runs the suite;
4. restores the original bytes and asserts the SHA-256 is byte-for-byte identical again;
5. keeps the raw failing output next to this file under `_mutations/`.

A mutation that does not turn the suite red is reported as SURVIVED and fails this driver,
because a surviving mutation means the behaviour it changes is not pinned by any test.

Usage:  python jobs/JOB-0036-social-layer-c/run_mutations.py
"""

from __future__ import annotations

import hashlib
import os
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
OUT = pathlib.Path(__file__).resolve().parent / "_mutations"
TARGET_DIR = ROOT / ".tmp" / "target-socialc"


def sha256(path: pathlib.Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


class Mutation:
    def __init__(self, name: str, relative: str, old: str, new: str, why: str, kind: str):
        self.name = name
        self.relative = relative
        self.old = old
        self.new = new
        self.why = why
        self.kind = kind


MUTATIONS = [
    Mutation(
        name="m1_drop_the_day_gate",
        relative="crates/world-sim/src/systems/religion_system.rs",
        old="        if !crate::tick::is_first_tick_of_day(cx.state, now) {\n"
        "            return Ok(());\n"
        "        }\n",
        new="",
        why="every religion rule is quoted per local year; without the gate a 15 % a year "
        "chance is rolled 24 times a day and becomes a certainty inside the first day",
        kind="semantics",
    ),
    Mutation(
        name="m2_forget_the_yearly_conflict_memory",
        relative="crates/world-sim/src/religion.rs",
        old="            if ledger.conflicted(*a, *b, year) {\n"
        "                continue;\n"
        "            }\n",
        new="",
        why="CAP-061 acceptance is '教派冲突不重复'; dropping the once-per-year memory lets the "
        "same opposed pair be narrated on every day of the same year",
        kind="semantics",
    ),
    Mutation(
        name="m3_relax_the_year_memory_to_pass",
        relative="crates/world-sim/src/customs.rs",
        old="        self.violations_in(year_start_day, days_per_year)\n"
        "            .iter()\n"
        "            .any(|violation| violation.being == being)\n",
        new="        let _ = (being, year_start_day, days_per_year);\n"
        "        false\n",
        why="CHANGE-THAT-MAKES-AN-ASSERTION-EASIER: 'a being breaks at most one taboo a year' "
        "only fails if the log remembers the earlier violation, so a memory that always answers "
        "false looks like a permissive-but-quiet rule. It must be caught by the duplicate scan.",
        kind="relaxation",
    ),
    Mutation(
        name="m4_flip_the_contest_tie_break",
        relative="crates/world-sim/src/sports.rs",
        old="right.1.cmp(&left.1).then(left.0.raw().cmp(&right.0.raw()))",
        new="right.1.cmp(&left.1).then(right.0.raw().cmp(&left.0.raw()))",
        why="CAP-064 acceptance is '赛果确定'; a tie-break that depends on iteration order is "
        "not derivable from the state, so `is_reproducible` and the payload canonicality check "
        "must both reject it",
        kind="semantics",
    ),
    Mutation(
        name="m5_accept_an_epic_that_disagrees_with_its_legend",
        relative="crates/world-sim/src/sports.rs",
        old="        if epic != (legend >= EPIC_LEGEND_THRESHOLD) {\n"
        "            // `epic` is derived from the legend, never chosen: a record that disagrees with its\n"
        "            // own threshold is corrupt.\n"
        "            return None;\n"
        "        }\n",
        new="        let _ = EPIC_LEGEND_THRESHOLD;\n",
        why="the bounded/derived-value rule: `epic` is a function of `legend`, so a payload that "
        "claims otherwise must be refused, not silently accepted (超限被拒而不是静默截断)",
        kind="rejects-too-little",
    ),
]


def run_suite() -> tuple[int, str]:
    env = dict(os.environ)
    env["CARGO_TARGET_DIR"] = str(TARGET_DIR)
    completed = subprocess.run(
        ["cargo", "test", "-p", "world-sim", "--all-targets"],
        cwd=ROOT,
        env=env,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    return completed.returncode, completed.stdout + completed.stderr


def failing_evidence(output: str) -> list[str]:
    lines = []
    for line in output.splitlines():
        stripped = line.strip()
        if re.search(r"^(test .* FAILED|failures:|assertion|  left:|  right:|thread .* panicked)", stripped):
            lines.append(stripped)
        elif re.search(r"^(test result: FAILED|error: test failed)", stripped):
            lines.append(stripped)
    return lines


def main() -> int:
    OUT.mkdir(parents=True, exist_ok=True)
    results: list[tuple[Mutation, int, str, bool]] = []
    for mutation in MUTATIONS:
        path = ROOT / mutation.relative
        original = path.read_bytes()
        before = hashlib.sha256(original).hexdigest()
        text = original.decode("utf-8")
        count = text.count(mutation.old)
        if count != 1:
            print(f"[ERROR] {mutation.name}: anchor appears {count} times in {mutation.relative}")
            return 2
        mutated = text.replace(mutation.old, mutation.new).encode("utf-8")
        path.write_bytes(mutated)
        after = hashlib.sha256(path.read_bytes()).hexdigest()
        if after == before:
            print(f"[ERROR] {mutation.name}: replacement changed no bytes")
            return 2
        try:
            code, output = run_suite()
        finally:
            path.write_bytes(original)
        restored = hashlib.sha256(path.read_bytes()).hexdigest()
        if restored != before:
            print(f"[FATAL] {mutation.name}: restore is not byte-identical ({before} -> {restored})")
            return 3
        evidence = failing_evidence(output)
        (OUT / f"{mutation.name}.txt").write_text(
            f"# {mutation.name}\n"
            f"file: {mutation.relative}\n"
            f"kind: {mutation.kind}\n"
            f"why: {mutation.why}\n"
            f"sha256 before: {before}\n"
            f"sha256 mutated: {after}\n"
            f"sha256 restored: {restored}\n"
            f"cargo test -p world-sim --all-targets exit code: {code}\n"
            f"\n--- raw evidence ---\n" + "\n".join(evidence) + "\n\n--- full output ---\n" + output,
            encoding="utf-8",
        )
        results.append((mutation, code, before, restored == before))
        status = "RED" if code != 0 else "SURVIVED"
        print(f"[{status}] {mutation.name} exit={code} first={evidence[0] if evidence else '(none)'}")

    print("\n| mutation | kind | exit | restored sha | verdict |")
    print("|---|---|---|---|---|")
    survived = 0
    for mutation, code, before, restored in results:
        verdict = "caught" if code != 0 else "SURVIVED"
        if code == 0:
            survived += 1
        print(f"| {mutation.name} | {mutation.kind} | {code} | {before[:16]}… | {verdict} |")
    return 1 if survived else 0


if __name__ == "__main__":
    sys.exit(main())
