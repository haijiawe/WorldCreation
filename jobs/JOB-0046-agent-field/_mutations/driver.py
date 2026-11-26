"""JOB-0046 变异驱动器：CAP-058 agent 场切片。

每轮：从 pristine 原文恢复 → 施加一处变异 → 跑快速套件（`world-sim --lib agentfield` 加
`--test agentfield`）→ `finally` 还原 → 按 SHA-256 核对。不可编译的变异记为 BUILD ERROR，
永不计为 KILLED。
"""

import hashlib
import os
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(r"D:\WorldCreation")
TARGET = ROOT / ".tmp" / "target-main"
EVIDENCE = ROOT / ".tmp" / "agentfield-mutations"
LOG = EVIDENCE / "summary.txt"

FILES = {
    "mod": ROOT / "crates" / "world-sim" / "src" / "agentfield" / "mod.rs",
    "field": ROOT / "crates" / "world-sim" / "src" / "agentfield" / "field.rs",
    "choice": ROOT / "crates" / "world-sim" / "src" / "agentfield" / "choice.rs",
    "tests": ROOT / "crates" / "world-sim" / "tests" / "agentfield.rs",
}

MUTATIONS = [
    (
        "M1_a_rebellion_becomes_socializing_instead_of_moving",
        "field",
        "            Self::Rebel | Self::Defect => BeingIntent::Move,",
        "            Self::Rebel | Self::Defect => BeingIntent::Socialize,",
    ),
    (
        "M2_the_projection_ignores_the_tags_entirely",
        "field",
        "pub fn derive_intent(tags: &[AffordTag], op: OpKey) -> BeingIntent {\n    old_intent(tags, op).kernel_intent()\n}",
        "pub fn derive_intent(_tags: &[AffordTag], op: OpKey) -> BeingIntent {\n    old_intent(&[], op).kernel_intent()\n}",
    ),
    (
        "M3_the_capability_gate_is_removed",
        "choice",
        "            if afford < MIN_AFFORD_BP {\n                continue;\n            }",
        "            // mutated: what cannot be done is thought of anyway",
    ),
    (
        "M4_the_risk_term_is_dropped_from_the_score",
        "choice",
        "    afford * appeal - (scale - afford) * risk / 2",
        "    afford * appeal",
    ),
    (
        "M5_the_baseline_appeal_is_dropped",
        "choice",
        "    let appeal = i64::from(appeal_bp) + i64::from(ACTION_BASELINE_BP);",
        "    let appeal = i64::from(appeal_bp);",
    ),
    (
        "M6_the_shortlist_is_cut_before_ranking",
        "choice",
        "    actions.sort_by_key(|action| std::cmp::Reverse(action.score));\n    actions.truncate(MAX_ACTIONS);",
        "    actions.truncate(MAX_ACTIONS);\n    actions.sort_by_key(|action| std::cmp::Reverse(action.score));",
    ),
    (
        "M7_an_actor_with_no_capability_gets_a_fabricated_fallback",
        "choice",
        "pub fn best_action(drives: &Drives, caps: &Caps) -> Option<Action> {\n    generate_actions(drives, caps).into_iter().next()\n}",
        "pub fn best_action(drives: &Drives, caps: &Caps) -> Option<Action> {\n    generate_actions(drives, caps)\n        .into_iter()\n        .next()\n        .or(Some(Action {\n            object: ObjKey::SelfGround,\n            op: OpKey::Hold,\n            intent: BeingIntent::Idle,\n            afford_bp: 5_000,\n            appeal_bp: 0,\n            score: 0,\n        }))\n}",
    ),
    (
        "M8_every_object_has_the_same_openness",
        "choice",
        "pub const fn openness(object: ObjKey) -> i32 {\n    match object {",
        "pub const fn openness(object: ObjKey) -> i32 {\n    let _ = object;\n    return 6_000;\n    #[allow(unreachable_code)]\n    match object {",
    ),
    (
        "M9_the_tie_break_runs_backwards",
        "choice",
        "    actions.sort_by_key(|action| std::cmp::Reverse(action.score));",
        "    actions.sort_by_key(|action| std::cmp::Reverse(action.score));\n    actions.reverse();",
    ),
]

COMMAND = [
    "cargo",
    "test",
    "-p",
    "world-sim",
    "--lib",
    "--test",
    "agentfield",
    "--",
    "--test-threads=1",
]


def sha(path: pathlib.Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def run_suite(tag: str) -> tuple[bool, str]:
    env = dict(os.environ)
    env["CARGO_TARGET_DIR"] = str(TARGET)
    proc = subprocess.run(COMMAND, cwd=ROOT, capture_output=True, text=True, env=env)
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
        print("the pristine tree is already red; refusing to attribute that to a mutation:")
        print("\n".join(baseline_text.splitlines()[-20:]))
        return 1

    lines = [
        "JOB-0046 agent-field slice — mutation driver",
        f"pristine: {', '.join(f'{k}={v[:16]}' for k, v in digests.items())}",
        f"baseline exit 0: {baseline_ok}",
        "",
    ]
    killed = 0
    survived = []
    build_errors = []
    misses = []
    for label, key, old, new in MUTATIONS:
        path = FILES[key]
        source = pristine[key]
        count = source.count(old)
        if count != 1:
            print(f"{label}: ANCHOR MISS (count={count})")
            lines.append(f"{label}: ANCHOR MISS (count={count})")
            misses.append(label)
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
    lines.append(
        f"KILLED={killed} SURVIVED={len(survived)} BUILD_ERROR={len(build_errors)} MISS={len(misses)}"
    )
    if survived:
        lines.append("survived: " + ", ".join(survived))
    if build_errors:
        lines.append("build errors: " + ", ".join(build_errors))
    if misses:
        lines.append("anchor misses: " + ", ".join(misses))
    LOG.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    print("\n".join(lines))
    return 0 if not survived and not build_errors and not misses else 1


if __name__ == "__main__":
    sys.exit(main())
