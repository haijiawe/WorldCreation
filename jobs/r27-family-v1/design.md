# R27 家庭关系 v1 设计

## 1. 状态

`Society` 末尾追加：

```text
marriages: BTreeMap<u32, Marriage>
guardians: BTreeMap<EntityId, EntityId>   // 被监护人 -> 监护人
```

`Marriage`：

```text
id: u32
first: EntityId     // 较小 id
second: EntityId    // 较大 id
started_tick: Tick
ended_tick: Option<Tick>
```

有效婚姻 = `ended_tick == None` 且双方都在世。婚姻没有仪式事件，也没有离婚；只有配偶死亡/失踪时结束。`Marriage` 不是政治联姻（后者仍在 `politics::diplomacy`，是 faction 之间的事实）。

## 2. 婚配规则

`family::marriage_candidates(state)` 按地点返回可婚男女：

- 活着、有出生台账、`age >= ADULT_FROM_YEARS`（18 岁）；
- 没有有效配偶；
- 异性；
- 不是近亲：不是彼此的父母/子女，且没有同一对父母（同父或同母的兄弟姐妹不婚）；
- 女性年龄 `< FERTILE_TO_YEARS`（50）优先；男性 `< 60`。这是作者设定的婚配窗口，不是现实普查。
- 同一地点内按 `(年龄, id)` 升序贪心配对，年龄差 `<= MAX_SPOUSE_AGE_GAP`（10 岁）；找不到就留单身。顺序稳定，不用 RNG。

`FamilySystem` 只在日界运行（cadence 24），一次最多形成 `MAX_MARRIAGES_PER_DAY` 段（16），避免开局一日把所有单身者配完造成尖峰；实际 28 人规模通常一两段。

## 3. 监护规则

未成年人 = `age < ADULT_FROM_YEARS`。

当一名未成年人的 `BirthRecord.father`/`mother` 都不在世（或没有记录）且当前没有监护人：

- 候选 = 同一 `Household` 内活着、成年、不是本人的成员；
- 优先非兄弟姐妹（避免未成年人管更小的弟妹）；再按 `(出生日早, id 小)` 选最年长者；
- 没有同户候选就不指定，不跨地点硬塞。

`FamilySystem` 每次日界清理失效关系：被监护人成年/死亡、监护人死亡/失踪 → 删除；再补新孤儿。

## 4. 继承规则

`family::heirs(state, dead)` 返回有序继承人：

1. 有效配偶（活着、不是死者本人）；
2. 死者的子女（`BirthRecord.father/mother == dead`），活着且不是同 tick 死者；
3. 同户存活成员；
4. 同地点存活者（R26 前旧回退）；
5. 都没有 → 国库。

同一人只出现一次（按 being id 去重）。`AgingSystem` 仍用 `inheritance::heir_shares` 平分，余数给第一个；总额守恒断言不放宽。

未成年人（`age < ADULT_FROM_YEARS`）的份额若其监护人在世且不是同 tick 死者，则记到监护人钱包；否则记到未成年人本人。监护人钱包也只写一次（先累计 credits）。

## 5. 父亲选择

`PopulationSystem` 先选母亲，再选父亲：

```text
if family::spouse_of(state, mother) in fathers:
    father = spouse
else:
    father = fathers[(day_index+slot) % fathers.len()]
```

不新增 RNG 抽取；母亲选择（R25 的加权条件抽签）完全不变。配偶是否合格由现有 `fathers` 集合判定（活着、同地点、育龄、男性）。

## 6. 变更与落地

新增 `Mutation`：

```text
AddMarriage { id, first, second }
EndMarriage { id }
SetGuardian { ward, guardian: Option<EntityId> }
```

- `AddMarriage`：applier 校验双方存在/活着/异性/无有效配偶/`first < second`；`started_tick = state.meta.tick`。
- `EndMarriage`：applier 只结束有效婚姻；`ended_tick = state.meta.tick`。
- `SetGuardian`：`Some` 时校验监护人与被监护人同户、成年、活着、非本人；`None` 删除。
- `SetBeingBirth` 不自动建婚姻/监护；只保留 R26 的入籍。

`AgingSystem` 在死亡收口时对每个死者发 `EndMarriage`（同一婚姻只发一次）；`FamilySystem` 下一日界补监护人。`SetBeingAlive(false)` 不隐式清婚姻，避免一个 mutation 改两件事。

## 7. 系统顺序

`FamilySystem` 用 id `53`，阶段 `ResolveDomains`，日频，`parallel_safe=false`（读 Society 写 Society）。

- `PopulationSystem` id 11 先运行：当天出生用昨天的婚姻状态；
- `AgingSystem` id 46 运行：死亡、遗产、结束婚姻；
- `FamilySystem` id 52 最后：清理失效监护、补孤儿、形成新婚姻。

这样同一天不会出现“刚结婚就生”或“刚死就继承”的时序歧义。

## 8. 失败与降级

- 找不到候选：不写，保持单身/无监护。
- 关系指向死者：FamilySystem 下一日界清理；AgingSystem 的继承人筛选已先排除同 tick 死者。
- 近亲判定只覆盖父母/子女/同父同母兄弟姐妹；更远亲属不排除（OPEN-45 的完整亲属图仍未做）。
- 没有家庭继承人：保留同地点回退，避免钱消失。

## 9. 回滚

删除 `marriages`/`guardians` 与 `FamilySystem`，恢复 `SchemaVersion=28`、父亲索引选择与同地点继承；旧 29 快照被拒绝是预期行为。

## 10. 不声称

本批不是婚姻法/继承法校准，不包含离婚、再婚、收养、遗嘱、遗产税、嫁妆、家庭住址；所有年龄窗口与近亲范围是作者设定（SEEDED）。`S6-E7`/`CAP-121` 仍 D2，`S7-E7` 仍 D1，D3 = 0。
