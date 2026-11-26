"""JOB-0048 变异驱动器：事件日志保留策略。"""

import hashlib
import os
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(r"D:\WorldCreation")
TARGET = ROOT / ".tmp" / "target-main"
EVIDENCE = ROOT / ".tmp" / "retention-mutations"
LOG = EVIDENCE / "summary.txt"

FILES = {
    "retention": ROOT / "crates" / "world-sim" / "src" / "retention.rs",
    "session": ROOT / "crates" / "world-sim" / "src" / "session.rs",
}

MUTATIONS = [
    (
        "M1_the_default_kind_becomes_droppable",
        "retention",
        "        // `calendar.day_boundary` is deliberately NOT derived: the calendar is the one fact a\n        // reader needs in order to date everything else, and it is cheap — one event a day.\n        _ => Retention::Durable,",
        "        _ => Retention::Derived,",
    ),
    (
        "M2_the_contact_graph_kind_becomes_durable",
        "retention",
        '        "being.contact" => Retention::Derived,',
        '        "being.contact" => Retention::Durable,',
    ),
    (
        "M3_every_kind_is_treated_as_derived",
        "retention",
        "fn derived_kind(kind: &str) -> Option<&'static str> {\n    match kind {\n        \"being.contact\" => Some(\"being.contact\"),\n        \"narrative.tick_digest\" => Some(\"narrative.tick_digest\"),\n        _ => None,\n    }\n}",
        "fn derived_kind(kind: &str) -> Option<&'static str> {\n    let _ = kind;\n    Some(\"being.contact\")\n}",
    ),
    (
        "M4_prune_keeps_the_oldest_instead_of_the_newest",
        "retention",
        "    for event in state.narrative.events.iter().rev() {\n        let Some(kind) = derived_kind(event.kind().as_str()) else {\n            kept.push(event.clone());\n            continue;\n        };\n        let count = budget.entry(kind).or_insert(0);\n        *count += 1;\n        if *count <= keep {\n            kept.push(event.clone());\n        }\n    }\n    kept.reverse();",
        "    for event in state.narrative.events.iter() {\n        let Some(kind) = derived_kind(event.kind().as_str()) else {\n            kept.push(event.clone());\n            continue;\n        };\n        let count = budget.entry(kind).or_insert(0);\n        *count += 1;\n        if *count <= keep {\n            kept.push(event.clone());\n        }\n    }",
    ),
    (
        "M5_pruning_renumbers_the_sequence",
        "retention",
        "    kept.reverse();\n    state.narrative.events = kept;\n    executed",
        "    kept.reverse();\n    state.narrative.events = kept;\n    state.narrative.next_sequence = world_domain::EventSequence::FIRST;\n    executed",
    ),
    (
        "M6_prune_is_not_idempotent",
        "retention",
        "    let executed = plan(&state.narrative.events, keep);\n    if executed.is_noop() {\n        return executed;\n    }",
        "    let executed = plan(&state.narrative.events, keep.saturating_sub(1));",
    ),
    (
        "M7_the_session_never_prunes",
        "session",
        "        crate::retention::prune(&mut working, crate::retention::DERIVED_KEEP);\n        self.world = working;\n        if !landed_changes.is_empty() {",
        "        self.world = working;\n        if !landed_changes.is_empty() {",
    ),
    (
        "M8_an_empty_budget_still_keeps_everything",
        "retention",
        "        if *count <= keep {",
        "        if *count <= keep.max(1) {",
    ),
]

COMMAND = [
    "cargo",
    "test",
    "-p",
    "world-sim",
    "--lib",
    "--test",
    "retention",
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
        print("\n".join(baseline_text.splitlines()[-20:]))
        return 1

    lines = [
        "JOB-0048 retention slice — mutation driver",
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
