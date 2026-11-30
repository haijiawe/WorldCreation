# r19-birth-fate 契约

## 1. 身份与状态

- job_id：`r19-birth-fate`
- 状态：completed
- owner：MainAgent（用户授权直接执行）
- 开始日期：2026-11-29
- 依赖 job / 外部决策：R18 `jobs/r18-fate-lifespan`（命理寿元基线）；用户已确认允许 `SchemaVersion` 25→26，开局人口按“世界之外迁入的移民”处理（父母不在本世界，四柱完整），不补造父母。
- 是否可与其他 job 并行：no；本批改 `world-sim` 状态布局、`world-store` 支持版本、`app-api` 物化哈希与 kernel-vectors 金样，属于串行共享契约。
- 并行时不会触碰的其他 owned paths：无并行 job。

## 2. 目标

每个 `being` 在诞生或入世的同一 tick 拥有一条可持久化的 `BirthRecord`（出生日/时/分、性别、父亲、母亲、祖德、四柱八字）；新生子女必须带父母与出生时刻闭环；R18 的“按年龄反推命盘”降级为旧夹具路径，不再是默认路径。

### 对应 capability

- `CAP-050` 人口动态、聚合人口、承载容量：出生台账与新生闭环，仍 D2。
- `CAP-073` 八字、紫微、西占、神煞、合婚、三元：出生即四柱、性别合参，仍部分。
- `CAP-120` 先天身份：出生时刻、性别、父母、祖德、四柱八字（本批新增登记）。

### 非目标

