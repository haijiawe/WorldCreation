# R84 契约：生态生产者链敏感度 v1（承载—退化—演替—增长，E15 仍 D1）

状态：**passed**（2026-12-02）
设计格：`S6-E15` / `S7-E15`
前置：R48（土壤与地力）、R49（三龄级与演替）、R82（通用 OAT 引擎与土壤链预设）、R83（水文链预设）

## 1. 目标

把 R82 的 one-at-a-time 引擎接到**第三条链**：R48/R49 的生产者承载与日增长账。只读分析，回答“在默认生产者点附近，区域食物承载力、退化修正、演替成熟度、日增长率、现有生产者生物量各扰动 ±10% 时，区域生产者承载能力与当日增长量变化多少”。

这是一条**生产者子链**，不是完整生态链：不含消费者、捕食、繁殖、三龄级老化、灾害与物种分化。`S6-E5` / `S7-E5` 的 D2 状态不变；E15 仍 D1。

**不升 E15**：不声称跨尺度误差传播、参数先验、置信区间或全局方差分解。也不改 `WorldState` / `SchemaVersion` / `state_hash` / 快照 / RNG / tick / 系统调度 / 六臂基线。R84 只新增纯函数、一个独立诊断 bin 与证据目录。

## 2. 语义

### 2.1 日账模型

五个标量，全部整数：

| 符号 | 含义 | 单位 | 默认 |
|---|---|---|---|
| `food_capacity_g` | 区域食物承载力 | 克 | 500 |
| `output_bp` | 环境退化修正（`10,000` = 未退化） | 基点 | 10,000 |
| `maturity_bp` | 演替成熟度（`10,000` = 顶极） | 基点 | 10,000 |
| `growth_bp` | 生产者日增长率（承载能力下方剩余空间的份额） | 基点 | 2,000 |
| `standing_crop_g` | 现有生产者生物量 | 克 | 500 |

计算顺序与 `crates/world-sim/src/nature/ecology.rs` 一致：

```text
base_capacity = food_capacity_g × CARRYING_CAPACITY_PER_CAPACITY_GRAM   (2)
after_output  = floor(base_capacity × output_bp / 10,000)
coefficient   = 2,000 + 8,000 × maturity_bp / 10,000
capacity_g    = floor(after_output × coefficient / 10,000)
headroom      = max(capacity_g − standing_crop_g, 0)
growth_g      = 0                                      若 headroom = 0 或 growth_bp ≤ 0
              = clamp(max(1, floor(headroom × growth_bp / 10,000)), 0, headroom)
```

`floor` 均向零取整，与 `scale_grams` 的 `i128` 乘法/整数除法一致。`growth_g` 的“至少 1 克”下限只在有剩余空间时生效，且被 `headroom` 钳住，所以增长永不超过承载能力。

默认点：

```text
base_capacity = 1,000 g
coefficient   = 10,000 bp
capacity_g    = 1,000 g
growth_g      = 100 g
```

### 2.2 OAT

复用 `world_hydro::sensitivity::one_at_a_time_bounded`，参数顺序固定 `food_capacity, output, maturity, growth, standing_crop`，±`delta_bp`（默认 1,000 = ±10%）。弹性：

```text
E_bp = (高输出 − 低输出) × 50,000,000 / (基准输出 × delta_bp)
```

参数在界上被夹住时用未夹住一侧的单边弹性；基准输出 ≤0、参数基准值 0、`delta=0`、低/高值相等时写 `None`。`maturity=10,000` 与 `output=10,000` 的默认高扰动会被上界夹住，必须走单边弹性，不能把弹性减半。

边界：

- `food_capacity_g`：`(0, 1_000_000_000)`；
- `output_bp`：`(0, 10_000)`；
- `maturity_bp`：`(0, 10_000)`；
- `growth_bp`：`(0, 10_000)`；
- `standing_crop_g`：`(0, 1_000_000_000)`。

输入先夹到上述范围；`food_capacity_g` 或 `capacity_g` 为 0 是合法边界，输出 0、弹性全 `None`，不返回 `None`。

### 2.3 输出

`EcologySensitivityReport`：

- 基准五参数与 `base_capacity_g`、`base_growth_g`；
- 五行，每行给参数名、基准/低/高值、低/高 `capacity_g` 与 `capacity_elasticity_bp`、低/高 `growth_g` 与 `growth_elasticity_bp`；
- `delta_bp`。

默认读数（500 / 10,000 / 10,000 / 2,000 / 500）：

```text
capacity_g = 1,000
growth_g   = 100
```

预期弹性（默认点）：

| 参数 | capacity 弹性 | growth 弹性 |
|---|---:|---:|
| `food_capacity` | 10,000 | 20,000 |
| `output` | 10,000 | 20,000 |
| `maturity` | 8,000（单边） | 16,000（单边） |
| `growth` | None（不参与 capacity） | 10,000 |
| `standing_crop` | None（不参与 capacity） | −10,000 |

`maturity` 的两条弹性按单边公式计算：低值 9,000 → 系数 9,200 → 承载 920 g、增长 84 g；高值被 10,000 夹住，所以是 `(100−84)/100 ÷ 10% = 1.6`，即 16,000 bp。`food_capacity` / `output` 的 growth 弹性是 20,000 bp（承载变化 10% 使剩余空间变化 20%），不是错误。

