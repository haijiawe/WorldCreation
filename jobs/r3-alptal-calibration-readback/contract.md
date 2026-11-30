# r3-alptal-calibration-readback 契约

## 1. 身份与状态

- job_id：`r3-alptal-calibration-readback`
- 状态：done（2026-11-28）
- owner：lead
- 开始日期：2026-11-28
- 依赖 job / 外部决策：R3（`docs/13` §R3）、设计包 `docs/design/world-engine-20261124/data/real/`、EnviDat DOI `10.16904/envidat.380` 与 `10.16904/envidat.310`
- 是否可与其他 job 并行：yes（只碰 `world-hydro` 的测试与校准说明，不动 `world-sim`、不改 schema、不改金样）
- 并行时不会触碰的其他 owned paths：`crates/world-sim/**`、`tests/world-golden/**`、`tests/population/**`

## 2. 目标

把设计包里唯一一份真实校准数据（Alptal/Erlenbach 48 个完整水文年 + Studibach 事件 A）接进 `world-hydro` 的测试，证明 `ALPTAL_RUNOFF_PPM = 0.735` 是从数据算出来的，而不是手抄的；同时把“第一世界以现实世界为参照”作为已确认的设计原则记进 `docs/09` 与 `docs/13`。

### 对应 capability / 设计格

- 不新增 `CAP-*`；对应设计格 `S5/E3`、`S6/E3`、`S7/E3` 的校准证据列（只补证据，不升 D 级）。
- 目标 D 级：**D2 不变**。理由：真实数据只覆盖产流系数，年降雨、流域面积、取水许可、需求仍是设计默认；85 mm 设计暴雨是外推，不是实测回放。

### 非目标

- 不改 `RAIN_MM` / `RAIN_CHANCE_PER_MILLE`，不改水账、食物、人口、金样。
- 不把 `ALPTAL_RUNOFF_PPM` 改值；它已经是 48 年中位数。
- 不声称 `world-hydro` 或 `S5/E3` 已是 D3。
- 不复制原始 XLSX；只复制设计包已生成的派生层 CSV/JSON。

## 3. 范围与所有权

### Owned paths

```text
crates/world-hydro/tests/calibration_data.rs
crates/world-hydro/tests/data/alptal_annual.csv
crates/world-hydro/tests/data/studibach_event_a.json
crates/world-hydro/tests/data/README.md
crates/world-hydro/Cargo.toml
crates/world-hydro/CALIBRATION.md
docs/09-open-decisions.md
docs/13-world-engine-core-rewrite.md
docs/14-execution-spec-v2.md
jobs/r3-alptal-calibration-readback/**
```

### Forbidden paths

```text
crates/world-sim/**
tests/world-golden/**
tests/population/**
docs/15-144-grid-audit.csv
docs/design/world-engine-20261124/**   （只读来源，不改）
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：no
- 是否改变默认数值：no

## 4. 输入与约束

- 必读：`crates/world-hydro/CALIBRATION.md`、`crates/world-hydro/src/calibration.rs`、`crates/world-hydro/tests/basin.rs`、设计包 `data/real/README.md` 与 `out/calibration.json`。
- 当前数据版本：`SchemaVersion` 25、`GeneratorVersion` 4。
- 不可违反的不变量：测试只读数据，不把设计包的 Python 结果当成本仓结果；`ALPTAL_RUNOFF_PPM` 保持 735,000 ppm。
- 未决事项：R11b 的默认日降雨重标（80 mm × 35% = 10,220 mm/年 vs Alptal 约 2,300 mm/年）仍待产品决定，本批不做。

> **R11b 后记（2026-11-28）**：「80 mm × 35% = 10,220 mm/年」是错误口径——80 mm 是 `world-hydro` 的暴雨情景，不是 `world-sim` 的日雨。旧默认实际是 350‰ / 40 mm、年雨 2,618.875 mm，只比 Alptal 高 14.0%；R11b 已改成 572‰ / 21 mm。本契约保留原文作为当时事实。

## 5. 设计摘要

- 模块与依赖边：`world-hydro` 是叶子 crate，只依赖 `world-domain` 与 `serde`；测试新增 `serde_json` dev-dependency，不进入生产依赖。
- 状态写者：无。
- 新命令/事件/proposal：无。
- 失败与降级：数据缺失或列数不符时测试直接失败，不静默跳过。
- 回滚：删测试与数据目录、还原 `Cargo.toml`/`CALIBRATION.md`/文档。

### 行为提取表

| 来源证据 | 可观察行为 | 新契约/规则 | 测试 |
|---|---|---|---|
| 设计包 `alptal_annual.csv`（48 年） | 中位数 0.735、均值 0.732、P10–P90 0.643–0.815 | `ALPTAL_RUNOFF_PPM` 必须等于数据中位数 | `calibration_data.rs` |
| 设计包 `studibach_event_a.json` | 7.8 mm 降雨 / 5.89 mm 直接径流 / 0.7551 | 事件 A 与年中位数差 < 0.05 | `calibration_data.rs` |
| 设计包 `out/calibration.json` | 原设计 0.53、校准 0.735、delta 0.205 | 只读对照，不改默认 | `CALIBRATION.md` |

## 6. 测试与验收

### 必须新增/更新

- 正向：数据完整、中位数等于常数、事件 A 落在年尺度带内。
- 边界/失败：缺列、年数不足、系数越界都应让测试失败（用断言实现，不造坏数据文件）。
- 确定性/golden：不改。
- 回放/存档：不改。
- 权限/安全：无。
- UI/E2E：无。
- 性能：无。

### 验收命令（从仓库根运行）

```text
cargo test -p world-hydro --test calibration_data
cargo test -p world-hydro
cargo fmt --check
node jobs/grid-audit-v2/verify-grid-audit.mjs
git diff --check
```

每项记录真实退出码。

### 完成定义

- 两个数据文件在 `crates/world-hydro/tests/data/`，来源与派生方法写进 `README.md`。
- 测试从数据算出中位数 = `ALPTAL_RUNOFF_PPM`，并校验事件 A。
- `CALIBRATION.md` 明确「数据已回读，但仍不是 D3」及原因。
- `docs/09` 记录「第一世界现实参照、后续世界变化」；`docs/13`/`docs/14` 记录本批与 R11b 待决项。
- 零生产代码改动、零 schema/金样改动。

## 7. 风险与恢复

- 主要风险：把「数据回读」误写成 D3；把设计包的 Python 结果当本仓结果；数据文件与设计包漂移。
- 失败检测：中位数断言失败、事件 A 超差、`cargo fmt --check` 失败。
- 回滚：`git checkout -- crates/world-hydro/Cargo.toml crates/world-hydro/CALIBRATION.md docs/09-open-decisions.md docs/13-world-engine-core-rewrite.md docs/14-execution-spec-v2.md`，并删除 `crates/world-hydro/tests/data/`、`calibration_data.rs`、本 job 目录。
- 需要人工确认的门：无（本批只补证据）。
