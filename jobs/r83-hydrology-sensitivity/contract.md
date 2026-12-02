# R83 契约：水文链敏感度 v1（暴雨—产流—土壤，E15 仍 D1）

状态：**passed**（2026-12-02；提交 `b789698`；验收见 [`verification.md`](verification.md)）
设计格：`S6-E15` / `S7-E15`
前置：R3（10 km² 水文核心）、R4（`Basin` 进世界状态）、R82（通用 OAT 引擎与土壤链预设）

## 1. 目标

把 R82 的 one-at-a-time 引擎接到**第二条链**：R3/R4 的暴雨—产流—土壤日账。只读分析，回答“在基准暴雨点附近，降雨、产流系数、土壤容量、前期含水量、蒸散各扰动 ±10% 时，产流体积与日末土壤含水量变化多少”。

**不升 E15**：仍是 D1；不声称跨尺度误差传播、参数先验、置信区间或全局方差分解。也不改 `WorldState` / `SchemaVersion` / `state_hash` / 快照 / RNG / tick / 系统调度 / 六臂基线。

## 2. 语义

### 2.1 日账模型

输入五个标量，全部整数：

| 符号 | 含义 | 单位 | 默认 |
|---|---|---|---|
| `rain` | 日降雨 | µm | 80,000（80 mm） |
| `coefficient` | 产流系数 | ppm | 735,000（0.735） |
| `capacity` | 土壤桶容量 | µm | 150,000（150 mm） |
| `initial` | 前期土壤含水量 | µm | 60,000（60 mm） |
| `et` | 蒸散目标 | µm | 5,000（5 mm） |

逐格（1,000 格均匀）按 R3/R4 `Basin::apply_day` 的同一顺序：

```text
runoff       = floor(rain × coefficient / 1,000,000)
infiltration = rain − runoff
after_inf    = initial + infiltration
et_actual    = min(after_inf, et)
after_et     = after_inf − et_actual
deep         = max(after_et − capacity, 0)
soil_end     = after_et − deep
runoff_ml    = runoff × 10,000 m² × 1,000 格
```

`runoff_ml` 用 `Millilitres::from_depth_and_area` 的同一换算（`1 µm × 1 m² = 1 mL`），不写第二份面积常数。日账闭合：`rain = runoff + et_actual + deep + (soil_end − initial)`，逐项整数相等。

### 2.2 OAT

复用 `one_at_a_time_bounded`，参数顺序固定 `rain, coefficient, capacity, initial, et`，±`delta_bp`（默认 1,000 = ±10%）。弹性：

```text
E_bp = (高输出 − 低输出) × 50,000,000 / (基准输出 × delta_bp)
```

参数在界上被夹住时用未夹住一侧的单边弹性；基准输出 ≤0、参数基准值 0、`delta=0`、低/高值相等时写 `None`。

边界：

- `rain`、`coefficient`、`et`：`(0, 1_000_000)`；
- `capacity`：`(1, 1_000_000)`；
- `initial`：`(0, capacity)`；
- 输入先夹到上述安全范围；若 `initial × 11 > capacity × 9`，返回 `None`，CLI 报错，不生成不合法扰动。

这组界保证 `capacity` 下扰 10% 后仍不低于 `initial` 上扰 10%，避免 `Basin` 的“初始含水量超过容量”错误被静默吞掉。`capacity` 下界只取 1，安全性由 `initial × 11 ≤ capacity × 9` 的基准校验保证；不再额外抬高下界，否则默认点会被夹住、丢掉 10% 的容量扰动。

### 2.3 输出

`HydrologySensitivityReport`：

- 基准五参数与 `base_runoff_um`、`base_runoff_ml`、`base_soil_end_um`、`base_deep_percolation_um`；
- 五行，每行给参数名、基准/低/高值、低/高 `runoff_ml` 与 `runoff_elasticity_bp`、低/高 `soil_end_um` 与 `soil_end_elasticity_bp`；
- `delta_bp`。

默认读数（80 mm / 0.735 / 150 mm / 60 mm / 5 mm）：

```text
runoff_um = 58,800
runoff_ml = 588,000,000,000（588,000 m³）
soil_end  = 76,200 µm
deep      = 0
```

默认点 `capacity` 对产流与土壤末值都不敏感（`soil_end < capacity`），这是结构性的 0，不是扫描失败；`rain`/`coefficient` 应接近单位弹性，`initial` 对 `soil_end` 有正弹性，`et` 对 `soil_end` 有负弹性。

