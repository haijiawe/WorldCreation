# r23-seir-death-ledger 契约

## 1. 身份与状态

- job_id：`r23-seir-death-ledger`
- 状态：passed
- owner：世界引擎 / 社会人口与健康
- 开始日期：2026-11-29
- 依赖 job / 外部决策：R7a（`seir` 事实链，id 52）、R16（`being.death_cause`）、R18/R19（默认死亡与出生台账）；OPEN-44 仍记录“`seir.died` 不翻 alive、不计入 chronicle deaths”
- 是否可与其他 job 并行：no；本批要改 `AgingSystem` 的死亡收口与测试
- 并行时不会触碰的其他 owned paths：不适用

## 2. 目标

当世界日志里已经有一条针对活着 being 的 `seir.died` 时，由 `AgingSystem` 在下一个日界把它收口为真正的世界死亡：`Being.alive=false`、`being.died`、`being.death_cause=Disease(6)`；SEIR 本身仍只写事实，不直接改 `alive`。

### 对应 capability

- `CAP-050`：人口动态与健康/死亡账本（R23 证据；不新增 CAP）
- 关联：`CAP-025` SEIR 事实链（R7a，保持不变）

### 非目标

- 不新增疾病概率、接触网络、医疗资源、免疫期或 SEIR 参数；`CASE_FATALITY_BP=10` 原样。
- 不把 `seir.died` 直接改成 `Being.alive` 写入；SEIR 继续 facts-only，死亡写入仍是 `AgingSystem`。
- 不在同 tick 内收口：`AgingSystem` 是日界系统，最早在下一个日界处理前一日 `seir.died`；这个一天延迟要写进UI/文档，不冒充即时。
- 不改 `being.died` 12 字节布局、`being.death_cause` 1 字节布局、schema、快照、RNG 顺序或 tick 顺序。
- 不改遗产分配规则：`AgingSystem` 已有“扫所有已死且钱包未结”路径，SEIR 死者会自然进入；本批不新增继承规则。
- 不改 `census` 诊断路径的注册表；它仍不跑 SEIR/Aging 的完整生产链。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/world-sim/src/systems/aging_system.rs
crates/world-sim/src/state.rs（仅死亡写者注释）
crates/world-sim/CALIBRATION.md
docs/06-feature-matrix.md
docs/09-open-decisions.md
docs/13-world-engine-core-rewrite.md
docs/14-execution-spec-v2.md
docs/15-144-grid-audit.csv
README.md
HANDOVER.md
AGENTS.md
jobs/r23-seir-death-ledger/**
```

### Forbidden paths（即使相关也不改）

```text
crates/world-sim/src/systems/seir_system.rs（保持 facts-only；只读参照）
crates/world-sim/src/change.rs
crates/world-sim/src/applier.rs
crates/world-domain/src/version.rs
crates/world-store/src/**
apps/studio/**
packages/contracts/**
tests/population/**
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：**no**。
- 若 no：不升 `SchemaVersion`，不生成新契约，不重钉 kernel/world-golden 的格式理由；只有行为可能改变。

## 4. 输入与约束

- 必读文档：`docs/13`（R7a/R16/R18/R19 与 R23 段）、`docs/14`、`docs/05`（系统元数据与死亡写者）、`docs/06` CAP-050、`docs/09` OPEN-44、`docs/10`（不涉及传输）、`jobs/r23-seir-death-ledger/design.md`。
- 相关 ADR：ADR-0004 核心重写；R7a 的 facts-only 边界是本批必须保留的约束。
- 当前数据/快照版本：`SchemaVersion=27`，`GeneratorVersion=4`；本批不动。
- 不可违反的不变量：`world-sim` 是唯一世界状态写入方；所有死亡都同时写 `being.died` 与 `being.death_cause`；同一 subject 同 tick 不重复死亡；`alive` 只在死亡通道里翻 false；`WorldState` 的 postcard 布局不变。
- 未决事项及采用的默认：`seir.died` 的事件语义已由 R7a 固定；本批只增加消费者。一天延迟是 `AgingSystem` 日界节奏的已知代价，不改成每 tick 运行。
- 安全能力：不涉及模型、工具、导入导出或网络。
- 禁止引入的依赖/技术：不新增 crate、不新增系统 id、不改 schema、不新增 RNG 流。

## 5. 设计摘要

- 模块与依赖边：`aging_system.rs` 读取 `Narrative`（已有 `META` 读权限），用 `seir::Transition::from_event` 解码 `seir.died`；调用同文件已有的 `record_death`（写 `SetBeingAlive`、`being.died`、`being.death_cause`）。
- 状态写者：仍是 `AgingSystem`（system 46）；`seir_system` 不获得 `StateLens::Society` 写权限。
- 新命令/事件/proposal：无；只消费已有的 `seir.died`，产出已有的 `being.died` 与 `being.death_cause`。
- 失败与降级：`Transition::from_event` 解不出（kind 不匹配/长度不对）时跳过该事件，不 panic；subject 不在 `beings`、已死或已在本次 `deaths` 里时跳过；不把坏事件当成死亡。
- 性能规模与最坏输入：每个日界扫一遍 `narrative.folded_events()`（与 `AnchorLedger::fold` 同一个日志规模）；28/1,000 人世界均可接受。最坏是日志很大且无 `seir.died`，仍是 O(E) 读；不增加每 tick 成本。
- 回滚方案：删除 `reconcile_seir_deaths` 调用与函数即可回到 R22 行为；`seir.died` 事实仍保留，只是不再收口。

### 行为提取表（领域 job 必填）

| 来源证据（旧代码路径/测试） | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| `seir_system.rs` 的 `resolve_cases` 写 `seir.died`；`seir_system.rs` 文档“不改 `Being::alive`” | `seir.died` 只是一条 SEIR 事实；被写者仍活着 | `AgingSystem` 在下一个日界读到 `seir.died`，若 being 仍活着则收口 | `a_seir_death_is_settled_by_aging_on_the_next_day` |
| `aging_system.rs` 的 `record_death` | 死亡写 `SetBeingAlive(false)`、`being.died` 12B、`being.death_cause` 1B | SEIR 死亡复用同一 helper，cause=`Disease(6)`，actor=46 | 同上，断言事件/原因码 |
| `aging_system.rs` 的 `deaths` 列表与遗产结算 | 同一 tick 死者只处理一次；遗产只给仍活着的人 | 收口先于自然死亡循环，`deaths` 去重；自然循环跳过已收口者 | `a_seir_death_is_not_double_counted` |
| `seir_system.rs` 的 `the_system_never_touches_being_alive` | SEIR 不写 `SetBeingAlive` | 本批不改 SEIR，原测试继续通过 | 原测试保留 |

若某旧行为被有意放弃，写入非目标并说明用户影响；不得默默省略。

## 6. 测试与验收

### 必须新增/更新的测试

- `crates/world-sim/src/systems/aging_system.rs`：
  - `a_seir_death_is_settled_by_aging_on_the_next_day`：构造一条 `seir.died`（subject 活着），在下一日界运行 `AgingSystem`，断言 `SetBeingAlive(false)`、`being.died` 事件、`being.death_cause` payload `6`。
  - `a_seir_death_is_not_double_counted`：同一 subject 两条 `seir.died` 或已 `deaths`，只写一次死亡；已死者不再被收口。
- 既有 `seir_system::tests::the_system_never_touches_being_alive` 保持通过（证明边界未破）。

### 必须运行的命令

```powershell
$env:TMP = Join-Path $env:LOCALAPPDATA "wc-test-temp"
$env:TEMP = $env:TMP
New-Item -ItemType Directory -Path $env:TMP -Force | Out-Null

cargo test -p world-sim --lib aging
cargo test -p world-sim --lib seir
cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2
cargo clippy --all-targets --all-features --jobs 2 -- -D warnings
cargo fmt --all --check
just check-boundaries
just check-assets
just world-golden
just kernel-vectors
just check-ui-classes
just repo-map
just check-repo-map
node jobs/grid-audit-v2/verify-grid-audit.mjs
cargo test --manifest-path tests/population/Cargo.toml
```

### 真实入口

- `worldctl new --seed 20261129 --archetype realistic_earth`（默认 28 人/默认世界名）后跑一年 8,760 tick，记录 `state_hash`；若日志（含 `narrative-archive.bin`）出现 `seir.died`，继续到下一个日界检查 `being.died`/`being.death_cause`。若整年没有 `seir.died`，明确写“默认一年无 `seir.died`，本批只由夹具证明”；不能用实时 `event_feed` 单独断言全年无病例。

### 验收判据

- 新测试通过；SEIR 的“不改 alive”测试仍通过；SEIR 事件与死亡事件不重复；死亡原因码为 6。
- 全量测试、clippy、fmt、边界、golden、population 全部 exit 0；若 state_hash 变化，必须解释为 `seir.died` 被收口导致的真实状态变化，不静默重钉。
- 文档明确：一天延迟、SEIR facts-only、无疾病概率模型、无同 tick 即时死亡。

## 7. 回滚与后续

- 回滚：删除 `reconcile_seir_deaths` 函数与调用，保留 `seir.died` 事实；默认世界若原本无该事件则哈希不变。
- 后续：疾病概率/接触网络/医疗资源仍未建；`seir.died` 的即时性若要改成同 tick，需新系统或改 SEIR 边界（另立批次，不在本批混入）。
