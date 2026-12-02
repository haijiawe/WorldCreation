# R84 验收：生态生产者链敏感度 v1（承载—退化—演替—增长，E15 仍 D1）

> 状态：passed（定向测试、独立复算、CLI、全量、六臂与 144 格审计均已收口）
>
> 日期：2026-12-02
>
> 提交：`1f30be1`（2026-12-02）
>
> 契约：[`contract.md`](contract.md)
>
> 主证据：[`ecology-default.csv`](ecology-default.csv)、[`ecology-degraded.csv`](ecology-degraded.csv)、[`ecology-saturated.csv`](ecology-saturated.csv)、[`ecology-barren.csv`](ecology-barren.csv)、[`verify-ecology.txt`](verify-ecology.txt)、[`grid-audit.txt`](grid-audit.txt)

## 1. 结论

R84 把 R82 的通用 OAT 引擎接到**第三条链**：R48/R49 的**生产者**承载与日增长账。`ecology_sensitivity` 对 `food_capacity / output / maturity / growth / standing_crop` 五个参数逐个做 ±10% 扰动，输出 `capacity_g` 与 `growth_g` 两条局部弹性；`ecoctl ecology-sensitivity` 输出 table 或 19 列 CSV。

**`S6-E15` / `S7-E15` 仍是 D1，不升 D2/D3**。这条链只覆盖生产者承载（食物承载力 → 退化修正 → 演替系数）与当日增长，不含消费者、捕食、繁殖、三龄级老化、灾害、物种分化或迁移；OAT 是基准点附近的局部单参数弹性，不是置信区间、参数先验、蒙特卡洛或全局方差分解。144 格分布保持 **D1 63 / D2 36 / D3 1 / N/A 44**。

## 2. 语义与公式

### 2.1 日账

五个标量，全部整数，默认值取 R48/R49 的默认生产者点：

| 参数 | 默认 | 单位 |
|---|---:|---|
| `food_capacity` | 500 | 克 |
| `output` | 10,000 | 基点（`10,000` = 未退化） |
| `maturity` | 10,000 | 基点（`10,000` = 顶极） |
| `growth` | 2,000 | 基点（每日剩余空间的份额） |
| `standing_crop` | 500 | 克 |

顺序与 `nature::ecology` 一致：

```text
base_capacity = food_capacity × 2
after_output  = floor(base_capacity × output / 10,000)
coefficient   = 2,000 + 8,000 × maturity / 10,000
capacity      = floor(after_output × coefficient / 10,000)
headroom      = max(capacity − standing_crop, 0)
growth        = 0                                      若 headroom = 0 或 growth_bp ≤ 0
              = clamp(max(1, floor(headroom × growth_bp / 10,000)), 0, headroom)
```

`floor` 均向零取整，与 `scale_grams` 的 `i128` 乘法/整数除法一致。“至少 1 克”下限只在有剩余空间时生效，并被 `headroom` 钳住，因此增长永不超过承载能力。

默认点：

```text
base_capacity = 1,000 g
coefficient   = 10,000 bp
capacity      = 1,000 g
growth        = 100 g/日
```

### 2.2 OAT 与界

复用 `one_at_a_time_bounded`，参数顺序固定 `food_capacity, output, maturity, growth, standing_crop`。弹性：

```text
未夹住：E_bp = (高输出 − 低输出) × 50,000,000 / (基准输出 × delta_bp)
单边：  E_bp = (基准输出 − 低输出) × 100,000,000 / (基准输出 × delta_bp)
```

参数界：

- `food_capacity`、`standing_crop`：`(0, 1_000_000_000)` 克；
- `output`、`maturity`、`growth`：`(0, 10_000)`；
- 输入先夹到上述范围；`food_capacity = 0` 或 `capacity = 0` 是合法边界，返回全 0 输出与全 `None` 弹性，不报错。

默认 `maturity=10,000` 与 `output=10,000` 的高扰动被上界夹住，因此 `maturity` 走单边弹性：低值 9,000 → 系数 9,200 → 承载 920 g、增长 84 g；高值仍是 10,000 → 承载 1,000 g、增长 100 g。容量弹性 `(1000−920)/1000 ÷ 10% = 8,000 bp`，增长弹性 `(100−84)/100 ÷ 10% = 16,000 bp`，**不是对称的 4,000/8,000**。

### 2.3 CSV

