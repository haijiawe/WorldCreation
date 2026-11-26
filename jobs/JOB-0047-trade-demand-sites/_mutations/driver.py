"""JOB-0047 变异驱动器：贸易需求侧。

每轮：从 pristine 原文恢复 → 施加一处变异 → 跑快速套件（`world-sim --lib trade` 加
`--test trade`）→ `finally` 还原 → 按 SHA-256 核对。
"""

import hashlib
import os
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(r"D:\WorldCreation")
TARGET = ROOT / ".tmp" / "target-main"
EVIDENCE = ROOT / ".tmp" / "trade-mutations"
LOG = EVIDENCE / "summary.txt"

FILES = {
    "trade": ROOT / "crates" / "world-sim" / "src" / "systems" / "trade_system.rs",
}

MUTATIONS = [
    (
        "M1_only_markets_are_demand_sites_again",
        "trade",
        "fn demand_sites(state: &WorldState) -> BTreeMap<EntityId, GoodLedger> {\n    let mut sites = market_ledgers(state);",
        "fn demand_sites(state: &WorldState) -> BTreeMap<EntityId, GoodLedger> {\n    let sites = market_ledgers(state);\n    return sites;\n    #[allow(unreachable_code)]\n    let mut sites = BTreeMap::new();",
    ),
    (
        "M2_a_place_with_nobody_is_a_demand_site",
        "trade",
        "        if !sites.contains_key(location) && crate::society::population_at(state, *location) > 0 {",
        "        if !sites.contains_key(location) {",
    ),
    (
        "M3_a_destination_without_a_ledger_is_skipped",
        "trade",
        "            let ledger = ledgers.get(&location).copied().unwrap_or_default();",
        "            let Some(ledger) = ledgers.get(&location).copied() else {\n                continue;\n            };",
    ),
    (
        "M4_every_route_is_one_hop",
        "trade",
        "    let distance = from.counter().abs_diff(to.counter());",
        "    let distance = 0;",
    ),
    (
        "M5_transport_becomes_free",
        "trade",
        "    loss.max(1).min(shipped)",
        "    0",
    ),
    (
        "M6_the_target_stock_is_ignored",
        "trade",
        "    economy::spec(GOOD).map_or(Grams::ZERO, |spec| spec.target_stock)",
        "    Grams::ZERO",
    ),
    (
        "M7_the_levy_is_not_charged",
        "trade",
        "        if totals.levy > Money::ZERO {",
        "        if false {",
    ),
    (
        "M8_the_route_cap_is_ignored",
        "trade",
        "        let shipped = available\n            .min(wanted)\n            .min(MAX_SHIPMENT_PER_ROUTE.get().max(0));",
        "        let shipped = available.min(wanted);",
    ),
]

COMMAND = [
    "cargo",
    "test",
    "-p",
    "world-sim",
    "--lib",
    "--test",
    "trade",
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
        "JOB-0047 trade demand-site slice — mutation driver",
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