## 3. CLI

新增独立诊断入口 `ecoctl`（`crates/world-sim/src/bin/ecoctl.rs`）：

```text
ecoctl                         打印默认生态生产者表
ecoctl ecology-sensitivity [选项]
  --food-capacity-g N          区域食物承载力，默认 500
  --output-bp BP               退化修正，默认 10000
  --maturity-bp BP             演替成熟度，默认 10000
  --growth-bp BP               日增长率，默认 2000
  --standing-crop-g N          现有生产者生物量，默认 500
  --delta-bp BP                扰动幅度，默认 1000
  --format table|csv           默认 table
ecoctl help | --help | -h
```

- table：先打印基准五项与 `capacity_g` / `growth_g`，再按 `|growth_elasticity_bp|`（`None` 排最后）降序打印五行；
- csv：逐个参数五行，固定 19 列：
  `food_capacity_g, output_bp, maturity_bp, growth_bp, standing_crop_g, delta_bp, base_capacity_g, base_growth_g, parameter, base_value, low_value, high_value, low_capacity_g, high_capacity_g, capacity_elasticity_bp, low_growth_g, high_growth_g, growth_elasticity_bp`；
- 非法数字、越界值、`delta_bp > 10,000`、未知选项非 0 退出；`--help` 返回 0；
- 无参 `ecoctl` 不读文件、不写文件、不读时钟。

## 4. 测试

`crates/world-sim/src/nature/ecology_sensitivity.rs` 新增至少 8 条：

1. 默认点 `capacity_g` 与 `ecology::producer_capacity` 在真实 `WorldState` 上逐位一致；`growth_g` 与 `ecology::growth_grams` 逐位一致；
2. 默认点 `food_capacity` / `output` 的 capacity 弹性为 10,000 bp、growth 弹性为 20,000 bp；
3. 默认点 `maturity` 是单边弹性（capacity 8,000、growth 16,000），不是被减半的 4,000/8,000；
4. `growth` 对 growth 弹性 10,000、对 capacity 为 `None`；
5. `standing_crop` 对 growth 弹性 −10,000、对 capacity 为 `None`；
6. 退化点（`output=6,000`、`maturity=7,000`、`standing=300`）与直接 `producer_capacity` / `growth_grams` 逐位一致；
7. 饱和点（`standing=capacity`）growth 为 0、growth 弹性全 `None`，capacity 弹性仍可定义；
8. 零值边界（`food_capacity=0`）capacity/growth 全 0、弹性全 `None`；`delta_bp=0` 全 `None`；
9. 3 组参数矩阵与 `ecology::producer_capacity` + `growth_grams` 逐位一致；
10. 参数顺序、行数、非负输出与输入夹取语义。

原有 `world-sim` 单测不得减少。

## 5. 独立复算

`jobs/r84-ecology-sensitivity/verify-ecology.mjs` 只读 CSV，用 BigInt 复算：

- `base_capacity`、`after_output`、`coefficient`、`capacity_g`；
- `headroom`、`growth_g`（含至少 1 克下限与钳制）；
- 两条弹性（含界上单边）；
- 表头、每档五行、顺序 `food_capacity, output, maturity, growth, standing_crop`、总行数。

至少 200 项检查，输出 `RESULT PASS checks=... failures=0 files=...`。默认复算四份：默认点、退化点、饱和点、零值边界。

## 6. 验收

- `cargo test -p world-sim --lib`：原单测 + 新增 ≥8 全过；
- `ecoctl` 的 table/CSV/help/非法参数有原始日志；
- 独立复算至少 200 项 PASS；
- `cargo fmt --all -- --check`、`cargo check --workspace --all-targets --jobs 1`、`cargo clippy --workspace --all-targets --jobs 1 -- -D warnings`、`just world-golden`、`just kernel-vectors`、`just check-generated`、`just check-repo-map`、`just check-boundaries`、`just check-assets`、144 格审计、`just test-population` 全过；
- 全量测试段数 / passed 如实回填，不写预期值；
- 144 格分布仍 **D1 63 / D2 36 / D3 1 / N/A 44**，E15 仍 D1；
- 六条 `state_hash` 与 R83 逐位相同（R84 不改状态/调度）。

## 7. 不做什么

- 不做消费者、捕食、繁殖、三龄级老化、灾害、物种分化、迁移；
- 不把生产者承载/增长当成完整生态链，不把 OAT 的 ±10% 当成参数误差，不把弹性当成置信区间；
- 不新增 schema、命令、事件、系统或 Studio 面板；
- 不因为第三条链就宣布 E15 完成；`OPEN-49` 仍不关闭。

## 8. 风险

- **单边弹性**：默认 `maturity=10,000`、`output=10,000` 的高扰动被上界夹住；必须用单边公式解释，不能读成 8,000/16,000 的对称弹性。
- **结构性零**：`growth` 与 `standing_crop` 不参与 capacity；饱和点的 growth 弹性全 `None` 是结构性的，不是扫描失败。
- **口径混淆**：`growth_g` 是一天的生产者增量，不是净初级生产力、不是总生物量、不是食物供给保证。
- **CLI 位置**：`ecoctl` 是 `world-sim` 包内的独立 bin，只读纯函数；不并进 `worldctl` 的 JSON 命令面，避免改 R31–R83 的 CLI 契约。
