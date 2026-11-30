# r61-command-log-diagnostics 验证

## 1. 结论

`passed`。R61 给命令日志补了**只读诊断**：`world-store::input_log` 新增
`CommandLogStatus`/`CommandLogReport` 与 `CommandLog::inspect()`，`worldctl info` 输出
`command_log` 对象，报告 `missing`/`ok`/`truncated`/`invalid`、字节数、有效记录数、
唯一/重复 `command_id`、首末 `issued_at_tick`、未解析字节和可读错误。`CommandLog::load()`
的严格拒绝完全没改：`worldctl command` 与 Studio 打开损坏日志仍然失败；诊断不修复、不截断、
不分段，也不把坏日志变成“可以安全打开”。

没有改 schema、快照格式、日志格式、命令 payload、RNG、tick 顺序或 `Fingerprint`。
OPEN-48 的日志分段、保存/日志原子性、跨进程不持久化原裁决结果与权限分级仍未做。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/world-store/src/input_log.rs` | 新增 `CommandLogStatus`、`CommandLogReport`、`CommandLog::inspect()` 与 6 条测试；`load()` 未改 | 只读扫描日志，保留严格加载语义 |
| `crates/world-store/src/lib.rs` | 导出 `CommandLogReport`、`CommandLogStatus` | `worldctl` 使用 |
| `tools/dev/worldctl/src/commands.rs` | `info()` 增加 `command_log` 对象 | 让 `worldctl info` 直接报日志现状 |
| `tools/dev/worldctl/tests/cli.rs` | 新增 2 条真实进程测试 | 覆盖缺失/正常/截断/坏魔数且世界不变 |
| `docs/05-domain-runtime-contracts.md` | §6.1 补 `command_log` 四种状态与边界 | 运行时契约 |
| `docs/06-feature-matrix.md` | CAP-122 补 R61 | 能力矩阵 |
| `docs/13-world-engine-core-rewrite.md` | 新增 R61 小节与“不许声称”条目 | 批次记录 |
| `docs/14-execution-spec-v2.md` | 顶部基线改到 R61 / 4,122 | 执行规范 |
| `docs/16-remaining-work-queue.md` | R61 条目、HEAD、4,122、166.7 秒 | 队列与基线 |
| `AGENTS.md`、`README.md`、`HANDOVER.md` | 同步 R61 与 4,122 | 入口文档 |
| `jobs/r61-command-log-diagnostics/contract.md` | 状态 passed、完成日期、测试名对齐 | 收口 |

## 3. 已实测

### 3.1 world-store 定向

命令：

```text
cargo test -p world-store input_log -- --test-threads=1
```

结果：`11 passed; 0 failed; 0 ignored`（`world-store-tests.txt`）。原有 5 条保留，本批新增 6 条：

| 测试 | 覆盖 |
|---|---|
| `inspect_reports_missing_log` | 文件不存在 → `status=missing`、`exists=false`、`records=0`、首末 tick `null` |
| `inspect_reports_valid_log_and_duplicates` | 3 条记录、2 个唯一 id、1 条重复、首末 tick 均为 3；`duplicate_command_ids` 只列 1 个不同重复 id |
| `inspect_reports_truncated_length_field_and_keeps_valid_prefix` | 完整头部 + 1 条记录 + 1 字节尾巴 → `records=1`、`unique=1`、`unparsed_bytes=1`、`status=truncated`；`load()` 仍报“记录长度字段被截断” |
| `inspect_reports_truncated_record_body` | 长度字段完整、记录体不足 → `records=0`、`unparsed_bytes=7`、`status=truncated` |
| `inspect_reports_short_header_and_bad_magic_as_invalid` | 不足 10 字节头部、坏魔数 → `status=invalid`、`header_ok=false` |
| `inspect_reports_unknown_version_and_bad_record_as_invalid` | 未知版本、记录体 postcard 解码失败 → `status=invalid` |

实现中修过一个真实小 bug：`unique_command_ids` 最初只在循环结束后赋值，截断提前返回时
`records=1` 但 `unique=0`；已改为每次插入 `seen` 后立即更新，截断测试断言 `unique=1`。
这是本批唯一的实现返工。

### 3.2 worldctl CLI

命令：

```text
cargo test -p worldctl --test cli -- --test-threads=1
```

结果：`16 passed; 0 failed; 0 ignored`（`worldctl-cli-tests.txt`；原 14 条 + 新 2 条）。

新增两条：

- `info_reports_missing_and_valid_command_log`：新世界 `status=missing`、`records=0`；
  手工写两条信封后 `status=ok`、`records=2`、`unique_command_ids=2`、首末 tick 0 与 2；
  两次 `info` 的 `state_hash`/`tick` 不变。
- `info_reports_truncated_and_invalid_logs_without_failing`：截断尾巴 →
  `status=truncated`、`records=1`、`unparsed_bytes=2`、错误含“记录长度字段被截断”；
  坏魔数 → `status=invalid`、`header_ok=false`、错误含“魔数不匹配”；两次 `info` 都
  exit 0，世界 tick/hash 不变。

### 3.3 真实 CLI 端到端

目录 `.tmp/r61-e2e`，世界 `cd2a6558ef097276249197751a22a9d7`（seed 1、`realistic_earth`、28 人）：

| 步骤 | 命令/入口 | 结果 |
|---|---|---|
| 初始 | `worldctl new --world-dir .tmp/r61-e2e/world --seed 1` | tick 0 `a5a1d13b9925872c22ce4086b321ba45e2816ff9d2a6900f558a2491e2c7feaa` |
| 取生灵 | `worldctl query --view being_list --limit 1` | being `AEAAAAAAAAAAAAAAAAAAAAAAAB`，地点 `AJAAAAAAAAAAAAAAAAAAAAAAAB`（`tropical_rainforest site 1`） |
| 命令 | `worldctl command --world-dir .tmp/r61-e2e/world --kind order_being --being AE…AB --intent forage --command-id r61-e2e-1 --ticks 1` | `ACCEPTED`，tick 0→1，`80a83e23d8183ecb8384b24db42bfeb5a1e92ba144cade449731563d1185b169`，日志 **75 字节** |
| 正常 info | `worldctl info --world-dir .tmp/r61-e2e/world` | `status=ok`、`bytes=75`、`records=1`、`unique_command_ids=1`、`duplicates=0`、首末 tick `"0"`、`header_ok=true`、`version=1`、`unparsed_bytes=0`、`error=null`；世界 tick 1、hash 同上 |
| 回放 | `worldctl replay --world-dir .tmp/r61-e2e/world --to 1` | exit 0，`first_divergence=null`、`ticks_compared=1`，final hash 同上 |
| 截断副本 | 复制为 `world-truncated`，向日志追加 1 字节 `0x10`（76 字节），`info` | exit 0，`status=truncated`、`bytes=76`、`records=1`、`unique=1`、`unparsed_bytes=1`、`error=记录长度字段被截断`；世界 tick 1 / hash 不变 |
| 截断副本命令 | `worldctl command` 同一副本 | **exit 1**，stderr `worldctl: could not read the command log: 命令日志格式错误：记录长度字段被截断` |
| 坏魔数副本 | 复制为 `world-invalid`，把日志写成 10 字节 `NOTMAGI\0\x01\x00`，`info` | exit 0，`status=invalid`、`header_ok=false`、`records=0`、`unparsed_bytes=10`、`error=魔数不匹配`；世界 tick 1 / hash 不变 |
| 坏魔数副本命令 | `worldctl command` 同一副本 | **exit 1**，stderr `worldctl: could not read the command log: 命令日志格式错误：魔数不匹配` |

关键 JSON（正常日志，截取 `command_log`）：

```json
{"bytes":75,"records":1,"unique_command_ids":1,"duplicate_command_id_count":0,
 "duplicate_command_ids":[],"first_issued_at_tick":"0","last_issued_at_tick":"0",
 "header_ok":true,"version":1,"unparsed_bytes":0,"status":"ok","error":null}
