# R43 验证：命令输入日志与跨进程重放（OPEN-48）

## 1. 结论

含玩家命令的世界现在可以**跨进程重放**：命令信封写进 `inputs/commands.wcin`，
新进程读回并注入后，`worldctl replay` 从基线重放到目标 tick，逐代哈希与逐 tick
轨迹全部匹配；把日志移走后同一份快照立刻在 tick 3 分叉。OPEN-48 从“命令世界
不可跨进程重放”收窄为“Studio 路径与日志分段未做”。

## 2. 已实测

### 2.1 命令日志

| 检查 | 结果 |
|---|---|
| `cargo test -p world-store --lib input_log` | 5 passed（缺失文件读空、往返保序、空追加不建文件、坏魔数、截断记录） |
| 端到端日志大小 | `inputs/commands.wcin` 92 字节（1 条 `set_market_tax`） |

### 2.2 跨进程重放（真实入口）

世界：`.tmp/r43`，`new --seed 1 --archetype realistic_earth --beings 28`（不带 `--name`，
否则 `world_id` 变、哈希全变），初始 `state_hash=1b952df4…`（与 R40 基线一致）。

| tick | 动作 | state_hash |
|---|---|---|
| 0 | new | `1b952df4…` |
| 1 | `tick --ticks 1` | `cc4c8f5f…` |
| 3 | `command --kind set_market_tax --location AJAA…B --tax-bp 800 --ticks 2` | `258b0f12…` |
| 12 | `tick --ticks 9` | `5274ed12…` |

`replay --to 12`（exit 0）：

```json
{"baseline_generation":"3","baseline_tick":"3","final_hash":"5274ed12…",
 "first_divergence":null,"oldest_baseline_tick":"1",
 "saves_verified":[{"generation":"3","state_hash":"258b0f12…","tick":"3"},
                   {"generation":"4","state_hash":"5274ed12…","tick":"12"}],
 "ticks_compared":9}
```

即从 tick 1 的存档重放到 tick 3 时，命令在 tick 1 的输入阶段被重新裁决，
复现了 `258b0f12…`；随后从 tick 3 到 12 的 9 个 tick 逐 tick 匹配轨迹。

### 2.3 反证（测试能区分对错）

把 `inputs/commands.wcin` 临时改名后同一条 `replay --to 12`（exit 1）：

```json
{"actual_state_hash":"952155f2…","baseline_generation":"2","baseline_tick":"1",
 "expected_state_hash":"258b0f12…","kind":"replay_divergence","tick":"3"}
```

恢复日志后再次 exit 0。分叉点正是命令落地后的第一个存档，符合预期。

### 2.4 单元与集成测试

| 检查 | 结果 |
|---|---|
| `cargo test -p world-sim --test command_replay` | 2 passed（注入历史复现记录哈希；不注入时重跑得到不同状态） |
| `cargo test -p world-sim --test session_persistence` | 16 passed（同进程存档/回放回归） |
| `cargo test -p world-sim --lib` | 943 passed |
| `cargo fmt --all` | exit 0 |
| `cargo clippy -p world-sim -p world-store -p worldctl --all-targets -- -D warnings` | exit 0 |
| 全量 workspace | 见 §2.5 |

反证用例一开始用 `order_being` 写 `Move → Idle`：夹具的认知系统会在后续 tick
自然把该 being 改成 `Idle`，于是“没有命令”的重跑也得到同一状态，测试恒真。
改成 `treasury_grant`（国库扣款 + 钱包进账 + 审计事件，系统不会自发复现）后
反证才成立——`without_the_history_the_same_save_diverges` 现在断言两次重跑的
`Fingerprint` 不同。

### 2.5 全量测试

`cargo test --workspace --all-targets --no-fail-fast --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2`
（`$env:TMP` 指向 `%LOCALAPPDATA%\wc-test-temp`）：

```text
207 段 / 4,011 passed / 0 failed / 9 ignored / 1 filtered   exit 0
```

比 R40 的 206 段 / 4,004 多 1 段、7 passed：`command_replay` 2 条 + `input_log` 5 条。

## 3. 设计说明

### 3.1 为什么持久化输入而不是输出

`ChangeSet` 只有 `Clone/Debug/Default/PartialEq/Eq`，没有 `Serialize`，也从不落盘；
把它变成可序列化会把「变更集」这一内部类型抬成外部协议，且变更集里的事件 id、
时间戳都依赖落地时的状态，回放时无法原样复现。`CommandEnvelope` 本身有
`Serialize` + 自定义 `Deserialize`（带 schema 校验），而裁决 `evaluate` 是纯函数：
同一份输入在同一份状态上必然得到同一份变更。因此日志存信封。

### 3.2 两条注入路径必须同时改

只改 `replay_to` 不够：`worldctl replay` 先在 `advance_to` 阶段从最旧存档逐代推进、
校验每个存档的 `payload_hash`，这条路径走的是 `advance` 而不是 `replay_to`。
所以 `advance` 在 `history_injected` 时也从历史重新裁决；两条路径用同一套过滤
（`issued_at_tick == 当前 tick` / `issued_at_tick + 1 == entry.tick`）。

### 3.3 只取一边，不重复应用

`submit_command` 同时把变更集放进 `queued_commands`、把信封放进 `command_history`。
注入历史后两者等价，`advance` 与 `replay_to` 在 `history_injected` 时只走历史，
跳过 `queued_commands` 与 `landed_commands`，否则同一条命令会被应用两次。

### 3.4 基线过滤

`issued_at_tick < baseline_tick` 的命令已经反映在基线快照里，再注入会重复应用。
`replay_to` 用 `self.baseline.meta.tick` 过滤，`advance` 用 `working.meta.tick`
精确匹配当前 tick，两条路径都不会跨基线注入。

## 4. 推断

- 命令日志 92 字节对应 1 条 `set_market_tax`（8 字节头 + 4 字节长度 + postcard 载荷）；
  更大载荷的线性增长没有实测。
- 跨进程重放的成本与同进程相同（每条命令在每个 tick 只裁决一次），没有单独 profile。

## 5. 未验证

- Studio / Tauri 的 `submit_player_command` 路径没有写日志：从 Studio 下命令的世界，
  仍无法跨进程重放。这是 OPEN-48 的剩余部分。
- 命令日志没有分段（`inputs/<first>-<last>.wcin`），单文件线性增长；长期运行会变大。
- 命令日志与快照的原子性只做到“先保存、后写日志”：保存成功而日志写入失败时
  返回 contradiction，但不会自动回滚快照。
- 多条命令同 tick 的排序只用 `command_id` 验证过一例；`advance` 与 `replay_to`
  的排序键一致性由代码结构保证，没有专门的乱序测试。

## 6. 运行记录

```text
cargo test -p world-store --lib input_log           5 passed
cargo test -p world-sim --test command_replay       2 passed
cargo test -p world-sim --test session_persistence  16 passed
cargo test -p world-sim --lib                       943 passed
cargo fmt --all                                     exit 0
cargo clippy … -D warnings                          exit 0
全量 workspace                                      207 段 / 4,011 passed / 0 failed / 9 ignored / exit 0
```

## 7. 偏差

- 契约在开工后补写（代码先于 `contract.md`），本批没有修改 schema 或不可逆边界，
  按 `docs/09` 的默认处理，不构成范围扩张。
- `command_replay_hint` 的措辞从“命令只在内存”改成“命令日志缺失”：日志存在时
  不再提示分叉不可避免，缺失时才提示。
