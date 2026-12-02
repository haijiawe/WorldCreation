# R83 验收：水文链敏感度 v1（暴雨—产流—土壤日账，E15 仍 D1）

> 状态：passed（定向测试、独立复算、CLI、全量、六臂与 144 格审计均已收口）
>
> 日期：2026-12-02
>
> 提交：`b789698`（2026-12-02）
>
> 契约：[`contract.md`](contract.md)
>
> 主证据：[`hydrology-default.csv`](hydrology-default.csv)、[`hydrology-wet.csv`](hydrology-wet.csv)、[`hydrology-dry.csv`](hydrology-dry.csv)、[`hydrology-boundary.csv`](hydrology-boundary.csv)、[`verify-hydrology.txt`](verify-hydrology.txt)、[`grid-audit.txt`](grid-audit.txt)

## 1. 结论

R83 把 R82 的通用 OAT 引擎接到**第二条链**：R3/R4 的均匀 1,000 格暴雨—产流—土壤日账。`hydrology_sensitivity` 对 `rain / coefficient / capacity / initial / et` 五个参数逐个做 ±10% 扰动，输出 `runoff_ml` 与 `soil_end_um` 两条局部弹性；`hydroctl hydrology-sensitivity` 输出 table 或 20 列 CSV。

**`S6-E15` / `S7-E15` 仍是 D1，不升 D2/D3**。这条链仍是均匀格日账，不是水库调度、取水许可、需求覆盖、跨子流域汇流、河道峰值或年际气候序列；OAT 是基准点附近的局部单参数弹性，不是置信区间、参数先验、蒙特卡洛或全局方差分解。144 格分布保持 **D1 63 / D2 36 / D3 1 / N/A 44**。

## 2. 语义与公式

### 2.1 日账

五个参数全部为整数，默认值来自 R3/R4 设计暴雨：

| 参数 | 默认 | 单位 |
|---|---:|---|
| `rain` | 80,000 | µm（80 mm） |
| `coefficient` | 735,000 | ppm（0.735） |
| `capacity` | 150,000 | µm（150 mm） |
| `initial` | 60,000 | µm（60 mm） |
| `et` | 5,000 | µm（5 mm） |

逐格按 `Basin::apply_day` 同一顺序：

```text
runoff       = floor(rain × coefficient / 1_000_000)
infiltration = rain − runoff
after_inf    = initial + infiltration
et_actual    = min(after_inf, et)
after_et     = after_inf − et_actual
deep         = max(after_et − capacity, 0)
soil_end     = after_et − deep
runoff_ml    = runoff × 10,000 m² × 1,000 格
```

`runoff_ml` 走 `Millilitres::from_depth_and_area` + `Grid::cell_area()` + `Grid::CELLS`，不写第二份面积常数。日账闭合：`rain = runoff + et_actual + deep + (soil_end − initial)`。

### 2.2 OAT 与界

复用 `one_at_a_time_bounded`，参数顺序固定 `rain, coefficient, capacity, initial, et`。弹性：

```text
未夹住：E_bp = (高输出 − 低输出) × 50,000,000 / (基准输出 × delta_bp)
单边：  E_bp = (基准输出 − 低输出) × 100,000,000 / (基准输出 × delta_bp)
```

参数界：

- `rain`、`coefficient`、`et`：`(0, 1_000_000)`；
- `capacity`：`(1, 1_000_000)`；
- `initial`：`(0, capacity)`；
- 若 `initial × 11 > capacity × 9`，`hydrology_sensitivity` 返回 `None`，CLI 报错，不静默夹取。

`capacity` 下界只取 1，安全性由基准校验保证；不再把下界抬到 `ceil(initial×11/9)`，否则默认点 135,000 会被夹到 150,000，容量扰动被吞掉。

### 2.3 CSV

固定 20 列：

```text
rain_um, coefficient_ppm, capacity_um, initial_um, et_um, delta_bp,
base_runoff_um, base_runoff_ml, base_soil_end_um, base_deep_percolation_um,
parameter, base_value, low_value, high_value, low_runoff_ml, high_runoff_ml,
runoff_elasticity_bp, low_soil_end_um, high_soil_end_um, soil_end_elasticity_bp
```

行顺序固定 `rain, coefficient, capacity, initial, et`；`None` 写空字段；CSV 不排序，方便独立复算。

## 3. 实现范围

- `crates/world-hydro/src/sensitivity.rs` 追加 `HydrologySensitivityInput` / `HydrologySensitivityRow` / `HydrologySensitivityReport`、`hydrology_sensitivity`、`hydrology_outputs` 与 7 条单测。
- `crates/world-hydro/src/lib.rs` re-export 新类型与函数。
- `crates/world-hydro/src/bin/hydroctl.rs` 追加 `hydrology-sensitivity` 子命令、`HydrologyArgs`、`--rain-um/--coefficient-ppm/--capacity-um/--initial-um/--et-um/--delta-bp/--format`，table 按 `|runoff_elasticity_bp|` 降序，CSV 固定 20 列；帮助追加对应段落。
- 新增 `jobs/r83-hydrology-sensitivity/verify-hydrology.mjs`、四份 CSV、CLI 与门禁日志。
- **不改** `WorldState`、`SchemaVersion` 40、`GeneratorVersion` 4、快照格式、`Fingerprint`、RNG、tick、系统调度或六臂基线。

