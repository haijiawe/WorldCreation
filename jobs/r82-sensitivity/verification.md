# R82 验收：敏感度工具 v1（土壤侵蚀链 OAT，E15 仍 D1）

> 状态：passed（定向测试、独立复算、CLI、全量门禁已收口）
>
> 提交：`db46851`（2026-12-02）
>
> 日期：2026-12-02
>
> 契约：[`contract.md`](contract.md)
> 主证据：[`sensitivity-all.csv`](sensitivity-all.csv)、[`sensitivity-0.csv`](sensitivity-0.csv)、[`sensitivity-8.csv`](sensitivity-8.csv)、[`sensitivity-13.csv`](sensitivity-13.csv)、[`verify-sensitivity.txt`](verify-sensitivity.txt)、[`grid-audit.txt`](grid-audit.txt)

## 1. 结论

R82 交付**第一个可复算的敏感度工具**：`world-hydro::sensitivity` 的通用 OAT 引擎对一组命名标量参数逐个做 ±10% 扰动，输出低/高读数与归一化弹性；`erosion_sensitivity` 把它接到 R48/R77/R78/R79/R81 的土壤侵蚀链 `A = R·K·LS·C·P`，并给出侵蚀后地力、耕地地力、表土年损失与到 200 mm / 50 mm 的静态外推年数。CLI `hydroctl sensitivity` 输出 15 档汇总表或 27 列 CSV。

**`S6-E15` / `S7-E15` 仍是 D1，不升 D2/D3**。OAT 是基准点附近的**局部单参数弹性**，不是置信区间、参数先验、蒙特卡洛、全局方差分解或跨尺度误差传播；`R/K/LS/C/P` 仍是参照/模型假设，敏感度不能把假设变成实测。144 格分布保持 **D1 63 / D2 36 / D3 1 / N/A 44**，`docs/15` 的 `project_level` 未改。

## 2. 语义与公式

### 2.1 通用 OAT

`crates/world-hydro/src/sensitivity.rs`：

```text
低值 = 基准值 × (10_000 − delta_bp) / 10_000，夹进 (min, max)
高值 = 基准值 × (10_000 + delta_bp) / 10_000，夹进 (min, max)
```

每个参数单独扰动，其余保持基准。弹性以基点表示（`10_000` = 1.0）：

```text
未夹住：E_bp = (高输出 − 低输出) × 50_000_000 / (基准输出 × delta_bp)
上界夹住：E_bp = (基准输出 − 低输出) × 100_000_000 / (基准输出 × delta_bp)
下界夹住：E_bp = (高输出 − 基准输出) × 100_000_000 / (基准输出 × delta_bp)
```

界上参数改用未夹住一侧，避免 `P=10,000` 的弹性被对称差分错误减半。基准输出 ≤0、参数基准值 0、`delta_bp=0`、低/高值相等或跨度为 0 时写 `None`，不制造 `0/0`。

### 2.2 土壤链预设

`erosion_sensitivity(input)` 固定五个参数：

| 参数 | 基准值 | 界 | 来源 |
|---|---|---|---|
| `R` | `rain_erosivity(profile.annual_precip_mm)` | `(0, i64::MAX)` | R48 的 8 节点分段线性 |
| `K` | `profile.erodibility_k_x1e4` | `(0, i64::MAX)` | R48 的质地—K 参照 |
| `LS` | `slope_length_factor_bp(slope_bp)` | `(0, i64::MAX)` | R77 的坡度坡长 |
| `C` | `10_000 − clamp(cover_bp, 0, 10_000)` | `(0, 10_000)` | 未覆盖度，夹到 0…1 |
| `P` | `support_practice_factor_bp_with_practice(...)` | `(0, 10_000)` | R79/R81 的 `P` |

年侵蚀 `A = R·K·LS·C·P / 1e14`，单位 `0.01 t/(ha·yr)`，与 `soil::annual_loss_from_factors` 逐位一致。侵蚀后地力 `fertility_after_loss_bp` 的 `penalty = min(4_000, A/5)`，再乘表土厚度因子得到耕地地力。表土年损失 `A/13`（0.01 mm），阈值年数 `ceil((当前−目标)/年损失)`；当前已低于目标返回 0，年损失为 0 返回 `None`。表外气候返回 `None`。

