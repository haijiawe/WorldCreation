# r24-household-summary 契约

## 1. 身份与状态

- job_id：`r24-household-summary`
- 状态：passed
- owner：世界引擎 / 社会人口与健康（只读投影）
- 开始日期：2026-11-29
- 依赖 job / 外部决策：R22（`BirthRecord.household_id`、`BirthRow.household_id/household_size`）、R21（出生台账投影）、R23（默认世界证据）
- 是否可与其他 job 并行：no；本批改 `BirthRow` 线缆字段与 Studio 出生列
- 并行时不会触碰的其他 owned paths：不适用

### 对应 capability

- `CAP-050`：人口动态与健康/死亡账本（R24 只读投影证据；不新增 CAP）
- 关联：`CAP-045`/`CAP-*` 无新增；`S6-E7` 仍 D2

## 2. 目标

在不新增 `Household` 实体、不改 schema/快照/RNG/tick 的前提下，把 R22 的出生户号扩展成一条可解释的只读摘要：

- `BirthRow` 末尾追加 `household: HouseholdSummary | null`（additive，已有字段语义不变）。
- `HouseholdSummary` 从同一批 `BirthRecord` 派生：
  - `member_count`：同户出生成员总数，含已死者；
  - `alive_count`：同户仍存活成员数；
  - `head_id/head_name/head_age_years`：存活成员中出生日最早者（平局取 being id 较小者），不是真实户主；
  - `current_location_id/current_location_name`：存活成员当前最常见地点（平局取 id 较小者），不是住址。
- Studio 出生列在已有“户 N（M 人）”后显示“推定户主 / 当前多住”，并保留“出生户不是当前住址”的 `title`。

### 非目标

- 不建 `Household` 实体、户主变更、成员表、住址、婚姻、抚养、继承；这些仍属 OPEN-45。
- 不改变 `BirthRecord` 字段、`household_id` 分配规则、`household_size` 语义（仍是存活人数）。
- 不新增 `ProjectionView`（封闭枚举保持 3 个）、不改分页游标、不改投影信封。
- 不改 `world-sim` 状态、schema、快照、RNG、tick、人口系统、死亡账本或任何一种子。
- 不从状态里推断真实地理/城市层级；`current_location` 只是引擎 `Location`。

## 3. 范围与所有权

### 本批拥有/允许修改

```text
crates/app-api/src/projection.rs
crates/app-api/tests/projection.rs
tools/dev/contracts-gen/src/main.rs
packages/contracts/src/generated/**
packages/contracts/src/contract.test.ts
apps/studio/src/projection/client.ts
apps/studio/src/projection/client.test.ts
apps/studio/src/pages/world/BeingListPanel.tsx
apps/studio/src/pages/world/worldIa.test.tsx
docs/06-feature-matrix.md
docs/07-studio-ui-and-projection.md
docs/09-open-decisions.md
docs/13-world-engine-core-rewrite.md
docs/14-execution-spec-v2.md
docs/15-144-grid-audit.csv
README.md
HANDOVER.md
AGENTS.md
jobs/r24-household-summary/**
```

### 明确不改

```text
crates/world-sim/**
crates/world-domain/**
crates/world-store/**
crates/worldctl/**
crates/app-api/src/projection.rs 之外的状态写者
tests/population/baseline.json
```

## 4. 设计约束

- 线缆规则：`BirthRow` 只追加字段；`household` 必须在场且为对象或 `null`，不得省略。
- DTO 规则：`member_count >= alive_count >= 0`；有存活成员必须有完整 head 与 current location；无存活成员则 head/location 全 `null`。
- 投影规则：只读 `WorldState`，不修改；同一 revision 下同一页必须逐字节稳定；不新增查询。
- UI 规则：显示“推定”“当前多住”，不得把派生 head/location 写成真实户主/住址；`null` 显示“未登记/未立户”，不造默认值。
- 解码规则：JS 侧遇到坏形状拒绝整页（`ProjectionDecodeError`），不静默降级为 `null`。
- 生成物规则：`packages/contracts` 只能由 `contracts-gen` 生成，手改无效；必须把 `HouseholdSummary` 加入显式导出清单。

## 5. 行为提取表（领域 job 必填）

| 旧行为/旧事实 | 新行为 | 由谁执行 | 测试 |
|---|---|---|---|
| `BirthRecord.household_id` 是出生户标签，`BirthRow` 只给户号与存活人数 | 同一批出生台账派生 `HouseholdSummary`；存活人数与头/地点同源 | `app-api::projection::household_summaries` | `birth_household_summary_uses_the_oldest_living_member_as_head` |
| 户内可能有已死者 | `member_count` 含死者、`alive_count` 不含；死者地点不参与 current location | 同上 | 同上（Doran 已死、在 Old Quarry） |
| 无台账/户号 0 | `BirthRow.household = null`，`household_id=0` 仍“未立户” | `birth_row` | `being_list_projects_the_birth_ledger_without_inventing_records` |
| Studio 出生列只显示“户 N（M 人）” | 有摘要时显示“户 N（A 存活 / M 出生）”，另起一行“推定户主 X · 当前多住 Y” | `BeingListPanel` | `worldIa.test.tsx` |
| JS 解码器只校验户号/人数 | 追加 `parseHouseholdSummary`，校验字段完整性与计数一致性 | `apps/studio/src/projection/client.ts` | `client.test.ts` |

## 6. 验证与回滚

### 必须运行的命令

```powershell
$env:TMP  = Join-Path $env:LOCALAPPDATA "wc-test-temp"
$env:TEMP = $env:TMP
cargo test -p app-api --test projection
cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2
cargo clippy --all-targets --all-features --jobs 2 -- -D warnings
cargo fmt --all --check
just generate
just check-generated
just check-boundaries
just check-assets
just kernel-vectors
just world-golden
just check-ui-classes
just test-population
corepack pnpm --filter studio typecheck
corepack pnpm --filter studio test
corepack pnpm --filter @worldcreation/contracts typecheck
corepack pnpm --filter @worldcreation/contracts test
just repo-map
just check-repo-map
node jobs/grid-audit-v2/verify-grid-audit.mjs
```

真实入口：

```powershell
worldctl new --world-dir jobs/r24-household-summary/world-28 --seed 20261129 --archetype realistic_earth
worldctl tick --world-dir ... --ticks 8760
worldctl query --world-dir ... --view being_list --limit 100
```

### 验收判据

- `BirthRow.household` 在正式 28 人世界全部非空且 28 行都有 head/member/alive/current location；户号 0/无台账仍 `null`。
- 同户含死者时 `member_count` 与 `alive_count` 分得开；死者地点不参与 current location。
- 线缆字段、TS 类型、JS 解码器、Studio 列一致；`just check-generated` 通过。
- 全量 Rust、Studio typecheck/test、clippy、fmt、boundaries、UI classes、population 全部 exit 0。
- 不改 schema/快照/RNG/tick；真实世界 `state_hash` 与同 seed R23 逐位一致（只读投影不改状态）。
- 不把本批说成 `Household` 实体；OPEN-45 只标“户摘要投影已补，实体/婚姻/继承仍 OPEN”。

### 回滚

删除 `HouseholdSummary`、`BirthRow.household`、投影函数、解码器分支与 UI 行即可回到 R22 行为；无 schema/迁移/数据修复需求。

## 7. 回滚与后续

- 回滚：删除本批新增的只读字段与派生函数；`BirthRecord.household_id` 保持不变。
- 后续：真正的 `Household` 实体、户主变更、成员表、住址、婚姻/抚养/继承仍 OPEN-45；城市/地区层级仍 OPEN-46。本批不混入。
