"""JOB-0055 inflation slice: five mutations, each must be killed by the integration tests.

The point of this driver is not the count. Two of the mutations target the *wiring* the integration
tests exist for — the levy byte offset and the treasury field — because a unit test that builds its
own payload cannot see either.
"""

import hashlib
import os
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(r"D:\WorldCreation")
TARGET = ROOT / ".tmp" / "target-sub-c"
EVIDENCE = ROOT / ".tmp" / "inflation-mutations"

FILES = {
    "inflation": ROOT / "crates" / "world-sim" / "src" / "inflation.rs",
    "tests": ROOT / "crates" / "world-sim" / "tests" / "inflation.rs",
}

MUTATIONS = [
    (
        "M1_the_levy_is_read_from_the_wrong_offset",
        "inflation",
        "pub const LEVY_OFFSET: usize = 24;",
        "pub const LEVY_OFFSET: usize = 16;",
    ),
    (
        "M2_the_treasury_is_not_part_of_the_supply",
        "inflation",
        "        treasury: state.polity.treasury,",
        "        treasury: Money::ZERO,",
    ),
    (
        "M3_a_negative_levy_is_subtracted",
        "inflation",
        "        if levy <= 0 {",
        "        if levy == 0 {",
    ),
    (
        "M4_the_index_divides_by_grams_instead_of_kilograms",
        "inflation",
        "    let numerator = i128::from(money.get().max(0)) * i128::from(BP_SCALE) * grams_per_kilogram;",
        "    let numerator = i128::from(money.get().max(0)) * i128::from(BP_SCALE);",
    ),
    (
        "M5_an_unknown_index_is_reported_as_zero",
        "inflation",
        "    if grams <= 0 {\n        return None;\n    }",
        "    if grams <= 0 {\n        return Some(0);\n    }",
    ),
]

COMMAND = [
    "cargo",
    "test",
    "-p",
    "world-sim",
    "--lib",
    "--test",
    "inflation",
    "--",
    "--test-threads=1",
]


def sha(path: pathlib.Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def run_suite(tag: str):
    env = dict(os.environ)
    env["CARGO_TARGET_DIR"] = str(TARGET)
    proc = subprocess.run(COMMAND, cwd=ROOT, capture_output=True, text=True, env=env)
    text = proc.stdout + proc.stderr
    (EVIDENCE / f"{tag}.txt").write_text(text, encoding="utf-8", newline="\n")
    return proc.returncode == 0, text


def main() -> int:
    EVIDENCE.mkdir(parents=True, exist_ok=True)
    pristine = {k: p.read_text(encoding="utf-8") for k, p in FILES.items()}
    digests = {k: sha(p) for k, p in FILES.items()}
    for key, digest in digests.items():
        print(f"pristine {key} = {digest[:16]}")

    ok, text = run_suite("baseline")
    print(f"baseline exit 0: {ok}")
    if not ok:
        print("\n".join(text.splitlines()[-20:]))
        return 1

    lines = [
        "JOB-0055 inflation slice — mutation driver",
        f"pristine: {', '.join(f'{k}={v[:16]}' for k, v in digests.items())}",
        f"baseline exit 0: {ok}",
        "",
    ]
    killed = survived = build_errors = misses = 0
    for label, key, old, new in MUTATIONS:
        path = FILES[key]
        source = pristine[key]
        if source.count(old) != 1:
            print(f"{label}: ANCHOR MISS")
            lines.append(f"{label}: ANCHOR MISS")
            misses += 1
            continue
        try:
            path.write_text(source.replace(old, new), encoding="utf-8", newline="\n")
            ok, text = run_suite(label)
            if ok:
                print(f"{label}: SURVIVED")
                lines.append(f"{label}: SURVIVED")
                survived += 1
            elif "error[" in text or "error: could not compile" in text:
                print(f"{label}: BUILD ERROR")
                lines.append(f"{label}: BUILD ERROR")
                build_errors += 1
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

    ok, _ = run_suite("post-restore")
    lines.append(f"post-restore exit 0: {ok}")
    lines.append("")
    lines.append(
        f"KILLED={killed} SURVIVED={survived} BUILD_ERROR={build_errors} MISS={misses}"
    )
    (EVIDENCE / "summary.txt").write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    print("\n".join(lines))
    return 0 if survived == 0 and build_errors == 0 and misses == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
