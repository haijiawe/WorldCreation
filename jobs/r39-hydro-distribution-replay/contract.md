# R39 水文的分布级回放：多 seed 对齐 Alptal 逐日序列（`S6-E3`）

- 状态：进行中（2026-11-30）
- 上游：R11b（日雨校准）、R11c1/R11c2/R11c3（Markov + 经验强度 + 长旱尾）、R38（天体 v1）
- 依赖 job / 外部决策：`docs/18-d3-feasibility.md` §3.1 已论证「值级逐日回放不可行、分布级可行」；本批先产证据，**D 级是否升 D3 由用户在看完对照表后决定**
- 对应 `CAP-*`：`CAP-031`（气候、天气、环境退化）；设计格 `S6-E3`（气候/海洋/水文，区域/局地尺度）
- 目标 D 级：**不升，先补回放证据**（当前 D2；本批只产 `S6-E3` 的 replay_evidence 列）

## 1. 范围

### 做

1. 实测侧：从 `docs/design/world-engine-20261124/data/real/alptal_met.xlsx`（EnviDat `10.16904/envidat.380`，1978–2025）导出逐日 `date,rain_mm` 到 `tests/hydro-replay/data/alptal_daily.csv`（17,521 行），口径与 `crates/world-sim/CALIBRATION.md` §1.6 一致：**湿润日 = rain > 0**。
2. 新增 `crates/world-sim/tests/rain_distribution_replay.rs`：用 `hydrology_system::rain_on(state, tick)` 做**多 seed 纯函数采样**（8 个 seed × 6 个世界年 = 17,520 天，与实测 17,521 天同量级），不推进世界、不写状态。
3. 统计 7 组指标并与实测逐项比对：湿日率、湿日雨量（均值 / P50 / P90 / P99）、干段长度（均值 / P90 / 最大）、湿段均值、年雨量（均值 / 标准差 / 最小 / 最大）、12 个月湿日率。
4. 测试一次失败汇报**全部**越界项（不是首个失败就断），并把对照表以 Markdown 打到 stdout，供 `verification.md` 原样引用。
5. 同时断言：同 seed 同一天逐位相同（确定性重放），跨 seed 结果不同（样本真的换了根种子）。

### 不做

- 不改任何降雨模型参数、不改 `WEATHER_BLOCK_DAYS`、不改 schema/快照/RNG/tick。
- 不做值级逐日回放：引擎的 `day_index` 不对应真实日历，17,521 天原样驱动不成立（`docs/18` §3.1）。
- 不新增系统、不接 UI、不改 `worldctl` 子命令。
- 不自行把 `S6-E3` 记成 D3；`docs/15-144-grid-audit.csv` 的 `design_status` 保持原样，只补 `replay_evidence` 说明。

## 2. 口径

| 项 | 口径 | 来源 |
|---|---|---|
| 湿润日 | `rain > 0 mm`（不是 ≥1 mm） | `CALIBRATION.md` §1.6 |
| 湿日强度 | 仅统计湿润日的日雨量（mm） | 同上 |
| 干段 | 连续湿润日之间的干日天数；首尾不完整段不计 | 同 R11b 派生脚本 |
| 年雨量 | 按**世界年**（365 天）切片求和 | 本批 |
| 世界年长 | 365 天（`state.meta.clock.days_per_year`） | R18 |
| 样本量 | 8 seed × 6 年 = 48 个世界年 = 17,520 天 | 与实测 48 年 / 17,521 天对齐 |
| 种子 | `world_seed = 1..=8`（`WorldState::default()` 的 0 不在内，避免与既有单 seed 测试重叠） | 本批 |

## 3. 允许修改的路径

- `crates/world-sim/tests/rain_distribution_replay.rs`（新增）
- `tests/hydro-replay/data/alptal_daily.csv`（新增，实测导出）
- `jobs/r39-hydro-distribution-replay/*`（新增）
- `docs/15-144-grid-audit.csv` 的 `S6-E3` 行（只补 `replay_evidence`，不改 `design_status`）

## 4. 验收命令

- `cargo test -p world-sim --test rain_distribution_replay -- --nocapture`
- 与既有单 seed 测试一起：`cargo test -p world-sim --test rain_persistence --test rain_seasonality --test rain_distribution_replay`
- 全量（收口时）：`cargo test --workspace --all-targets --no-fail-fast --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2`

## 5. 回滚

删除新增测试与数据目录，`docs/15` 的 `S6-E3` 行恢复原值。不改模型、不改 schema，回滚无迁移成本。

## 6. 判定

- 通过条件：7 组指标全部落在容差内，且同 seed 确定性、跨 seed 有差异。
- 不通过的处理：记录偏差项与量级，回到 `docs/13` R11c 段评估是模型问题还是容差口径问题；**不得**为了让测试变绿而放宽容差，除非在 `verification.md` 写清理由并单列。
