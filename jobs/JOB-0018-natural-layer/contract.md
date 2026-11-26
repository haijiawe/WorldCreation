# JOB-0018 — 自然层（CAP-030 … CAP-036）契约

状态：施工契约（先于实现写下，实现完成后由 `verification.md` 给出证据）。
施工单元：`u-nature`。主理人已冻结接口，本单元不改变任何对外 wire 契约。

## 1. 目标

把 `docs/06-feature-matrix.md` 里 7 条「完全没动」的自然层能力，落成 `world-sim` 中的**真实机制**：

| CAP | 名称 | 旧工程来源 | 本单元机制 |
| --- | --- | --- | --- |
| CAP-030 | 地质、地形、地理、领土 | `nature/{GeologyTerrain,GeographyTerritory}Engine.ts` | 区域站点格 + 邻接 + 海拔/地形派生 + 领土声明（邻接门控）+ 区域资源边界不变量 |
| CAP-031 | 气候、天气、环境退化 | `nature/{Climate,Weather,Environment}Engine.ts` | 季节天气分布、温度、极端天气触发、退化累积与「无活动 N 日后恢复」 |
| CAP-032 | 生态：生物量/植物/能量/养分/个体/出生 | `nature/Ecology*.ts` | 生物量账本、生产量增长、营养级能量传递守恒、出生（物种裂变守恒）、个体派生读模型 |
| CAP-033 | 捕食、兽群、生物行为、受伤 | `CreatureAgentEngine.ts`、`shared/domain/creatureBehavior.ts` | 栖息地门控的捕食、兽群稀释、受伤风险派生、需求/胃内容物派生 |
| CAP-034 | 灾害、灾变、瘟疫 | `DisasterEngine.ts`、`EcologyCatastrophe.ts`、`PlagueEngine.ts` | 地形/季节门控的灾害抽签、生命周期（active/recovering/past）、恢复事件、重复触发幂等、瘟疫 |
| CAP-035 | 种族生态、迁徙、混血、文明等级 | `RaceEcologyEngine.ts` | 迁徙（邻接 + 压力门控，可追溯记录）、混血（同营养级 + 生物量守恒，可追溯）、文明等级派生 |
| CAP-036 | 生态资源同步与动物个体观察 | `EcologyResourceSync.ts`、`EcologyIndividuals.ts` | 区域生物量 → 地点食物库存的绝对写同步（幂等、不双计）、个体观察读模型 |

## 2. Owned paths（本单元可写）

- `crates/world-sim/src/nature/**`
- `crates/world-sim/src/systems/nature_world_system.rs`
- `crates/world-sim/src/systems/nature_life_system.rs`
- `crates/world-sim/src/systems/mod.rs`（注册两个新系统）
- `crates/world-sim/src/change.rs`、`crates/world-sim/src/applier.rs`（追加 4 个 `Mutation` 变体）
- `crates/world-sim/src/lib.rs`（导出 `nature` 模块）
- `crates/world-sim/tests/nature.rs`、`crates/world-sim/tests/registry_validation.rs`（同步系统数与冲突集）
- `jobs/JOB-0018-natural-layer/**`

## 3. Forbidden paths（本单元不写）

`crates/app-api/**`、`crates/world-store/**`、`crates/world-ai/**`、`crates/model-client/**`、
`crates/process-guard/**`、`tools/**`、`tests/**`（仓库根）、`justfile`、`docs/**`、`apps/**`、`assets/**`。

`crates/world-domain/**` 名义上可写，但本单元**不改**：所有新数值都用既有 `Grams`/`BasisPoints`/`CentiCelsius`。

## 4. 不变量（可单独证伪）

1. **区域邻接/资源边界（CAP-030）**：站点格 `SITE_GRID_WIDTH = 8`，`are_adjacent` 只在曼哈顿距离为 1 时为真；任一区域满足 `Σ(location.food_capacity) ≤ region.food_capacity`，`nature_world_system` 运行后 `geography::resource_boundary_violations` 必须为空。
2. **季节周期/极端值/退化恢复（CAP-031）**：温度是 `(season, climate_code)` 的纯函数且夏 > 冬；极端天气只从该季节的权重表里抽；退化等级 `0..=100`，每游戏日最多 `+5`（极端天气）或 `+10×灾害等级`（灾害），无新增退化满 `30` 游戏日后每日 `-2`，且不会低于 0。
3. **单位统一/守恒/个体不反写种群真源（CAP-032）**：所有生物量都是 `Grams`；捕食与植食是**转移**，`Σ biomass` 在一次转移前后严格相等；出生/混血把母体生物量**转移**给子代，同样严格相等；个体只由 `individuals::observe` 派生，任何 `IndividualView` 都不写回 `Ecology`。
4. **栖息地门控/需求与肠道状态（CAP-033）**：捕食者与猎物必须在同一栖息地（同一 region）才可能发生转移；`hunger` 由胃内容物派生（`gut` 由最近一次捕食事件的质量换算），`injury` 由捕食事件的受伤风险派生，均不回写 `Being.hunger`/`Being.energy`。
5. **生命周期与幂等（CAP-034）**：灾害阶段由 `(start_day, end_day, recovered_day)` 决定；同一 `(kind, region)` 在「未恢复」窗口内不会再次启动（幂等）；恢复事件对同一 `start_day` 至多一次。
6. **迁移/混血可追溯（CAP-035）**：每次迁徙写 `nature.population.migration`（from/to/count/tick），事件里的 `count` 必须等于同一 tick 实际 `SetBeingLocation` 的数量；每次混血写 `nature.species.hybrid`（parent_a/parent_b/child/biomass/tick），父代与子代都必须存在且生物量守恒。
7. **资源同步不双计（CAP-036）**：同步是**绝对写**，目标值只由 `(location.food_capacity, region 生产者生物量, 退化修正)` 决定，与当前库存无关；因此 `target(target(x)) == target(x)`，重复同步不累积。