```

证据文件：`e2e/new.*`、`e2e/being.*`、`e2e/command.*`、`e2e/info-ok.*`、`e2e/replay.*`、
`e2e/info-world-truncated.*`、`e2e/command-world-truncated.*`、
`e2e/info-world-invalid.*`、`e2e/command-world-invalid.*`。

### 3.4 全量

命令：

```text
cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1
```

结果：**207 段 / 4,122 passed / 0 failed / 9 ignored / 1 filtered，exit 0**
（`test-all.txt`、`test-all-exit.txt`）。R60 为 4,114；本批新增 `world-store` 6 条与
`worldctl` 2 条，共 8 条。

### 3.5 六臂

命令：`just test-population`。结果 **166.7 秒 exit 0**（`test-population.txt`、
`test-population-exit.txt`）。六条 `state_hash` 与 R60 逐位相同：

```text
trade_off   e5729176…  alive=746 births=0 deaths=254
trade_on    ec4eaf57…  alive=988 births=0 deaths=12
movement_on 014663d3…  alive=988 births=0 deaths=12
world_live  eb9f7123…  alive=988 births=0 deaths=12
forage_only a606e5c0…  alive=988 births=0 deaths=12
nature_live 9abc1b6d…  alive=988 births=0 deaths=12
```

alive/births/deaths、逐地点死亡、`grain_by_location`、transport 与 band 宽度均未改。

### 3.6 其他门禁

- `cargo fmt --all --check`：exit 0（`fmt.txt` 为空，`fmt-write.txt` 为空）。
- `cargo clippy -p world-store -p worldctl --all-targets -- -D warnings`：exit 0（`clippy.txt`）。
- `node jobs/grid-audit-v2/verify-grid-audit.mjs`：**16 PASS / 0 FAIL**（`grid-audit.txt`、
  `grid-audit-exit.txt`），分布仍 D1 63 / D2 36 / D3 1 / N/A 44。
- `git diff --check`：exit 0（`diff-check.txt` 为空，`diff-check-exit.txt`）。
- release `worldctl` 构建成功（`worldctl-build.txt`）。

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| `CAP-122` 命令输入可观测性 | `info.command_log` 报四种状态与计数；坏日志不阻止 `info`，但 `command` 仍拒绝 | 3.1、3.2、3.3 |
| `CommandLog::load` 严格拒绝不变 | 截断/坏魔数仍返回 `InputLogError`；CLI 仍 exit 1 | 3.1、3.3 |
| 世界状态不受诊断影响 | 正常/截断/坏魔数三种 `info` 的 tick 1、hash `80a83e23…` 全部不变 | 3.2、3.3 |
| 回放 | 正常日志 `replay --to 1` `first_divergence=null` | 3.3 |
| 日志格式未变 | header 10 字节 + `len(u32)+postcard`，正常日志 75 字节；未写新格式 | 3.3 |
| 确定性基线 | 六臂六条 hash 与 R60 逐位相同 | 3.5 |

## 5. 确定性和恢复

- Golden/hash：真实世界 tick 0 `a5a1d13b…`、tick 1 `80a83e23…`；截断/坏魔数副本仍是
  tick 1 / `80a83e23…`。六臂六条 hash 与 R60 逐位相同。
- 回放：正常日志 `replay --to 1` exit 0、`first_divergence=null`、`ticks_compared=1`。
- 存档 round-trip：未改快照格式；`info` 只读，不保存、不推进、不写日志。
- 故障注入：手工追加 1 字节造成长度字段截断；手工写 10 字节坏魔数；两者都只由副本承担，
  原始世界未被修改。`load()` 对两者的拒绝由单测与 `worldctl command` exit 1 双重证明。
- 未覆盖的边界：真实磁盘 IO 失败（权限拒绝、只读文件、短读）没有做系统级注入；
  `inspect()` 把 IO 错误归 `invalid` 的分支只有代码路径，没有真实文件系统证据。

## 6. 偏差

- 与 contract 的范围偏差：无。所有改动都在 owned paths 内，没有碰 `world-sim`、`app-api`、
  Studio、schema、快照、日志格式或 `docs/15`。
- 实现返工：`unique_command_ids` 的提前返回漏算已在 3.1 说明；最终测试覆盖 `unique=1`。
- contract 里的旧测试名 `inspect_reports_truncated_tail`、`info_reports_corrupt_log_without_failing`
  与实际落地的拆分测试名不一致，已把 contract 的行为表改为实际名称，避免后续按旧名找不到测试。
- `just test-population` 166.7 秒，R60 为 196.7 秒；六条哈希逐位不变，耗时差异按机器负载记录，
  不声明加速。

## 7. 未验证与风险

- 未测大日志：只用 75 字节正常日志、76 字节截断副本与 10 字节坏头；`inspect()` 是线性扫描，
  1000 人/多年命令日志的耗时与内存没有测量，也没有设上限。
- 未测超过 16 个不同重复 id 的列表截断；代码是“计数不封顶、列表前 16 个不同值”，
  该上限没有专门断言。
- 未测权限拒绝/只读文件/网络盘短读；IO 失败归 `invalid` 是代码路径推断。
- `info` 现在会扫描整个日志；日志很大时 `info` 的延迟会增加，这是观测成本，不是世界推进成本。
- `inspect()` 不是修复工具，也不是安全门：`truncated`/`invalid` 仍必须被 `command` 与
  Studio 拒绝；调用方不能因为 `info` exit 0 就认为日志可用。
- OPEN-48 的日志分段、保存/日志原子性、跨进程持久化原裁决结果、权限分级/多人仍未做；
  本批没有改变单文件线性增长与保存/日志非同事务。

## 8. 安全与性能

- 权限/工具/路径：只读本地 `<world>/inputs/commands.wcin`；没有新增网络、模型、工具或写路径。
- 敏感数据：日志含玩家命令信封（命令 id、kind、payload、tick），不含密钥；`info` 只输出统计与
  前 16 个重复 id，不输出 payload。
- 性能是否达到 contract 目标：contract 只要求小样本线性扫描，没有设大日志 SLA；本批满足。
- 若未达到：不适用；大日志成本已登记为剩余风险，不阻塞后续。

## 9. 关闭

- 是否允许后续 job 依赖本结果：yes。`CommandLogReport` 可作为日志分段/原子追加决策的观测基础；
  `worldctl info.command_log` 可作为长跑日志增长与坏尾出现率的取证入口。
- 标记 passed 的依据：四种状态都有单测/CLI 证据；真实 CLI 正常、截断、坏魔数三档都验证了
  `info` 不失败、世界不变、`command` 仍拒绝；全量 4,122 passed；六臂不变。
- 回滚点：回退本批 commit；日志格式与快照未变，旧世界可直接继续使用。
- 需要重新评估的 ADR/未决事项：OPEN-48 剩余项仍需用户决策；本批只把现状变可见，没有替
  “是否分段/是否原子追加/是否持久化原裁决”做默认。

## 10. 证据文件

```text
jobs/r61-command-log-diagnostics/contract.md
jobs/r61-command-log-diagnostics/verification.md
jobs/r61-command-log-diagnostics/world-store-tests.txt
jobs/r61-command-log-diagnostics/worldctl-cli-tests.txt
jobs/r61-command-log-diagnostics/test-all.txt
jobs/r61-command-log-diagnostics/test-all-exit.txt
jobs/r61-command-log-diagnostics/test-population.txt
jobs/r61-command-log-diagnostics/test-population-exit.txt
jobs/r61-command-log-diagnostics/clippy.txt
jobs/r61-command-log-diagnostics/fmt.txt
jobs/r61-command-log-diagnostics/fmt-write.txt
jobs/r61-command-log-diagnostics/grid-audit.txt
jobs/r61-command-log-diagnostics/grid-audit-exit.txt
jobs/r61-command-log-diagnostics/diff-check.txt
jobs/r61-command-log-diagnostics/diff-check-exit.txt
jobs/r61-command-log-diagnostics/worldctl-build.txt
jobs/r61-command-log-diagnostics/e2e/new.stdout.txt
jobs/r61-command-log-diagnostics/e2e/new.stderr.txt
jobs/r61-command-log-diagnostics/e2e/new.exit.txt
jobs/r61-command-log-diagnostics/e2e/being.stdout.txt
jobs/r61-command-log-diagnostics/e2e/being.stderr.txt
jobs/r61-command-log-diagnostics/e2e/being.exit.txt
jobs/r61-command-log-diagnostics/e2e/command.stdout.txt
jobs/r61-command-log-diagnostics/e2e/command.stderr.txt
jobs/r61-command-log-diagnostics/e2e/command.exit.txt
jobs/r61-command-log-diagnostics/e2e/info-ok.stdout.txt
jobs/r61-command-log-diagnostics/e2e/info-ok.stderr.txt
jobs/r61-command-log-diagnostics/e2e/info-ok.exit.txt
jobs/r61-command-log-diagnostics/e2e/replay.stdout.txt
jobs/r61-command-log-diagnostics/e2e/replay.stderr.txt
jobs/r61-command-log-diagnostics/e2e/replay.exit.txt
jobs/r61-command-log-diagnostics/e2e/info-world-truncated.stdout.txt
jobs/r61-command-log-diagnostics/e2e/info-world-truncated.stderr.txt
jobs/r61-command-log-diagnostics/e2e/info-world-truncated.exit.txt
jobs/r61-command-log-diagnostics/e2e/command-world-truncated.stdout.txt
jobs/r61-command-log-diagnostics/e2e/command-world-truncated.stderr.txt
jobs/r61-command-log-diagnostics/e2e/command-world-truncated.exit.txt
jobs/r61-command-log-diagnostics/e2e/info-world-invalid.stdout.txt
jobs/r61-command-log-diagnostics/e2e/info-world-invalid.stderr.txt
jobs/r61-command-log-diagnostics/e2e/info-world-invalid.exit.txt
jobs/r61-command-log-diagnostics/e2e/command-world-invalid.stdout.txt
jobs/r61-command-log-diagnostics/e2e/command-world-invalid.stderr.txt
jobs/r61-command-log-diagnostics/e2e/command-world-invalid.exit.txt
```

`.tmp/r61-e2e/world`、`world-truncated`、`world-invalid` 是 gitignore 的本地世界；
上面的 `e2e/` 是同一批输出的归档副本，随提交。