固定 19 列：

```text
food_capacity_g, output_bp, maturity_bp, growth_bp, standing_crop_g, delta_bp,
base_capacity_g, base_growth_g, parameter, base_value, low_value, high_value,
low_capacity_g, high_capacity_g, capacity_elasticity_bp, low_growth_g,
high_growth_g, growth_elasticity_bp
```

行顺序固定 `food_capacity, output, maturity, growth, standing_crop`；`None` 写空字段；CSV 不排序，方便独立复算。

## 3. 实现范围

- 新增 `crates/world-sim/src/nature/ecology_sensitivity.rs`：`ECOLOGY_MAX_CAPACITY_G`、`ECOLOGY_PARAMETERS`、`EcologySensitivityInput` / `Row` / `Report`、`ecology_sensitivity`、`capacity_of`、`growth_of`、`row_named` 与 11 条单测。
- `crates/world-sim/src/nature/mod.rs` 追加 `pub mod ecology_sensitivity;`。
- `crates/world-sim/src/lib.rs` re-export 新类型与函数。
- 新增 `crates/world-sim/src/bin/ecoctl.rs`：独立只读 bin；无参打印默认 table，`ecology-sensitivity` 支持五项输入、`--delta-bp`、`--format table|csv`；table 按 `|growth_elasticity_bp|` 降序，CSV 固定 19 列；`help/--help/-h` 返回 0，非法数字/越界值/未知选项/未知格式返回 `Usage` 并以 1 退出。`ecoctl` 不读世界目录、不写文件、不推进 tick，**不并进 `worldctl` 的 JSON 命令面**，避免改 R31–R83 的 CLI 契约。
- 新增 `jobs/r84-ecology-sensitivity/verify-ecology.mjs`、四份 CSV、CLI 与门禁日志。
- **不改** `WorldState`、`SchemaVersion` 40、`GeneratorVersion` 4、快照格式、`Fingerprint`、RNG、tick、系统调度或六臂基线。

## 4. 定向测试

```powershell
$env:CARGO_TARGET_DIR='E:\GitHub\我的项目\WorldCreation-main\target'
cargo test -p world-sim --lib --jobs 1 -- --test-threads=1
```

结果见 [`test-world-sim.txt`](test-world-sim.txt)：`world-sim` lib **1,052 passed / 0 failed**（R83 为 1,041；新增 11 条）。新增覆盖：

1. 默认点与 `ecology::producer_capacity` + `growth_grams` 在真实 `WorldState` 上逐位一致（1,000 g / 100 g）。
2. `food_capacity` 与 `output` 的承载弹性 10,000 bp、增长弹性 20,000 bp（承载变化 10% 使剩余空间变化 20%）。
3. `maturity=10,000` 走上界单边：低值 9,000 → 920 g / 84 g，容量弹性 8,000 bp、增长 16,000 bp。
4. `growth` 只动增长（10,000 bp），容量弹性 `None`；`standing_crop` 对增长 −10,000 bp、对容量 `None`。
5. 退化点（`output=6,000`、`maturity=7,000`、`standing=300`）与直接 `producer_capacity` / `growth_grams` 逐位一致（456 g / 31 g）。
6. 饱和点（`standing=1,000`）增长 0、增长弹性全 `None`，容量弹性仍可定义。
7. 零值边界（`food_capacity=0`）承载/增长全 0、弹性全 `None`；`delta_bp=0` 全 `None`。
8. 3 组参数矩阵与真实函数逐位一致。
9. 行顺序、行数、非负输出与输入夹取语义。

## 5. 独立复算

```powershell
$node='C:\Users\MSUser\AppData\Local\Doubao\User Data\sandbox_runtime\bases\fa694f517e5995233c80a9a8db5212c2\node\node.exe'
& $node jobs\r84-ecology-sensitivity\verify-ecology.mjs
```

结果见 [`verify-ecology.txt`](verify-ecology.txt)：**`RESULT PASS checks=456 failures=0 files=4`**。脚本不链接 Rust，用 BigInt 复算：

- `base_capacity / after_output / coefficient / capacity`；
- `headroom`、`growth`（含至少 1 克下限与钳制）；
- 基准点数、低/高参数值（含夹取）、低/高输出；
- 两条弹性（含界上单边）；
- 表头 19 列、每组五行、顺序 `food_capacity, output, maturity, growth, standing_crop`、总行数。

