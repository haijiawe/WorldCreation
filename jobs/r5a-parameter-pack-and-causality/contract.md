# r5a-parameter-pack-and-causality 契约

## 1. 身份与状态

- job_id：r5a-parameter-pack-and-causality（R5 前半）
- 状态：completed
- owner：r5a-parameter-pack（dev-agent）
- 开始日期：2026-11-27
- 依赖 job / 外部决策：R2（种子链，已收口）、R4（水文进 world-sim，已收口）；OPEN-34（取水上限）未决，本批不得自行发明
- 是否可与其他 job 并行：no；本批同时动 SchemaVersion、快照读侧与归档格式，任何并行 job 都会撞在同一批字节上

## 2. 目标

让一份快照能回答三件事：它用的是哪一套参数（参数包随快照冻结）、某条事实是谁引起的（caused_by 贯通到能答的那几类）、这条因果链哪里断（worldctl explain 显式报缺）。

### 对应 capability

- CAP-*：语义回放 / 数据溯源（docs/14 §R5、docs/13 §5.3）
- 设计格：沿用 R4 已登记的水文格；本批不新增设计格，只补参数包与因果证据

### 非目标

- 不做全量事件溯源重算（docs/14:233）
- 不给全部 98 类事件补因果边（超出本批，见 §5.2 的选点）
- 不补 command 输入日志落盘（见 §5.2 的取舍与理由）
- 不发明取水上限（OPEN-34 归 R6）

## 3. 范围与所有权

### Owned paths

```text
crates/world-domain/src/version.rs
crates/world-store/src/snapshot.rs
crates/world-store/src/archive.rs
crates/world-sim/src/state.rs
crates/world-sim/src/change.rs
crates/world-sim/src/applier.rs
crates/world-sim/src/systems/**
crates/world-hydro/src/calibration.rs
crates/world-hydro/CALIBRATION.md
crates/app-api/src/materialise.rs
tools/dev/worldctl/src/**
tests/kernel-vectors/golden/kernel-vectors.txt
tests/population/baseline.json
jobs/r5a-parameter-pack-and-causality/contract.md
jobs/r5a-parameter-pack-and-causality/verification.md
```

已知必然越界的一处（记入 verification §6 偏差）：crates/world-sim/src/retention.rs 是归档记录的唯一生产者，归档 v3 记录 caused_by 只能在那里写；不改它就无法交付第 3 件事。

### Forbidden paths

```text
crates/world-gen/**                              R2 刚收口
crates/world-hydro/src/basin.rs 及其它算法文件    只许动 calibration.rs
crates/world-sim/src/systems/hydrology_system.rs  R4 刚收口
tests/world-golden/**                            R2 的地盘
docs/dependency-rules.json                       不新增 crate 依赖，不必改
justfile
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：yes
- SchemaVersion 22 → 23（WorldMeta 末尾追加字段，postcard 位置编码，旧 payload 一律拒绝）
- 叙事归档 FORMAT_VERSION 2 → 3（记录追加 caused_by，旧字节一律拒绝，不迁移）
- 两者都是「布局改动即版本改动，旧字节拒绝、不迁移」的既有规矩，与 R4 同类动作一致

## 4. 输入与约束

- 必读文档：docs/14 §R5、docs/13 §5.3、docs/05 §2.2/§6、docs/10 §2.3、AGENTS.md §2/§3/§5
- 当前数据/快照版本：SchemaVersion 22、GeneratorVersion 3、归档 FORMAT_VERSION 2
- 不可违反的不变量：
  1. 不改弱任何既有断言；tests/population/baseline.json 的 tolerance 一个数都不改
  2. 缺环必须显式报缺，不得写成「已实现」
  3. version.rs 与 snapshot.rs 必须同批改
  4. 注释一律中文（碰到英文注释顺手中文化）
- 禁止引入的依赖/技术：不新增 crate 依赖（blake3 不进 world-hydro）

## 5. 设计摘要

### 5.1 「校准数据版本」的语义（本批第一件事，结论先行）

**定义**：WorldMeta.calibration_digest: [u8; 32] = blake3(calibration::catalog_encoding())，其中 catalog_encoding() 是 CATALOG 的规范化字节串：

```text
对每条 ConstantNote，按表内顺序依次写入：
  name   长度前缀(u32 LE) + UTF-8 字节
  value  i64 LE（8 字节）
  unit   长度前缀(u32 LE) + UTF-8 字节
  origin 1 字节枚举序（Measured=0, DesignDefault=1, RepositoryChoice=2）
  source 长度前缀(u32 LE) + UTF-8 字节
