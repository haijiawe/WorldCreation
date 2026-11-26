"""JOB-0045 变异驱动器：industry 片。

每轮：从 pristine 原文恢复 → 施加一处变异 → 跑快速套件（`world-sim --lib industry` 加
`--test industry`）→ `finally` 还原 → 按 SHA-256 核对。不可编译的变异记为 BUILD ERROR，
永不计为 KILLED：编译不过的变体什么也证明不了。
"""

import hashlib
import os
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(r"D:\WorldCreation")
TARGET = ROOT / ".tmp" / "target-main"
EVIDENCE = ROOT / ".tmp" / "industry-mutations"
LOG = EVIDENCE / "summary.txt"

FILES = {
    "mod": ROOT / "crates" / "world-sim" / "src" / "industry" / "mod.rs",
    "power": ROOT / "crates" / "world-sim" / "src" / "industry" / "power.rs",
    "workshop": ROOT / "crates" / "world-sim" / "src" / "industry" / "workshop.rs",
    "invention": ROOT / "crates" / "world-sim" / "src" / "industry" / "invention.rs",
    "system": ROOT / "crates" / "world-sim" / "src" / "systems" / "industry_system.rs",
    "tests": ROOT / "crates" / "world-sim" / "tests" / "industry.rs",
}

MUTATIONS = [
    (
        "M1_the_technology_gate_is_removed",
        "system",
        "        if !cx\n            .state\n            .civilization\n            .discovered\n            .contains(&TechNode::SteamPower)\n        {\n            return Ok(());\n        }",
        "        // mutated: the technology gate is gone",
    ),
    (
        "M2_the_resource_gate_is_removed",
        "workshop",
        "    if entry.food_stock.get() < crate::industry::MIN_FOOD_FOR_WORKSHOP {\n        return false;\n    }",
        "    // mutated: the food gate is gone",
    ),
    (
        "M3_the_power_price_is_never_charged",
        "system",
        "    if inventions.count() < industry::inventions_required_for(power.current()) {\n        return Ok(());\n    }",
        "    // mutated: the invention price is not charged",
    ),
    (
        "M4_the_year_gate_drops_the_day_gate",
        "system",
        "        if crate::culture::day_of_year(cx.state, now) != 0\n            || !crate::tick::is_first_tick_of_day(cx.state, now)\n        {\n            return Ok(());\n        }",
        "        if crate::culture::day_of_year(cx.state, now) != 0 {\n            return Ok(());\n        }",
    ),
    (
        "M5_a_workshop_hangs_off_the_world_instead_of_its_location",
        "system",
        "        push(out, &kinds.founded, location, built.to_payload());",
        "        push(\n            out,\n            &kinds.founded,\n            crate::politics::world_subject(cx.state).unwrap_or(location),\n            built.to_payload(),\n        );",
    ),
    (
        "M6_a_rung_may_be_climbed_backwards",
        "power",
        "        if rung.level <= self.current() {\n            return false;\n        }",
        "        // mutated: a rung may be re-filed or reversed",
    ),
    (
        "M7_the_invention_ceiling_is_ignored",
        "invention",
        "        if self.inventions.len() >= crate::industry::MAX_INVENTIONS\n            && !self\n                .inventions\n                .iter()\n                .any(|entry| entry.invention_id == invention.invention_id)\n        {\n            return false;\n        }",
        "        // mutated: the ceiling is gone",
    ),
    (
        "M8_an_out_of_range_efficiency_is_clamped_instead_of_refused",
        "invention",
        "        if !(MIN_EFFICIENCY_BP..=MAX_EFFICIENCY_BP).contains(&efficiency_bp) {\n            return None;\n        }",
        "        let efficiency_bp = efficiency_bp.clamp(MIN_EFFICIENCY_BP, MAX_EFFICIENCY_BP);",
    ),
    (
        "M9_the_current_rung_is_read_from_the_first_record_not_the_last",
        "power",
        "        self.rungs\n            .last()\n            .map_or(PowerLevel::FIRST, |rung| rung.level)",
        "        self.rungs\n            .first()\n            .map_or(PowerLevel::FIRST, |rung| rung.level)",
    ),
]

COMMAND = [
    "cargo",
    "test",
    "-p",
    "world-sim",
    "--lib",
    "--test",
    "industry",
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
        "JOB-0045 industry slice — mutation driver",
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
