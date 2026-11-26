# R7a SEIR 传染病（facts-only A′）契约

> 依据：`jobs/r7a-seir-habitat/design.md`（409 行）。本文按该文档 §7.1 的槽位逐项填写，
> 并记录与 §7.1 建议不一致的地方（见 §5.5 偏差）。

## 1. 身份与状态

- job_id：`r7a-seir-habitat`（SEIR 部分）
- 状态：in_progress
- owner：r7a-seir-impl（子代理）
- 开始日期：本次运行
- 依赖 job / 外部决策：无外部决策。生境斑块部分**不在本批**（design.md §7.2 要求与 R6 合并升版）。
- 是否可与其他 job 并行：yes（文件面与 R6 只在 `census.rs` / `baseline.json` 相交，见 §7）
- 并行时不会触碰的其他 owned paths：`crates/world-gen/**`、`crates/world-hydro/**`、`crates/world-store/**`

## 2. 目标

在 `crates/world-sim` 里增加一套 **facts-only 的 SEIR 事实层**：暴露/发病/恢复/死亡四类转移
全部是 `seir.*` 事件，外加每天一条 `seir.census` 汇总事实；**不给 `WorldState` 加任何字段，
不升 `SchemaVersion`**，并且**从不写 `Being::alive`**。

### 对应 capability

- `CAP-*：E7 健康/流行病`（`docs/13:100`、`docs/13:321`）。本批只交付 D2（代码 + 参数 +
  失败路径 + 测试 + 一个已核实的一手校准参照），**不声称 D3**。

### 非目标

- **不做**逐 being 健康字段（design.md §2.2 路线 B），不升 `SchemaVersion`。
- **不做**聚合 compartment 状态段（路线 C）。
- **不做**生境斑块（`S = cA^z`）：它必须升版，且得等 R2 落定（design.md §4.3、§7.2）。
- **不做**投影字段：`WorldOverviewRow` / `BeingRow` 不读日志，本批不加感染列（design.md §2.4）。
- **不读归档**：`world-sim` 仍然只扫实时段；A′ 的设计目标正是不依赖归档。
- 感染死亡**不**触发 `Mutation::SetBeingAlive`，因此 `chronicle_system` 的 `deaths` 计数不含它。
- 不属于本批但发现的问题：感染致死要不要成为第五个 `Being::alive` 写者，记在
  `jobs/r7a-seir-habitat/verification.md` §7。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/world-sim/src/seir.rs                    （新建）