## 5. Schema 影响

**无。** 不新增 `WorldState` 字段，不新增 `Ecology`/`Physical`/`Society` 字段，不动
`crates/world-domain/src/version.rs` 与 `crates/world-store/src/snapshot.rs` 的 `SUPPORTED_SCHEMA_VERSIONS`，
不重生成 `tests/kernel-vectors`、`tests/world-golden`。

自然层的持久状态全部放在**既有字段**里：

- `Ecology.biomass: BTreeMap<EntityId, Grams>`（物种 → 生物量）
- `Ecology.species: Vec<SpeciesRecord>`（物种名册；新增物种用 `AddSpecies`）
- `Physical.regions[].food_capacity`、`Physical.locations[].food_stock/food_capacity/regen_per_tick`
- `Society.beings[].location`（迁徙）
- `Narrative.events`（`nature.*` 事件日志：天气、退化、灾害、瘟疫、捕食、出生、混血、迁徙、领土）

活动态（灾害阶段、退化等级、领土归属、迁徙/混血历史、个体观察）**从事件日志派生**，
不落新表：这样「可追溯」和「幂等」都变成对同一条日志的断言，而不是两份可能漂移的副本。
派生窗口 `EVENT_SCAN_WINDOW = 512`（只看最近 512 条事件），保证每 tick 成本 O(1) 而不是 O(事件数)。

`Mutation` 追加 4 个变体（`Mutation` 不序列化、不进快照，仅 `world-sim` 内部使用）：

| ordinal | 变体 | aggregate | field |
| --- | --- | --- | --- |
| 20 | `SetBiomass { species, value }` | `ecology` | `biomass` |
| 21 | `SetRegionCapacity { id, food_capacity }` | `region` | `food_capacity` |
| 22 | `SetLocationCapacity { id, food_capacity, regen_per_tick }` | `location` | `capacity` |
| 23 | `AddSpecies { id, name, trophic_code, biomass }` | `ecology` | `species` |

## 6. 系统

| id | 名称 | Stage | Cadence | reads | writes | parallel_safe |
| --- | --- | --- | --- | --- | --- | --- |
| 18 | `NatureWorldSystem` | `DerivePhysical` | 每 tick | Meta, Physical, Ecology, Narrative | Physical, Ecology, Narrative | false |
| 19 | `NatureLifeSystem` | `ResolveDomains` | 12 tick | Meta, Physical, Ecology, Society, Narrative | Physical, Ecology, Society, Narrative | false |

两者都只在 `nature::layer_active(state)`（`primary_planet.is_some() && !regions.is_empty()`）时动作；
否则直接 `Ok(())`，不产出任何 mutation/事件。这样既有的 `common::registry()` fixture
（`primary_planet = None`）与空世界断言不受影响。

`default_registry()` 由 17 个系统变 19 个：`systems::ALL_META` 同步，`registry_validation.rs`
的系统数与冲突集同步（用真实 registry 打印生成，不手算）。

## 7. 测试清单

单元测试（`crates/world-sim/src/nature/*.rs` 内 `#[cfg(test)]`）：

- 站点/邻接/地形/边界（geography）
- 天气权重和 = 10 000、只抽本季合法天气、温度季节序（climate）
- 退化累积/恢复/输出修正（environment）
- 转移守恒、出生守恒、栖息地（ecology）
- 捕食捕获率上界、兽群稀释、受伤（predation）
- 灾害门控、等级/时长/损失、阶段、幂等判据（hazard）
- 迁徙规模、混血门控、文明等级（race）
- 资源同步幂等（resource_sync）
- 个体观察确定性、不写状态（individuals）

集成测试 `crates/world-sim/tests/nature.rs`（跑真实 registry）：

- 守恒恒等式：一次捕食转移前后 `Σ biomass` 相等
- 栖息地门控：不同 region 的捕食者/猎物不发生转移
- 灾害幂等：同一 region 在未恢复窗口内只出现一个 `nature.disaster.start`
- 迁徙可追溯：事件里的 count 等于实际 `SetBeingLocation` 数，from/to 与 payload 一致
- 资源同步不双计：连续两 tick 同步后库存等于目标值，不累积
- 退化恢复：极端天气后退化上升，无活动 30 日后回落
- 确定性：同 seed 两次跑 240 tick，`state_hash` 相等

## 8. 门禁

- `cargo fmt --all -- --check`
- `cargo clippy --all-targets --all-features -- -D warnings`
- `cargo test -p world-sim --all-targets`
- `cargo test`（全仓）
- `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json`
- 变异测试 ≥ 3 条（打在核心机制上，记录原始失败文本）

构建目录：`$env:CARGO_TARGET_DIR='D:\WorldCreation\.tmp\target-nature'`，交付后删除。