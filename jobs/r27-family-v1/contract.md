# r27-family-v1 契约

## 1. 身份与状态

- job_id：`r27-family-v1`
- 状态：passed
- owner：世界引擎 / 社会人口与家庭
- 开始日期：2026-11-29
- 依赖 job / 外部决策：R22 出生户、R24 户摘要、R25 分年龄生育、R26 `Household` 实体；OPEN-45（婚姻/抚养/继承）
- 是否可与其他 job 并行：no；本批改 `Society` 快照布局与 `SchemaVersion`

### 对应 capability

- `CAP-121`：出生户/户实体（R26 D2）
- 设计格：`S6-E7` 区域/局地 社会/人口/健康，仍判 D2；`S7-E7` 仍 D1，不因本批升级
- 本批不宣称 D3；没有真实婚姻登记/继承法参照

## 2. 目标

把 R26 的“户实体成员表”推进到**家庭关系 v1**：

- `Society` 末尾追加 `marriages: BTreeMap<u32, Marriage>` 与 `guardians: BTreeMap<EntityId, EntityId>`；`Marriage{id, first, second, started_tick, ended_tick}`，一段婚姻只有两名在世人，`first < second`。
- 新的 `FamilySystem`（id 53，日频，ResolveDomains）在每个日界：
  1. 把配偶已死/失踪的活跃婚姻标记结束；
  2. 在同地点、成年、异性、非近亲、无配偶的人中按稳定顺序配对，形成新婚姻；
  3. 对父母双方都不在世的未成年人，从同户存活成年人中指定一名监护人；
  4. 监护人/被监护人死亡、被监护人成年时清掉监护关系。
- `PopulationSystem` 的父亲选择改为：母亲有活跃配偶且配偶仍是本地点合格父亲时，优先用配偶；否则退回 `fathers[(day_index+slot)%len]`，不新增 RNG。
- `AgingSystem` 的遗产顺序改为：活跃配偶 → 子女 → 同户存活成员 → 同地点存活者（旧回退）→ 国库；未成年继承人的份额交给其监护人（监护人同一 tick 也死则不转交），仍是转账，不印钞。
- `SchemaVersion` 28→29；`world-store` 只支持 29，28 及更旧在容器头拒绝。

### 非目标

- 不建离婚/再婚/一夫多妻/同性婚姻/收养/遗嘱/遗产税；不建婚姻仪式事件。
- 不建“家庭”独立实体，不存住址；`Household` 仍是出生户。
- 不改 `BirthRecord` 字段、不换出生概率、不改死亡概率、不改 tick 语义。
- 不新增 projection view/UI 字段/线缆类型；本批只落状态与模拟行为。
- 不把 `S7-E7` 从 D1 升到 D2；文明层没有家庭投影。

## 3. 范围与所有权

### Owned paths

```text
crates/world-sim/src/state.rs
crates/world-sim/src/change.rs
crates/world-sim/src/applier.rs
crates/world-sim/src/family.rs
crates/world-sim/src/lib.rs
crates/world-sim/src/systems/mod.rs
crates/world-sim/src/systems/family_system.rs
crates/world-sim/src/systems/aging_system.rs
crates/world-sim/src/systems/population_system.rs
crates/world-domain/src/version.rs
crates/world-store/src/snapshot.rs
crates/world-store/README.md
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
jobs/r27-family-v1/**
```

### Forbidden paths

```text
crates/app-api/**                     # 不加 projection/UI
packages/contracts/**                 # 线缆形状不变（只允许 just generate 的版本常量）
apps/studio/**                        # UI 不改
tests/world-golden/**                 # 世界生成器不变
tests/kernel-vectors/**               # 只允许随 schema 版本重钉既有信封
```

### 共享契约变更

- DTO/schema/RNG/tick 顺序/快照格式：**schema 与快照布局 yes（29）**；DTO、RNG、tick 顺序 no。
- 旧快照：28 及更旧一律拒绝。
- 新快照：`marriages`、`guardians` 追加在 `households` 之后；postcard 只追加，不重排。

## 4. 输入与约束

