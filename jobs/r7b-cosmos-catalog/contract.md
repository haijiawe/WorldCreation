# r7b-cosmos-catalog 契约

> 依据：`jobs/r7b-cosmos-catalog/design.md`（392 行，只读分析产物）。
> 本文件只写「本批做什么、边界在哪、怎么验收」，不重复设计论证。

## 1. 身份与状态

| 项 | 值 |
|---|---|
| job_id | `r7b-cosmos-catalog` |
| 状态 | completed |
| owner | r7b-catalog-impl（lead 派发） |
| 开始日期 | 2026-11-28 |
| 依赖 | R2（种子链，已收口）；R5a（`SchemaVersion` 23，已收口） |
| 并行性 | 否。它让 `WorldOutput` 字节变 → `world_id` 变 → `state_hash` 变，与 R6 抢
|  | `tests/population/baseline.json` 这个公共写点。**本批不碰 baseline**（见 §7）。 |

## 2. 目标

在 `crates/world-gen` 里加 S0–S2 的「目录 + 统计代理」，并把三层的常数登记成有出处的溯源。

| 尺度 | 产出 | 关键约束 |
|---|---|---|
| S0 宇宙背景 | `age_kyr`、`redshift_micro`、`cmb_milli_kelvin`、`epoch` + 四个登记常数 | `T = T₀(1+z)` 纯整数；`world-math` 不加任何函数 |
| S0 红移↔时间 | 78 点冻结锚点表 + 分段线性插值 | 分段常数会让温度跳变；多项式要 `powf`，撞红线 |
| S1 大尺度结构 | 100 Mpc 盒子里 512 个晕（位置 + 质量 + UI 分组标签） | 统计代理，不做 N 体；**只能判 D1** |
| S2 星系目录 | 128 颗星系（序号 / 质量 / 形态 / 金属丰度 / SFR 三段） | 128 是**本仓选择**，设计卡没给数量 |

### 对应 capability

- `CAP-014`（派生种子链）：S0–S2 的种子在这一批第一次有内容消费方。
- 设计格 `S0-E0` / `S0-E1` / `S0-E2`、`S1-E1` / `S1-E2`、`S2-E5`：本批**补证据，不升级**。
  `docs/15-144-grid-audit.csv` 是 R2 的产物，本批一个字都没改（含判定列）。

### 非目标

- 全 N 体引力演化、真实星系图、1:1 地球：设计 §6.1 的永久排除项。
- S0 的「视界 46.5 Gly / 可观测球 / 共动坐标」、CMB 功率谱与天图：`docs/14:257` 给的 R7b
  范围只到「年龄 / 红移 / CMB 温度」。
- 不升 `SchemaVersion`（见 §3）。
- 不把 `Universe` 改成从 S2 星系目录派生（设计 §4.1 的已知裂隙，留给 R6 之后）。
- 不改 `Purpose` 闭集：继续借 `Purpose::Fate`（设计 §4.2）。

## 3. 范围与所有权

### Owned paths（实际改动的）

```text
crates/world-gen/src/catalog.rs            新增：S0/S1/S2 目录与纯函数
crates/world-gen/src/output.rs             WorldOutput 末尾追加 catalog
crates/world-gen/src/pipeline.rs           构造时填值
crates/world-gen/src/provenance_section.rs PROVENANCE_SCHEMA 1→2，追加三条 DatasetProvenance
crates/world-gen/src/lib.rs                导出
crates/world-gen/src/version.rs            CURRENT 3→4
crates/world-gen/tests/catalog.rs          新增 20 条测试
crates/world-gen/tests/provenance_section.rs 更新两条既有断言 + 新增一条数据集分类断言
tests/world-golden/golden/world-golden.txt 重钉
crates/app-api/src/materialise.rs          REALISTIC_EARTH_SEED_ONE_STATE_HASH 重钉
jobs/r7b-cosmos-catalog/contract.md        本文件
jobs/r7b-cosmos-catalog/verification.md    验证记录
```

`docs/agent-map.md` 由验收命令 `repo-map --out` 重写，属生成物（见 verification §6）。

### Forbidden paths（一个字都没改）

```text
crates/world-sim/**                R6 的边界（WaterNet，schema 24）
crates/world-store/**              R6 的边界
crates/world-hydro/**              R6 的边界
crates/world-domain/**             SchemaVersion 不动
docs/15-144-grid-audit.csv         R2 的产物
tests/population/baseline.json     R6 与 R7b 的公共写点，由 lead 统一重钉
docs/dependency-rules.json
justfile
```

### 共享契约变更

- **不改 `SchemaVersion`**（仍为 24）。S0–S2 是 `(种子, 常数)` 的纯函数、永不改变、无逐 tick
  消费者，所以进 `WorldOutput` 不进 `WorldState`。先例是 `provenance_section.rs` 把整段溯源
  挡在快照之外。
- **改 `GeneratorVersion` 3→4**：`WorldOutput` 多装了一段目录，这是世界内容的语义变更。
- **改 `PROVENANCE_SCHEMA` 1→2**：数据集出处从 1 条变 4 条。它只影响 `WorldOutput` 的字节。
- **改 `WorldOutput` 的线格式**：`catalog` 追加在**末尾**（`feedback` 与 `provenance` 之后）。
  `postcard` 不是自描述的，重排会让所有既有世界的每个字段错位。

