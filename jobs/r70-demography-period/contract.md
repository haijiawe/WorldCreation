# R70 契约：人口期间账本与暴露人年

## 0. 批次

- 批次目录：`jobs/r70-demography-period/`
- 上游：R19（出生台账/`being.born`）、R23（SEIR 死亡收口）、R66（E7a 多 seed 矩阵）、R69（年龄带与死因横截面）
- 设计格：`S6-E7`（子格 `E7a` 人口率、`E7e` 疾病与健康）
- CAP：`CAP-050`
- OPEN：`OPEN-44` 的“多年人口校准缺人年暴露”边界
- 目标：把 R69 的终点横截面推进到**期间账本**：从 `being.born` / `being.died` 事件取出生与死亡 tick，
  按每个 being 的出生—死亡区间精确累计暴露人年，给出期间 CBR/CDR 与 18 个年龄带的暴露/死亡/死亡率，
  用同一批 R66 世界核对“CDR 11.070‰ 是否因为把人年算少了”。
- D 级：**不升 D3**。这是 E7a 的暴露口径修正与证据前置；`S6-E7a`/`S6-E7e` 仍 D2，
  是否接受现有矩阵为 D3 需要用户另行裁定。

## 1. 允许修改

- `crates/app-api/src/state_view/demography.rs`（追加 `PeriodView`、`PeriodAgeBandRow` 与计算）
- `crates/app-api/src/state_view/mod.rs`（只在模块文档补一句期间账本）
- `jobs/r70-demography-period/`（契约、验证、采集脚本与读数）
- `docs/06-feature-matrix.md`（CAP-050 只补期间账本）
- `docs/13-world-engine-core-rewrite.md` R70 段
- `docs/14-execution-spec-v2.md` 测试基线
- `docs/15-144-grid-audit.csv`（`S6-E7` 的 `data_evidence`/`gap`/日期/next_batch）
- `docs/16-remaining-work-queue.md`
- `docs/18-d3-feasibility.md`（只补证据前置，不改 D 级）
- `AGENTS.md`、`README.md`、`HANDOVER.md`

## 2. 明确不改

- `WorldState`、`SchemaVersion`（仍 38）、快照格式、`Fingerprint`、RNG、tick 语义。
- `HealthView`/`ClinicRow` 的线缆形状与 `packages/contracts` 生成物；本批不新增 DTO 合同。
- 任何系统调度、死亡概率、生育概率、家庭/城市/经济规则。
- 不新增 Studio 面板，不新增 `StateLayerKind` 层，不新增 `worldctl` 子命令。
- 不改弱 R16/R19/R23/R29/R66/R69 的任何断言。

## 3. 设计

### 3.1 为什么期间账本必须从事件取时间

R66 的 CBR/CDR 用“初始人口 × 年数”当分母。这个分母在千人一年臂上忽略了 86 个死者与 67 个新生儿的
中间暴露，会把 CDR 放大。状态里没有 `being` 的出生/死亡 tick 字段（`Being` 只有 `alive`），
所以时间只能从事件取：

- `being.born`：payload 是 `tick(8) ‖ newborn_id(16)`，`subject` 是出生地点；
- `being.died`：`subject` 是死者，tick 是事件 tick；
- `being.death_cause`：仍按 `subject + tick` 关联，R69 的读法不变。

年龄仍读 `Life.age_days`；死者不再老化，所以死者的 `age_days` 是死亡时年龄。出生 tick 优先用
`being.born` 事件的 payload；没有事件的开局既有居民用 `BirthRecord.birth_day` 回推；两者都没有时
用“死亡/末 tick − 年龄”回推，并计入 `birth_tick_missing`，不伪造。

### 3.2 暴露人年

对每个有 `Life` 的 being：

```text
birth_tick  = born_at[being] 或 birth_day × day_length_ticks 或 end − age_days × day_length_ticks
death_tick  = died_at[being] 或 end（活着）
window      = [max(birth_tick, 0), min(death_tick, end)]
exposure    = max(0, window.end − window.start)
```

再把 `exposure` 按年龄边界 `0, 5, …, 85` 岁切成 18 段；每段用
`death_tick − (age_at_death − age_boundary_days) × day_length_ticks` 求边界 tick，
与 `window` 相交。这样一个人跨过 5 岁生日时，暴露会落在两个年龄带，而不是整段算到死亡年龄带。

`person_years_x100 = Σ exposure_ticks × 100 / (day_length_ticks × days_per_year)`。
期间 CBR/CDR 用 `events × 10_000_000 / person_years_x100` 得到“每千人 ×100”的整数，
不做浮点。年龄带死亡率同式，分子是该带期间死亡事件数。

### 3.3 形状

`DemographyView` 追加：

```text
period
  from_tick / to_tick
  person_years_x100
  births / deaths
  cbr_per_1000_x100 / cdr_per_1000_x100
  birth_tick_inferred / death_tick_missing
  age_bands[18]
    band, exposure_years_x100, deaths, mortality_per_1000_x100
```

`births` / `deaths` 只计窗口内的事件；`birth_records` 仍是出生台账总条数，二者不是同一个数。
`birth_tick_inferred` 是出生 tick 只能由年龄或出生日回推、不是直接来自 `being.born` 的人数；
`death_tick_missing` 是已死但找不到 `being.died`、因而没有暴露终点的人数。
`from_tick` 固定为 0（世界一生），`to_tick` 是当前 tick；本批不开放任意窗口查询。
没有 `Life` 的人仍进 R69 的 `age_missing`，不进入期间暴露。

### 3.4 失败与降级

- 事件 payload 长度不对、`newborn_id` 非法：不建立出生 tick，计入 `birth_tick_missing`（若该人也没有
  `BirthRecord` 与可回推年龄），不猜。
- 已死但没有 `being.died` 事件：计入 `death_tick_missing`，不进入暴露，避免把“不知道何时死”算成
  活到末 tick。
- 世界 tick 为 0、没有事件、没有 `Life`：所有期间计数为 0，不产生假的率。
- `worldctl info` 的读世界失败路径不变；本批不引入新的 IO。

## 4. 验收

- 单测：两个 being（一个活到末 tick、一个中途死亡）的暴露人年与 CBR/CDR 精确等于手算值。
- 单测：`being.born` payload 解析出新生儿 id，期间 `births` 计数正确；开局既有居民不被当成出生。
- 单测：跨 5 岁边界的暴露分到两个年龄带，不整段落到死亡年龄带。
- 单测：已死但没有 `being.died` 事件时进 `death_tick_missing`，不产生暴露。
- 真实入口：对 R66 的 16 个世界跑 `worldctl info`，把 `demography.period` 聚合成
  `jobs/r70-demography-period/summary.json`；报告每世界与合并的 CBR/CDR、暴露人年、
  年龄带死亡与死亡率，并与 R66 的“初始人口 × 年数”口径并列。
- 全量：`cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1`。
- 六臂：`just test-population`，六条 hash 必须不变（本批不改状态/调度/RNG）。
- clippy/fmt/generated/boundaries/repo-map/assets/diff-check。
- 144 格审计：分布仍 `D1 63 / D2 36 / D3 1 / N/A 44`，`S6-E7` 的证据指针指向本批。

## 5. 回滚

删除 `DemographyView.period` 与相关计算/测试即可回到 R69 的终点横截面；不涉及状态迁移、
快照兼容或数据恢复。