- 必读：`docs/13` R22/R24/R25/R26、`docs/09` OPEN-45、`docs/10` §2、`docs/15` S6-E7/S7-E7、`docs/16` R27。
- 当前版本：`SchemaVersion` 28，`GeneratorVersion` 4，201 段 / 3,905 passed。
- 不变量：同一构建/初始快照/输入日志同哈希；货币总量只转账；死者钱包清零；婚姻双方在世人、异性、无重叠；监护人不得是本人、必须是同户成年人。
- 未决：离婚、再婚、收养、遗嘱、遗产税、真实婚姻/继承法参照仍 OPEN。

## 5. 设计摘要

- 模块：`family.rs` 只放纯规则（婚配候选、近亲判定、遗产顺序、监护人候选）；`FamilySystem` 发变更；`applier` 落状态；`AgingSystem` 只读关系决定继承人。
- 状态写者：只有 `FamilySystem`、`AgingSystem` 的死亡收口与 `SetBeingBirth` 入籍写 `Society` 的家庭字段；`PopulationSystem` 只读。
- 失败与降级：找不到配偶/监护人就不写；关系指向死者/失踪者时由 `FamilySystem` 清理；没有家庭继承人时保留 R26 前的同地点回退。
- 性能：每地点候选按 id/年龄排序，1000 人一天一次，最坏 O(n²) 但单地点 ≤ 1000；没有每 tick 扫描全史。
- 回滚：删除婚姻/监护字段与 FamilySystem，恢复 schema 28、旧继承人选择与父亲索引。

### 行为提取表

| 来源证据 | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| 当前父亲 `fathers[(day_index+slot)%len]` | 父母无婚姻关系 | 母亲有配偶时优先配偶 | population 单测 |
| 当前继承按同地点活人平分 | 遗产与家庭无关 | 配偶→子女→同户→同地点→国库 | aging 单测 |
| 当前无监护 | 孤儿无人管 | 同户成年监护人 + 未成年份额转交 | family 单测 |
| 当前无婚姻状态 | 只有出生台账 | `Society.marriages` 日频形成/结束 | family 单测 + replay |

## 6. 测试与验收

### 必须新增/更新

- `family`：婚配候选排除未成年人/同性别/近亲/已有配偶；稳定排序；监护人候选同户成年且非本人；遗产顺序 spouse→child→household→location；未成年份额给监护人。
- `family_system`：新婚姻落地、配偶死亡结束、孤儿指定监护人、监护人死亡清理。
- `population`：有配偶的母亲优先配偶父亲；配偶不合格时回退旧索引且不额外消耗 RNG。
- `aging`：配偶先于子女、子女先于同户、无家庭回退同地点；未成年份额给监护人；总金额守恒。
- `world-store`：支持集 `[29]`，28 拒绝，当前 round-trip。
- 真实入口：28 人 1 年、1000 人 1,000 tick；婚姻/监护数量、继承守恒、replay 无分叉。
- 六臂：只允许 `state_hash` 因 schema 29 与新系统重钉，alive/births/deaths/逐地点/粮食/运输不得变；若变必须解释为婚姻改变父亲的下游。

### 验收命令

```powershell
$env:TMP  = Join-Path $env:LOCALAPPDATA "wc-test-temp"
$env:TEMP = $env:TMP
cargo test -p world-sim family --jobs 2
cargo test -p world-sim population --jobs 2
cargo test -p world-sim aging --jobs 2
cargo test -p world-store --jobs 2
cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2
cargo clippy --all-targets --all-features --jobs 2 -- -D warnings
cargo fmt --all --check
just test-population
just kernel-vectors
just world-golden
just check-generated
just check-boundaries
node jobs/grid-audit-v2/verify-grid-audit.mjs
```

### 必须成立

1. 婚姻双方活着、异性、无重叠；同一天不会重婚。
2. 配偶死亡后婚姻在当日结束；孤儿在下一个日界有同户监护人。
3. 遗产总额不变；配偶、子女、同户、同地点顺序可观察；未成年份额不落给死者。
4. 28 人一年与 1000 人 1,000 tick 可 replay，无分叉。
5. 六臂计数若因父亲换成配偶而移动，必须记录为下游效应，不能改 band 或断言掩盖。

### 回滚判据

婚姻重婚/指向死者、监护指向非成年人、遗产总额变化、旧快照误读、replay 分叉 → 回滚本批，不重钉掩盖。

## 7. 契约修订（如发生）

（待验证阶段填写）