## 4. 定向测试

```powershell
$env:CARGO_TARGET_DIR='E:\GitHub\我的项目\WorldCreation-main\target'
cargo test -p world-hydro --lib --jobs 1 -- --test-threads=1
```

结果见 [`test-world-hydro.txt`](test-world-hydro.txt)：**49 passed / 0 failed**（R82 为 42；新增 7 条）。新增覆盖：

1. 默认点与 `storm::run_design_storm` 的 `runoff_um / runoff_ml / soil_end_um / deep_percolation_um` 逐位一致，五行顺序固定。
2. `rain` 与 `coefficient` 的产流弹性 10,000 bp。
3. `initial` 对 `soil_end` 正弹性、`et` 负弹性；默认 `capacity` 两条弹性均为 `None`。
4. 溢流夹具（200 mm 雨、100 mm 容量、80 mm 前期含水、3 mm 蒸散）`capacity` 对 `soil_end` 弹性 10,000 bp，`deep=30,000 µm`。
5. `initial × 11 > capacity × 9` 返回 `None`。
6. `delta_bp=0` 全部弹性 `None`。
7. 3 组参数与 `Basin::apply_day` + `route_subcatchments` 的 `runoff_ml`、`soil_end`、`deep` 逐位一致。

## 5. 独立复算

```powershell
$node='C:\Users\MSUser\AppData\Local\Doubao\User Data\sandbox_runtime\bases\fa694f517e5995233c80a9a8db5212c2\node\node.exe'
& $node jobs\r83-hydrology-sensitivity\verify-hydrology.mjs
```

结果见 [`verify-hydrology.txt`](verify-hydrology.txt)：**`RESULT PASS checks=284 failures=0 files=4`**。脚本不链接 Rust，用 BigInt 复算：

- `runoff_um / infiltration / et_actual / deep / soil_end`；
- `runoff_ml = runoff_um × 10,000 × 1,000`；
- 基准点数、低/高参数值（含夹取）、低/高输出；
- 两条弹性（含界上单边）；
- 表头 20 列、每组五行、顺序 `rain, coefficient, capacity, initial, et`、总行数。

四份 CSV：

| 文件 | 情景 | 用途 |
|---|---|---|
| `hydrology-default.csv` | 80 mm / 0.735 / 150 mm / 60 mm / 5 mm | 默认点 |
| `hydrology-wet.csv` | 200 mm / 0.735 / 100 mm / 80 mm / 3 mm | 桶溢流，`capacity` 非零弹性 |
| `hydrology-dry.csv` | 10 mm / 0.735 / 150 mm / 60 mm / 5 mm | 小雨点 |
| `hydrology-boundary.csv` | 0 mm / 0.735 / 150 mm / 0 mm / 0 mm | 零值边界，全部 `None` |

## 6. CLI 读数

默认 table 见 [`cli-default.txt`](cli-default.txt)：

- `base_runoff_um=58,800`、`base_runoff_ml=588,000,000,000`（588,000 m³）、`base_soil_end_um=76,200`、`base_deep_percolation_um=0`；
- `rain`：产流弹性 10,000 bp，土壤末值 2,782 bp；
- `coefficient`：产流弹性 10,000 bp，土壤末值 −7,716 bp；
- `capacity`：两条弹性 `None`（桶未溢流，结构性 0）；
- `initial`：土壤末值 7,874 bp；
- `et`：土壤末值 −656 bp。

溢流点 `hydrology-wet.csv`：`runoff=147,000 µm`（1,470,000,000,000 mL = 1,470,000 m³）、`soil_end=100,000`、`deep=30,000`，`capacity` 对 `soil_end` 弹性 10,000 bp，`rain` 对 `soil_end` 变为 `None`（土壤始终顶到容量）。

小雨点 `hydrology-dry.csv`：`runoff=7,350 µm`、`soil_end=57,650`，`initial` 对土壤末值 10,407 bp、`rain` 459 bp；零值边界全部输出 0、弹性全 `None`。

CLI 回归：

- 无参 `hydroctl` 与 R82 的 [`cli-noargs.txt`](../r82-sensitivity/cli-noargs.txt) 逐行相同（`NOARGS_IDENTICAL`）。
- `sensitivity --climate 0`、`sensitivity --climate 0 --format csv`、`sensitivity` 与 R82 对应日志逐行相同，见 [`cli-regression.txt`](cli-regression.txt)。
- `--help` exit 0，见 [`cli-help.txt`](cli-help.txt)；越界值、过湿基准、未知选项 exit 1，见 [`cli-invalid-range.txt`](cli-invalid-range.txt)、[`cli-invalid.txt`](cli-invalid.txt)、[`cli-unknown.txt`](cli-unknown.txt)。

