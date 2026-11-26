# JOB-0014-inter-region-trade 契约

> 本批交付 `CAP-044`：市场之间的跨区粮食运输（确定性成本模型），以及 `being.born` /
> `being.died` 两个事件 kind 的生产者 —— 在此之前两个常量已定义但没有任何系统发射它们，
> 所以编年摘要里的 births / deaths 恒为 0。

## 1. 身份与状态

- job_id：JOB-0014-inter-region-trade
- 状态：completed（CAP-044 判定为「部分」，缺口见 `verification.md` §6）
- owner：u-trade（子代理），主理人 lead 统一提交
- 开始日期：2026-11-16
- 依赖 job / 外部决策：JOB-0007（economy：整数定价、grain ledger、市场税）、JOB-0008
  （society：人口曲线基线 691 alive / 18 births / 327 deaths）、JOB-0009（narrative：
  `narrative.tick_digest`）
- 是否可与其他 job 并行：yes；本批只动 `crates/world-sim`、`crates/world-domain`、
  `tools/dev/worldctl` 与本 job 目录
- 并行时不会触碰的其他 owned paths：`crates/app-api`、`apps/studio`、`crates/fate-engine`、
  `crates/model-client`、`crates/world-ai`、`crates/agent-runtime`、`assets`、`docs`

## 2. 目标

同一 seed 的两跑逐 tick `state_hash` 相等，并且在此前提下：粮食能从 surplus 市场沿一条
有成本（实打实烧粮 + 公会抽成）的路线运到 deficit 市场，冷区因此在 1,000 being × 1,000 tick
里多活下来一批人；`being.born` / `being.died` 有真实生产者，编年摘要的 births / deaths
两列不再是结构性零。

### 对应 capability

- `CAP-044`：商业公会、贸易、运输、货币通胀（`docs/06-feature-matrix.md:57`）
- `CAP-041`（编年摘要，间接）：`narrative.tick_digest` 的 births / deaths 两列变真

### 非目标

- 本批不做图级路网：状态里没有坐标、没有邻接边、没有 route 实体，hop 数是用于给路线排序的
  伪度量。详见 `verification.md` §6.2。
- 本批不做货币通胀模型：公会抽成（levy）只进 `Polity::treasury`，没有钱包、没有价格指数、
  没有货币供应量。
- 本批不改 `docs/`：`docs/05-domain-runtime-contracts.md` 的系统表与 digest 布局描述、
  `docs/06-feature-matrix.md` 的 CAP-044 状态行需要主理人同步（清单见 `verification.md` §7）。
- 不属于本批但发现的问题记录位置：`verification.md` §6（未验证项）与 §7（交接）。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/world-sim/**
crates/world-domain/**
tests/kernel-vectors/**      （仅在需要重生成金样时；本批实际无需重生成）
tests/world-golden/**        （同上）
tools/dev/worldctl/**
jobs/JOB-0014-inter-region-trade/**
```

### Forbidden paths（即使相关也不改）

```text
crates/app-api/**
apps/studio/**
crates/fate-engine/**
crates/model-client/**
crates/world-ai/**
crates/agent-runtime/**
assets/**
docs/**
jobs/JOB-000*/** 等其它 job 目录
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：**否**。
  - `WorldState` 没有新增字段（trade 只用既有的 `Economy.markets` 与 `Polity.treasury`），
    所以 `SchemaVersion::CURRENT` 保持 **5**，没有迁移。
  - tick 顺序不变：新系统 id 17 在 `Stage::ResolveDomains` 内按 id 升序排在 16 个既有系统
    之后。
  - RNG 不变：贸易不用随机数。
- 若 yes：不适用。
- **但有一条行为契约改变**（不是格式改变）：`narrative.tick_digest` 的 payload 从 12 字节
  `tick(8) ‖ observed_events(4)` 变成 24 字节 `tick(8) ‖ alive(4) ‖ births(4) ‖ deaths(4) ‖
  accepted(4)`（与 `chronicle_system::DIGEST_PAYLOAD_LEN` 同一布局）。理由与影响见
  `verification.md` §2.3；`docs/05` 对应段落需主理人同步。

## 4. 输入与约束

- 必读文档：`docs/06-feature-matrix.md`（CAP-044 行）、`docs/05-domain-runtime-contracts.md`
  （系统表、单位约定、digest 布局）、`docs/02` 确定性规则、`AGENTS.md`、
  `jobs/JOB-0007-nature-and-economy/verification.md`、
  `jobs/JOB-0008-society-and-civilization/verification.md` §3.1。
