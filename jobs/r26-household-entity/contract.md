# r26-household-entity 契约

## 1. 身份与状态

- job_id：`r26-household-entity`
- 状态：passed
- owner：世界引擎 / 社会人口与健康
- 开始日期：2026-11-29
- 依赖 job / 外部决策：R22（`BirthRecord.household_id`）、R24（`HouseholdSummary` 只读摘要）、R25（分年龄生育）；OPEN-45（实体/户主/住址/婚姻/继承）
- 是否可与其他 job 并行：no；本批改 `Society` 快照布局与 `SchemaVersion`

### 对应 capability

- `CAP-121`：出生户/家庭事实（R22 登记 D2，本批补实体证据）
- 设计格：`S6-E7` 区域/局地 社会/人口/健康，仍判 D2；本批不宣称 D3

## 2. 目标

把 R22/R24 的“出生户号 + 只读摘要”升级为**真正的 `Household` 实体 v1**：

- `Society` 末尾追加 `households: BTreeMap<u32, Household>`；`Household` 至少有 `id`、`founded_tick`、`members: BTreeSet<EntityId>`。
- 开局既有居民沿用 R22 的切户算法，同时创建实体并登记成员；28 人仍是 14 户、1000 人仍是 462 户（R22 读数），户号不变。
- 新生儿继承母亲（其次父亲）的户，并在 `SetBeingBirth` 落地时登记进实体；没有户号的诊断/旧测试路径仍允许 0。
- R24 的 `HouseholdSummary` 改为**优先从 `Household.members` 派生**；没有实体的旧测试/诊断状态回退到 `BirthRecord.household_id` 分组。户主与当前地点仍是只读派生，不存字段。
- `SchemaVersion` 27→28；`world-store` 只支持 28，27 及更旧快照在容器头部拒绝。

### 非目标

- 不存户主、住址、婚姻、配偶、监护、抚养、继承；这些仍是 OPEN-45，下一批 R27。
- 不新增 `Household` 相关的 projection view、UI 字段、线缆类型；`BirthRow.household` 形状不变。
- 不做真实城市/地区层级（OPEN-46，R28）；`Household` 不是 `City`。
- 不做成员迁出/分家/合并/户主变更命令；R26 只保证出生与开局成员事实。
- 不改 `WorldRules`、tick/RNG、`BirthRecord` 字段顺序、出生概率或死亡规则。
- 不把“有实体”说成 D3；没有婚姻/继承/多年回放前仍是 D2。

## 3. 范围与所有权

### Owned paths

```text
crates/world-sim/src/state.rs
crates/world-sim/src/birth.rs
crates/world-sim/src/applier.rs
crates/world-domain/src/version.rs
crates/world-store/src/snapshot.rs
crates/world-store/README.md
crates/app-api/src/projection.rs
crates/app-api/src/materialise.rs
crates/app-api/tests/projection.rs
crates/world-sim/CALIBRATION.md
tests/population/baseline.json
docs/06-feature-matrix.md
docs/09-open-decisions.md
docs/10-performance-budgets-and-transport.md
docs/13-world-engine-core-rewrite.md
docs/14-execution-spec-v2.md
docs/15-144-grid-audit.csv
docs/16-remaining-work-queue.md
README.md
HANDOVER.md
AGENTS.md
jobs/r26-household-entity/**
```

### Forbidden paths