### 2.3 CSV 与排序

CSV 固定 27 列，行顺序固定 `R, K, LS, C, P`；`None` 写空字段。表格汇总按 `|loss_elasticity_bp|` 选每档最敏感参数，明细行按 `|E|` 排序，但 CSV 不排序，方便独立复算。

## 3. 实现范围

- 新增 `crates/world-hydro/src/sensitivity.rs`（引擎、土壤链预设、13 条单测）。
- `crates/world-hydro/src/soil.rs` 抽出 `annual_loss_from_factors` 与 `fertility_after_loss_bp`，旧包装改为调用；公式与旧路径逐位一致。
- `crates/world-hydro/src/lib.rs` 增加 `pub mod sensitivity` 与 re-export。
- `crates/world-hydro/src/bin/hydroctl.rs` 增加 `sensitivity` 子命令、`--format table|csv`、`CliError`；无参调用仍打印 R3 暴雨与 R48 土壤表。
- 新增 `jobs/r82-sensitivity/verify-sensitivity.mjs` 与四份 CSV。
- **不改** `WorldState`、`SchemaVersion` 40、`GeneratorVersion` 4、快照格式、`Fingerprint`、RNG、tick、系统调度或六臂基线。

## 4. 定向测试

```powershell
cargo test -p world-hydro --lib
```

结果：**42 passed / 0 failed / 0 ignored**（R81 为 29；新增 13 条）。覆盖：

- 线性模型 `y=2a+3b`：`E_a=2,500bp`、`E_b=7,500bp`；
- 乘法模型 `y=a·b`：两个参数都是 `10,000bp`；
- 饱和模型 `y=min(a,100)`、`a=100`：上侧被模型截断，`E=5,000bp`；
- 参数在**参数界**上被夹住：`one_at_a_time_bounded` 用下侧单边，`E=10,000bp`（不是 5,000）；
- 基准输出 0 / 参数 0 / `delta=0`：`None`；参数非负、行顺序与输入一致；
- 15 档 × 4 坡度 × 3 种 `P` 的土壤链基准与旧路径逐位一致；
- `R/K/LS/C` 单位弹性、`P=5,000` 半侵蚀、雨林 18/44 年、冰盖地力 `None`、表外气候 `None`。

## 5. 独立复算与 CSV

`node jobs/r82-sensitivity/verify-sensitivity.mjs` 只读 CSV，不链接 Rust，用 BigInt 复算 `A`、`C/P` 夹取、侵蚀后地力、耕地地力、表土年损失、两个阈值年数、双弹性（含界上单边）：

```text
RESULT PASS checks=1142 failures=0 files=4
```

四份 CSV：

| 文件 | 内容 | 大小 |
|---|---|---:|
| `sensitivity-all.csv` | 15 档 × 5 参数 = 75 行 + 表头 | 9,811 B |
| `sensitivity-0.csv` | 气候 0（clay）单档 5 行 | 1,012 B |
| `sensitivity-8.csv` | 气候 8（silt_loam）单档 5 行 | 1,069 B |
| `sensitivity-13.csv` | 气候 13（sand，冰盖）单档 5 行 | 897 B |

读数（`sensitivity-0.csv`）：3% 坡、耕地覆盖、`generic`、300 mm 表土，`base_loss=26,503`、`base_fertility=4,500`、`annual_topsoil_loss=2,038`（0.01 mm）、到 200 mm 5 年、到 50 mm 13 年；`R` 的 `E=10,000bp`。`P` 行基准 10,000，上侧被界夹住，单边弹性 `10,000bp`。冰盖（`sensitivity-13.csv`）`base_fertility=0`，地力弹性为空。

## 6. CLI 行为