- 相关 ADR：确定性内核（同步 tick 内禁 IO/网络/随机时钟；一切随机走 `world-rng`）。
- 当前数据/快照版本：`SchemaVersion::CURRENT == 5`（本批不升）。
- 不可违反的不变量：
  - 同一 seed 两跑逐 tick `state_hash` 相等 ⇒ 禁 `f64`、禁 `HashMap` 迭代顺序、禁系统时钟、
    禁未播种随机；一切遍历用 `BTreeMap` 升序。
  - 粮食守恒：`origin.stock −= shipped`、`destination.stock += delivered`、
    `burned == shipped − delivered > 0`，且任何市场不得被运到低于 `target_stock`。
  - `world-sim` / `world-domain` 无 IO（`io_free` 边界检查会拦）。
- 未决事项及采用的默认：
  - 「路网」在本抽象层做不到 ⇒ 采用确定性成本模型（`hops` = 同 region 1 跳，跨 region
    `1 + |region 序号差|`，截断到 `MAX_HOPS = 4`），并**明说它不是路网**。
  - 「货币通胀」无法在不加状态的前提下建模 ⇒ 只做公会抽成入国库，标记为 CAP-044 的缺口。
- 安全能力：不新增任何能力。
- 禁止引入的依赖/技术：不新增 crate 依赖；不用 `f64`；不在 tick 内做 IO。

## 5. 设计摘要

- 模块与依赖边：
  - `crates/world-sim/src/systems/trade_system.rs`（新，id 17）只依赖
    `world_domain`（单位、stage、cadence）与 crate 内的 `economy` / `state` / `change`。
  - 依赖方向不变：`world-domain ← world-sim ← …`。
- 状态写者：
  - `Economy`：17 号系统写 `GoodLedger.stock` / `produced_last` / `consumed_last`（与 7/8/9/10
    号系统同为写者，所以并行安全标记为 false，并被注册表冲突集收录）。
  - `Polity`：17 号系统 `AddPolityTreasury` 累加 levy（与 10/12 号系统同为写者）。
  - `Narrative`：2 号系统（needs）新增 `being.died`，11 号系统（population）新增
    `being.born`；两者都只 `AppendEvent`，不写别的 narrative 字段。
- 新命令/事件/proposal：
  - 事件 `trade.clearing`，payload 32 字节 `shipped(8) delivered(8) burned(8) levy(8)`（LE i64）。
  - 事件 `being.born`，payload 24 字节 `tick(8) newborn_id_raw(16)`；subject 是出生地
    （`applier` 要求 subject 在 pre-tick 已存在，新生儿不满足）。
  - 事件 `being.died`，payload 12 字节 `tick(8) hunger(4 i32)`；subject 是该 being。
- 失败与降级：路线若会把整船货烧光（`delivered == 0`）则不发货，不产生无货的成本；
  无 surplus / 无 deficit 时本系统零写入（`ChangeSet::is_empty`）。
- 性能规模与最坏输入：路线数 = surplus 市场数 × deficit 市场数（本世界 14 个市场 ⇒ ≤49），
  排序后贪心分配，O(n·m·log(n·m))，1,000 being × 1,000 tick 的 release census 约 13–16 s。
- 回滚方案：删掉 `systems/mod.rs` 里 `TradeSystem` 的一行注册即回到 16 系统；事件生产者是
  独立的两处 `AppendEvent`，可单独回退。

### 行为提取表

| 来源证据（旧代码路径/测试） | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| `crates/world-sim/src/systems/market_system.rs`（10 号只报价与收税，不搬货） | 每个 market 的粮食库存各自独立演化，良田积压、冷区归零 | 新增 17 号系统，每 tick 把 surplus 市场的粮按路线运到 deficit 市场 | `trade_system::tests::a_surplus_feeds_a_deficit` |
| `crates/world-sim/src/economy.rs::GoodSpec::target_stock`（GRAIN 600） | 价格围绕目标库存回归 | 只有 `stock > target` 才算 surplus、`stock < target` 才算 demand；任何市场不得被运到低于 target | `one_market_is_never_stripped_below_its_target` |
| `crates/world-sim/src/systems/chronicle_system.rs`（16 号：`EVENT_KIND_BEING_BORN/DIED` 已定义、无生产者） | 24 字节 digest 的 births / deaths 恒 0 | 2 号在饿死时发 `being.died`、11 号在出生时发 `being.born`；digest 计数逻辑改为公共函数，由 6 号与 16 号共用 | `needs_system::tests::a_starving_being_emits_a_death_event`、`population_system::tests::every_birth_emits_a_birth_event_at_the_location`、`tests/chronicle.rs::a_being_that_starves_through_a_whole_tick_reaches_the_digest` |
| `crates/world-sim/src/systems/narrative_system.rs`（6 号：12 字节 digest，在默认注册表里每 tick 抢先发射，使 16 号永远让位） | 出货注册表的 digest 只有 tick + observed，没有人口 | 6 号改发 24 字节 chronicle 布局；16 号保留「已有 digest 则让位」的守卫作为精简注册表的后备 | `narrative_system::tests::a_birth_and_a_death_reach_the_digest` |
| `crates/world-sim/src/applier.rs::Mutation::AppendEvent` 校验（subject 必须是 pre-state 实体） | 事件不能挂在还不存在的实体上 | `being.born` 的 subject 用出生地 location | `population_system::tests::every_birth_emits_a_birth_event_at_the_location` |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：`trade_system` 10 条单元测试（surplus→deficit、无损不发货、路线成本随 hop 上升、
  levy 上界、账本恒等式、clearing 事件、确定性、不击穿 target、无饥饿世界零写入）；
  `needs_system` 2 条（饿死发事件 / 未饿死不发）；`population_system` 1 条（每次出生一个事件，
  主体是出生地）；`tests/chronicle.rs` 2 条整 tick 端到端（饿死与出生分别到达 digest）。
