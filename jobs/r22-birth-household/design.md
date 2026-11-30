# r22-birth-household 设计

## 1. 目的

R19 已经让每个人有出生日、四柱、性别与父母；R21 把这些事实展示出来。但读模型仍然回答不了“这个人和谁是一家”。本批先做最小、可核对的**出生户**：

- 给每个开局既有居民一个出生户号；
- 新生儿落到母亲的出生户；
- 投影和 Studio 显示户号与当前存活同户人数。

它是“出生时所在的户”，不是当前住址、不是婚姻、不是继承。这个限制必须写进 UI 标题与文档，避免把 `household_id` 当成完整家庭实体。

## 2. 数据形状

`BirthRecord` 末尾追加：

```rust
/// 出生户号；0 表示没有立户。它不是当前住址，也不随搬迁/婚姻改变。
pub household_id: u32,
```

- `u32`：10 万人、平均 2.2 人/户时约 45,455 户，远小于 2^32；线缆是 JSON number，不用 `bigint`。
- 字段追加在 `bazi` 之后，`BirthRecord` 其余字段顺序不变；`SchemaVersion` 26→27。
- 0 保留给“未立户/旧路径/诊断状态”，不与真实户号 1 冲突。

## 3. 分户规则

### 3.1 开局既有居民

在 `app-api::materialise` 写完所有开局 `being` 与 `BirthRecord` 后调用：

```text
for Location in state.physical.locations (BTreeMap 顺序):
    founders = 该 Location 下 father=None && mother=None && household_id=0 的 being，按 id 升序
    for 每一段按尺寸循环 [2,2,3,2,1,3,2,4,2,1] 切分:
        把这一段的所有 founder 的 BirthRecord.household_id 写成同一个 next_id
        next_id += 1
```

- 尺寸循环之和 22，平均 2.2 人/户；这是对现实户规模（瑞士 2023 约 2.2 人/户）的粗对齐，不是分布校准。尺寸是作者设定（SEEDED）。
- 为什么按 Location：开局居民已经按地点落位；同一地点的人先视为同一居住片区的分户对象。它不是“同住一栋楼”的事实，只是开局分户的确定性起点。
- 28 人默认（14 个地点、每地点 2 人）→ 14 户、每户 2 人；3 人（3 个地点、每地点 1 人）→ 3 户；带 Region 的 3 人夹具只占用 2 个地点 → 2 户；1000 人 → 每地点约 71 人，按循环切出 462 户（1–4 人/户）。
- 户号从 1 开始，按 `Location` 顺序连续；同一 seed、同一人口参数得到同一户号。

### 3.2 新生儿

`newborn_record` 在建记录时读取父母台账：

```text
mother 的 household_id 非 0 → 用它
否则 father 的 household_id 非 0 → 用它
否则 0
```

- 生产路径父母都有台账（R19 已强制），所以新生儿有非 0 户；只有在诊断/旧路径缺父母台账时才是 0。
- 同一 tick 多胎不会新建户号，因此不需要全局计数器，也不会出现“同胞不同户”。
- 户号不因母亲死亡、搬迁或婚姻改变；这是“出生户”，不是当前共居。

## 4. 投影与 UI

`BirthRow` 末尾追加：

| 字段 | 类型 | 语义 |
|---|---|---|
| `household_id` | `u32`（JSON number） | 出生户号；0 = 未立户 |
| `household_size` | `u32` | 投影时同户号下仍 `alive` 的 being 数；0 户不计 |

- `being_page` 顶部扫描一次 `state.society.births` 与 `beings`，构建 `BTreeMap<u32, u32>` 户号→活人数；`birth_row` 只查表，不逐行重扫全部人口。
- 人数只算活人：死者保留在状态里，但不再算“现在同户几人”；这与 `being_list` 的 `alive` 语义一致。
- `birth=null` 时整个出生对象为空，不显示户号；`household_id=0` 时显示“未立户”，不伪造户内人数。

Studio 出生列：

```text
男 · 3 岁 · 户 7（2 人）
丙子 庚子 癸卯 壬戌
```

- 没有台账 → “未登记”；有台账但户号 0 → “未立户”；正常 → “户 N（M 人）”。
- `title` 带世界日、出生时刻、祖德与“出生户，不是当前住址”。
- 不在表格里展开成员名单；要成员名单时另开“户详情”批次。

## 5. 失败与边界

| 情况 | 行为 |
|---|---|
| `BirthRecord` 缺失 | `birth=null`，UI“未登记” |
| `household_id=0` | UI“未立户”，不计算人数 |
| 户内成员全死 | `household_size=0`；仍显示户号，明确不是活户 |
| 户号超过 u32 | 分户函数饱和到 `u32::MAX`；10 万人不会触发 |
| 500 行页 | 户号/人数各 4 字节，远低于 `MAX_PAGE_BYTES` |
| 旧 schema 26 快照 | 按现有规则拒绝，不迁移 |

## 6. 与 R21 的关系

- R21 的 `BirthRow` 字段顺序保持；R22 在末尾追加两个字段，属于 additive。
- 前端解码器仍严格：`household_id`/`household_size` 必须是非负安全整数，缺失或坏形状抛 `ProjectionDecodeError`。
- R21 的 `birth=null` 诊断路径不变；R22 不把 `census` 变成有出生台账。

## 7. 非目标与后续

- 不建 `Household` 实体、户主、住址、当前共居、搬户、分家。
- 不建婚姻/意愿、抚养义务、继承顺序、遗嘱、遗产税。
- 不做真实行政区/城市/经纬度；`Location` 仍不是城市。
- 后续若要把“出生户”升级成“当前户”，必须先有户实体、搬户命令与状态迁移，不能在投影里悄悄改语义。

## 8. 验证策略

- 单元：分户尺寸、户号连续、28/3/1000 三档户数、婴儿继承、父母无户为 0。
- 投影：户号/人数、无台账 `null`、JSON 显式字段。
- 契约：生成后 `BirthRow` 出现两个新字段；`check-generated` 干净。
- 真实世界：28/3/1000 人各建一次，`being_list` 读户号与人数；记录 schema 27 与新 state_hash。
- 全量 Rust/Studio 门禁按契约第 6 节执行；schema 变更后 golden/kernel 重生成。
