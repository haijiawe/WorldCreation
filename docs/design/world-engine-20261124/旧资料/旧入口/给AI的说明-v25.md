> 已归档：这是旧版本，不要从这里开始读。当前入口是项目根目录的《世界引擎-先看这个.md》。

# AGENTS.md — 世界引擎 agent 入口

> 给后续 agent 读，不是玩家宣传页。先读 `HANDOFF.md`，再按顺序读本文件、`docs/format.md`、`docs/architecture.md`、`docs/status.md`、`docs/design-summary.md`、`contracts/manifest.json`。

## 1. 项目目标

把“世界引擎”做成真实地球/宇宙的**分层 1:1 底座**：按 seed 生成物理自洽的宇宙、星系、恒星、行星系统、行星、地表、文明、行为、逻辑、市场、基础设施、健康生态。

**不是最小世界。** 不允许用“有字段/有卡片/有场景”冒充“有机制/可计算/跑通”。

## 2. 当前真实状态

- 设计：v21 已收口，144 系统格 **0 D0 / 60 D1 / 40 D2 / 0 D3 / 44 NA**；行为格 **107 D1 / 0 P / 0 N / 37 NA**。
- 代码：`worldsim-p0` 是 **P0.4 垂直切片**，不是完整 M0–M6。
  - 5×5 抽象地块、5 个 NPC、365 天、市场、账本、生态、规则智能体。
  - 10 km² 水文切片（1000 格 × 100 m），按 25×40 子流域映射进 5×5 每格，默认 `watershed_mode="grid"`。
  - 产流系数用真实 Alptal/Erlenbach 48 年数据校准：**0.735**（事件 A 校验 0.755）。
  - **26 项测试通过**。
- **D3 全局仍是 0**：没有完整真实数据入库、没有 100 智能体、没有多人/模组。M2 只校准了产流系数，`share`、`cap`、空间映射仍未校准。

## 3. 不可违背的规则

1. **同 seed 必须同摘要、同 metrics。** 不要引入未受控的随机源。
2. **所有资源变化必须过 Ledger。** 保护账户（`npc:`/`cell:`/`market:`/`government:`）不允许负值。
3. **定居点必须在最低点（河谷）**，不是几何中心；否则水往低处流，井只出不进。
4. **口渴/饥饿触发喝/吃**，不能写成“库存 > 0 才行动”；否则库存归零时必然死亡。
5. **水文口径**：入渗 = 降雨 − 径流，ET 从土壤扣；否则水量平衡是假闭合。
6. **REAL / SEEDED / HYBRID 必须分开标记。** 程序化补值不能冒充实测。
7. **2D 状态权威，2.5D 主表现，3D 可选只读。**
8. **设计值与校准值分离。** `DESIGN_RUNOFF_COEFF=0.53` 只是对照；默认必须是 `CALIBRATED_RUNOFF_COEFF=0.735`。
9. **不许说“世界完整了”。** 只有测试、守恒、校准和回放都过，才能升级深度。

## 4. 先跑什么

```bash
cd worldsim-p0
python3 -m unittest discover -s tests -v   # 26/26
python3 tools/calibrate.py                 # 真实数据校准报告
python3 run_slice.py                       # 三场景 + 10 km² 水文 + 第 365 天快照
```

产出：

- `out/calibration.json` / `out/calibration.md`：校准统计与边界。
- `out/p0_report.json`：机器可读运行报告（含三场景、水文、确定性）。
- `out/state_day365.json`：第 365 天状态快照（25 格 + 5 NPC + 市场 + 账本 + 事件日志）。
- `out/p0_report.md`：人读摘要。

## 5. 文档格式

- **主交付：Markdown。** `HANDOFF.md`、`AGENTS.md`、`docs/*.md` 是后续 agent 的稳定入口，不依赖飞书。
- **机器契约：JSON。** `contracts/*.schema.json`、`out/*.json` 可程序校验。
- **代码即契约：** `worldsim/*.py` + `tests/*.py` 是最终事实；文档和代码冲突时以测试和可运行代码为准，并回写文档。
- **真实数据：** `data/real/`，原始文件 + `README.md` 的 provenance；派生的 `alptal_annual.csv` 与 `studibach_event_a.json` 可复算。
- **飞书 docx：可选人读镜像。** 完整设计原文在飞书到 v23；v24/v25 只有 Markdown；agent 交接不需要先读飞书。

## 6. 修改代码时的最小验收

- 改任何资源逻辑：必须补 `Ledger` 守恒/负库存测试。
- 改 NPC 决策：必须跑 normal 365 天，确认 5/5 存活；再跑 drought/epidemic。
- 改水文：必须确认 `rain = runoff + ET + Δsoil + deep`，误差 ≤ 0.01 mm。
- 改产流系数/校准：必须重跑 `tools/calibrate.py`，更新 `out/calibration.*` 与 `docs/reports/v25-calibration.md`。
- 改输出结构：必须同步更新 `contracts/*.schema.json`，并跑 schema 校验。
- 新增“世界层”：必须同时写状态、过程、输出、守恒/边界、失败/验收；只加字段不算完成。

## 7. 不要做

- 不要把 5×5 说成 1:1 地球。
- 不要用“设计级 D2”冒充“已校准”。
- 不要用“一个瑞士流域”冒充“全球校准”。
- 不要用 `0.735` 冒充整个水文图已校准；`share`、`cap`、25×40 均匀切块仍是 P0 抽象。
- 不要把 `out/` 的旧结果当新结果；每次先重跑。
- 不要在没有测试的情况下改 NPC 生存逻辑。