四份 CSV：

| 文件 | 情景 | 用途 |
|---|---|---|
| `ecology-default.csv` | 500 g / 10,000 / 10,000 / 2,000 / 500 g | 默认点 |
| `ecology-degraded.csv` | 500 g / 6,000 / 7,000 / 2,000 / 300 g | 退化点 |
| `ecology-saturated.csv` | 500 g / 10,000 / 10,000 / 2,000 / 1,000 g | 饱和点，增长为 0 |
| `ecology-barren.csv` | 0 g / 10,000 / 10,000 / 2,000 / 500 g | 零值边界 |

## 6. CLI 读数

默认 table 见 [`cli-default-table.txt`](cli-default-table.txt)：

- `capacity=1,000 g`、`growth=100 g/日`；
- `food_capacity`：承载 10,000 bp、增长 20,000 bp；低值 450 g → 900 g / 80 g，高值 550 g → 1,100 g / 120 g；
- `output`：承载 10,000 bp、增长 20,000 bp；低值 9,000 → 900 g / 80 g；
- `maturity`：单边承载 8,000 bp、增长 16,000 bp；低值 9,000 → 920 g / 84 g；
- `growth`：承载 `None`、增长 10,000 bp；低值 1,800 → 90 g，高值 2,200 → 110 g；
- `standing_crop`：承载 `None`、增长 −10,000 bp；低值 450 g → 110 g，高值 550 g → 90 g。

退化点（`output=6,000`、`maturity=7,000`、`standing=300`）：`base_capacity=456 g`、`base_growth=31 g`；`food/output` 承载 9,978 bp、增长 29,032 bp；`maturity` 7,346 / 20,967 bp；`growth` 增长 9,677 bp；`standing_crop` 增长 −19,354 bp。

饱和点（`standing=1,000`）：`capacity=1,000 g`、`growth=0`，增长弹性全空；`food_capacity` 承载弹性仍为 10,000 bp。

零值边界（`food_capacity=0`）：承载/增长全 0、弹性全空。

CLI 回归：

- `--help` exit 0，见 [`cli-help.txt`](cli-help.txt)、[`cli-sub-help.txt`](cli-sub-help.txt)。
- 越界 `food_capacity`/`output`/`delta`、未知格式、缺值、未知选项均 exit 1，见 [`cli-invalid-food.txt`](cli-invalid-food.txt)、[`cli-invalid-output.txt`](cli-invalid-output.txt)、[`cli-invalid-delta.txt`](cli-invalid-delta.txt)、[`cli-invalid-format.txt`](cli-invalid-format.txt)、[`cli-missing-value.txt`](cli-missing-value.txt)、[`cli-unknown.txt`](cli-unknown.txt)。
- 无参 `ecoctl` 的 table 与默认 19 列 CSV 由 [`ecology-default.csv`](ecology-default.csv) 覆盖，不读世界目录、不写文件。

## 7. 门禁

- `cargo fmt --all -- --check`：0，见 [`fmt-check.txt`](fmt-check.txt)（`FMT_EXIT=0`）。
- `cargo check --workspace --all-targets --jobs 1`：exit 0，见 [`cargo-check.txt`](cargo-check.txt)。
- `cargo clippy --workspace --all-targets --jobs 1 -- -D warnings`：exit 0，见 [`clippy.txt`](clippy.txt)。
- 全量：`cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --skip a_spawned_sidecar_runs_on_its_own_console_not_on_ours --skip spawn_passes_a_model_path_with_a_space_as_one_argument --skip drop_stops_the_child_without_a_panic --test-threads=1` **exit 0，208 段 / 4,241 passed / 0 failed / 9 ignored / 4 filtered**（R83 为 4,230，新增 11 条），见 [`test-all.txt`](test-all.txt)、[`test-all-exit.txt`](test-all-exit.txt)。
- `just world-golden`：**234 向量 / 33 archetype/seed 世界**，与生成器逐字节一致；`just kernel-vectors`：**4,086 B / 50 向量**；`just check-generated` / `check-repo-map` / `check-boundaries` / `check-assets` 均 exit 0，见同名日志。
- 144 格审计：**16 PASS / 0 FAIL**，分布 **D1 63 / D2 36 / D3 1 / N/A 44**，`S6-E15`/`S7-E15` 仍 D1，见 [`grid-audit.txt`](grid-audit.txt)。
- `just test-population`：**414.4 秒 exit 0 / baseline 8 passed**（日志内 wall 412.8 s）；六条 `state_hash` 与 R83 逐位相同——`trade_off 9d5ff2e1…` 752/0/248、`trade_on 0de11712…`、`movement_on d7729fde…`、`world_live abb833ca…`、`forage_only 6a7756d0…`、`nature_live cd2ec411…`，其余五臂均 1000/0/0；provenance 全部 `BIT-IDENTICAL`。见 [`test-population.txt`](test-population.txt)、[`test-population-exit.txt`](test-population-exit.txt)、[`test-population-elapsed.txt`](test-population-elapsed.txt)。
- 文档回填：`docs/09`、`docs/13`、`docs/14`、`docs/15`、`docs/16`、`docs/18`、`HANDOVER.md`、`AGENTS.md`。

