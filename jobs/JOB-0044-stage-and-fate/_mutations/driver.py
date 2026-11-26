"""The stage slice mutation driver (JOB-0044).

Each round: restore pristine files -> apply one mutation -> run the fast suite
(`world-sim --lib stage` plus `--test stage`) -> restore pristine -> verify the restore
byte for byte. A mutation that does not compile is reported as BUILD ERROR, never as
KILLED: an unbuildable variant proves nothing.
"""

import hashlib
import io
import pathlib
import shutil
import subprocess
import sys

ROOT = pathlib.Path(r"D:\WorldCreation")
TARGET = ROOT / ".tmp" / "target-main"
EVIDENCE = ROOT / ".tmp" / "stage-mutations"
LOG = EVIDENCE / "summary.txt"

FILES = {
    "anchor": ROOT / "crates" / "world-sim" / "src" / "stage" / "anchor.rs",
    "ambiance": ROOT / "crates" / "world-sim" / "src" / "stage" / "ambiance.rs",
    "dilemma": ROOT / "crates" / "world-sim" / "src" / "stage" / "dilemma.rs",
    "applier": ROOT / "crates" / "world-sim" / "src" / "applier.rs",
    "tests": ROOT / "crates" / "world-sim" / "tests" / "stage.rs",
}

MUTATIONS = [
    (
        "M1_the_year_gate_drops_the_day_gate",
        "anchor",
        """if crate::culture::day_of_year(cx.state, now) != 0
            || !crate::tick::is_first_tick_of_day(cx.state, now)
        {
            return Ok(());
        }""",
        """if crate::culture::day_of_year(cx.state, now) != 0 {
            return Ok(());
        }""",
    ),
    (
        "M2_the_anchor_is_written_for_the_tick_that_filed_it",
        "anchor",
        "                tick: now.next(),",
        "                tick: now,",
    ),
    (
        "M3_an_anchor_pays_off_before_its_moment",
        "anchor",
        "            if !record.fires_on(today) {\n                continue;\n            }",
        "            if record.resolved || record.missed {\n                continue;\n            }",
    ),
    (
        "M4_the_anchor_fact_hangs_off_the_world_instead_of_the_being",
        "anchor",
        "                draft: EventDraft::new(due_kind_id.clone(), EventActor::System(SYSTEM_ID), id)",
        "                draft: EventDraft::new(\n                    due_kind_id.clone(),\n                    EventActor::System(SYSTEM_ID),\n                    crate::politics::world_subject(cx.state).unwrap_or(id),\n                )",
    ),
    (
        "M5_a_landed_anchor_loses_the_live_check",
        "applier",
        "            require_being(state, *being)?;\n            require_being_alive(state, *being)?;",
        "            require_being(state, *being)?;",
    ),
    (
        "M6_a_mood_is_filed_from_todays_news",
        "ambiance",
        "        let floor = now.get().saturating_sub(ticks_per_day);",
        "        let floor = now.get();",
    ),
    (
        "M7_a_numeric_promise_in_a_label_is_accepted",
        "dilemma",
        "    if carries_a_number(&label) {",
        "    if false && carries_a_number(&label) {",
    ),
    (
        "M8_an_expired_anchor_is_refiled_every_tick",
        "anchor",
        "        !self.resolved && !self.missed && is_expired(self.grace_day, day)",
        "        !self.resolved && is_expired(self.grace_day, day)",
    ),
    (
        "M9_the_year_cap_is_ignored",
        "anchor",
        "            if selected >= MAX_ANCHORS_PER_YEAR {\n                break;\n            }",
        "            if selected >= MAX_ANCHORS_PER_YEAR * 1_000 {\n                break;\n            }",
    ),
]

COMMAND = [
    "cargo",
    "test",
    "-p",
    "world-sim",
    "--lib",
    "--test",
    "stage",
    "--",
    "--test-threads=1",
]


def sha(path: pathlib.Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def run_suite(tag: str) -> tuple[bool, str]:
    env = dict(**__import__("os").environ)
    env["CARGO_TARGET_DIR"] = str(TARGET)
    proc = subprocess.run(
        COMMAND,
        cwd=ROOT,
        capture_output=True,
        text=True,
        env=env,
    )
    text = proc.stdout + proc.stderr
    (EVIDENCE / f"{tag}.txt").write_text(text, encoding="utf-8", newline="\n")
    return proc.returncode == 0, text


def main() -> int:
    EVIDENCE.mkdir(parents=True, exist_ok=True)
    pristine = {key: path.read_text(encoding="utf-8") for key, path in FILES.items()}
    digests = {key: sha(path) for key, path in FILES.items()}
    for key, digest in digests.items():
        print(f"pristine {key} = {digest[:16]}")

    baseline_ok, baseline_text = run_suite("baseline")
    print(f"baseline exit 0: {baseline_ok}")
    if not baseline_ok:
        tail = "\n".join(baseline_text.splitlines()[-20:])
        print("the pristine tree is already red; refusing to attribute that to a mutation:")
        print(tail)
        return 1

    lines = [
        "JOB-0044 stage slice — mutation driver",
        f"pristine: {', '.join(f'{k}={v[:16]}' for k, v in digests.items())}",
        f"baseline exit 0: {baseline_ok}",
        "",
    ]
    killed = 0
    survived = []
    build_errors = []
    for label, key, old, new in MUTATIONS:
        path = FILES[key]
        source = pristine[key]
        count = source.count(old)
        if count != 1:
            print(f"{label}: ANCHOR MISS (count={count})")
            lines.append(f"{label}: ANCHOR MISS (count={count})")
            continue
        try:
            path.write_text(source.replace(old, new), encoding="utf-8", newline="\n")
            ok, text = run_suite(label)
            if ok:
                print(f"{label}: SURVIVED")
                lines.append(f"{label}: SURVIVED")
                survived.append(label)
            elif "error[" in text or "error: could not compile" in text:
                print(f"{label}: BUILD ERROR")
                lines.append(f"{label}: BUILD ERROR (a variant that does not compile proves nothing)")
                build_errors.append(label)
            else:
                print(f"{label}: KILLED")
                lines.append(f"{label}: KILLED")
                killed += 1
        finally:
            path.write_text(source, encoding="utf-8", newline="\n")

    for key, path in FILES.items():
        restored = sha(path) == digests[key]
        lines.append(f"final restore {key} byte-identical: {restored}")
        print(f"final restore {key} byte-identical: {restored}")

    after_ok, _after = run_suite("post-restore")
    lines.append(f"post-restore exit 0: {after_ok}")
    lines.append("")
    lines.append(f"KILLED={killed} SURVIVED={len(survived)} BUILD_ERROR={len(build_errors)}")
    if survived:
        lines.append("survived: " + ", ".join(survived))
    if build_errors:
        lines.append("build errors: " + ", ".join(build_errors))
    LOG.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    print("\n".join(lines))
    return 0 if not survived and not build_errors else 1


if __name__ == "__main__":
    sys.exit(main())