## 4. 输入与约束

- 必读：`AGENTS.md`、`docs/13` §7 R7、`docs/14` §6 R7、`docs/09` OPEN-37/38、
  `jobs/r7b-cosmos-catalog/design.md`。
- 当前数据版本：`SchemaVersion` 24、`GeneratorVersion` 4（本批之后）。
- 不可违反的不变量：
  1. `WorldOutput` 字段只能追加，不能重排。
  2. 领域代码不得调用依赖平台 libm 的超越函数。
  3. `Ω_Λ` 是推导值，不是独立实测。
  4. S1 对焦点行星零影响，不许写成「有用途」。
  5. `#![deny(missing_docs)]`：所有新类型、字段、常量都要中文文档注释。
- 禁止引入的依赖：无新增依赖（`world-gen/Cargo.toml` 未改）。

## 5. 设计摘要

- **模块与依赖边**：新增 `crate::catalog`，只依赖 `world-rng`（流）、`world-domain`（无）、
  `serde`。没有新增 crate 依赖边（`boundary-check` 报 `dependency_edges=55`，与改前一致，
  见 verification §3）。
- **状态写者**：无。本批不产生任何 tick 期写入。
- **随机流分配**：三条合成 entity id `seed_entity(S0/S1/S2 level, 0)`，最高字节 `0xFF`，
  与真实 `EntityKind`（码 `0..=10`）不相交；`Purpose::Fate`（借第二次）；`tick = 0`。
  测试 `catalog_streams_cannot_collide_with_layer_streams` 钉着这条。
- **失败与降级**：唯一失败模式是随机流取尽（`GenError::Rng`），每次生成最多几千次抽取。
- **性能规模**：目录编码 7,729 字节；生成耗时中位数 107.1 µs（含目录 70.9 µs）。
- **回滚**：`catalog` 是末尾字段，删掉它 + 把 `GeneratorVersion` 退回 3 + 重钉金样即可。

## 6. 测试与验收

### 新增/更新的测试

- 正向：`crates/world-gen/tests/catalog.rs` 20 条（同 seed 同字节、三层覆盖各自独立、CMB
  整数式逐样本复算、锚点表严格递减、六点验收 ≤1%、`Ω_Λ = 1 − Ω_m`、晕/星系值域、目录
  自洽、穿越线格式）。
- 边界/失败：`cmb_milli_kelvin(-5)` 按 0 处理；插值在表两端夹取；晕质量分位权重和为
  `HALO_MASS_WEIGHT_TOTAL`。
- 确定性/golden：`same_seed_generates_the_same_catalog_bytes` + 重钉后的 `world-golden`。
- 红线：`the_catalog_module_uses_no_transcendental_function` 用 `include_str!` 编译期嵌入
  源码扫描（运行时读盘会撞 `io_free: true`，见 verification §6 的偏差条）。
- 溯源：`the_cosmos_datasets_carry_the_right_class_and_seed` 钉 HYBRID/SEEDED 分类与种子。

### 验收命令（从仓库根运行，逐条记退出码）

```text
cargo check --workspace
cargo test -p world-gen
cargo run --quiet -p world-golden -- --check
cargo run --quiet -p kernel-vectors -- --check
cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json
cargo run --quiet -p repo-map -- --out docs/agent-map.md
cargo fmt --all --check
cargo clippy --all-targets --all-features -- -D warnings
```

### 完成定义

- 同 seed 同目录、改任一层种子只有那一层变、CMB 纯整数 —— 全部有测试。
- `kernel-vectors --check` 的 diff 必须为空（它钉 Philox KAT 与 `domain.envelope.*` 的 schema，
  与本批无关）。**实测不为空，原因见 verification §6 第 3 条**：那是 R6 已把
  `SchemaVersion::CURRENT` 升到 24 造成的，不是本批改动。
- `tests/population/baseline.json` 不改，由 lead 在两批都落地后统一重钉。

## 7. 风险与恢复

- **主要风险**：`baseline.json` 的六组 `state_hash` 会变（`WorldOutput` 字节变 → `world_id`
  变）。本批**故意不改它**，留给 lead 统一重钉。
- **失败检测**：金样的四类计数器（biosphere / civilization / narrative / feedback）在重钉
  前后逐字相同；它们若变，说明目录内容渗进了 L0–L6 的随机流，那是接线错误而不是重钉。
- **回滚步骤**：见 §5 最后一条。
- **备份**：改前已 `Copy-Item` 7 个待改文件到 `.tmp/r7b-backup/`（仓库没有 `.git`）。

## 8. 交接

- 后续可用：`world_gen::catalog::*`（`CosmosCatalog` / `CosmicBackground` /
  `LargeScaleStructure` / `GalaxyCatalog` 与各自的纯函数）。
- 后续必须做：`tests/population/baseline.json` 的统一重钉（lead）。
- 已知未还的债：`Purpose::Cosmology` 专用 purpose；`Universe` 从 `galaxy` 种子派生；
  晕质量函数的一手文献参照。
