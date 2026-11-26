# JOB-0043 — 探索层（CAP-069）：探险、任务、航海、星际

> 状态：`completed`（**本批施工已完成**）—— 能力判定为 **partial**（见 `verification.md` §9）。
> 施工状态看下面的 Owned paths / 验收命令 / 变异是否做完；能力判定看 `docs/06-feature-matrix.md` §1.2 的 CAP-069 现状列。
> 两者不是同一句话。

## 身份

| 项 | 值 |
|---|---|
| Job | JOB-0043 |
| 能力 | CAP-069 探险、任务、航海、星际 |
| Owner | 主理人（lead，亲手施工） |
| 起始 HEAD | `a47e8ed` |
| schema 影响 | **无**。`SchemaVersion` 仍 5；kernel-vectors 3,418 B / 44 向量与 world-golden 234 / 33 世界**未重生成** |
| 注册表影响 | 系统 **32 → 34**（`exploration_system` 33、`frontier_system` 34）；冲突集 **352 → 422** |

## Owned paths（本次只动这些）

- `crates/world-sim/src/exploration/{mod,dungeon,quest,frontier}.rs`（新建）
- `crates/world-sim/src/systems/{exploration,frontier}_system.rs`（新建）
- `crates/world-sim/src/lib.rs`（加一行 `pub mod exploration;`）
- `crates/world-sim/src/systems/mod.rs`（`pub mod` / `pub use` / `ALL_META` 32→34 / `default_registry` / doc）
- `crates/world-sim/tests/registry_validation.rs`（`registry.len()` 32→34、冲突集整表 352→422、doc 分组）
- `crates/world-sim/tests/exploration.rs`（新建，9 条集成测试）
- `jobs/JOB-0043-exploration-layer/**`

## Forbidden paths（本次没有写）

- `crates/world-sim/src/state.rs` 及一切状态布局（加字段 = 升 `SchemaVersion`）
- `crates/world-sim/src/systems/` 已出货的其余 31 个系统（33、34 是新增，不改旧行为）
- `crates/app-api/**`、`apps/**`、`packages/**`、`tools/**`、`services/**`、`docs/**`（docs 由主理人另行收口）

## 六条不可违反的不变量

1. **只写 `Narrative`，除非真的翻 alive**。`frontier_system` 的 `writes` 只有 `[Narrative]`；`exploration_system` 的 `writes` 是 `[Society, Narrative]`，因为 `Perished` 的探索者真的会死——声明成只写 `Narrative` 就是让 lens 表撒谎。
2. **杀一个人必须同时写一条 `being.died`**（12 B = `tick(8) + hunger(4)`，复用 `crate::systems::needs_system::DEATH_PAYLOAD_LEN`）。否则 `alive` 计数与死亡事实立刻失配，任何按事实折叠的读者都会算错。
3. **没有 region 的世界对这些系统是惰性的**：`crate::politics::world_subject(state)` 返回 `None` 时 `run` 必须 `return Ok(())`，不是 `InvalidChange`。这条来自 JOB-0042 §5.2 的整仓门禁缺陷（`WorldState::default()` 的世界第 1 tick 就死）。
4. **日首闸门单点**：所有按日/按季/按年的概率只在 `crate::tick::is_first_tick_of_day` 之后掷。按 tick 掷会让「每季 8%」在第一个小时变成必然。
5. **`days_per_year == 0` 早退**：没有日历就没有按年规则，直接返回，不 panic、不除零。
6. **每个事实的 subject 必须过 `WorldState::has_entity`**：地牢不是实体，所以 `exploration.dungeon_discovered` 挂 region；delve 挂地牢所在 region；posting/closure 挂 poster（being）；colony 挂 mother region；expedition 挂 leader（being）。

## 冻结项（施工中不改）

- `SchemaVersion` 仍 **5**，`SUPPORTED_SCHEMA_VERSIONS = &[5]`。
- `ALL_META: [SystemMetaDescriptor; 34]`，`registry.len() == 34`，`parallel_conflicts()` 恰 **422** 条。
- 系统 id：`exploration_system` = **33**、`frontier_system` = **34**（31/32 已被军事层占用）。
- 目的（`Purpose`）：地牢/初见用 `Purpose::Event`(17)，delve/colony 用 `Purpose::Population`(6)。不新增 purpose（那是 `world-rng` 表变更）。
- 名称不在这一层生成：中文名池属 D-NARR-1 旁路（`narrative.sqlite`），探索层只写闭集整数与定长载荷。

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

`a47e8ed`（JOB-0042 收口）。`git reset --hard a47e8ed` 即回到 32 系统 / 352 冲突 / 745 passed 的状态。