crates/world-sim/src/systems/seir_system.rs     （新建）
crates/world-sim/src/systems/mod.rs             （注册：ALL_META 48→49、构造列表、len 断言）
crates/world-sim/src/retention.rs               （seir.census 登记为 Derived）
crates/world-sim/src/lib.rs                     （导出 seir 模块）
crates/world-sim/tests/registry_validation.rs   （冲突集与 len 断言随 49 个系统重新生成）
crates/world-sim/SEIR_CALIBRATION.md            （新建）
jobs/r7a-seir-habitat/contract.md               （本文）
jobs/r7a-seir-habitat/verification.md           （新建）
tests/population/baseline.json                  （仅当六臂读数真的变了才动）
tools/dev/worldctl/src/census.rs                （ABSENT_SYSTEM_IDS 加 52）
```

`crates/world-sim/tests/registry_validation.rs` 与 `tools/dev/worldctl/src/census.rs` 是
**受影响的既有测试与工具**（子代理约定要求一并修好），不是本批的功能目标。

### Forbidden paths（即使相关也不改）

```text
crates/world-sim/src/state.rs        ← 本批核心约束：不给 WorldState 加字段
crates/world-domain/src/version.rs   ← 不升 SchemaVersion
crates/world-store/**                ← 快照与归档格式不动
crates/world-gen/**                  ← R2 刚收口
crates/world-hydro/**                ← R3/R4 刚收口
crates/world-rng/src/purpose.rs      ← 不新增 Purpose 变体（会动 RNG 键空间）
tools/dev/repo-map/**                ← 不新增 crate
docs/dependency-rules.json           ← 不新增 crate 依赖
justfile
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：**否**。
  - 不加 `WorldState` 字段 → `SchemaVersion` 不动（`crates/world-sim/src/state.rs:89` 仍是 23）。
  - 不加 `Purpose` 变体 → RNG 键空间不动（`crates/world-rng/src/purpose.rs` 仍是 20 个）。
  - 新系统 id `52` 追加在 `51`（`HydrologySystem`）之后，不重排任何既有 id。

## 4. 输入与约束

- 必读文档：`AGENTS.md`、`docs/13`（§R7、E7 缺口）、`docs/14`（§SEIR 校准报告）、
  `docs/05-domain-runtime-contracts.md`（系统描述符与事件信封）、`docs/10`（性能预算）、
  本 job 的 `design.md`。
- 相关 ADR：无新增。本批不改任何不可逆边界。
- 当前数据/快照版本：`SchemaVersion 23`、`GeneratorVersion 3`、48 个出货系统（本批后 49）。
- 不可违反的不变量：
  1. **绝不写 `Being::alive`**（design.md §1.1）。感染死亡只是 `seir.died` 事实。
  2. **每个循环都有上限**（`life.rs:131-141` 的样板）：本批每类 `seir.*` 事件每 tick ≤2。
  3. **确定性**：无时钟、无浮点、无 `HashMap`；being 按 `BTreeMap` 序访问，事件按序号升序。
  4. **折叠只读实时段**（照 `nature/mod.rs:22-24`），并且 A′ 让这条从「要全部历史」降级为
     「要最近一天」。
- 未决事项及采用的默认：
  - `Purpose` 复用：**用 `Purpose::Event = 17`**。理由与验证见 `verification.md` §4.2。
  - 感染致死不写 `alive`：按 design.md §1.1 的结论执行，**不由本批裁决**。
- 安全能力：无新增 capability；只写 `StateLens::Narrative`，读 `StateLens::Society` / `Meta`。
- 禁止引入的依赖/技术：无新 crate、无新依赖、无网络、无浮点数学。

## 5. 设计摘要

- 模块与依赖边：
  - `crates/world-sim/src/seir.rs`：纯数据 + 编解码 + 折叠（对应 `life.rs` 的位置）。
  - `crates/world-sim/src/systems/seir_system.rs`：`SeirSystem`（id 52，`Stage::ResolveDomains`，
    读 `Meta`+`Society`，写 `Narrative`，`Cadence::EVERY_TICK`，`parallel_safe = false`）。
- 状态写者：**零**。本批不新增 `Mutation` 变体，只用既有的 `Mutation::AppendEvent`。
- 新命令/事件/proposal：五个新 `KindId`：
  `seir.exposed` / `seir.infectious` / `seir.recovered` / `seir.died` / `seir.census`。
  全部合规（`[a-z0-9._]`、≤64 字节，`crates/world-domain/src/envelope.rs:184-258`）。
- 保留分级：前四类保持默认 `Durable`；`seir.census` 登记为 `Retention::Derived`
  （`retention.rs` 的表 + `derived_kind()` 两处必须同时改，否则 `plan` 与 `retention_of` 会分叉）。
- 失败与降级：种类名构造失败 → `SystemError::InvalidChange`；RNG 耗尽 → `SystemError::Rng`。
  没有"降级为静默跳过"的路径。
- 性能规模与最坏输入：每 tick 折叠 = 一次反向扫描找最近 census + 一次正向扫描转移事件；
  写事件上限 4 类 × 2 + 每天 1 条 census = 每 tick ≤9 条。1,000 being 下与 `life_cycle_system` 同阶。
- 回滚方案：删除两个新文件、回退 `systems/mod.rs` 与 `retention.rs` 的三处注册即可；
  没有状态、没有版本迁移，旧快照照常加载。

### 5.5 与 design.md §7.1 建议的偏差（逐条）

| # | §7.1 的建议 | 本批实际 | 理由 |
|---|---|---|---|
| 1 | `seir.census` payload 含 `location(16)`，按地点各一条 | **全世界一条/天**，payload = `day(4) ‖ s(4) ‖ e(4) ‖ i(4) ‖ r(4) ‖ d(4)` = 24 B，subject 取「最具体的既有实体」 | 基线里 `locations = 14`；按地点各一条就是每天 14 条，直接冲掉「每类每 tick ≤2」这条硬约束。全世界一条既满足上限，又直接回答 A′ 要回答的那个问题（"现在多少人感染"）。按地点的拆分需要空间模型，属于生境斑块（要升版）。 |
| 2 | 建议 id 52 | id **52** | 与建议一致；51 是 `HydrologySystem`，52 空闲。 |
| 3 | 校准参照 R0 = 1.3 | 一致，但**改成一手来源** | design.md §3.3 自陈是 Wikipedia 转述；本次直接读到 Chowell 2008 摘要原文，见 §6.3。 |
| 4 | 未提到 `registry_validation.rs` | 必须重新生成 888 条冲突集 | design.md §2.4 列的 5 处装配点漏了这一处；加系统必然改冲突集。 |

### 行为提取表

| 来源证据 | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| `life.rs:131-141` 每类事实每 tick ≤2 | 无论 1 个还是 1,000 个 being，单 tick 的 `seir.*` 事件数有上界 | `MAX_EXPOSED_PER_TICK = MAX_INFECTIOUS_PER_TICK = MAX_RECOVERED_PER_TICK = MAX_DIED_PER_TICK = 2`，`MAX_CENSUS_PER_TICK = 1` | `the_per_tick_cap_bounds_a_crowded_world` |
| `nature/mod.rs:22-24` 折叠只读实时段 | 归档一搬走，纯 A 会「凭空痊愈」 | A′：每天一条 `seir.census`（`Derived`），折叠 = 最近 census + 其后的转移事件 | `the_fold_survives_archived_transitions`（核心判据） |
| `life_cycle_system.rs:8-11` 不加字段 | 快照布局不变，旧存档照常读 | 不新增 `Mutation` 变体，不加 `WorldState` 字段 | `cargo test -p world-sim` 全绿 + `state.rs` 零改动 |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：暴露 → 发病 → 恢复/死亡四类转移各有一条被写出。
- 边界/失败：per-tick 上限在一千个 being 的世界里仍然成立。
- 确定性/golden：同一 world seed 两次折叠结果逐字节相同。
- **A′ 核心**：把转移事件压到 `DURABLE_KEEP` 之外后再折叠，S/E/I/R 仍与未压缩时一致。
- 回放/存档：不涉及（无状态）。
- 权限/安全：无。
- UI/E2E：无。
- 性能：不单独测，按 `docs/10` 的盘子在 verification 里记推断而非实测。

### 验收命令（从仓库根运行）

```text
cargo check --workspace
cargo test -p world-sim
cargo run --quiet -p kernel-vectors -- --check
cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json
cargo fmt --all --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test -p worldctl --lib
just test-population
```

### 6.3 校准参照（一手来源，已核实）

| 参数 | 值 | 一手来源 | 核实方式 |
|---|---|---|---|
| `R0`（季节性流感） | 平均 **1.3**，年度区间 0.9–2.1 | Chowell, Miller & Viboud 2008, *Epidemiol Infect* 136:852–64, PMID 17634159 | 读到 Europe PMC 的**摘要原文**："mean value 1.3 and important year-to-year variability (range 0.9-2.1)" |
| 潜伏期 | 约 **2** 天，范围 **1–4** 天 | WHO *Influenza (seasonal)* fact sheet | 读到 **WHO 页面正文**："the incubation period, is about 2 days, but ranges from 1–4 days" |
| 病死率 CFR | 1918 年 **>2.5%**；其他流感大流行 **<0.1%** | Taubenberger & Morens 2006, *EID* 12(1):15–22, PMC3291398 | 读到 Europe PMC 的**全文 XML**："Case-fatality rates were >2.5%, compared to <0.1% in other influenza pandemics" |
| 传染期 | 季节性流感 ≥70% 在第 7 天、≥90% 在第 9 天停止排毒 | *Infect Control Hosp Epidemiol* 2025, PMC11883656 | 读到**摘要原文**；这是"排毒代理"，不是直接测得的传染期，按设计默认使用 |

CDC 站点返回 403，**未采用**，因此不存在"引了 CDC 但没打开"的情况。

## 7. 风险与恢复

- 主要风险：`SeirSystem` 加进 `ResolveDomains` 会改变该阶段的镜头冲突集，进而改变
  `registry_validation.rs` 里被钉死的 888 条。处理方式：**重新生成**，不解宽断言。
- 失败检测：`cargo test -p world-sim` 的 `the_shipped_registry_pins_its_exact_conflict_set`。
- 回滚步骤：删两个新文件 + 回退三处注册；无数据迁移。
- 备份/数据恢复：不涉及。
- 需要人工确认的门：**感染致死是否应写 `Being::alive`**——本批按设计文档结论不写，
  但这是产品语义决定，留给后续批次裁决。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`crate::seir`（折叠函数与记录类型）、`SeirSystem`（id 52）、
  `retention_of("seir.census") == Derived`。
- 下一 job 入口：生境斑块（与 R6 合并升版）；感染致死写者裁决；`worldctl explain` 读 `seir.*`。
- 若阻塞：blocker / evidence / unblock_condition / resume_trigger / owner_gate。