```powershell
hydroctl sensitivity --climate 0 --slope-bp 300 --cover-bp 8000 --practice generic --improved-bp 0 --topsoil-mm-x100 30000 --delta-bp 1000
hydroctl sensitivity --climate 0 ... --format csv
hydroctl sensitivity --climate 99
```

- 单档表打印基准与 5 行参数明细；15 档汇总每档选 `|E|` 最大的参数；
- `--format csv` 输出 27 列，无注释行，`None` 为空字段；
- `--climate 99` 打印 `Error: --climate 必须在 0…14，收到 99` 并以 1 退出（自定义 `CliError`，不调 `std::process`）；
- `--help` / `-h` / `help` 在子命令内也返回 0；无参 `hydroctl` 输出逐行不变。

原始日志见 [`cli-default.txt`](cli-default.txt)、[`cli-csv.txt`](cli-csv.txt)、[`cli-invalid.txt`](cli-invalid.txt)、[`cli-noargs.txt`](cli-noargs.txt)。

## 7. 门禁

| 门禁 | 命令 | 结果 |
|---|---|---|
| 编译 | `cargo check --workspace --all-targets --jobs 1` | 0（2m34s） |
| 格式 | `cargo fmt --all -- --check` | 0 |
| Clippy | `cargo clippy --workspace --all-targets --jobs 1 -- -D warnings` | 0 |
| 金样 | `just world-golden` | 234 向量 / 33 世界 |
| 内核向量 | `just kernel-vectors` | 4,086 B / 50 向量 |
| 生成物 | `just check-generated` | 0 |
| 仓库地图 | `just repo-map` / `just check-repo-map` | 0 |
| 边界 | `just check-boundaries` | 0 |
| 资产 | `just check-assets` | 0 |
| 144 格审计 | `node jobs/grid-audit-v2/verify-grid-audit.mjs` | **16 PASS / 0 FAIL** |
| 六臂 | `just test-population` | **438.9 秒 / 8 passed / exit 0**；六条 `state_hash` 与 R81 逐位相同，不重钉 |
| 全量 | `cargo test --workspace --all-targets ... --test-threads=1` | **207 段 / 4,223 passed / 0 failed / 9 ignored / 4 filtered，exit 0** |

全量原始输出 [`test-all.txt`](test-all.txt)、退出码 [`test-all-exit.txt`](test-all-exit.txt)。4 filtered 仍是 `mcp-client` 白名单 1 条 + `model-client --test sidecar_spawn` 的 3 条 Windows 子进程写盘环境阻塞（沿用 R81 证据 `jobs/r81-contour/sidecar-spawn-env-block.txt`）。

## 8. 不声称

- 不写“E15 升 D2/D3”“敏感度分析已校准模型”“跨尺度误差预算完成”。
- OAT 的 ±10% 是分析扰动，不是参数的真实误差；弹性不是置信区间。
- `R/K/LS/C/P` 仍是 R48/R77/R79/R81 的参照或模型假设；表土阈值年数是按当前年侵蚀量线性外推的算术，不是世界预测。
- 只覆盖土壤侵蚀一条链，没有水文、生态、人口、政治链，也没有 Sobol/Morris、蒙特卡洛、先验或不确定度报表。
- 默认世界七区 `arable_contour_area_bp=0`，`P` 的表内档仍不可见（R81）。

## 9. 复现

```powershell
cargo test -p world-hydro --lib
cargo build -p world-hydro --bin hydroctl
node jobs/r82-sensitivity/verify-sensitivity.mjs
node jobs/grid-audit-v2/verify-grid-audit.mjs
cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --skip a_spawned_sidecar_runs_on_its_own_console_not_on_ours --skip spawn_passes_a_model_path_with_a_space_as_one_argument --skip drop_stops_the_child_without_a_panic --test-threads=1
```

## 10. 后续

`OPEN-49` 仍不关闭。下一步应把同一引擎接到水文、生态、人口、政治链，并单独评估跨尺度误差传播、参数先验与置信区间；在这些完成之前，E15 保持 D1，不能拿一条链的 OAT 宣布不确定度报表完成。
