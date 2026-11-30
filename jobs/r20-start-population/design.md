# R20 开局人口设计：现实参照、可选人数与地区

## 0. 结论

第一世界的开局不是“从外面搬一批人进来”，而是**世界一开始就已经有一批居民**。这批人的年龄结构照现实人口金字塔，性别由确定性哈希约 50/50，出生时刻由年龄反推，四柱由出生时刻自动排出；用户只决定“开局有多少人、落在哪个 Region”，不决定任何人的八字。

## 1. 用户口径

- “没有外来人口了，就默认 3 的。不是我选人，而是世界的刚开始，我选择多少人，能不能运行，他们在哪个城市在哪个地区，世界引擎很大的。”
- “先以现实世界为参考。”
- 已确认：默认世界仍是 28 人；`--beings 3` 是可运行的三人民族；人数和地区由用户选，人口结构按现实参照，四柱由出生时刻自动生成。

因此本批把“开局人口”定义为**世界初始化参数**，不是“移民名单”，也不是“八字清单”。

## 2. 现实参照落点

### 2.1 年龄结构

复用 `crates/world-sim/src/aging.rs::initial_life` 的 12 桶金字塔：

| 段 | 桶 | 占比 | 说明 |
|---|---|---|---|
| 0–15 | 2 | 1/6 | 孩子 |
| 16–49 | 7 | 7/12 | 育龄成人 |
| 50–64 | 1 | 1/12 | 成熟段 |
| 65–84 | 2 | 1/6 | 老年段 |

这不是完整生命表，但比“0–85 均匀分布”更接近现实，也保住开局育龄人口。R20 不另造年龄表，避免两套现实参照。

### 2.2 性别

`birth::founder_sex` 用世界种子与 `EntityId` 的确定性哈希决定，期望约 50/50。R20 不引入“出生性别比 105:100”之类的新表：那会把“开局成人性别比”和“出生性别比”混在一起，且会改默认世界哈希。

### 2.3 四柱

每人由 `aging::initial_life` 得到 `age_days`，`birth::founder_record` 反推 `birth_day = -age_days`、`birth_hour`、`birth_minute`，再由 `birth::bazi_for_day` 排出四柱。四柱是**出生时刻的函数**，不是人口生成输入。用户若想让某人命局不同，只能改出生时刻；本批不暴露“逐人改八字”的入口。

## 3. 人口参数

```rust
pub struct StartPopulation {
    pub total: u32,
    pub regions: Vec<String>,
}
```

- `total`：开局总人数，`1..=MAX_START_BEINGS`（100,000）。
- `regions`：空表示全部 Region；非空时按 `Region.name` 精确匹配，可多个（CLI 用逗号分隔）。
- 不传 `StartPopulation`：走 R19 固定 28 人路径，哈希不变。
- 传 `StartPopulation`：先按 Region 过滤 Location，再在选中地点间**连续、确定性**分配：
  - `base = total / locations.len()`，`extra = total % locations.len()`；
  - 前 `extra` 个地点各多 1 人；
  - 每个地点内部按 slot 连续生成，ID 顺序稳定。
- 对 `total=28`、无 Region 过滤，分配结果恰为每个地点 2 人；ID 顺序、hunger/energy 与默认路径一致，因此哈希也应一致（测试会钉住）。
- 每个地点内 hunger 用 `400 + (slot % 2) * 1900`，energy 用 `6000 + (counter % 4) * 500`。这样 28 人逐位同旧路径，1000 人也不会把 `BasisPoints` 顶出上限。
- 钱包仍每人 `GENESIS_PURSE=1000`；钱总量 = N × 1000，仍是唯一造币点。

## 4. 为什么不做 City 实体

当前空间只有 `Region { name, climate_code, food_capacity, x, y }` 与 `Location { region, name, food_stock, ... }`。没有独立 `City`，也没有真实经纬度/国名。用户说“城市/地区”时，本轮先映射到 `Region`（地区）与 `Location`（聚落）。把 `Location` 直接叫“城市”会伪造一个不存在的行政层级；新增 `City` 实体则要改 schema、快照、投影、网格，属于另一批。

R20 的输出会报 `beings_by_location`，让用户看到“这批人落在哪些 Region / Location”，但不冒充现实城市名。

## 5. 失败与边界

| 输入 | 行为 |
|---|---|
| `total=0` | `INVALID_ARGUMENT`，退出码 2 |
| `total>100000` | `INVALID_ARGUMENT`，退出码 2 |
| `regions` 含未知名字 | `INVALID_ARGUMENT`，列出可选 Region |
| 选中 Region 没有 Location | `INVALID_ARGUMENT` |
| 选中地点总数为 0 | `INVALID_ARGUMENT` |
| N 远大于地点承载 | 允许开盘；跑起来可能饥荒，不静默改小 N |

## 6. 与 R19 的关系

- `BirthRecord` 已经是状态的一部分；R20 只决定“写多少条、写到哪些地点”，不改字段。
- `fate_lifespan::birth_input` 仍优先读台账；四柱权威不变。
- 默认 28 人的初始哈希应仍是 `8356c4135b7b4da9df658fdf5f6740476e1f002c8d06e750720c3e13943d7894`；若变，说明默认路径被改，必须回退。
- R20 不碰 `world-sim` 状态与 schema；因此 kernel-vectors / population baseline 不需要重钉（除非默认哈希意外变化）。

## 7. 验收

1. 不传参数：28 人、14 地点、每人 `BirthRecord`、初始哈希 `8356c413…`。
2. `--beings 3`：3 人、3 个地点（默认前 3 个）、每人 `BirthRecord`、能 tick 1,000。
3. `--beings 28`：28 人，与默认路径同哈希（测试钉住）。
4. `--beings 1000`：1000 人、14 地点（约 71/72 人每地点）、每人 `BirthRecord`、能 tick；记录粮食/死亡读数。
5. `--beings 3 --region <name>`：3 人全部落在该 Region 的 Location。
6. 未知 Region / 0 / 超上限：退出码 2，不生成世界。
