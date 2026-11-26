# JOB-0045 — 工业层（CAP-046）：工坊、发明与动力阶梯

> 状态：`completed`（**本批施工已完成**）—— 能力判定为 **partial**（见 `verification.md` §9）。
> 施工状态看下面的 Owned paths / 验收命令 / 变异是否做完；能力判定看 `docs/06-feature-matrix.md` §1.1 的 CAP-046 现状列。
> 两者不是同一句话。

## 身份

| 项 | 值 |
|---|---|
| Job | JOB-0045 |
| 能力 | CAP-046 蒸汽机械与产业跃迁 |
| Owner | 主理人（lead，亲手施工） |
| 起始 HEAD | `cadbd2f` |
| schema 影响 | **无**。`SchemaVersion` 仍 5；工坊、发明、动力等级全部是事实，一个状态字段都没加；kernel-vectors 3,418 B / 44 向量与 world-golden 234 / 33 世界**未重生成** |
| 注册表影响 | 系统 **36 → 37**（`IndustrySystem` 37）；冲突集 **483 → 523** |

## Owned paths（本次只动这些）

- `crates/world-sim/src/industry/{mod,power,workshop,invention}.rs`（新建）
- `crates/world-sim/src/systems/industry_system.rs`（新建）
- `crates/world-sim/src/lib.rs`（加一行 `pub mod industry;`）
- `crates/world-sim/src/systems/mod.rs`（`pub mod` / `pub use` / `ALL_META` 36→37 / `default_registry` / doc）
- `crates/world-sim/tests/registry_validation.rs`（`registry.len()` 36→37、冲突集整表 483→523、计数说明段）
- `crates/world-sim/tests/industry.rs`（新建，10 条集成测试）
- `jobs/JOB-0045-industry/**`

## Forbidden paths（本次没有写）

- 一切状态布局（`crates/world-sim/src/state.rs`）：加字段 = 升 `SchemaVersion` = 重生成 44 kernel-vectors + 234 world-golden + 人口四臂基线。
- `crates/world-sim/src/change.rs`：本批**没有**新增 `Mutation` 变体。工坊、发明、动力全是 `AppendEvent`。
- `crates/world-sim/src/systems/technology_system.rs`：科技梯子是既有能力，本批只**读**它，不改它。
- 已出货的其余 36 个系统（37 是新增）。
- `crates/app-api/**`、`apps/**`、`packages/**`、`tools/**`、`services/**`（投影与界面是后续 job 的事）。

## 六条不可违反的不变量

1. **只写 `Narrative`**。`IndustrySystem` 的 `writes` 只有 `[Narrative]`，`parallel_safe: false`。本层不翻 alive、不移动 being、不动一克库存、不改科技梯子——`industry_writes_nothing_but_facts` 逐段比对 `physical`/`society`/`economy`/`civilization` 四个 section 的前后快照。
2. **科技闸门是既有的梯子，不是新造的一套**。世界必须已发现 `TechNode::SteamPower`（第 4 级），否则 `run` 在读到任何别的东西之前就 `return Ok(())`。
3. **资源闸门必须真的存在**。location 需同时满足 `food_stock >= MIN_FOOD_FOR_WORKSHOP`（20 g）与 `population_at >= MIN_BEINGS_FOR_WORKSHOP`（3 人）。旧引擎**完全没有这道门**——`SteamMachineryEngine` 建坊只看骰子。
4. **年闸门是年，不是日**。`day_of_year == 0` **且** `is_first_tick_of_day` 同时成立才发；只查前者会让「一年一次」退化成「一天 24 次」。JOB-0044 为这条付过代价（上限 8 发了 20 个）。
5. **每个事实的 subject 必须过 `WorldState::has_entity`**：工坊不是实体，建坊/扩建挂 location；发明挂 inventor（being）；动力等级挂 `world_subject()`（最低 region）。
6. **只许往上升**。`PowerLedger::climb` 拒收不高于当前的记录；`WorkshopLedger::expand` 拒收不升阶的扩建；`Invention::from_event` 拒收 `efficiency_bp` 落在 `2_000..=10_000` 之外的记录，**不 clamp**（解码期 clamp 会掩盖坏日志）。

## 冻结项（施工中不改）

- `SchemaVersion` 仍 **5**，`SUPPORTED_SCHEMA_VERSIONS = &[5]`。
- `ALL_META: [SystemMetaDescriptor; 37]`，`registry.len() == 37`，`parallel_conflicts()` 恰 **523** 条。
- 系统 id：`IndustrySystem` = **37**。
- 旧引擎的数值原样保留：`INVENTION_PROBABILITY_BP = 800`（8%）、`WORKSHOP_EXPAND_PROBABILITY_BP = 1_000`（10%）、`POWER_UPGRADE_PROBABILITY_BP = 400`（4%）、`TRAIN_MILESTONE_INVENTION_PROBABILITY_BP = 3_000`、`CITY_FOUNDED_WORKSHOP_PROBABILITY_BP = 5_000`、`MAX_WORKSHOPS = 30`、`MAX_INVENTIONS = 50`。
- 载荷宽度：`WORKSHOP_LEN = 46`、`EXPANSION_LEN = 29`、`INVENTION_LEN = 32`、`POWER_LEN = 5`。
- 升级价钱：`inventions_required_for(level) = level.code() * 3`（旧 `inventions.length >= powerLevel * 3`）。
- **不生成名称**：旧引擎用 `INVENTION_NAME_PARTS_A` × `_B` 拼中文名，本层不拼——命名属 D-NARR-1 旁路（`narrative.sqlite`）。
- `Mutation::ordinal()` 本批**没有新增变体**。

## 验收命令（全部必须 exit 0）

```
cargo test -p world-sim --all-targets --no-fail-fast
cargo clippy -p world-sim --all-targets --all-features -- -D warnings
cargo fmt -p world-sim -- --check
cargo run -q -p kernel-vectors -- --check
cargo run -q -p world-golden -- --check
cargo test -p worldctl --test golden
```

## 变异要求

≥6 条真红（含至少一条 relaxation 型）。证据放 `_mutations/`，驱动脚本不复用（`finally` 无条件还原 + 逐文件 SHA-256 核对 + `post-restore` 必须绿）。

## 回滚点

`cadbd2f`（JOB-0044 收口）。`git reset --hard cadbd2f` 即回到 36 系统 / 483 冲突 / 837 passed 的状态。
