# r62-command-log-atomic-segments 契约

## 1. 身份与状态

- job_id：`r62-command-log-atomic-segments`
- 状态：passed
- owner：dev-agent
- 开始日期：2026-11-30
- 依赖 job / 外部决策：R43/R59/R60/R61 已让 `inputs/commands.wcin` 成为真实入口；用户已授权继续关闭 OPEN-48，本批只做“日志分段 + 保存/日志原子性”
- 是否可与其他 job 并行：no；会改 `world-store::input_log`、`app-api` 的保存顺序与 `worldctl` 命令路径
- 并行时不会触碰的其他 owned paths：—

## 2. 目标

让命令日志在长跑中不再无限增大，并让“快照已保存、日志没写”与“日志已写、快照没保存”两个崩溃窗口不再造成静默的跨进程分叉：

1. `inputs/commands.wcin` 仍是活动段；超过上限时轮转为 `inputs/commands.NNNNNN.wcin`，`load()` 按段号顺序聚合成同一条输入历史。
2. 日志追加发生在推进/保存**之前**；如果日志写失败，世界不推进。
3. 打开世界时只注入 `issued_at_tick < 快照 tick` 的命令；日志尾部领先快照的记录视为未提交，不进入会话。
4. 记录格式仍是 `len(u32)+postcard(CommandEnvelope)`，版本仍为 1；本批不持久化裁决结果、不做权限分级。

### 对应 capability

- `CAP-122`：玩家命令与交互闭环；本批补命令输入日志的容量与提交边界，不新增命令种类、不改变裁决。

### 非目标

- 不做裁决结果持久化（R63）。
- 不做权限分级/多人认证（R63）。
- 不修复坏日志、不自动截断坏尾巴；`load()` 对截断/坏格式仍拒绝。
- 不改 schema、快照格式、RNG、tick 顺序、`CommandEnvelope` 编码或命令 payload。
- 不改 `Narrative`、`Fingerprint` 或世界哈希。

## 3. 范围与所有权

### Owned paths

```text
crates/world-store/src/input_log.rs
crates/world-store/src/lib.rs
crates/app-api/src/catalog.rs
crates/app-api/src/command.rs
crates/app-api/src/workspace.rs
tools/dev/worldctl/src/commands.rs
tools/dev/worldctl/tests/cli.rs
docs/05-domain-runtime-contracts.md
docs/06-feature-matrix.md
docs/09-open-decisions.md
docs/13-world-engine-core-rewrite.md
docs/14-execution-spec-v2.md
docs/16-remaining-work-queue.md
AGENTS.md
README.md
HANDOVER.md
jobs/r62-command-log-atomic-segments/
```

### Forbidden paths

