# r24-household-summary 设计

## 1. 问题

R22 给 `BirthRecord` 加了 `household_id`，`BirthRow` 只暴露户号和存活人数。用户在生灵表里能看到“户 N（M 人）”，但看不到：

- 这户还有谁（已死成员算不算）；
- 谁是推定户主；
- 这户存活成员现在主要住在哪里。

R22 已明确：户号是出生事实标签，不是 `Household` 实体，也不是住址。因此 R24 只补“可解释的摘要”，不把标签升级成实体。

## 2. 方案

### 2.1 数据结构

`BirthRow` 末尾追加：

```rust
pub household: Option<Box<HouseholdSummary>>
```

`HouseholdSummary`：

```rust
head_id: Option<String>
head_name: Option<String>
head_age_years: Option<u16>
member_count: u32
alive_count: u32
current_location_id: Option<String>
current_location_name: Option<String>
```

`Box` 只用于压低 `ProjectionRow::Being` 的枚举体积；线缆仍是 `HouseholdSummary | null`。

### 2.2 派生规则

`household_summaries(state)` 扫一次 `state.society.births`：

1. 只收 `household_id != 0` 且 `Society.beings` 仍有该 id 的记录；
2. `member_count` 加一（含死者）；
3. 存活成员 `alive_count` 加一，并参与 head 与 location 统计；
4. head 候选键为 `(birth_day, being id)`，取最小（出生日越早越年长；平局 id 小者）；
5. location 统计存活成员的 `Being.location`，取计数最大；平局取 location id 小者；
6. 没有存活成员时 head 与 location 全部 `None`，不拿死者当户主；
7. 地点名读不到时退回 base32，与 `BeingRow.location_name` 同一约定。

`birth_row` 保留 `household_id` 与 `household_size`；`household_size` 继续等于 `HouseholdSummary.alive_count`，没有摘要时为 0。`age_years_at` 与 `birth_row` 共用，避免两套年龄算法。

### 2.3 为什么不做 `Household` 实体

- 实体需要户主变更、成员增删、住址、婚姻/抚养/继承；这些不是 R22 的出生标签能自动推出的。
- 若把“最年长存活者”写成真实户主，会在户主死亡/迁出后失真；本批明确叫“推定”。
- 不改 schema/快照/RNG/tick，避免把一次投影补全变成全量基线重钉。
- OPEN-45 保留为“实体未建”；R24 只把“户摘要投影”标记为已补。

### 2.4 失败/降级

- 找不到 being 的出生记录：跳过，不参与摘要（不能凭记录造一个不在人口表的人）。
- 户号 0：不生成摘要，`household=null`。
- 没有出生台账：`birth=null`，不生成摘要。
- JS 解码器遇到 `member_count=0`、`alive_count>member_count`、head 半截、location 半截：抛 `ProjectionDecodeError`，不降级成 `null`。
- UI 对 `null` 显示“未登记/未立户”；对已死户显示“无存活成员（共 N 人）”，不伪造户主。

## 3. 验证策略

- `app-api` 单测：单成员户 head=本人；三人户（两活一死）head=最年长活人、member=3、alive=2、死者地点不参与 current location。
- `client.test.ts`：完整摘要解码成功；坏计数/半截 head 拒绝。
- `worldIa.test.tsx`：出生列文字与“推定户主 / 当前多住”行。
- 真实 28 人世界：`being_list` 28 行全部有摘要；与 R23 同 seed 的 `state_hash` 逐位一致（本批只读）。
- 全量 Rust/前端门禁；`just check-generated` 保证 `HouseholdSummary` 已导出。

## 4. 回滚

删除 `HouseholdSummary`、`BirthRow.household`、`household_summaries`、解码器分支与 UI 行；无 schema/迁移/数据修复。`BirthRecord.household_id` 及其分配逻辑不变。