- 不做家庭/户实体、婚姻/意愿模型、抚养义务、继承顺序。
- 不做分年龄生育率、婴儿/孕产妇死亡、疾病/意外概率。
- 不做 `BirthRecord` 的 UI 投影/导出；`app-api` 既有命盘导出仍走旧代理生日。
- 不把性别/祖德/命基说成现实校准或典籍数值校准；这些是“典籍方向 + 作者量化（SEEDED）”。
- `census` 诊断路径不经过 `materialise`，本批不为它补出生台账。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/world-sim/src/birth.rs
crates/world-sim/src/lib.rs
crates/world-sim/src/state.rs
crates/world-sim/src/change.rs
crates/world-sim/src/applier.rs
crates/world-sim/src/fate_lifespan.rs
crates/world-sim/src/systems/aging_system.rs
crates/world-sim/src/systems/population_system.rs
crates/world-sim/tests/chronicle.rs
crates/world-sim/tests/population.rs
crates/world-domain/src/version.rs
crates/world-store/src/snapshot.rs
crates/app-api/src/materialise.rs
tests/kernel-vectors/golden/kernel-vectors.txt
tests/population/baseline.json
jobs/r19-birth-fate/**
docs/06-feature-matrix.md
docs/09-open-decisions.md
docs/10-performance-budgets-and-transport.md
docs/13-world-engine-core-rewrite.md
docs/14-execution-spec-v2.md
docs/15-144-grid-audit.csv
docs/agent-map.md（生成物，`just repo-map` 重生成）
AGENTS.md
README.md
HANDOVER.md
crates/world-sim/CALIBRATION.md
crates/world-store/README.md
```

### Forbidden paths（即使相关也不改）

```text
docs/03-implementation-plan.md（只保留历史，不追加新 job）
jobs/JOB-*（历史记录不改）
旧项目路径
docs/design/world-engine-20261124/（只读设计包）
apps/studio/**（本批不投影、不改 UI）
crates/world-ai/**、crates/agent-runtime/**（无关）
Python 训练侧
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：**yes**。
- `SchemaVersion` 25→26：`WorldState.society` 末尾追加 `births: BTreeMap<EntityId, BirthRecord>`；postcard 布局变化，旧快照拒绝，无迁移器。
- 新增 `Mutation::SetBeingBirth`（ordinal 56，aggregate_kind `being`，field `birth`）；不新增系统、不改 tick 顺序、不改 RNG 流。
- kernel-vectors 已用 `cargo run -p kernel-vectors -- --write` 重生成（50 向量 / 4,086 B，schema 26）。
- `GeneratorVersion` 仍 4；`world-golden` 234 向量 / 33 世界不变。

## 4. 输入与约束

- 必读文档：`AGENTS.md`、`docs/05-domain-runtime-contracts.md`、`docs/06-feature-matrix.md`、`docs/08-security-capabilities.md`、`docs/09-open-decisions.md`、`docs/10-performance-budgets-and-transport.md`、`docs/13` R18/R19、`docs/14`、`jobs/r18-fate-lifespan/contract.md` 与 `verification.md`。
- 相关 ADR：ADR-0004 核心重写。
- 当前数据/快照版本：输入 R18 `SchemaVersion=25`；输出 26。
- 不可违反的不变量：
  - `world-sim` 是唯一世界状态写入方；`world-domain` 无 IO。
  - 出生与付粮在同一 change set；不允许“being 已存在而谷物从未支出”。
  - 新生儿的 `AddBeing` 与 `SetBeingBirth` 同属一个 change set，且父母必须在 tick 前已存在。
  - 同一构建、同一初始快照、同一输入日志得到同一 `state_hash`。
  - 不新增全局 RNG；性别/祖德/出生时分的确定性来自既有状态与 BLAKE3 投影。
  - 出生时刻只按世界时钟投影；不把墙钟带进世界时间。
- 未决事项及采用的默认：家庭/户、婚姻、抚养义务、分年龄生育、婴儿/孕产妇死亡留 OPEN；默认世界一年 0 出生按 28 人小样本解释，不据此声称繁衍通过。
- 安全能力：无新增外部权限、网络、模型调用；出生台账只进世界状态。
- 禁止引入的依赖/技术：不引入 `rand`、不引入新的日期库、不引入真实星历库、不改 `world-domain` 依赖图。

## 5. 设计摘要

- 模块与依赖边：`birth.rs` 依赖 `fate_engine`（排盘）、`blake3`（开局时/分投影）、`world_domain`（EntityId/Tick/历法）、`state`/`anchor`；`population_system` 调 `birth::newborn_record`；`aging_system` 优先读 `Society.births`；`materialise` 调 `birth::founder_record`。
- 状态写者：`AgingSystem` 首次登记、`PopulationSystem` 新生儿、`applier` 应用 `SetBeingBirth`；其余模块只读。
- 新命令/事件/proposal：无新命令/事件；新增内部 mutation `SetBeingBirth`。
- 失败与降级：排盘失败 → `SystemError::Failed`，不写半条出生；父母缺台账 → `BirthError::MissingParent`，不出生；重复登记 → applier 拒绝；`chart_input_for_day` 固定 24 小时命理时钟，非 24 小时世界仍可排盘。
- 性能规模与最坏输入：28 人默认世界、8,760 tick；census 1,000 人 / 1,000 tick；出生台账为 `BTreeMap`，每条 34 字节量级，查找 O(log n)。
- 回滚方案：回滚代码与 kernel-vectors/baseline，恢复 `SchemaVersion=25`；26 快照在旧构建下被拒绝，不回写 25。

### 行为提取表

| 来源证据（旧代码路径/测试） | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| R18 `fate_lifespan::birth_input` 按 `current_day - age_days` 反推出生日 | 同一个人每次重算命盘都从当前年龄反推 | 有 `BirthRecord` 时直接读 `birth_day/bazi/civil_year`；无台账才走旧反推 | `fate_lifespan.rs::a_birth_record_supplies_the_birth_time_and_bazi` |
| R18 `AgingSystem` 用 `initial_life` 首次登记年龄 | 新生儿首次登记会抽到 0–85 岁 | 有台账时 `age_days = current_day - birth_day`，新生儿为 0；当天不重复长岁 | `aging_system.rs::a_newborn_with_a_birth_record_is_registered_at_zero` |
| R12/JOB-0111 `PopulationSystem` 无父母、无性别 | 出生只有一个 `AddBeing` 和钱包礼物 | 按 `BirthRecord.sex` 分父/母，轮转配对；同一 change set 写 `AddBeing` + `SetBeingBirth`；礼物仍从母亲钱包出 | `population_system.rs::a_birth_carries_a_birth_record_with_both_parents` |
| 开局 28 人物化 | 无出生事实，年龄只存在 `Life` | 写 `founder_record`：外来移民（父母不在本世界）、祖德按未知中性记 0、性别按摘要、四柱按时/分完整排出、时/分沿用 R18 同一投影 | `materialise.rs::every_founder_carries_a_birth_record_without_parents`；初始哈希 `8356c413…` |
| 无出生规则 | — | 性别：父母十六字 + 子女流年二字 + 祖德；纯阳反女、纯阴反男；九阳九阴 XOR。祖德：父母均值 + 双方已兑现锚点均值，夹 ±100 | `birth.rs` 6 条单测 |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：开局 28 人全部有出生台账；新生儿同 change set 带父母；有台账的命盘使用出生时八字；新生儿按 0 岁登记。
- 边界/失败：纯阳/纯阴反转；九阳九阴 XOR；祖德 ±2 改变多数；祖德继承上下夹；重复出生记录拒绝；父母缺台账拒绝；未知 schema 拒绝。
- 确定性/golden：初始哈希 `8356c413…`；默认年 `e3d41350…`；第二年 `d8fe8d62…`；五年 `f9a635c1…`；kernel-vectors schema 26；world-golden 234 向量 / 33 世界。
- 回放/存档：快照 round-trip 与未知版本拒绝测试已更新到 26；12×730 与 one-shot 同哈希；五年探针从分块续跑。
- 权限/安全：无新增外部权限；boundary-check 0 violations。
- UI/E2E：不适用（本批不投影、不改 UI）。
- 性能：默认年 one-shot 23.22 秒；五年三段 362.53 秒；census 六臂正常。

### 验收命令（从仓库根运行）

```text
$env:TMP  = Join-Path $env:LOCALAPPDATA "wc-test-temp"
$env:TEMP = $env:TMP
cargo test --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cargo run -p boundary-check -- --rules docs/dependency-rules.json
cargo run -p world-golden -- --check
node jobs/grid-audit-v2/verify-grid-audit.mjs
cargo test --manifest-path tests/population/Cargo.toml
worldctl replay --world-dir jobs/r19-birth-fate/world-one-year --to 8760
node jobs/r18-fate-lifespan/compare-year1.mjs jobs/r19-birth-fate/world-one-year/narrative-archive.bin jobs/r19-birth-fate/world-chunk-year1/narrative-archive.bin
```

每项真实退出码见 `gates.txt`。

### 完成定义

- 对应 CAP 有真实入口和证据：`CAP-050`、`CAP-073`、`CAP-120`。
- 无越界依赖，生成物无 diff。
- 涉及状态：golden/replay/round-trip 通过；旧 25 快照拒绝。
- 不涉及 AI。
- `verification.md` 已写实测/推断/未验证/偏差。
- 未完成项明确保留为后续 job，不隐藏在注释/TODO。

## 7. 风险与恢复

- 主要风险：出生台账与旧“按年龄反推”路径不一致会让同一人换命盘；新生儿在同一 change set 未带父母会破坏闭环；`SchemaVersion` 升级会让全部旧快照不可读；默认世界一年 0 出生会掩盖新生路径。
- 失败检测：初始/年度/五年哈希；`a_birth_record_supplies_the_birth_time_and_bazi`；`a_birth_carries_a_birth_record_with_both_parents`；kernel-vectors 与快照测试；人口六臂门禁。
- 回滚步骤：回滚本批代码、kernel-vectors、baseline 与文档；恢复 schema 25；旧 26 快照不迁移。
- 备份/数据恢复：`jobs/r19-birth-fate/world-default`、`world-chunk-year1` 可由 `worldctl new` 重建；证据 JSON 与日志已入库。
- 需要人工确认的门：用户已确认 schema 升级与开局移民（父母不在本世界、四柱完整）。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`crates/world-sim/src/birth.rs`、`Society.births`、`Mutation::SetBeingBirth`、`app-api::materialise` 的开局台账。
- 下一 job 入口：家庭/户实体、婚姻/意愿模型、分年龄生育与婴儿死亡；`BirthRecord` 投影/UI。
- 若阻塞：blocker / evidence / unblock_condition / resume_trigger / owner_gate：无阻塞；遗留见 `verification.md` §7。
