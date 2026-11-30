# r21-birth-projection 设计

## 1. 目的

R19 已让每个 being 拥有 `BirthRecord`，R20 让开局人数与 Region 成为用户参数。但读模型仍停在 R19 之前：`being_list` 只有姓名、地点、饥饿、能量、存活，用户看不到“这些人是谁、多大、什么命”。本批把出生台账接进正式投影与 Studio 表格，不改世界状态。

## 2. 数据流

```text
WorldState.society.births: BTreeMap<EntityId, BirthRecord>
        │
        ├─ app-api::projection::birth_row(state, record)
        │     ├─ 直接展开 birth_day/hour/minute/sex/father/mother/ancestral_virtue
        │     ├─ BirthBazi.pillars [[u8;2];4] → fate-engine 常量表 → [String;4]
        │     ├─ BirthBazi.element_counts → [u16;5]
        │     └─ 从 state.meta.tick 与 state.rules.days_per_year 派生 age_days/age_years
        │
        ├─ BeingRow.birth: Option<BirthRow>（没有台账 = null）
        ├─ contracts-gen → packages/contracts/src/generated/bindings.ts
        └─ apps/studio client.ts 严格解码 → BeingListPanel 第 3 列
```

## 3. 字段形状

`BeingRow` 末尾追加：

```rust
pub birth: Option<BirthRow>,
```

`BirthRow`：

| 字段 | 类型 | 语义 |
|---|---|---|
| `birth_day` | `i64`（线缆 number） | 世界日；负值表示早于纪元 |
| `birth_hour` | `u8` | 本地出生小时 0..=23 |
| `birth_minute` | `u8` | 本地出生分钟 0..=59 |
| `sex` | `String` | `female` / `male` |
| `father_id` | `string \| null` | 父亲 id；开局既有居民为 `null`，不表示没有父亲 |
| `mother_id` | `string \| null` | 母亲 id；同上 |
| `ancestral_virtue` | `i16` | 祖德；开局既有居民 0 |
| `pillars` | `[string;4]` | 年、月、日、时四柱，如 `甲子` |
| `element_counts` | `[u16;5]` | 木、火、土、金、水 |
| `age_days` | `u32` | 当前世界日 − 出生日，饱和到 0 |
| `age_years` | `u16` | `age_days / state.rules.days_per_year`，不硬编码 365 |

`birth_day` 用 `#[ts(type = "number")]`：世界日在可预见规模内远小于 2^53，JSON number 不丢精度；如果未来世界日接近 2^53，必须改成十进制字符串并升版本，而不是让前端用 `BigInt` 猜。

## 4. 为什么是 `Option`

`WorldState` 有两类来源：

1. `materialise` 正式开局：R20 已保证每个初始 being 都有 `BirthRecord`；新生儿由 R19 写入。
2. `census`/诊断/旧测试夹具：没有经过 `materialise`，`society.births` 为空。

投影不能把第 2 类伪装成“有出生记录”。`None` → JSON `null` → UI “未登记”，这是唯一诚实表达。`census` 本身不改：它是另一种证据路径，不是正式开局。

## 5. 年龄与四柱

- 当前世界日：`world_sim::culture::day_of(state, state.meta.tick)`。
- `age_days = max(0, current_day - birth_day)`；未来出生（不应发生）也被钳到 0，避免负数年龄。
- `age_years = age_days / max(1, state.rules.days_per_year)`；默认 365 天世界给 32 岁，自定义 366 天世界不会差一岁。
- 四柱：编码在 `BirthBazi.pillars` 的 `[[u8;2];4]`；只通过 `fate_engine::constants::{HEAVENLY_STEMS, EARTHLY_BRANCHES}` 转文本。越界返回 `?`，不 panic；坏状态不能把整个投影页打崩。
- 五行计数原样透出，不在投影层重算十神/旺衰。

## 6. 前端

- `client.ts` 的 `parseBeingRow` 必读 `birth`：`null` 合法；对象走 `parseBirthRow`。
- `parseBirthRow` 校验：
  - `sex` 只能是 `female`/`male`；
  - `pillars` 恰好 4 个非空字符串；
  - `element_counts` 恰好 5 个非负安全整数；
  - `birth_day`/`age_days`/`age_years`/时分/祖德是安全整数。
- 缺失 `birth` 与坏形状都抛 `ProjectionDecodeError`，不当作 `null`。这和 `place_id` 的严格规则一致：坏页不能被显示成一个合法世界。
- 表格列：姓名 / 位置 / 出生 / 饥饿 / 能量 / 状态。出生列第一行 `男 · 32 岁`（或“未登记”），第二行四柱；`title` 带世界日、出生时刻与祖德，便于排查。
- CSS：数值列右对齐从第 3/4 列移到第 4/5 列；新增 `.world-table__birth` 只控制四柱的等宽与字距。

## 7. 失败与边界

| 情况 | 行为 |
|---|---|
| 没有 `BirthRecord` | `birth = null`，UI “未登记” |
| 四柱编码越界 | 该柱 `?`，页面继续 |
| `birth` 缺失/坏形状 | 前端解码失败，不静默降级 |
| `birth_day` 在未来 | `age_days = 0`，不显示负年龄 |
| 世界 `days_per_year=0` | 使用 1 防止除零；这是状态异常，但投影不 panic |
| 500 行页 | 追加字段远低于 `MAX_PAGE_BYTES`；分页/游标不变 |

## 8. 非目标与后续

- 不做家庭/户、婚姻、抚养、继承；OPEN-45 仍开。
- 不做独立 City/行政区/真实地名；OPEN-46 仍开。
- 不做“出生详情页”或命盘大图；本批只在列表里给出可核对的最小事实。
- `census` 仍无出生台账；如果要把 census 也变成有台账，必须另开批次并明确它是不是正式世界。

## 9. 验证策略

- Rust 单测/集成：有台账、无台账、JSON null、四柱长度、年龄派生。
- 契约：`just generate` 后 `check-generated`。
- 前端：解码器合法/缺失/柱数错误；表格表头、性别年龄、四柱、未登记。
- 全工作区测试与 UI 类名门禁按契约第 6 节执行。
