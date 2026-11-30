# r22-birth-household 契约

## 1. 身份与状态

- job_id：`r22-birth-household`
- 状态：passed
- owner：世界引擎 / 社会人口读模型
- 开始日期：2026-11-29
- 依赖 job / 外部决策：R19 出生台账（`BirthRecord`）、R20 开局人口、R21 出生投影；用户“都以现实世界为参考”“你看着做吧”
- 是否可与其他 job 并行：no；本批要改 `BirthRecord`、schema 与 Studio 出生列
- 并行时不会触碰的其他 owned paths：不适用

## 2. 目标

给每个出生台账一个稳定的**出生户号**，让 Studio 能读出“这个人和谁同一户”，并让新生儿落到母亲的户里；不把没有户的记录伪造成家庭。

### 对应 capability

- `CAP-121`：家庭/出生户：同户编号与户内人数（R22 证据）
- 关联：`CAP-120`（出生台账，R19–R21）

### 非目标

- 不建独立 `Household` 实体、户主、住址、当前共居地址或搬户。
- 不建婚姻/意愿、抚养义务、继承顺序、遗嘱、遗产税（OPEN-45 仍开）。
- 不做独立 `City`、行政区、经纬度或真实地名（OPEN-46 仍开）。
- 不改 `PopulationSystem` 的配对规则、生育率、死亡规则、RNG 或 tick 顺序。
- 不接受用户逐人指定户号或家庭关系。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/world-domain/src/version.rs
crates/world-sim/src/birth.rs
crates/world-sim/src/state.rs
crates/world-sim/src/systems/population_system.rs
crates/world-sim/src/lib.rs
crates/world-sim/src/fate_lifespan.rs（仅测试夹具）
crates/world-sim/src/systems/aging_system.rs（仅测试夹具）
crates/app-api/src/materialise.rs
crates/app-api/src/projection.rs
crates/app-api/src/lib.rs
crates/app-api/tests/projection.rs
crates/world-store/src/snapshot.rs
crates/world-store/src/saves.rs（仅 schema 说明/测试夹具）
crates/world-store/src/synthetic.rs（仅测试夹具，如需要）
tools/dev/contracts-gen/src/main.rs
tools/dev/worldctl/**（仅真实读数所需，如无必要不改）
packages/contracts/src/generated/bindings.ts
packages/contracts/src/contract.test.ts
apps/studio/src/projection/client.ts
apps/studio/src/projection/client.test.ts
apps/studio/src/pages/world/BeingListPanel.tsx
apps/studio/src/pages/world/worldIa.test.tsx
apps/studio/src/pages/WorldPage.test.tsx
apps/studio/src/pages/world.css
tests/kernel-vectors/**
tests/world-golden/**
tests/population/baseline.json（如 schema 变更使其失配）
jobs/r22-birth-household/**
docs/06-feature-matrix.md
docs/07-studio-ui-and-projection.md
docs/09-open-decisions.md
docs/13-world-engine-core-rewrite.md
docs/14-execution-spec-v2.md
docs/15-144-grid-audit.csv
docs/agent-map.md（由 `just repo-map` 生成）
AGENTS.md
HANDOVER.md
README.md
crates/world-sim/CALIBRATION.md
```

### Forbidden paths（即使相关也不改）

```text
crates/world-sim/src/change.rs（如本批能避免新增 Mutation，就不动）
crates/world-sim/src/applier.rs（同上）
apps/studio/src/map/LocationInterior.tsx
apps/studio/src/map/MapSection.tsx
```

本批优先把户号作为出生事实写进 `BirthRecord`，因此正常路径不需要新增变更通道；若实现中发现必须新增 Mutation，先更新本契约再动 forbidden 文件。

### 共享契约变更

- `SchemaVersion` 26→27：`BirthRecord` 末尾追加 `household_id: u32`（0 = 未立户）。
- 不新增 `Society` 字段、不改 `Being`；旧快照按现有规则拒绝，不做迁移。
- `being_list` 的 `BirthRow` 追加 `household_id: u32`、`household_size: u32`（additive）。
- 不改 `GeneratorVersion`（仍 4）、快照编码、RNG、tick 顺序或 `PopulationSystem` 的配对/生育率。

## 4. 输入与约束

- 必读：`docs/05` 领域契约、`docs/06` CAP-120、`docs/09` OPEN-45/46、`docs/13` R19/R20/R21、`docs/15` S6-E7、R21 的 `contract.md`。
- 不新增 crate、不新增 npm 依赖、不在 UI 手写 DTO。
- `world-sim` 是唯一状态写者；`BirthRecord` 只能由 `SetBeingBirth` 写入，物化路径在建世界时写初始状态。
- 户号规则：
  - 开局既有居民：按 `Location` 分组，组内按 being id 升序，用固定尺寸循环 `[2,2,3,2,1,3,2,4,2,1]`（平均 2.2 人/户，粗对齐现实户规模）切户；户号从 1 开始、按 `Location` 的 `BTreeMap` 顺序连续。
  - 新生儿：继承母亲 `BirthRecord.household_id`；母亲无户时继承父亲；父母都无户时为 0（未立户）。生产路径父母都有台账，故默认世界应为非 0。
  - 户号是**出生户**，不是当前共居地址；不因搬迁、死亡、婚姻改变。
- 户内人数：投影时统计同一户号下仍 `alive` 的 being；`0` 表示未立户，不参与统计。
- 失败与降级：出生记录缺失 → `birth=null`（沿用 R21）；`household_id=0` → UI “未立户”；坏形状前端仍抛 `ProjectionDecodeError`。
- 现实参照口径：平均 2.2 人/户只是粗目标，尺寸循环是作者设定（SEEDED），不是住户调查分布校准；D2，不判 D3。

## 5. 设计摘要

- 数据流：`BirthRecord.household_id` → `BirthRow.household_id/household_size` → 生成契约 → Studio `BirthCell`。
- 写者：开局由 `app-api::materialise` 在写完 28/自定义人口后调用 `birth::assign_founder_households`；新生儿由 `PopulationSystem` 在 `newborn_record` 里继承。
- 无新命令/事件/proposal，无新 Mutation（优先）。
- 性能：每页最多 500 行；户内人数用一次 `BTreeMap<u32,u32>` 统计（扫描全部出生记录），500 行增量远低于 `MAX_PAGE_BYTES`。
- 回滚：删除 `household_id` 字段与投影字段、回退 schema 27、恢复 R21 生成契约；无数据迁移，旧快照本来就不支持。

## 6. 测试与验收

### 必须新增/更新

- `birth.rs`：创始人 5 人按 2/2/1 分 3 户；新生儿继承母亲户；父母无户时为 0；户号连续；户内人数只算活人。
- `materialise.rs`：28 人默认世界每 2 人一户、14 户；3 人全地点 3 户（带 Region 的 3 人夹具只占用 2 个地点，断言按实际地点数 2 户）；1000 人 1–4 人/户、462 户（按 2.2 平均的粗目标，实际以循环为准）。
- `worldIa.test.tsx`：出生列显示“户 7（2 人）”或“未立户”，表头仍 6 列。
- `projection.rs`：`BirthRow` 的户号与户内人数；无台账仍 `null`；JSON 显式字段。
- `client.test.ts`：合法户号/人数、越界/缺失拒绝。
- `contract.test.ts`：`BirthRow` 新字段类型。

### 必须运行的命令

- `cargo test -p world-sim --lib birth`
- `cargo test -p app-api --test projection`
- `cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2`
- `just generate` + `just check-generated`
- `just world-golden`（schema 变更后按需 `--write` 重生成）
- `just kernel-vectors`（同上）
- `just check-ui-classes`
- `corepack pnpm -r lint`
- `corepack pnpm --dir packages/contracts test`
- `corepack pnpm --dir apps/studio test -- src/pages/world/worldIa.test.tsx src/projection/client.test.ts`
- `corepack pnpm --dir apps/studio test -- --maxWorkers=1`（环境允许时）
- 真实世界：`worldctl new` 28/3/1000 人各一次，`worldctl query --view being_list` 读户号/人数

### 验收标准

- 默认 28 人世界的 `being_list` 28 行都有非 0 户号；每户 2 人（默认每地点 2 人），共 14 户。
- 3 人世界 3 行都有非 0 户号（每地点 1 人，共 3 户）。
- 无台账的 `census`/fixture 仍 `birth=null`，不显示户号。
- schema 27、golden/kernel 已重生成并记录新哈希；`BirthRecord` 只追加字段，不重排。
- 不改变人口系统计数与配对规则；真实世界读数与 R21 相比，除哈希/户字段外人口数不变。

### 回滚

删除 `household_id`、`assign_founder_households`、投影/UI 字段与测试，恢复 schema 26 与 R21 生成契约；旧世界不需要迁移，因为 schema 27 之前的世界本来就不再被支持。
