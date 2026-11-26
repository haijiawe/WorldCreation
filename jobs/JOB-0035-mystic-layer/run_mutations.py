#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""JOB-0035 变异台：每条变异独立编译、独立跑、按字节还原（SHA-256 核对）。

纪律（照 jobs/JOB-0034-training-growth/run_mutations.py）：

1. 每条变异只改**一处**（`old` 必须在文件里恰好出现一次，否则中止，不猜）。
2. 改完立刻跑对应测试；无论成败，`finally` 里按**原始字节**还原。
3. 还原后用 SHA-256 与原始字节双重核对，任何一条不符即 exit 1。
4. 跑变异之前先跑一次**未变异**的同名过滤，必须 1 passed——否则「过滤没命中任何
   测试」会被误读成「变异被杀死」。
5. 变异若 exit 0（测试没抓到），记为 `survived` 并 exit 3：存活变异等于没人守。
6. 原始失败文本、变异后的源码、还原记录全部落盘到 `_mutations/`，供 verification.md 引用。

用法：`python jobs/JOB-0035-mystic-layer/run_mutations.py`
"""

from __future__ import annotations

import hashlib
import json
import os
import re
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path

if hasattr(sys.stdout, "reconfigure"):
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")

REPO = Path(r"D:\WorldCreation")
JOB_DIR = REPO / "jobs" / "JOB-0035-mystic-layer"
OUT_DIR = JOB_DIR / "_mutations"
TARGET_DIR = r"D:\WorldCreation\.tmp\target-mystic"
FATE = "crates/fate-engine/src/mystic"


@dataclass(frozen=True)
class Mutation:
    """一条变异：改一处、跑一个测试、记一份证据。"""

    ident: str
    title: str
    capability: str
    relative: str
    old: str
    new: str
    test_target: str
    filter: str


MUTATIONS: list[Mutation] = [
    Mutation(
        ident="m1-realm-polarity",
        title="把 realm_of 的比较方向翻成 <=（修为越多境界越低）",
        capability="CAP-070 境界单调",
        relative=f"{FATE}/cultivation.rs",
        old="        if cultivation_units >= REALM_THRESHOLDS[candidate.index()] {",
        new="        if cultivation_units <= REALM_THRESHOLDS[candidate.index()] {",
        test_target="mystic_cultivation",
        filter="realm_of_never_decreases_as_units_grow",
    ),
    Mutation(
        ident="m2-realm-threshold-flat",
        title="把筑基门槛从 10_000 压到 1_000（阈值表不再严格递增）",
        capability="CAP-070 境界单调",
        relative=f"{FATE}/cultivation.rs",
        old="    10_000,",
        new="    1_000,",
        test_target="mystic_cultivation",
        filter="realm_ladder_is_closed_and_strictly_increasing",
    ),
    Mutation(
        ident="m3-cost-ceiling",
        title="把最高一档突破代价从 250/200/150 抬到 400/300/200（合计 900 > 上界 600）",
        capability="CAP-070 突破代价上限",
        relative=f"{FATE}/cultivation.rs",
        old="        health_milli: 250,\n        fortune_milli: 200,\n        spirit_milli: 150,",
        new="        health_milli: 400,\n        fortune_milli: 300,\n        spirit_milli: 200,",
        test_target="mystic_cultivation",
        filter="every_breakthrough_cost_stays_within_its_ceiling",
    ),
    Mutation(
        ident="m4-cooldown-off",
        title="把 evaluate 的冷却分支短路掉（天谴可在冷区内连发）",
        capability="CAP-072 触发冷却",
        relative=f"{FATE}/backlash.rs",
        old="        if let Some(remaining) = self.cooldown_remaining(rule, tick) {",
        new="        if let Some(remaining) = self.cooldown_remaining(rule, tick).filter(|_| false) {",
        test_target="mystic_backlash",
        filter="cooldown_blocks_every_reroll_inside_the_window",
    ),
    Mutation(
        ident="m5-myth-audit-off",
        title="把神话层的 echo 审计短路掉（事实被改写也报 OK）",
        capability="CAP-072 历史事实不可篡改",
        relative=f"{FATE}/history.rs",
        old="            if !myth.echo.matches(fact) {",
        new="            if !myth.echo.matches(fact) && false {",
        test_target="mystic_history",
        filter="audit_detects_a_rewritten_fact",
    ),
    Mutation(
        ident="m6-prophecy-audit-off",
        title="把预言层的 echo 审计短路掉（事实被改写也报 OK）",
        capability="CAP-071 预言不篡改历史",
        relative=f"{FATE}/history.rs",
        old="            if !prophecy.echo.matches(fact) {",
        new="            if !prophecy.echo.matches(fact) && false {",
        test_target="mystic_history",
        filter="audit_detects_a_rewritten_fact",
    ),
    Mutation(
        ident="m7-divination-moment-blind",
        title="把时刻的四个分量从派生种子里抹成 0（占卜对时刻不再敏感）",
        capability="CAP-071 占卜结果可复现",
        relative=f"{FATE}/divination.rs",
        old=(
            "        moment.year as i64 as u64,\n"
            "        moment.month as i64 as u64,\n"
            "        moment.day as i64 as u64,\n"
            "        moment.hour as i64 as u64,"
        ),
        new="        0,\n        0,\n        0,\n        0,",
        test_target="mystic_divination",
        filter="every_input_component_changes_the_derived_seed",
    ),
    Mutation(
        ident="m8-karma-credit-skew",
        title="让贷方记 amount-1（借贷不再等额，业力凭空少一毫）",
        capability="CAP-071 因果账目守恒",
        relative=f"{FATE}/karma.rs",
        old="            credit_milli: amount_milli,",
        new="            credit_milli: amount_milli.saturating_sub(1),",
        test_target="mystic_karma",
        filter="two_sides_stay_equal_across_a_busy_ledger",
    ),
]

SUMMARY_RE = re.compile(r"test result: (\w+)\. (\d+) passed; (\d+) failed")


def sha256_of_bytes(payload: bytes) -> str:
    return hashlib.sha256(payload).hexdigest()


def run_cargo_test(target: str, filter_text: str) -> tuple[int, str]:
    env = dict(os.environ)
    env["CARGO_TARGET_DIR"] = TARGET_DIR
    command = ["cargo", "test", "-p", "fate-engine", "--test", target]
    if filter_text:
        command.append(filter_text)
    completed = subprocess.run(
        command,
        cwd=str(REPO),
        env=env,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
    )
    return completed.returncode, (completed.stdout or "") + (completed.stderr or "")


def main() -> int:
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    rows: list[dict[str, object]] = []
    failures: list[str] = []

    for mutation in MUTATIONS:
        path = REPO / mutation.relative
        before_bytes = path.read_bytes()
        before_sha = sha256_of_bytes(before_bytes)
        original_text = before_bytes.decode("utf-8")

        occurrences = original_text.count(mutation.old)
        if occurrences != 1:
            print(
                f"[abort] {mutation.ident}: old 片段在 {mutation.relative} 出现 "
                f"{occurrences} 次（必须恰好 1 次）",
                file=sys.stderr,
            )
            return 2

        # 先证明这条过滤在未变异时是绿的，且真的命中了测试。
        base_code, base_output = run_cargo_test(mutation.test_target, mutation.filter)
        base_match = SUMMARY_RE.search(base_output)
        base_passed = int(base_match.group(2)) if base_match else -1
        if base_code != 0 or base_passed < 1:
            print(
                f"[abort] {mutation.ident}: 未变异基线不是绿的"
                f"（exit {base_code}, passed {base_passed}）",
                file=sys.stderr,
            )
            (OUT_DIR / f"{mutation.ident}.baseline.txt").write_text(
                f"[exit code: {base_code}]\n{base_output}", encoding="utf-8", newline="\n"
            )
            return 2

        mutated_text = original_text.replace(mutation.old, mutation.new, 1)
        mutated_bytes = mutated_text.encode("utf-8")
        mutated_sha = sha256_of_bytes(mutated_bytes)

        code = -1
        output = ""
        try:
            path.write_bytes(mutated_bytes)
            code, output = run_cargo_test(mutation.test_target, mutation.filter)
        finally:
            path.write_bytes(before_bytes)

        after_bytes = path.read_bytes()
        after_sha = sha256_of_bytes(after_bytes)
        restored = after_bytes == before_bytes and after_sha == before_sha

        match = SUMMARY_RE.search(output)
        passed = int(match.group(2)) if match else -1
        failed = int(match.group(3)) if match else -1

        (OUT_DIR / f"{mutation.ident}.mutated.rs").write_text(
            mutated_text, encoding="utf-8", newline="\n"
        )
        (OUT_DIR / f"{mutation.ident}.cargo_test.txt").write_text(
            f"[exit code: {code}]\n{output}", encoding="utf-8", newline="\n"
        )
        (OUT_DIR / f"{mutation.ident}.restore.txt").write_text(
            "\n".join(
                [
                    f"file: {mutation.relative}",
                    f"before_sha256: {before_sha}",
                    f"mutated_sha256: {mutated_sha}",
                    f"after_sha256: {after_sha}",
                    f"byte_identical: {after_bytes == before_bytes}",
                    f"restored: {restored}",
                    "",
                ]
            ),
            encoding="utf-8", newline="\n",
        )

        killed = code != 0
        rows.append(
            {
                "ident": mutation.ident,
                "title": mutation.title,
                "capability": mutation.capability,
                "file": mutation.relative,
                "target": mutation.test_target,
                "filter": mutation.filter,
                "exit_code": code,
                "passed": passed,
                "failed": failed,
                "killed": killed,
                "restored": restored,
                "before_sha256": before_sha,
                "after_sha256": after_sha,
            }
        )
        print(
            f"[{'killed' if killed else 'SURVIVED'}] {mutation.ident}"
            f" exit={code} passed={passed} failed={failed} restored={restored}"
        )
        if not restored:
            failures.append(f"{mutation.ident}: 还原失败（{after_sha} != {before_sha}）")
        if not killed:
            failures.append(f"{mutation.ident}: 变异存活（测试未抓到）")

    (OUT_DIR / "summary.json").write_text(
        json.dumps(rows, ensure_ascii=False, indent=2), encoding="utf-8", newline="\n"
    )

    lines = [
        "| # | 变异 | 改了什么 | 抓它的测试 | exit | 失败数 | 还原 |",
        "| --- | --- | --- | --- | --- | --- | --- |",
    ]
    for index, row in enumerate(rows, start=1):
        lines.append(
            f"| {index} | `{row['ident']}` | {row['title']} | "
            f"`{row['filter']}` | {row['exit_code']} | {row['failed']} | {row['restored']} |"
        )
    (OUT_DIR / "summary.md").write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    print("\n".join(lines))

    if failures:
        print("\n".join(f"[fail] {item}" for item in failures), file=sys.stderr)
        return 1 if any("还原失败" in item for item in failures) else 3
    return 0


if __name__ == "__main__":
    raise SystemExit(main())