```

**采纳了派工单的建议，但落点改了，理由如下**：

- 语义上完全采纳：取 CATALOG 的规范化摘要，32 字节 blake3，进 WorldMeta 末尾。任何一个校准常数、单位、来源分类或出处文字改了，摘要就变——这才是 docs/14:237 要的「参数包变更会让回放拒绝」。反过来只记手写修订号（"2026-11" 之类）就是改数不改号查不出来的假门禁。
- 落点改动：docs/dependency-rules.json 给 world-hydro 的 allowed_dependencies 只有 world-domain，而该文件在本批禁止修改，所以 blake3 不能进 world-hydro。因此拆成两半：
  - world-hydro::calibration::catalog_encoding() -> Vec<u8>：只做规范化编码，不含哈希，纯整数与字节拼接，与 crate 的「全整数、无平台依赖」口径一致；
  - 摘要由已经有 blake3 的 world-sim（world-sim/Cargo.toml:19）计算，world-hydro 仍然是纯 crate。

**什么变了摘要会变**（这是这条定义的全部意义，也是本批 §6 第 1 条的实测项）：任一常数取值、常数名、单位、来源分类、出处文字，或 CATALOG 的条目数与顺序。同样要说清**什么不会**让它变：只在代码里改了常数却忘了同步 CATALOG——这正是要的效果，因为 CATALOG 是「每个常数及其来源」的唯一权威表，表里没有的数不被认识。这条性质由 world-hydro 的测试钉住（改一个数就换一个摘要）。

**代价**：SchemaVersion 22 → 23，旧快照一律拒绝。与 R4 同类动作一致，可接受。**R6 还要再升一次**（供水网要往 WorldState 里加段），这里先记账。

### 5.2 caused_by 的选点（只补能真实回答「谁引起」的，其余显式报缺）

CausedBy 三个变体（envelope.rs:457）结构够用，不改。本批的选点：

| 事件 | 生产者 | 因果边 | 理由 |
|---|---|---|---|
| being.born | population_system | 保持 None | 出生没有上游「事实」，食物是状态不是事件；硬补一条就是编造 |
| being.died（饿死） | needs_system | Event(该地点最近一条 being.born) | 需求侧压力由上一批新生儿带来，且那条事件确实在日志里，可反查 |
| material.field.harvested | farming_system | Event(该地点最近一条 being.born) | 收成随本地人口走，「为什么这一茬要收」答得出来 |
| material.vehicle.arrived | logistics_system | Event(同车最近一条 material.vehicle.departed) | 闭合链：出发→到站，两头都在日志里 |
| trade.clearing | trade_system | 保持 None | 一次成交的因是价格与库存，都是状态不是事件 |
| trade.market_opened | market_system | 保持 None | 挂牌的因是承载与人口，同样是状态 |

其余 90 余类事件保持 None。worldctl explain 对 None 的环显式输出 "link": "missing"，并写明「该环无因果边（本批未补）」，绝不含糊成「已实现」。

**CausedBy::Command 仍然是断的**：全仓 CommandEnvelope（envelope.rs:479）从未被 world-sim 消费，也没有任何 command 输入日志落盘（dependency-rules.json 里登记了 input_segments 表，但没有生产者）。本批**不补 command 日志**：目前没有任何路径把 command 喂进 tick，补一张永远没人写的表只是又一个假门禁。因此 explain 遇到 CausedBy::Command 时输出 "link": "broken" 并写清「命令输入日志尚未落盘（无生产者），这一环追不到持久化记录」。

### 5.3 归档 v3

ArchivedEvent 追加 caused_by: Option<CausedBy>。编码沿用现有「显式 tag、不省略」的口径：先写 1 字节变体 tag（0 = None，1 = Event，2 = Command，3 = Proposal），有值再写长度前缀 + id 文本。FORMAT_VERSION 2 → 3，v2 文件一律 ArchiveError::UnsupportedFormat，不迁移。

### 5.4 worldctl explain

第七个子命令：

```text
worldctl explain --world-dir <dir> (--tick <n> | --event <event-id>) [--depth <n>]
```

输出一行紧凑 JSON：command / parameter_pack / target / chain。每一环带 link 字段：

- "evidence"：有该事件（叙事日志或归档），附带 kind/tick/actor/subject；
- "missing"：该环无因果边（本批未补），显式报缺；
- "broken"：CausedBy::Command，追不到持久化实体；
- "open"：未决项（例如取水上限 OPEN-34）。

**参数包不符即拒绝**：explain 先用当前构建重算 catalog_encoding() 的摘要，与 state.meta.calibration_digest 比较；不等就以 Exit::Contradiction（退出码 1）结束，并打印期望值与实际值两个摘要，不给近似结论。

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：calibration_digest 随常数变化（改一个数换摘要）；explain 打印一条完整链
- 边界/失败：schema 22 快照被拒绝（错误变体 VersionUnsupported）；归档 v2 被拒绝（UnsupportedFormat）；参数包不符时 explain 拒绝（退出码 1）
- 确定性/golden：kernel-vectors.txt 的 schema_version 行重钉 23
- 回放/存档：归档 v3 round-trip 通过；worldctl replay 仍绿
- 其他：just test-population 六组基线重钉（哈希变了只换哈希，tolerance 不动）

### 验收命令（从仓库根运行，逐条记退出码）

```text
cargo check --workspace
cargo test -p world-sim
cargo test -p world-store
cargo test -p app-api
cargo test -p worldctl
cargo test -p world-hydro
cargo run --quiet -p kernel-vectors -- --check
cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json
cargo fmt --all --check
cargo clippy --all-targets --all-features -- -D warnings
just test-population
```

## 7. 风险与恢复

- 主要风险：WorldMeta 追加字段让所有旧快照与六组人口基线失效；caused_by 若选点错误会让 state_hash 抖动超出 tolerance
- 失败检测：just test-population 的 tolerance 断言；kernel-vectors --check
- 回滚步骤：SchemaVersion 回到 22、归档回到 v2、删除 calibration_digest 字段；旧存档与旧代码一并保留
- 需要人工确认的门：OPEN-34 取水上限（R6）

## 8. 交接

- 完成后哪些路径供下一 job 使用：WorldMeta.calibration_digest、caused_by 的生产者、归档 v3 记录、worldctl explain
- 下一 job 入口：R6 会再升一次 SchemaVersion（23 → 24），并把 OPEN-34 的 cap 接进 explain 的 open 环