## 3. CLI

`hydroctl hydrology-sensitivity [选项]`：

```text
--rain-um N            日降雨，默认 80000
--coefficient-ppm N    产流系数，默认 735000
--capacity-um N        土壤容量，默认 150000
--initial-um N         前期含水量，默认 60000
--et-um N              蒸散目标，默认 5000
--delta-bp BP          扰动幅度，默认 1000
--format table|csv     默认 table
```

- table：先打印基准五项与基准 `runoff_ml` / `runoff_m3` / `soil_end` / `deep`，再按 `|runoff_elasticity_bp|` 降序打印五行；
- csv：逐个参数五行，固定 20 列：`rain_um, coefficient_ppm, capacity_um, initial_um, et_um, delta_bp, base_runoff_um, base_runoff_ml, base_soil_end_um, base_deep_percolation_um, parameter, base_value, low_value, high_value, low_runoff_ml, high_runoff_ml, runoff_elasticity_bp, low_soil_end_um, high_soil_end_um, soil_end_elasticity_bp`；
- 非法值、`initial × 11 > capacity × 9`、未知选项非 0 退出；`--help` 返回 0；
- 无参 `hydroctl` 与 R82 的 `sensitivity` 输出逐行不变。

## 4. 测试

`crates/world-hydro/src/sensitivity.rs` 新增至少 7 条：

1. 默认点与 `storm::run_storm` / `Basin::apply_day` 的 `runoff_ml`、`soil_end_um`、`deep_percolation_um` 逐位一致；
2. `rain` 与 `coefficient` 的 `runoff` 弹性为 10,000 bp；
3. `initial` 对 `soil_end` 为正弹性、`et` 对 `soil_end` 为负弹性；
4. 默认点 `capacity` 的 `runoff` / `soil_end` 弹性为 `Some(0)` 或不可定义时明确；
5. 湿前期 + 大暴雨让 `capacity` 对 `soil_end` 产生非零弹性；
6. `initial × 11 > capacity × 9` 返回 `None`；
7. 参数顺序、行数、非负输出与 `delta_bp=0` 的 `None` 语义。

原有 42 条 `world-hydro` 单测不得减少。

## 5. 独立复算

`jobs/r83-hydrology-sensitivity/verify-hydrology.mjs` 只读 CSV，用 BigInt 复算：

- `runoff_um`、`infiltration`、`et_actual`、`deep`、`soil_end`；
- `runoff_ml = runoff_um × 10,000 × 1,000`；
- 两条弹性（含界上单边）；
- 表头、每档五行、顺序 `rain, coefficient, capacity, initial, et`、总行数。

至少 200 项检查，输出 `RESULT PASS checks=... failures=0 files=...`。默认复算四份：默认点、溢流点、小雨点、零值边界。

## 6. 验收

- `cargo test -p world-hydro --lib`：原 42 + 新增 ≥7 全过；
- `hydroctl hydrology-sensitivity` 的 table/CSV/help/非法参数有原始日志；
- 独立复算至少 200 项 PASS；
- `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --jobs 1 -- -D warnings`、`just world-golden`、`just kernel-vectors`、`just check-generated`、`just check-repo-map`、`just check-boundaries`、`just check-assets`、144 格审计、`just test-population` 全过；
- 全量测试段数 / passed 如实回填，不写预期值；
- 144 格分布仍 **D1 63 / D2 36 / D3 1 / N/A 44**，E15 仍 D1。

## 7. 不做什么

- 不做水库调度、取水许可、需求覆盖、跨子流域汇流、河道峰值、年际气候序列；
- 不把均匀 1,000 格日账当成真实流域，不把 `runoff_ml` 当成供水保证；
- 不把 OAT 的 ±10% 当成参数误差，不把弹性当成置信区间；
- 不新增 schema、命令、事件、系统或 Studio 面板；
- 不因为第二条链就宣布 E15 完成；`OPEN-49` 仍不关闭。

## 8. 风险

- **结构性零**：默认点 `capacity` 不影响任何输出，容易被误读为“容量不重要”；文档与 CLI 必须说明它只在接近饱和时起作用。
- **整数舍入**：`runoff_um` 向零取整，弹性可能偏离 10,000 几个 bp；用逐位复算而不是浮点容差。
- **安全界**：`initial × 11 > capacity × 9` 直接拒绝，不偷偷夹取基准值。
- **CLI 回归**：新增子命令不能改 R82 的 `sensitivity` 分支或无参输出；由旧日志对照。