```text
crates/world-domain/**
crates/world-sim/**（本批不改会话内核）
crates/world-store/src/{saves,snapshot,archive,layout}.rs
apps/studio/**
assets/content/**
docs/15-144-grid-audit.csv
docs/design/world-engine-20261124/**
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：no。
- 日志文件布局从“单文件”扩成“活动段 + 归档段”，但单条记录格式与版本不变；旧单文件世界无需迁移，直接继续读写。
- 新增 `CommandLog::load_committed(baseline_tick)` 只读过滤；不进入世界状态或 `Fingerprint`。

## 4. 输入与约束

- 必读文档：`AGENTS.md`、`docs/05` §6.1、`docs/09` OPEN-48、`docs/13` R61、`docs/16`。
- 当前数据/快照版本：`SchemaVersion=38`，`GeneratorVersion=4`。
- 不可违反的不变量：`world-sim` 是唯一世界状态写入方；日志只存输入；`load()` 的严格拒绝不放松；同一快照 + 同一已提交日志得到同一结果。
- 未决事项及采用的默认：OPEN-48 的“分段”与“保存/日志原子性”按本契约实现；裁决持久化与权限分级留给 R63。
- 安全能力：无新增权限；CLI/Studio 仍只读写本地世界目录。
- 禁止引入的依赖/技术：不新增 crate 依赖；不引入 IO 到 `world-domain`/`world-sim`。

## 5. 设计摘要

### 5.1 分段

- 活动段固定为 `<world>/inputs/commands.wcin`；归档段为 `<world>/inputs/commands.000001.wcin`、`commands.000002.wcin`……
- 段上限 `COMMAND_LOG_MAX_BYTES = 1_048_576`（1 MiB）。`append()` 在写入前估算“当前段长度 + 本批字节”；超过上限且当前段已有记录时，先把活动段改名为下一个段号，再创建新的活动段与头部。
- 单条记录大于上限时仍写入空活动段，不拆分记录；上限是轮转阈值，不是单条上限。
- `load()` 先按段号升序读归档段，再读活动段；每段都必须有完整头部。`inspect()` 做同样的聚合，`bytes` 为所有段之和，`records` 为所有段有效记录之和，错误定位到具体段。
- `exists()` 在活动段或任一段存在时为 true；`record_command_history` 的去重集合来自 `load()`，因此跨段仍按 `command_id` 去重。

### 5.2 保存/日志原子性

- `worldctl command` 与 Studio `advance_world` 的顺序改为：提交命令 → 追加日志 → 推进 tick → 保存快照。
- 日志追加失败：直接返回错误，不推进、不保存；世界停在原 tick。
- 推进/保存失败：日志里可能留下“领先快照”的命令；打开世界时用 `load_committed(snapshot.tick)` 过滤，`issued_at_tick >= snapshot.tick` 的记录不注入。
- 保存成功：快照 tick 已大于命令的 `issued_at_tick`，日志记录被保留并注入；`replay_to` 从该快照继续时仍能看到输入历史。
- 这不需要在快照里加字段：快照 tick 就是提交水位。日志可以领先，读取方只认水位之前的记录。

### 5.3 失败与降级

- 活动段/归档段缺失：`load()` 返回空历史（还没有命令），`inspect()` 为 `missing`。
- 任一段头部坏、记录解码失败：`load()` 仍拒绝；`inspect()` 报 `invalid` 并给出段名。
- 段尾截断：`load()` 仍拒绝；`inspect()` 报 `truncated` 并保留前面完整记录。
- 轮转时崩溃在“改名后、新活动段创建前”：`load()` 仍能读归档段；下一次 append 创建新活动段。
- 轮转时崩溃在“新活动段写入一半”：`load()` 报截断；这是已有坏日志语义，不静默修复。

## 6. 测试与验收

### 必须新增/更新的测试

- 分段：用小阈值 `append_with_limit` 写多批，断言段文件数、`load()` 顺序、`load_committed()` 过滤、`inspect()` 聚合。
- 聚合边界：只有归档段、没有活动段时仍能读；活动段为空/只有头部时返回前面的归档记录。
- 原子性：`load_committed(baseline)` 丢弃 `issued_at_tick >= baseline` 的记录，保留 `< baseline` 的记录。
- 真实 CLI：`worldctl command` 的日志在推进前已存在；保存后 `info.command_log.records` 正确；`replay` 仍 `first_divergence=null`。
- 故障注入：日志追加失败时世界不前进（用只读目录或测试夹具）；保存失败后重开不注入领先记录（用 `load_committed` 单测 + 真实 CLI 截断副本证明读取边界）。
- 全量：`cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1`。
- 六臂：`just test-population`，六条 `state_hash` 必须与 R61 逐位相同。

### 验收命令

```text
cargo test -p world-store input_log -- --test-threads=1
cargo test -p worldctl --test cli -- --test-threads=1
cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1
just test-population
cargo fmt --all --check
cargo clippy -p world-store -p app-api -p worldctl --all-targets -- -D warnings
node jobs/grid-audit-v2/verify-grid-audit.mjs
git diff --check
```

### 完成定义

- 长日志可以分段，读取顺序与单文件逐条相同。
- 日志写失败不推进世界；日志领先快照时重开不注入未提交记录。
- 单条记录格式、日志版本、schema、快照、世界哈希不变。
- `verification.md` 已写实测/推断/未验证/偏差；OPEN-48 只剩裁决持久化与权限分级（R63）。

## 7. 风险与恢复

- 主要风险：把“日志领先”误当成“日志损坏”；本批明确 `load_committed` 只过滤、`load()` 仍严格。
- 失败检测：`worldctl info.command_log` 的 `bytes/records` 跨段聚合；`replay` 分叉；六臂哈希。
- 回滚：`git revert` 本批 commit；旧单文件日志仍可读，分段文件可手工合并回活动段。
- 备份/数据恢复：分段不删除记录；轮转只改名。
- 需要人工确认的门：无；用户已授权关闭 OPEN-48 的这两项。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`CommandLog::load_committed` 作为 R63 持久化裁决结果的读入口；段文件命名与轮转逻辑供 R63 的决策日志复用。
