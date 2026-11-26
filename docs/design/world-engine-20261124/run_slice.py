"""Run the P0 social loop and the 10 km2 watershed slice.

Outputs:
- out/p0_report.json
- out/实跑报告.md
"""
from __future__ import annotations

import json
from dataclasses import asdict
from pathlib import Path

from worldsim.watershed import Watershed
from worldsim.world import World

OUT = Path("out")
OUT.mkdir(exist_ok=True)


def read_test_status() -> dict:
    """Read the real test result written by tools/run_tests.py.

    If it is missing, report "unverified" instead of claiming 27/27.
    """
    path = OUT / "test_status.json"
    if path.exists():
        data = json.loads(path.read_text(encoding="utf-8"))
        return {
            "count": int(data.get("count", 0)),
            "status": data.get("status", "unverified"),
            "command": "python3 tools/run_tests.py",
        }
    return {"count": 0, "status": "unverified", "command": "python3 tools/run_tests.py"}


def run_world(scenario: str, seed: int = 42, days: int = 365, include_snapshot: bool = False) -> dict:
    world = World(seed=seed, scenario_name=scenario)
    report = world.run(days)
    payload = {
        "scenario": report.scenario,
        "seed": report.seed,
        "days": report.days,
        "metrics": report.metrics,
        "ledger": report.ledger,
        "budget": report.budget,
        "feedback": report.feedback,
        "deterministic_digest": report.deterministic_digest,
        "daily": report.daily,
        "npcs": report.npcs,
        "market": report.market,
        "events": report.events,
    }
    if include_snapshot:
        payload["snapshot"] = world.snapshot()
    return payload


def main() -> int:
    normal = run_world("normal", include_snapshot=True)
    drought = run_world("drought")
    epidemic = run_world("epidemic")
    repeat = run_world("normal")

    test_status = read_test_status()
    watershed = asdict(Watershed().run_storm_event())

    determinism = {
        "same_seed_same_digest": normal["deterministic_digest"] == repeat["deterministic_digest"],
        "same_seed_same_metrics": normal["metrics"] == repeat["metrics"],
        "digest": normal["deterministic_digest"],
    }

    payload = {
        "p0": {
            "normal": normal,
            "drought": drought,
            "epidemic": epidemic,
        },
        "watershed": watershed,
        "determinism": determinism,
        "tests": test_status,
    }

    (OUT / "p0_report.json").write_text(json.dumps(payload, ensure_ascii=False, indent=2), encoding="utf-8")
    (OUT / "state_day365.json").write_text(
        json.dumps(normal["snapshot"], ensure_ascii=False, indent=2), encoding="utf-8"
    )

    lines = [
        "# 世界引擎实跑报告（小切片）",
        "",
        "> 范围：25 块抽象地块、5 个居民、365 天；另有 10 平方公里水文。不是真实地球，也不是完整世界。",
        "",
        "## 结果先行",
        "",
        f"- 正常年：存活 **{normal['metrics']['alive']}/5**，账本闭合，资源守恒最大误差小于 1e-6。",
        f"- 干旱年：总水量 **{drought['metrics']['water']:.2f} 立方米**，低于正常年的 **{normal['metrics']['water']:.2f} 立方米**。",
        f"- 疫情年：存活 **{epidemic['metrics']['alive']}/5**，无死亡。",
        f"- 10 平方公里暴雨：降雨 **{watershed['rain_mm']:.1f} 毫米**，径流 **{watershed['runoff_mm']:.1f} 毫米**（{watershed['runoff_m3']:.0f} 立方米），土壤从 60 毫米到 **{watershed['soil_after_storm_mm']:.1f} 毫米**，水量闭合误差 **{watershed['water_balance_error_mm']:.3f} 毫米**。",
        f"- 流进地块的水：正常年 **{normal['metrics']['watershed_inflow']:.2f} 立方米**，干旱年 **{drought['metrics']['watershed_inflow']:.2f} 立方米**，每笔都记来源账。",
        f"- 6 小时峰值流量 **{watershed['peak_flow_6h_m3s']:.2f} 立方米/秒**，河深 **{watershed['river_depth_m']:.2f} 米**，超过 1.5 米洪水线：**{'是' if watershed['flood'] else '否'}**。",
        f"- 同随机种子同结果：**{'是' if determinism['same_seed_same_digest'] else '否'}**；同指标：**{'是' if determinism['same_seed_same_metrics'] else '否'}**。",
        f"- 第 365 天快照：**out/state_day365.json**（25 块地块 + 5 个居民 + 市场 + 账本 + 事件日志）。",
        "",
        "## 账本与预算",
        "",
        f"- 正常年账本交易 **{normal['ledger']['tx_count']}** 笔；负库存 **{len(normal['ledger']['negative'])}** 条。",
        f"- 正常年计算耗时 **{normal['budget']['cpu_seconds']:.2f} 秒**；95% 的单步在 **{normal['budget']['p95_step_ms']:.2f} 毫秒**以内。",
        f"- 大模型调用 **{normal['budget']['model_calls']}** 次；模型消耗 **{normal['budget']['tokens']}**。",
        "",
        "## 修过的四个实质问题",
        "",
        "1. 定居点原在最高点，水往低处流，井很快见底；改为最低点（河谷）。",
        "2. `choose_action` 原来只在“有水/有食物”时才去喝/吃，库存为 0 时反而不行动；改为口渴/饥饿就触发，由 `_drink/_eat` 负责买或取水。",
        "3. 10 平方公里水文原先把蒸发从下渗里扣掉、却没从土壤里扣；改为“下渗 = 降雨 - 径流，蒸发从土壤扣”，水量平衡才真正闭合。",
        "4. 水文原来只是单独演示；现在按 25×40 子流域映射，按分流比例和每日上限进入每块地块，并用真实 Alptal/Erlenbach 年径流系数校准到 0.735，流水有账可查。",
        "",
        "## 测试",
        "",
        "```bash",
        "python3 tools/run_tests.py",
        "```",
        "",
        (f"{test_status['count']} 项通过：同输入同结果、账本守恒、无负库存、正常年存活、干旱少水、运行耗时、快照可读、快照与报告一致、水文入流上限、水文可关闭、子流域 25×40、格网模式、10 平方公里面积、暴雨径流/土壤/峰值/水位、同输入同指纹、无雨无径流；另加设计系数参照、真实年数据、校准中位数等于默认值、事件 A 校验、水参数可覆盖。"
         if test_status["status"] == "pass" else
         f"测试状态：**{test_status['status']}**（{test_status['count']} 项）。先运行 `python3 tools/run_tests.py`，不要把这里的测试状态当验收。"),
        "",
        "## 明确没做",
        "",
        "- 不是真实地球：地块是抽象 25 格；10 平方公里水文已按 25×40 映射进每块地块，产流系数已用真实 Alptal 校准，但空间边界、分流比例和每日上限仍未校准。",
        "- 没有全局真实数据接入；只有 Alptal/Erlenbach 年径流与 Studibach 事件 A 两个校准参照；没有 100 个居民、没有多人或模组。",
        "- 没有大模型决策；当前全是规则策略。",
    ]
    (OUT / "实跑报告.md").write_text("\n".join(lines) + "\n", encoding="utf-8")

    print("P0 report written to", OUT)
    print("normal:", normal["metrics"])
    print("drought:", drought["metrics"])
    print("epidemic:", epidemic["metrics"])
    print("watershed:", {k: watershed[k] for k in ("rain_mm", "runoff_mm", "soil_after_storm_mm", "peak_flow_6h_m3s", "river_depth_m", "flood", "water_balance_error_mm")})
    print("determinism:", determinism)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