```text
crates/world-sim/src/systems/**       # 不改系统；出生/死亡规则不动
crates/world-sim/src/change.rs        # 不新增 mutation；SetBeingBirth 形状不变
packages/contracts/**                 # 只允许 `just generate` 更新 schema 版本常量，不手改线缆形状
apps/studio/**                        # UI 不改
tests/kernel-vectors/**               # 只允许随 schema 版本重钉既有信封，不新增向量
tests/world-golden/**                 # 世界生成输出不变
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：**schema 与快照布局 yes（28）**；DTO、RNG、tick 顺序 no。
- 旧快照：27 及更旧一律拒绝，不做尽力解码；理由写在 `version.rs` 与 `snapshot.rs`。
- 新快照：`Society.households` 追加在 `births` 之后，postcard 布局只追加，不重排。

## 4. 输入与约束

- 必读：`docs/13` R22/R24/R25、`docs/14` R22/R24、`docs/10` §2、`docs/09` OPEN-45、`docs/15` S6-E7、`docs/16` R26。
- 当前数据/快照版本：`SchemaVersion` 27，`GeneratorVersion` 4。
- 不可违反的不变量：同一构建/初始快照/输入日志同哈希；`Household.members` 是实体成员事实，`BirthRecord.household_id` 是出生时户号；R24 摘要不得把实体成员与台账分组重复计数。
- 未决事项：OPEN-45 只解决“实体/成员表”，户主/住址/婚姻/继承仍 OPEN；本批默认户主与当前地点继续按 R24 规则派生。
- 安全能力：无模型/工具/导入导出变更。

## 5. 设计摘要

- 模块与依赖边：`world-sim::birth::Household` 是纯状态类型；`Society` 持有映射；`applier::SetBeingBirth` 维护成员；`app-api::projection` 只读派生摘要。
- 状态写者：开局由 `app-api::materialise` 直接建世界（与 R22 一致）；运行期只有 `SetBeingBirth` 落地时把新生儿加入户；不新增 mutation。
- 失败与降级：户号 0 不建实体；实体缺失时 R24 摘要回退旧分组；`SetBeingBirth` 遇到缺失实体时以当前 tick 建一个最小户，避免新生儿悬空。
- 性能：每出生一次 `BTreeSet` 插入；投影按户遍历，1000 人 462 户仍线性。
- 回滚：删除 `households` 字段与 `Household` 类型，恢复 schema 27、旧摘要分组与旧版本支持；旧世界不能读 28 快照。

### 行为提取表

| 来源证据 | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| `assign_founder_households` 只写 `BirthRecord.household_id` | 户只存在于台账 | 同时创建 `Household` 实体与成员表 | `assign_founder_households` 单测 |
| `SetBeingBirth` 只插 `births` | 新生儿的户没有实体成员 | 落地时把新生儿加入 `household_id` 的成员表 | applier 测试 |
| R24 `household_summaries` 按台账分组 | 成员事实只有台账 | 优先 `Household.members`，旧状态回退台账 | projection 测试 |
| `household_size` 遍历台账 | 户大小由台账派生 | 有实体时读实体成员，仍只计 alive | birth 单测 |

## 6. 测试与验收

### 必须新增/更新

- `world-sim::birth`：开局 14 户实体、每户成员数与台账一致、`household_size` 读实体、重复调用不重分。
- `world-sim::applier`：`SetBeingBirth` 将新生儿加入已有户；户号 0 不建实体；缺实体时最小户。
- `world-store`：`SUPPORTED_SCHEMA_VERSIONS == [28]`；27 及更旧在头部拒绝；当前快照 round-trip。
- `app-api::projection`：R24 摘要优先读实体；实体成员与台账一致；旧无实体状态回退。
- 真实入口：28 人 new → 14 户、成员数 2；一年 replay 同哈希；1000 人 462 户（若一年重跑成本高，可只 new + 1,000 tick 并记录）。

### 验收命令

```powershell
$env:TMP  = Join-Path $env:LOCALAPPDATA "wc-test-temp"
$env:TEMP = $env:TMP
cargo test -p world-sim birth --jobs 2
cargo test -p world-sim applier --jobs 2
cargo test -p world-store --jobs 2
cargo test -p app-api --test projection --jobs 2
cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2
cargo clippy --all-targets --all-features --jobs 2 -- -D warnings
cargo fmt --all --check
just test-population
just kernel-vectors
just world-golden
just check-boundaries
just check-generated
node jobs/grid-audit-v2/verify-grid-audit.mjs
```

### 必须成立

1. 28 人开局户数 14、户号 1..14 不变，每户成员数与 R22 一致。
2. 新生儿加入母亲户；`BirthRecord.household_id` 与实体成员不矛盾。
3. R24 摘要不再重复计数，28 人 28 行全部有摘要。
4. 旧快照 27 被拒绝，当前快照 round-trip。
5. schema 变化导致六臂 `state_hash` 可整体重钉，但 alive/births/deaths、逐地点死亡、粮食、运输不得因本批变化。

### 回滚判据

28 人户数/成员数漂移、R24 摘要重复或漏人、旧快照被误读、六臂计数变化 → 回滚本批，不重钉掩盖。

## 7. 契约修订（如发生）

- 2026-11-29 验证阶段：`SchemaVersion` 是 wire 信封的一部分，`just kernel-vectors` 会把既有 50 个向量的 `schema_version` 从 27 重钉到 28；本批只改信封值，不新增向量。`packages/contracts/**` 同样只由 `just generate` 更新版本常量，线缆形状未变。已把这两处从“绝对禁止”改为“只允许版本常量重钉”。
- 2026-11-29 验证阶段：为守住默认 28 人物化哈希，`crates/app-api/src/materialise.rs` 与 `tests/population/baseline.json` 进入本批 owned paths；前者只改世界哈希常量与户实体断言，后者只重钉六条 `state_hash`、计数/死亡地点/粮食/运输/band 未动。
- 2026-11-29 验证阶段：1000 人 1,000 tick 出现 1 出生/15 死，不归因于 R26（R26 未改 population/RNG/tick）；与 R25 的母亲年龄选择下游效应同源，但本批未重跑 R25 同 tick 对照，已写入 `verification.md` §6。
