# JOB-0044 — 舞台层（CAP-024）：氛围、困境、命运锚点

> 状态：`completed`（**本批施工已完成**）—— 能力判定为 **partial**（见 `verification.md` §9）。
> 施工状态看下面的 Owned paths / 验收命令 / 变异是否做完；能力判定看 `docs/06-feature-matrix.md` §1.2 的 CAP-024 现状列。
> 两者不是同一句话。

## 身份

| 项 | 值 |
|---|---|
| Job | JOB-0044 |
| 能力 | CAP-024 舞台导演 / 氛围 / 困境 / 命运锚点 |
| Owner | 主理人（lead，亲手施工） |
| 起始 HEAD | `5317730` |
| schema 影响 | **无**。`SchemaVersion` 仍 5；`Narrative.anchors` 是 v5 就已存在的字段，本批只是**终于有了写入者**；kernel-vectors 3,418 B / 44 向量与 world-golden 234 / 33 世界**未重生成** |
| 注册表影响 | 系统 **34 → 36**（`StageSystem` 35、`FateSystem` 36）；冲突集 **422 → 483** |

## Owned paths（本次只动这些）

- `crates/world-sim/src/stage/{mod,ambiance,dilemma,anchor}.rs`（新建）
- `crates/world-sim/src/lib.rs`（加一行 `pub mod stage;`）
- `crates/world-sim/src/change.rs`（新增 `Mutation::TakeAnchor`，变体 24）
- `crates/world-sim/src/applier.rs`（`TakeAnchor` 的 `validate` / `land` 两臂 + `ANCHOR_WINDOW_TICKS`）
- `crates/world-sim/src/systems/mod.rs`（`pub use` / `ALL_META` 34→36 / `default_registry` / doc）
- `crates/world-sim/tests/registry_validation.rs`（`registry.len()` 34→36、冲突集整表 422→483、doc 历史句）
- `crates/world-sim/tests/stage.rs`（新建，10 条集成测试）
- `jobs/JOB-0044-stage-and-fate/**`

## Forbidden paths（本次没有写）

- 一切状态布局（`crates/world-sim/src/state.rs`）：加字段 = 升 `SchemaVersion` = 重生成 44 kernel-vectors + 234 world-golden + 人口四臂基线。**氛围、心境、困境全部是推导出来的，不落地为字段。**
- `crates/world-domain/**`：`FateAnchor` / `AnchorKind` 是 v5 既有类型，本批不改 wire layout。
- 已出货的其余 34 个系统（35、36 是新增，不改旧行为）。
- `crates/app-api/**`、`apps/**`、`packages/**`、`tools/**`、`services/**`（投影与界面是后续 job 的事）。

## 六条不可违反的不变量

1. **只写 `Narrative`**。`StageSystem` 与 `FateSystem` 的 `writes` 都只有 `[Narrative]`；`parallel_safe: false`。本层不翻 alive、不动 `society`/`physical`。
2. **没有 region 的世界对这两个系统是惰性的**：`crate::politics::world_subject(state)` 返回 `None` 时 `run` 必须 `return Ok(())`，不是 `InvalidChange`。这条来自 JOB-0042 §5.2 的整仓门禁缺陷。
3. **日边界是唯一闸门**：`is_first_tick_of_day` 与 `day_of_year == 0` **必须同时**成立才发锚。`day_of_year == 0` 覆盖一整天的 24 个 tick，只查它会让「一年至多 8 个」变成「一天至多 8 个 × 24」。
4. **锚点事实挂 being 自己，且写进下一个决策 tick**：`fate.anchor_due` 的 subject 是被选中的 being（不是世界 region）；`Mutation::TakeAnchor { tick }` 必须是 `now.next()`，因为 `DecideLocal`(15) 在 `ResolveDomains`(35/36) 之前就跑完了。写 `now` 等于写进一个没人再读的槽位。
5. **未到期不得兑现**：`record.fires_on(day)` 才允许 `fate.anchor_resolved`。「只查 `resolved || missed`」会让因果早到就把三年后的事提前兑现。
6. **每个事实的 subject 必须过 `WorldState::has_entity`**；`TakeAnchor` 必须过 `apply` 的 `require_being_alive` 与 `anchor_tick < ctx.tick` 拒绝。死者不能领锚，锚不能写进已决策的 tick。

## 冻结项（施工中不改）

- `SchemaVersion` 仍 **5**，`SUPPORTED_SCHEMA_VERSIONS = &[5]`。
- `ALL_META: [SystemMetaDescriptor; 36]`，`registry.len() == 36`，`parallel_conflicts()` 恰 **483** 条。
- 系统 id：`StageSystem` = **35**、`FateSystem` = **36**。
- 闭集与常量：`AMBIANCE_LEN = 12`（kind1+weight2+day4+expire4+reason1）、`AMBIANCE_MIN_SCALE_BP = 6_000`、`ANCHOR_DUE_LEN = 30`、`ANCHOR_OUTCOME_LEN = 21`、`ANCHOR_GRACE_YEARS = 3`、`ANCHOR_PROBABILITY_BP = 2_500`、`MAX_ANCHORS_PER_YEAR = 8`、`DILEMMA_MIN_OPTIONS = 2` / `MAX = 4` / `LABEL_MAX_CHARS = 40` / `TTL_DAYS = 3`。
- `Mutation::ordinal()` 只追加不重编号：`TakeAnchor` = **24**。
- 名称不在这一层生成：`ANCHOR_LABEL` 是 `&'static str` 的布局标签（`intern_label` 解码期 `Box::leak`），散文属 D-NARR-1 旁路（`narrative.sqlite`）。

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

`5317730`（JOB-0043 收口）。`git reset --hard 5317730` 即回到 34 系统 / 422 冲突 / 827 passed 的状态。
