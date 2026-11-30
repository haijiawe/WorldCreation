# r26-household-entity 设计

## 1. 状态形状

```rust
pub struct Household {
    pub id: u32,
    pub founded_tick: Tick,
    pub members: BTreeSet<EntityId>,
}

pub struct Society {
    // ... 已有字段，绝不重排
    pub births: BTreeMap<EntityId, BirthRecord>,
    pub households: BTreeMap<u32, Household>, // schema 28 追加
}
```

- `Household.id` 与映射键相同，便于投影/日志直接读记录。
- `members` 含死者；死亡不删除成员，户是出生事实的累积，不是当前住址。
- `founded_tick` 只记实体成立时刻；开局既有居民的户记在世界 tick 0。
- 不存 `head` / `home` / `name`：R24 的推定户主与当前最常见地点仍是只读派生。

## 2. 开局分户

沿用 R22 `assign_founder_households` 的算法与顺序（Location 的 `BTreeMap` 顺序、地点内 being id 升序、`FOUNDING_HOUSEHOLD_SIZES` 循环），只额外建实体：

1. 已有实体时 `next_id = max(existing ids)+1`，否则从 1 开始。
2. 每个切出的户先收集成员 id，再插入 `Household { id, founded_tick: state.meta.tick, members }`。
3. 同时回写 `BirthRecord.household_id`，保持 R22 字段与实体一致。
4. 重复调用时只处理 `household_id == 0` 的既有居民，不重分已有户。

## 3. 运行期出生

`PopulationSystem` 仍只提交 `AddBeing` + `SetBeingBirth`，不新增 mutation。`applier::SetBeingBirth` 落地时：

- 插入 `births`；
- 若 `record.household_id != 0`，查找实体；缺失则以当前 tick 建最小户；
- `members.insert(id)`。

这样 `BirthRecord.household_id` 是出生时户号，`Household.members` 是实体成员表，两者在同一 change set 内建立。户号 0 不建实体。

## 4. 投影

`household_summaries` 先建立 `household_id -> members`：

- 有 `Household` 实体：成员表来自 `members`；
- 没有实体（旧测试/诊断/census 状态）：回退按 `BirthRecord.household_id` 分组；
- 户号 0 不参与。

之后沿用 R24 的派生：`member_count` 含死者、`alive_count` 只算 `Being.alive`、head 取存活成员出生日最早（平局 id 小）、location 取存活成员当前最常见（平局地点 id 小）。不重复计数：实体存在的户不再从台账追加成员。

## 5. Schema 28 与旧快照

- `SchemaVersion::CURRENT = 28`；`SUPPORTED_SCHEMA_VERSIONS = &[28]`。
- 27 是 `Society` 没有 `households` 的布局，postcard 会错位，必须拒绝。
- `Household` 追加在 `births` 之后，旧字段不重排；`BirthRecord` 本身不变。
- 不做迁移：R26 是布局变化，旧快照不能被当作新布局读；世界重建即可。

## 6. 失败与边界

- `founded_tick` 用 `state.meta.tick`，不读墙钟。
- `members` 使用 `BTreeSet`，迭代顺序稳定；不把 `HashSet` 进入状态。
- 没有户号的出生仍允许（诊断/旧测试），不强制所有 being 有户。
- 没有户主/住址/婚姻/继承；R24 文案“推定户主/当前多住”继续有效。

## 7. 回滚

删除 `Society.households` 与 `Household`，恢复 schema 27、`SUPPORTED_SCHEMA_VERSIONS=[27]`、`household_size` 与 projection 的台账分组，删除新测试与 R26 世界。28 快照在回滚后不可读，必须用 R25 世界重建。
