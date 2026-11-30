# r21-birth-projection 契约

## 1. 身份与状态

- job_id：`r21-birth-projection`
- 状态：passed（2026-11-29；verification/gates 已写）
- owner：世界引擎 / Studio 读模型
- 开始日期：2026-11-29
- 依赖 job / 外部决策：R19 出生台账（`BirthRecord`）、R20 开局人口（`globalThis` 人口参数）、`e44dc00`
- 是否可与其他 job 并行：no；本批会改投影 DTO 与 Studio 表格，避免与其他 UI 批次抢同一文件
- 并行时不会触碰的其他 owned paths：不适用

## 2. 目标

让正式开局与新生儿的 `being_list` 投影直接显示性别、整岁与四柱，且没有出生台账的诊断状态显示为 `null`，不伪造“无命”的人。

### 对应 capability

- `CAP-120`：出生台账投影/UI 读模型（R21 证据）

### 非目标

- 不改 `WorldState`、`BirthRecord`、schema、快照格式、RNG 或 tick 顺序。
- 不做家庭/户、婚姻、抚养、继承（OPEN-45 仍开）。
- 不做独立 `City`、行政区、经纬度与真实地名（OPEN-46 仍开）。
- 不把 `census` 从没有出生台账改成有台账；`null` 必须如实反映来源。
- 不在 UI 逐人选择性别、出生时刻或八字；这些只由出生台账给出。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/app-api/src/projection.rs
crates/app-api/src/lib.rs
crates/app-api/tests/projection.rs
tools/dev/contracts-gen/src/main.rs
packages/contracts/src/generated/bindings.ts
apps/studio/src/projection/client.ts
apps/studio/src/projection/client.test.ts
apps/studio/src/pages/world/BeingListPanel.tsx
apps/studio/src/pages/world/worldIa.test.tsx
apps/studio/src/pages/WorldPage.test.tsx
apps/studio/src/pages/world.css
jobs/r21-birth-projection/**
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
crates/world-domain/src/**（schema 与快照格式）
crates/world-sim/src/state.rs
crates/world-sim/src/birth.rs
crates/world-sim/src/systems/**
crates/world-store/src/**
tests/kernel-vectors/**
tests/population/**
apps/studio/src/map/LocationInterior.tsx
apps/studio/src/map/MapSection.tsx
```

`LocationInterior`/`MapSection` 只消费 `BeingRow`；本批通过生成类型与编译器保证它们仍能编译，不在这两个文件里新增出生字段 UI。

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：**DTO 是；其余 no**
- `BeingRow` 末尾追加 `birth: BirthRow | null`，已有字段语义与顺序不变（additive）。
- `BirthRow` 是新线缆类型；`birth_day` 是 JSON number（世界日远小于 2^53，前端不需要 `BigInt`）。
- 不改 `SchemaVersion`（仍 26）与 `GeneratorVersion`（仍 4）；旧快照无需迁移。
- 投影页没有版本握手：旧客户端遇到新增字段应忽略；本仓唯一的 UI 客户端同步更新。

## 4. 输入与约束

- 必读文档：`docs/07`、`docs/06` CAP-120、`docs/09` OPEN-45/46、`docs/13` R19/R20、当前 job contract。
- 相关 ADR：无新增 ADR；这是 DTO 的 additive 读模型变更。
- 当前数据/快照版本：`SchemaVersion::CURRENT=26`、`SUPPORTED_SCHEMA_VERSIONS=[26]`。
- 不可违反的不变量：
  - `world-sim` 是唯一状态写者；本批只读。
  - `BirthRecord` 是出生事实的唯一来源；投影不反推、不重算四柱。
  - 没有台账必须是 `null`，不能填默认性别/年龄/四柱。
  - 年龄从世界历 `day_of` 与 `birth_day` 派生；`age_years` 用当前世界的 `days_per_year` 整除，不硬编码 365。
  - 四柱文本只通过 `fate-engine::constants` 的十天干/十二地支表转换；越界编码显示 `?`，不 panic。
- 未决事项及采用的默认：
  - OPEN-45：家庭/婚姻仍未建；本批只显示出生台账。
  - OPEN-46：仍没有独立 City；本批不做地点层级。
- 安全能力：UI 只读投影，无写世界能力；不新增网络/文件能力。
- 禁止引入的依赖/技术：不新增 crate、不新增 npm 依赖、不在 UI 手写 DTO 副本。

## 5. 设计摘要

- 模块与依赖边：`world-sim::birth::BirthRecord` → `app-api::projection::BirthRow` → 生成契约 → `apps/studio` 解码器 → 生灵表。
- 状态写者：无；本批全部是读路径。
- 新命令/事件/proposal：无。
- 失败与降级：
  - 没有 `BirthRecord`：`birth = null`，UI 显示“未登记”。
  - `BirthBazi` 编码越界：对应柱显示 `?`，不 panic、不编造。
  - 投影行坏形状：前端解码抛 `ProjectionDecodeError`，不静默降级。
- 性能规模与最坏输入：一页最多 500 行；`BirthRow` 约 150–200 字节，500 行增量远低于 `MAX_PAGE_BYTES`。不改变分页与游标逻辑。
- 回滚方案：删除 `BirthRow` 与 `birth` 字段、回退生成文件与 UI 列即可；没有持久化迁移。

### 行为提取表（领域 job 必填）

| 来源证据（旧代码路径/测试） | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| `world-sim/src/birth.rs::BirthRecord` | R19 起每个诞生/入世 being 有出生日、时、分、性别、父母、祖德、四柱 | 投影只读展开同一字段；不重算四柱 | `being_list_projects_the_birth_ledger_without_inventing_records` |
| `world-sim/src/birth.rs::BirthBazi` | 四柱编码为 `[[u8;2];4]`，顺序年月日时；五行为 `[u16;5]` | 用 `fate-engine::constants` 转文本；越界为 `?` | 同上 + 前端 `pillars` 断言 |
| `app-api/src/projection.rs::being_row` | 原有 7 个字段由 `Being`/地点表读出 | 末尾追加 `birth`；已有字段不变 | 现有 `projection.rs` 全部测试 |
| `census` / 诊断状态 | 不经过 `materialise`，没有 `BirthRecord` | `birth = null`，UI “未登记” | 同上，fixture being 2 |
| `apps/studio/src/pages/world/BeingListPanel.tsx` | 表格 5 列：姓名/位置/饥饿/能量/状态 | 增加第 3 列“出生”；数值列右对齐改到第 4/5 列 | `worldIa.test.tsx` 表头与单元格断言 |

## 6. 测试与验收

### 必须新增/更新的测试

- `crates/app-api/tests/projection.rs`：有台账行、无台账行、JSON 显式 `null`、四柱长度、年龄派生。
- `apps/studio/src/projection/client.test.ts`：合法 `birth` 解码、缺失 `birth` 拒绝、柱数错误拒绝。
- `apps/studio/src/pages/world/worldIa.test.tsx`：表头含“出生”、性别/整岁、四柱、无台账“未登记”。

### 必须运行的命令

- `cargo test -p app-api --test projection`
- `cargo test --workspace --all-targets -- --skip the_child_receives_only_the_variables_the_spec_names`
- `just generate` + `just check-generated`
- `just check-ui-classes`
- `pnpm --dir apps/studio typecheck`
- `pnpm --dir apps/studio test -- src/pages/world/worldIa.test.tsx src/projection/client.test.ts`
- `just lint`（若本机 ruff/环境阻塞，按 `AGENTS.md` §4.1 记录）

### 验收标准

- 正式开局 28 人每行的 `birth` 非 `null`，性别/年龄/四柱来自 `BirthRecord`。
- 没有台账的 fixture/诊断状态显示 `null`，UI 显示“未登记”，不出现默认八字。
- `just check-generated` 干净；没有手写 DTO。
- 表格列与 CSS 对齐同步；UI 类名门禁通过。
- 不改变世界 schema、快照哈希、RNG 或 tick 语义。

### 回滚

撤销 `BirthRow`/`birth` 字段与 UI 列；重新 `just generate`；无数据迁移。