- 边界/失败：`transport_always_costs_at_least_one_gram`、`trade_without_a_deficit_does_nothing`、
  `hunger_free_world_is_untouched`。
- 确定性/golden：`trade_is_deterministic_across_runs`；census 同 seed 两跑同 `state_hash`；
  `kernel-vectors --check` 与 `world-golden --check` 无 diff（本批不改金样）。
- 回放/存档：`cargo test -p world-sim --all-targets` 内的 `session_persistence`、`determinism`。
- 权限/安全：不适用（无新能力）。
- UI/E2E：不适用（本批不碰 `apps/studio`）。
- 性能（如有）：`tools/dev/worldctl/src/bin/census.rs` release 构建，1,000 being × 1,000 tick。

### 验收命令（从仓库根运行）

```text
cargo test -p world-sim --all-targets
cargo test -p world-domain --all-targets
cargo clippy -p world-sim -p world-domain --all-targets --all-features -- -D warnings
cargo fmt --check
cargo run -q -p boundary-check -- --rules docs/dependency-rules.json
cargo run -q -p kernel-vectors -- --check
cargo run -q -p world-golden -- --check
# 本批额外：人口对照（release，约 15 s/臂）
cargo build --release -p worldctl --bin census
cargo run -q --release -p worldctl --bin census -- --seed 1 --beings 1000 --ticks 1000 --spawn even --movement off --forage off --trade off
cargo run -q --release -p worldctl --bin census -- --seed 1 --beings 1000 --ticks 1000 --spawn even --movement off --forage off --trade on
```

每项真实退出码与原始输出见 `verification.md` §5。

### 完成定义

- 对应 CAP 有真实入口和证据：是（census 可复跑，数字见 `verification.md` §3）。
- 无越界依赖，生成物无 diff：是（boundary-check 0 violation；两个 golden `--check` 通过）。
- 涉及状态时 golden/replay/round-trip 通过：是（未加状态字段，schema 仍 5）。
- 涉及 AI 时离线和坏输出不会阻塞 tick：不适用。
- `verification.md` 已写实测/推断/未验证/偏差：是。
- 未完成项明确保留为后续 job：是（路网、货币通胀，见 `verification.md` §6）。

## 7. 风险与恢复

- 主要风险：①「贸易」被误读为图级路网；②digest 布局改变打断依赖 12 字节布局的外部消费者；
  ③运输把市场运到 target 以下造成新的人为短缺。
- 失败检测：`one_market_is_never_stripped_below_its_target`、
  `the_ledger_identity_holds_for_one_shipment`、census 的 `grain_by_location` 分布、
  两条 12 字节布局断言（`narrative_system` 与 `tests/chronicle.rs`）。
- 回滚步骤：删 `systems/mod.rs` 的 `Box::new(TradeSystem::new())`；恢复 `narrative_system::run`
  的 12 字节 payload；删两处 `AppendEvent`。
- 备份/数据恢复：不涉及（无状态格式变化，旧快照仍可读）。
- 需要人工确认的门：digest 布局是跨 job 契约，需主理人确认后再同步 `docs/05`。

## 8. 交接

- 完成后哪些路径供下一 job 使用：
  - `crates/world-sim/src/systems/trade_system.rs`（常量 `MAX_SHIPMENT_PER_ROUTE`、
    `LOSS_PER_HOP_BP`、`LEVY_PER_HOP_BP`、`MAX_HOPS`、`EVENT_KIND_TRADE_CLEARING`）
  - `tools/dev/worldctl/src/bin/census.rs`（人口/贸易采样器，带 `--trade/--movement/--forage`
    三个开关）
  - `crates/world-sim/src/systems/chronicle_system.rs::digest_payload`（6 号与 16 号共用）
- 下一 job 入口：真路网（route 实体 + 邻接边 + 车次）与货币通胀需要新的 `WorldState` 字段，
  届时 `SchemaVersion::CURRENT` 6。
- 若阻塞：不阻塞。CAP-044 判「部分」，缺口在 `verification.md` §6。