## 7. 门禁

- `cargo fmt --all -- --check`：0，见 [`fmt-check.txt`](fmt-check.txt)。
- `cargo check --workspace --all-targets --jobs 1`：0（78.7 秒），见 [`cargo-check.txt`](cargo-check.txt)。
- `cargo clippy --workspace --all-targets --jobs 1 -- -D warnings`：0，见 [`clippy.txt`](clippy.txt)。
- 全量：`cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --skip a_spawned_sidecar_runs_on_its_own_console_not_on_ours --skip spawn_passes_a_model_path_with_a_space_as_one_argument --skip drop_stops_the_child_without_a_panic --test-threads=1` **exit 0，207 段 / 4,230 passed / 0 failed / 9 ignored / 4 filtered**（R82 为 4,223，新增 7 条），见 [`test-all.txt`](test-all.txt)、[`test-all-exit.txt`](test-all-exit.txt)、[`test-all-summary.txt`](test-all-summary.txt)。
- `just world-golden`：**234 向量 / 33 archetype/seed 世界**，与生成器逐字节一致；`just kernel-vectors`：**4,086 B / 50 向量**；`just check-generated` / `check-repo-map` / `check-boundaries` / `check-assets` 均 exit 0，见同名日志。
- 144 格审计：**16 PASS / 0 FAIL**，分布 **D1 63 / D2 36 / D3 1 / N/A 44**，`S6-E15`/`S7-E15` 仍 D1，见 [`grid-audit.txt`](grid-audit.txt)。
- `just test-population`：**426.4 秒 / 后端记录 427.8 秒，exit 0，baseline 8 passed / 0 failed**；六条 `state_hash` 与 R82 基线逐位相同——`trade_off 9d5ff2e1…` 752/0/248、`trade_on 0de11712…`、`movement_on d7729fde…`、`world_live abb833ca…`、`forage_only 6a7756d0…`、`nature_live cd2ec411…`，其余五臂均 1000/0/0；provenance 全部 `BIT-IDENTICAL`。见 [`test-population.txt`](test-population.txt)、[`test-population-exit.txt`](test-population-exit.txt)。
- 文档回填：`docs/09`、`docs/13`、`docs/14`、`docs/15`、`docs/16`、`docs/18`、`crates/world-hydro/CALIBRATION.md`、`HANDOVER.md`、`AGENTS.md`。

## 8. 风险与边界

- **结构性零**：默认点 `capacity` 不影响任何输出，必须解释为“桶未溢流”，不能读成“容量不重要”；溢流夹具证明它有非零弹性。
- **整数舍入**：`runoff_um` 向零取整，弹性可能偏离 10,000 几个 bp；用逐位复算而不是浮点容差。
- **安全界**：`initial × 11 > capacity × 9` 直接拒绝，不偷偷夹取基准值；`capacity` 下界只取 1，避免默认点被夹住。
- **CLI 回归**：新增子命令不能改 R82 的 `sensitivity` 分支或无参输出；已用旧日志逐行对照。
- **不声称**：不写“E15 升 D2/D3”“跨尺度误差预算完成”“水文链已校准”“`runoff_ml` 是供水保证”。

## 9. 复现

```powershell
$env:CARGO_TARGET_DIR='E:\GitHub\我的项目\WorldCreation-main\target'
$node='C:\Users\MSUser\AppData\Local\Doubao\User Data\sandbox_runtime\bases\fa694f517e5995233c80a9a8db5212c2\node\node.exe'
cargo test -p world-hydro --lib --jobs 1 -- --test-threads=1
cargo build -p world-hydro --bin hydroctl
& $node jobs\r83-hydrology-sensitivity\verify-hydrology.mjs
& $node jobs\grid-audit-v2\verify-grid-audit.mjs
```

CLI 四份 CSV 的重采命令：

```powershell
.\target\debug\hydroctl.exe hydrology-sensitivity --format csv > jobs\r83-hydrology-sensitivity\hydrology-default.csv
.\target\debug\hydroctl.exe hydrology-sensitivity --rain-um 200000 --capacity-um 100000 --initial-um 80000 --et-um 3000 --format csv > jobs\r83-hydrology-sensitivity\hydrology-wet.csv
.\target\debug\hydroctl.exe hydrology-sensitivity --rain-um 10000 --format csv > jobs\r83-hydrology-sensitivity\hydrology-dry.csv
.\target\debug\hydroctl.exe hydrology-sensitivity --rain-um 0 --initial-um 0 --et-um 0 --format csv > jobs\r83-hydrology-sensitivity\hydrology-boundary.csv
```

## 10. 后续

R83 只完成同一 OAT 引擎的第二条链，`OPEN-49` 仍不关闭。下一步若继续 E15，应接生态、人口或政治链，并另做跨尺度误差传播、参数先验、置信区间与不确定度报表；在这些完成前，E15 保持 D1，不能拿两条链的局部弹性宣布不确定度工具完成。
