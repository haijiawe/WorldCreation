# R61 命令日志诊断契约

## 1. 身份与状态

- job_id：`r61-command-log-diagnostics`
- 状态：passed
- owner：dev-agent
- 开始日期：2026-11-30
- 完成日期：2026-11-30
- 依赖 job / 外部决策：R43/R59/R60 已让 `inputs/commands.wcin` 成为真实入口；OPEN-48 的日志分段、保存/日志原子性、原裁决持久化与权限分级仍待决策，本批不碰
- 是否可与其他 job 并行：no；原因：会改 `world-store::input_log` 的公开 API 与 `worldctl info` 输出，需独占
- 并行时不会触碰的其他 owned paths：—

## 2. 目标

让命令日志在**不打开可写会话**的前提下可诊断：`worldctl info` 输出 `command_log` 只读对象，报告文件是否存在、字节数、有效记录数、唯一/重复命令 id、首末 tick、尾部是否截断或整体格式是否损坏；`CommandLog::load` 的严格拒绝语义保持不变。

### 对应 capability

- `CAP-122`：玩家命令与交互闭环；本批只补命令输入日志的可观测性，不新增命令种类、不改变裁决。

### 非目标

- 不做日志分段、轮转、压缩或修复；不自动截断坏尾巴。
- 不改变 `load()` 对截断/坏格式的拒绝；`worldctl command` / Studio 打开世界仍拒绝损坏日志。
- 不改变保存与日志的先后顺序，不引入保存/日志事务。
- 不持久化原裁决结果，不改变跨进程重复 id 返回 `DUPLICATE_COMMAND` 的语义。
- 不做权限分级、多人、取消/撤销。
- 不加 Studio 面板；只走 `worldctl info`。
- 不改 schema、快照格式、RNG、tick 顺序、`CommandEnvelope` 编码。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/world-store/src/input_log.rs
crates/world-store/src/lib.rs
tools/dev/worldctl/src/commands.rs
tools/dev/worldctl/tests/cli.rs
docs/05-domain-runtime-contracts.md
docs/06-feature-matrix.md
docs/13-world-engine-core-rewrite.md
docs/14-execution-spec-v2.md
docs/16-remaining-work-queue.md
AGENTS.md
README.md
HANDOVER.md
jobs/r61-command-log-diagnostics/
```

### Forbidden paths（即使相关也不改）

```text
crates/world-domain/**
crates/world-sim/**
crates/app-api/**
crates/world-store/src/{saves,snapshot,archive,layout}.rs
apps/studio/**
assets/content/**
docs/15-144-grid-audit.csv
docs/design/world-engine-20261124/**
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：no。
- 新增的 `CommandLogReport` 是 `world-store` 的只读诊断类型；`worldctl info` 输出新增 `command_log` 对象。两者都不进入世界快照，不参与 `Fingerprint`。
- 日志文件格式仍为 `magic("WCINPUT\0") | version(u16) | len(u32)+postcard`，一个字节不改。

## 4. 输入与约束

- 必读文档：`AGENTS.md`、`docs/05` §6.1、`docs/06` CAP-122、`docs/09` OPEN-48、`docs/13` R60、`docs/16`。
- 相关 ADR：ADR-0004；无新 ADR。
- 当前数据/快照版本：`SchemaVersion=38`，`GeneratorVersion=4`。
- 不可违反的不变量：`world-sim` 是唯一世界状态写入方；诊断只读；`load()` 的严格拒绝不得放松；同一快照 + 同一命令日志必须得到同一结果。
- 未决事项及采用的默认：OPEN-48 剩余项均不采用新默认；本批只把现状变可见。
- 安全能力：无新增权限；CLI 只读本地世界目录。
- 禁止引入的依赖/技术：不新增 crate 依赖；不引入 IO 到 `world-domain`/`world-sim`。

## 5. 设计摘要

- 模块与依赖边：`world-store::input_log::CommandLog::inspect()` 读文件并返回 `CommandLogReport`；`worldctl::commands::info` 调它并序列化为 JSON。`worldctl` 已依赖 `world-store`。
- 状态写者：无。`inspect()` 不写文件、不打开会话、不改索引。
- 新命令/事件/proposal：无。
- 失败与降级：文件不存在 → `status=missing`；头部/版本/记录解码失败 → `status=invalid`；记录长度或记录体在 EOF 处不完整 → `status=truncated`；其余 → `status=ok`。读文件 IO 失败也归 `invalid`，在 `error` 里保留文本，不让 `worldctl info` 因诊断失败而整体失败。
- 性能规模与最坏输入：线性扫描整个日志；记录数与字节数直接取自文件。重复 id 只保留前 16 个不同 id + 总数，避免坏日志把 `info` 输出撑爆。
- 回滚方案：回退本批 commit；日志格式与快照不受影响，旧世界可直接继续使用。

### 行为提取表（领域 job 必填）

| 来源证据（旧代码路径/测试） | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| `crates/world-store/src/input_log.rs::load` | 缺失文件返回空列表；坏魔数/短头/截断/解码失败返回 `InputLogError` | `load` 完全不变 | 既有 5 条测试继续跑 |
| R43/R59/R60 的 `commands.wcin` | 正常日志按追加顺序含命令信封 | `inspect` 报告 `records`、`unique_command_ids`、`duplicate_command_id_count`、首末 tick | `inspect_reports_valid_log_and_duplicates` |
| R60 的截断日志证据 | `load` 报“记录长度字段被截断” | `inspect` 报 `status=truncated`、`records=完整前缀数`、`unparsed_bytes>0`，但不修改文件 | `inspect_reports_truncated_length_field_and_keeps_valid_prefix`、`inspect_reports_truncated_record_body` |
| `worldctl info` 现有输出 | 只报世界状态，不报输入日志 | 新增 `command_log` 对象；坏日志仍是 exit 0，世界 hash/tick 不变 | `info_reports_missing_and_valid_command_log`、`info_reports_truncated_and_invalid_logs_without_failing` |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：`CommandLog::inspect` 对缺失、正常、含重复 id 的日志给出正确计数与首末 tick。
- 边界/失败：短头、坏魔数、坏版本、截断长度字段、截断记录体、postcard 解码失败分别落到 `invalid`/`truncated`，且 `load()` 仍拒绝。
- 确定性/golden：`worldctl info` 在正常/坏日志上 `state_hash`、`tick` 不变；`command_log` 字段稳定。
- 回放/存档：不改日志与快照；R60 的 CLI 重放样例仍通过（定向复跑）。
- 权限/安全：只读；不新增文件写路径。
- UI/E2E：无 UI；`worldctl info` 真实进程。
- 性能（如有）：日志线性扫描；只用小样本，不声明大日志性能。

### 验收命令（从仓库根运行）

```text
cargo test -p world-store input_log -- --test-threads=1
cargo test -p worldctl --test cli -- --test-threads=1
cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1
just test-population
cargo fmt --all --check
cargo clippy -p world-store -p worldctl --all-targets -- -D warnings
node jobs/grid-audit-v2/verify-grid-audit.mjs
git diff --check
```

### 完成定义

- `worldctl info` 在缺失/正常/截断/损坏四种日志上都能给出可解释的 `command_log`，且后两种不阻止 `info`。
- `CommandLog::load` 的严格行为与日志格式未变。
- 无越界依赖，生成物无 diff。
- `verification.md` 已写实测/推断/未验证/偏差。
- 未完成项明确保留为 OPEN-48 的剩余项，不隐藏在注释/TODO。

## 7. 风险与恢复

- 主要风险：把诊断状态误当成“可安全打开”；本批在文档与 JSON 字段名上明确 `invalid`/`truncated` 仍会被 `worldctl command` 拒绝。
- 失败检测：`worldctl info` 在坏日志上 exit 0 但 `status != ok`；`worldctl command` 仍 exit 1。
- 回滚步骤：`git revert` 本批 commit。
- 备份/数据恢复：诊断不写文件，无需备份。
- 需要人工确认的门：无；不触碰 OPEN-48 的不可逆边界。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`CommandLogReport` 可作为后续“日志分段/修复/原子追加”决策的观测基础；`worldctl info.command_log` 可作为长跑日志增长与坏尾出现率的取证入口。
