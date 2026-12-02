# R69 契约：人口年龄结构与死因全账本只读投影

## 0. 批次

- 批次目录：`jobs/r69-demography-ledger/`
- 上游：R16（死因账本）、R21（出生台账投影）、R29（HealthView）、R66（E7a 多 seed 矩阵）
- 设计格：`S6-E7`（子格 `E7a` 人口率、`E7e` 疾病与健康）
- CAP：`CAP-050`
- OPEN：`OPEN-44` 的“多年人口校准缺死因分层”边界
- 目标：给 `worldctl info` 一个只读的 `demography` 对象，按 5 岁年龄带报存活/死亡人数、平均/中位年龄、全死因计数与缺失登记计数，让 E7a/E7e 的“CDR 高在哪里”可被真实世界逐层核对
- D 级：**不升 D3**。这是可观测性与证据前置；`S6-E7a`/`S6-E7e` 仍 D2，是否升 D3 需要用户另行裁定

## 1. 允许修改

- `crates/app-api/src/state_view/mod.rs`
- `crates/app-api/src/state_view/demography.rs`（新增）
- `tools/dev/worldctl/src/commands.rs`（只在 `info` 增加 `demography` 字段）
- `jobs/r69-demography-ledger/`（契约、验证、采集脚本与读数）
- `docs/06-feature-matrix.md`（CAP-050 只补只读投影）
- `docs/13-world-engine-core-rewrite.md` R69 段
- `docs/14-execution-spec-v2.md` 测试基线
- `docs/15-144-grid-audit.csv`（`S6-E7` 的 `data_evidence`/`gap`/日期）
- `docs/16-remaining-work-queue.md`
- `docs/18-d3-feasibility.md`（只补证据前置，不改 D 级）
- `AGENTS.md`、`README.md`、`HANDOVER.md`

## 2. 明确不改

- `WorldState`、`SchemaVersion`（仍 38）、快照格式、`Fingerprint`、RNG、tick 语义。
- `HealthView`/`ClinicRow` 的线缆形状与 `packages/contracts` 生成物；本批不新增 DTO 合同。
- 任何系统调度、死亡概率、生育概率、家庭/城市/经济规则。
- 不新增 Studio 面板，不新增 `StateLayerKind` 层。
- 不改弱 R16/R21/R29/R66 的任何断言。

## 3. 设计

### 3.1 为什么放在 `app-api::state_view`

年龄与死因都是已有权威状态/事实的只读展开：

- 年龄来自 `Society.lives` 的 `Life.age_days`；死者不再老化，所以死者的 `age_days`
  就是死亡时的年龄（与 R16 的死亡事实同一时点）；
- 死因来自 `being.death_cause` 的 1 字节事件，按 `subject` 关联到死者；
- 出生台账来自 `Society.births`，只报总条数，不重算四柱或性别。

不写状态，不推进 tick，不改变 `HealthView` 的合同。因为它是诊断视图而不是产品
五层之一，放在 `state_view` 模块内但不加入 `StateLayerKind`。

### 3.2 形状

```text
DemographyView
  alive_count / dead_count / birth_records
  mean_age_years_x100 / median_age_years_x100
  age_missing / unknown_death_cause
  age_bands[18]   // 0-4, 5-9, ..., 80-84, 85+
    band, alive, dead, alive_male, alive_female
  deaths_by_cause[]
    cause, code, count
```

年龄带只统计有 `Life` 登记的人；没有登记的活人/死者计入 `age_missing`，不伪造年龄。
死因事件 payload 不是 1 字节、码值未知、或死者没有原因事件时，分别计入
`unknown_death_cause`，不猜原因。`deaths_by_cause` 只列非零项，按码值升序。

### 3.3 失败与降级

- `worldctl info` 读世界失败仍按原错误路径退出；`demography` 不引入新的 IO。
- 旧世界没有出生台账/年龄表时，`birth_records` 为 0、`age_missing` 等于人数，
  不把缺失读成 0 岁。
- 归档里的旧死亡事件通过 `folded_events()` 读取；已被裁剪的活日志不影响统计。

## 4. 验收

- 单测：年龄带边界（0/4/5/84/85）、死者在死亡年龄带、平均/中位年龄。
- 单测：三种死亡原因 + 一个无原因死者 + 一个坏 payload，计数不串、未知不猜。
- 单测：没有 `Life` 的人进 `age_missing`，不产生假的 0 岁。
- 真实入口：对 R66 的 16 个世界跑 `worldctl info`，把 `demography` 聚合成
  `summary.json`；至少报告总存活/死亡、死因分布、年龄带分布与每世界读数。
- 全量：`cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1`。
- 六臂：`just test-population`，六条 hash 必须不变（本批不改状态/调度/RNG）。
- clippy/fmt/generated/boundaries/repo-map/assets/diff-check。
- 144 格审计：分布仍 `D1 63 / D2 36 / D3 1 / N/A 44`，`S6-E7` 的证据指针指向本批。

## 5. 回滚

删除 `demography` 模块与 `worldctl info` 的一个字段即可回到 R68 的可观测面；
不涉及状态迁移、快照兼容或数据恢复。
