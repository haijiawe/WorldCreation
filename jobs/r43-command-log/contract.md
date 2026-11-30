# R43 契约：命令输入日志与跨进程重放（OPEN-48）

- 状态：进行中（开工时补写本契约，见 `verification.md` §7 的偏差记录）
- 设计格：`S4/E6`（治理与命令）、`S7/E2`（运行时与存档）
- 目标 D 级：`D2`（有代码、格式、失败路径与测试；不含真实数据校准）
- 关联：`docs/09` OPEN-48、`docs/05` §6.2（命令信封）、`docs/10`（存档与传输）

## 1. 问题

R31 把玩家命令接进闭环，但命令队列只在会话内存里：`landed_commands` 存的是
`ChangeSet`，它不实现 `Serialize`、也从不落盘。于是含命令的世界在新进程里
加载快照后 `replay_to` 必然分叉——这不是世界损坏，而是输入事实没有被持久化。
R31 的 `worldctl replay` 只能用 `command_replay_hint` 把分叉注释成“架构边界”。

## 2. 本批要做的

1. `world-sim`：`WorldSession` 记住裁决过的每一条 `CommandEnvelope`，并提供
   `attach_command_history` 让另一个进程注入；`advance` 与 `replay_to` 在
   `history_injected` 时从信封重新裁决，而不是依赖内存里的变更集。
2. `world-store`：新增 `input_log` 模块，把命令信封按提交顺序追加到
   `<world>/inputs/commands.wcin`（magic + 版本 + 逐条 `len(u32) + postcard`）。
3. `worldctl`：`command` 子命令在保存成功后追加日志（按 `command_id` 去重）；
   `replay` 读取日志并注入，跨进程重放含命令的世界。
4. 测试：一个“注入历史 → 复现记录哈希”的正向用例，一个“不注入 → 状态不同”的
   反证用例；命令日志本身的读写/截断/坏魔数用例。

## 3. 明确不改

- 不改 schema（保持 33）、不改快照格式、不改 `Fingerprint` 的定义。
- 不改 `Narrative.history` / 归档路径，不引入新的事件种类。
- 不改 RNG 分流，不改 tick 语义，不改 Studio 的 UI。
- 不把 `ChangeSet` 变成可序列化：持久化**输入**（命令信封）而不是**输出**（变更集）。

## 4. 验收命令

```powershell
cargo test -p world-store --lib input_log
cargo test -p world-sim --test command_replay
cargo test -p world-sim --test session_persistence --lib
cargo fmt --all
cargo clippy -p world-sim -p world-store -p worldctl --all-targets -- -D warnings
cargo test --workspace --all-targets --no-fail-fast --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2
```

端到端（真实入口）：

```powershell
worldctl new --world-dir .tmp/r43 --seed 1 --archetype realistic_earth --beings 28
worldctl tick --world-dir .tmp/r43 --ticks 1
worldctl command --world-dir .tmp/r43 --kind set_market_tax --location <市场 id> --tax-bp 800 --ticks 2
worldctl tick --world-dir .tmp/r43 --ticks 9
worldctl replay --world-dir .tmp/r43 --to 12
```

## 5. 回滚

`git revert` 本批提交即可。命令日志是新文件，删除 `inputs/commands.wcin` 不影响
任何快照；`attach_command_history` 不被调用时行为与 R31 完全一致。

## 6. 已知边界（不关闭 OPEN-48 的部分）

- Studio / Tauri 的 `submit_player_command` 路径还没有写日志，只有 `worldctl command` 有。
- 命令日志是单文件线性增长，没有按 tick 分段（`inputs/<first>-<last>.wcin` 的段命名尚未实现）。
- 跨进程重放只验证 `worldctl replay` 的路径；Studio 内部重放未接。
