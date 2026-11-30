# r62-command-log-atomic-segments 验证

## 1. 实测

### 1.1 定向测试

```text
cargo test -p world-store input_log -- --test-threads=1
15 passed / 0 failed
```

新增 4 条：

- `segments_rotate_and_load_in_order`
- `load_reads_archived_segments_without_an_active_segment`
- `load_committed_drops_records_at_or_after_the_snapshot`
- `inspect_names_the_bad_segment_and_keeps_earlier_records`

```text
cargo test -p app-api --lib workspace::tests -- --test-threads=1
25 passed / 0 failed
```

新增 `a_command_log_write_failure_leaves_the_world_at_its_tick`：把
`<world>/inputs/commands.wcin` 变成目录，`advance_world` 报「世界没有推进」，
移走坏路径后从磁盘打开仍是 tick 0。

```text
cargo test -p worldctl --test cli -- --test-threads=1
16 passed / 0 failed
```

### 1.2 真实 CLI（`.tmp/r62-e2e`）

世界 `cd2a6558ef097276249197751a22a9d7`，3 人，seed 1：

| 步骤 | 读数 | 证据 |
|---|---|---|
| `new` | tick 0，`state_hash=6d332a70…`，generation 1 | `e2e/new.*` |
| `command r62-e2e-1` | tick 1，`state_hash=caaa5798…`，活动段 75 字节 | `e2e/command.*` |
| `info` | `tick=1`，`command_log.status=ok`、`records=1`、`bytes=75`、首末 tick 0 | `e2e/info.*` |
| `replay --to 1` | `first_divergence=null`、`ticks_compared=1` | `e2e/replay.*` |
| 活动段改名为 `commands.000001.wcin` | `info` 仍 `records=1`、`bytes=75`、`status=ok` | `e2e/info-segment.*` |
| `replay --to 1`（只有归档段） | `first_divergence=null` | `e2e/replay-segment.*` |
| `command r62-e2e-3` | tick 2，`state_hash=7ec96cb6…`；两段 75+75=150 字节 | `e2e/command-segment.*` |
| `info`（两段） | `records=2`、`unique_command_ids=2`、`bytes=150`、首末 tick 0/1 | `e2e/info-segment2.*` |
| `replay --to 2`（两段） | `first_divergence=null`、`saves_verified` 2 代 | `e2e/replay-segment2.*` |

故障注入：复制世界，把活动段 `commands.wcin` 设为只读，再发 `r62-e2e-2`。
命令先报 `accepted=true`，随后 append 失败：

```text
worldctl: could not append the command log: 命令日志 IO 失败：拒绝访问。 (os error 5)
exit=1
```

`info` 仍是 `tick=1`、`latest_save.generation=2`，世界没有推进；证据
`e2e/command-readonly.*`、`e2e/info-readonly.*`。

### 1.3 全量

```text
cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- \
  --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1
```

结果：**207 段 / 4,127 passed / 0 failed / 9 ignored / 1 filtered，exit 0**
（`test-all.txt`、`test-all.stderr.txt`、`test-all.exit.txt`）。

### 1.4 六臂

```text
just test-population
```

结果：**181.5 秒，exit 0**（`test-population.txt`、`test-population.stderr.txt`、
`test-population.exit.txt`）。六条 `state_hash` 与 R61 逐位相同：
`e5729176…` / `ec4eaf57…` / `014663d3…` / `eb9f7123…` / `a606e5c0…` / `9abc1b6d…`；
alive/births/deaths 与逐地点/粮食/运输计数未变。

### 1.5 clippy / fmt

```text
cargo fmt --all
cargo clippy -p world-store -p app-api -p worldctl --all-targets -- -D warnings
```

两者 exit 0（2026-11-30）。

## 2. 推断

- 日志写失败时世界不推进，是 `advance_of` 在调用 `advance_requested` 之前执行
  `record_command_history` 的直接结果；app-api 单测用真实文件系统路径证明。
- 日志领先快照的尾巴不会注入，是 `load_committed(session.tick())` 的直接结果；
  `load_committed` 单测证明边界（`issued_at_tick == baseline` 被丢弃），真实 CLI
  的两段 `replay` 证明正常已提交记录仍被读到。
- 段轮转顺序与单文件顺序一致，由 `segments_rotate_and_load_in_order` 与
  `load_reads_archived_segments_without_an_active_segment` 证明；真实 CLI 用
  `commands.000001.wcin` + 新活动段复现 tick 2 哈希。

## 3. 未验证

- 1 MiB 真实轮转没有在 CLI 里跑满 1 MiB；轮转只用小阈值的单测覆盖。
- 轮转过程中进程被强制杀死（改名后、新活动段创建前）没有真实断电/杀进程证据；
  读取侧由「只有归档段」单测覆盖。
- 多进程同时追加同一日志没有锁；本批没有并发写者测试，也没有引入文件锁。
- `fsync`/`sync_data` 只证明调用成功，不证明掉电后介质一定保留；没有断电测试。

## 4. 偏差

- `worldctl command` 在日志 append 失败时已经把 `accepted=true` 打到 stdout，
  然后 exit 1；这是既有「先裁决、后落地」的输出顺序，世界没有推进。验收看
  `info` 的 tick/generation，而不是看那一行 accepted。
- `inspect().bytes` 从「活动段字节」变成「所有段合计」；R61 的单文件世界读数不变。
- `worldctl replay` 仍用 `load()` 读全部段，而不是 `load_committed()`；回放从更早
  基线开始，需要基线 tick 上尚未落地的那条命令。打开会话才用提交水位过滤。

## 5. 剩余风险

- 日志追加与快照保存仍不是同一个文件系统事务；本批用「先日志、后保存 + 快照 tick
  过滤」消掉静默分叉，但没有原子 rename/事务日志。极端情况下（日志 append 成功、
  保存成功、但日志段元数据未落盘）仍可能少记录，`replay` 会报分叉而不是静默通过。
- 日志损坏仍拒绝打开；本批没有修复/截断工具。
- 跨进程原裁决结果与权限分级不在本批；由 R63 另行实现。R62 只保证日志水位与保存顺序。