## 8. 风险与边界

- **单边弹性**：默认 `maturity=10,000`、`output=10,000` 的高扰动被上界夹住；必须按单边公式解释，不能把 `maturity` 读成对称的 4,000/8,000。
- **结构性零**：`growth` 与 `standing_crop` 不参与 capacity；饱和点的增长弹性全 `None` 是结构性的，不是扫描失败。
- **口径混淆**：`growth_g` 是一天的生产者增量，不是净初级生产力、总生物量或食物供给保证；`food_capacity_g` 是区域食物承载力，不是实测环境变量。
- **不是完整生态链**：没有消费者、捕食、繁殖、三龄级老化、灾害、物种分化或迁移；`S6-E5`/`S7-E5` 的 D2 状态不变。
- **不是 D2/D3**：OAT 只给局部单参数弹性，没有跨尺度误差传播、参数先验、置信区间、全局方差分解或不确定度报表；`OPEN-49` 仍不关闭。
- **CLI 位置**：`ecoctl` 是 `world-sim` 包内的独立 bin，不并进 `worldctl` 的 JSON 命令面；它只读纯函数，不是玩家命令，也不改世界。

## 9. 复现命令

```powershell
Set-Location 'E:\GitHub\我的项目\WorldCreation-main'
$env:CARGO_TARGET_DIR='E:\GitHub\我的项目\WorldCreation-main\target'

cargo fmt --all -- --check
cargo check --workspace --all-targets --jobs 1
cargo clippy --workspace --all-targets --jobs 1 -- -D warnings
cargo test -p world-sim --lib --jobs 1 -- --test-threads=1

# 重新生成四份 CSV（示例：默认点）
target\debug\ecoctl.exe ecology-sensitivity --format csv > jobs\r84-ecology-sensitivity\ecology-default.csv
target\debug\ecoctl.exe ecology-sensitivity --output-bp 6000 --maturity-bp 7000 --standing-crop-g 300 --format csv > jobs\r84-ecology-sensitivity\ecology-degraded.csv
target\debug\ecoctl.exe ecology-sensitivity --standing-crop-g 1000 --format csv > jobs\r84-ecology-sensitivity\ecology-saturated.csv
target\debug\ecoctl.exe ecology-sensitivity --food-capacity-g 0 --format csv > jobs\r84-ecology-sensitivity\ecology-barren.csv

$node='C:\Users\MSUser\AppData\Local\Doubao\User Data\sandbox_runtime\bases\fa694f517e5995233c80a9a8db5212c2\node\node.exe'
& $node jobs\r84-ecology-sensitivity\verify-ecology.mjs

just world-golden
just kernel-vectors
just check-generated
just repo-map
just check-repo-map
just check-boundaries
just check-assets
& $node jobs\grid-audit-v2\verify-grid-audit.mjs
just test-population
```

## 10. 后续

- 下一个链条可以是人口（`S6-E7a` / `S7-E7a`）或政治（`S6-E10` / `S7-E10`）的 OAT；无论接哪条，都必须保持“只回答局部单参数弹性”，不能宣布 E15 完成。
- 若要把 E15 从 D1 推到 D2/D3，需要跨尺度误差传播、参数先验/分布、置信区间、全局方差分解与不确定度报表；当前三份工具都不满足。
- `S6-E15`/`S7-E15` 仍是横切 backlog，`OPEN-49` 仍打开；本批不新增 schema、命令、事件、系统或 Studio 面板。
