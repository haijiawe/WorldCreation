# r25-age-specific-fertility 设计

## 1. 要解决什么

R12 把出生率从“每地点每天最多 4 个”改成 9‰/年，但“谁生”仍是：

```text
mother = mothers[(day_index + slot + 1) % mothers.len()]
```

这把 16 岁和 45 岁当成同一种母亲。现实里 30–34 岁的年龄别生育率最高，15–19 岁与 45–49 岁很低；只改总出生率会把“谁生”与“生多少”绑死。

本批把两者拆开：

- **生多少**：仍由 `birth_chance_per_million(residents, 9, days_per_year)` 决定，总锚点不动；
- **谁生**：在同地点育龄女性里，按 UN WPP 2024 瑞士年龄别生育率（每千名女性每年）的相对权重抽签。

## 2. 数据

`crates/world-sim/tests/data/demography_switzerland_2024.json` 追加：

```json
"age_specific_fertility_rates": {
  "source": "UN World Population Prospects 2024 (medium variant), Switzerland 2024, via PopulationPyramid.net",
  "url": "https://www.populationpyramid.net/fertility/switzerland/2024/",
  "units": "births per 1,000 women per year in each age group",
  "age_bands": ["15-19", "20-24", "25-29", "30-34", "35-39", "40-44", "45-49"],
  "rates_per_1000_women": [1.5, 19.7, 72.1, 111.0, 68.0, 15.3, 1.4],
  "total_fertility_rate": 1.44,
  "note": "只取年龄形状；总出生率仍由 R12 的 9‰/年锚点决定，不把 TFR 1.44 直接替换成 1.29。"
}
```

代码里的常量是同一组数（每百万人每年）：

```text
[1_500, 19_700, 72_100, 111_000, 68_000, 15_300, 1_400]
```

一处定义在 `aging.rs`，JSON 只是可审计参照；测试比较两者。

## 3. 算法

```text
annual_fertility_rate_per_million(age_years):
  age < 16 或 age >= 50 -> 0
  band = min((age - 16) / 5, 6)
  return FERTILITY_RATE_PER_MILLION_PER_YEAR[band]

fertility_weight(state, being):
  life = state.society.lives.get(being)
  Some(life) -> annual_fertility_rate_per_million(life.years(days_per_year))
  None       -> DEFAULT_FERTILITY_WEIGHT_PER_MILLION (50_000)
```

母亲候选仍是同地点、活着、`is_fertile`、有出生台账且为女性的 being；候选顺序仍按 `beings` 的 `BTreeMap` 顺序。只有真出生且候选多于一个时，才把“这次出生”的条件抽签 `roll ∈ [0, chance)` 按 `total_weight / chance` 放大成 `[0, total_weight)`，再按累计权重选母亲；不新增随机抽取。父亲仍按原有 `day_index + slot` 选，避免本批同时改父亲与母亲两个自由度。

## 4. 确定性

- 无出生 tick：不增加随机抽取，RNG 流位置不变；默认 28 人一年仍与 R24 同哈希。
- 有出生且只有一个母亲候选：直接选她，不额外抽签。
- 有出生且多个候选：复用条件抽签；因为 `roll < chance`，`roll` 在 `[0, chance)` 内均匀，放大后落在 `[0, total_weight)` 内近似均匀。
- 权重为 0 的候选永不被选中；所有候选权重为 0 时退回原 `day_index + slot` 顺序，保证不除零、不空选。
- 不使用浮点、不新增依赖、不改变 tick 或系统顺序。

## 5. 失败与降级

| 情况 | 行为 |
|---|---|
| 无 `lives` 台账 | 用回退权重 50,000，不伪造年龄 |
| 母亲候选只有一个 | 直接选，不消耗随机数 |
| 权重总和为 0 | 退回原顺序选择 |
| RNG 失败 | 返回 `SystemError::Rng`，不半写 change set |
| JSON 与常量不一致 | 测试失败；常量是唯一权威，JSON 是参照 |

## 6. 回滚

删除 `aging.rs` 的生育率表/权重函数和 `population_system.rs` 的加权选择，恢复 `mother = mothers[(day_index + slot + 1) % mothers.len()]`，删除 JSON 字段与测试，恢复六臂旧哈希和文档。无 schema/快照变化，回滚不需要迁移。
