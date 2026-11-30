# r16-death-cause 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | passed（R16 范围） |
| 完成时间 | 2026-11-28 |
| 对应 contract | [contract.md](contract.md) |
| 结论 | 每条生产 `being.died` 后新增一条 1 字节 `being.death_cause`，`being.died` 仍是 12 字节、`SchemaVersion` 仍是 25。四个生产死亡系统（Needs / Aging / War / Exploration）、五条通道（Hunger / Natural / OldAge / War / Exploration）都有原因码；默认年 28 alive / 0 死 / 0 cause、哈希 `cd118a8b…` 不变；第二年 25 alive / 3 死 / 3 条 `OldAge`。六臂只重钉有死亡的 `trade_off` 哈希，人口计数未变。 |

## 1. 结果

- 状态：passed（R16 范围：OPEN-44 的显式死因部分）
- 完成时间：2026-11-28
- 对应 contract：[`jobs/r16-death-cause/contract.md`](contract.md)
- 结论：死亡事实与死因现在是两条可机读事实：`being.died` 保留原 12 字节 payload，`being.death_cause` 在同一个 change set 里紧跟其后，subject/tick/actor 相同，payload 1 字节。默认年没有死亡，所以哈希与 R15 相同；第二年 3 条死亡各有一条 `OldAge=2`，archive 里逐条成对。`event_count` 只 +3 不是少写 cause，而是实时日志与 durable 归档的口径差异，见 §5。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/world-sim/src/death.rs` | 新增 `EVENT_KIND_DEATH_CAUSE`、`DEATH_CAUSE_PAYLOAD_LEN=1`、`DeathCause`（0 Unknown / 1 Hunger / 2 OldAge / 3 Natural / 4 War / 5 Exploration / 6 Disease 预留）、`append_death_cause` 与 3 条单测 | 集中定义原因码与事件构造，避免五个调用点各写一份 |
| `crates/world-sim/src/lib.rs` | 加 `pub mod death` | 暴露模块 |
| `crates/world-sim/src/systems/needs_system.rs` | 饥饿死亡 AppendEvent 之后追加 `Hunger`；单测改为断言 death + cause 两条 | 不改 `being.died` 12B |
| `crates/world-sim/src/systems/aging_system.rs` | 年龄别抽签死亡追加 `Natural`，到寿数死亡追加 `OldAge`；两条单测改断言 | 区分“年龄别全因抽中”与“到寿命上限” |
| `crates/world-sim/src/systems/war_system.rs` | 每个战死者追加 `War` | 战死有独立原因 |
| `crates/world-sim/src/systems/exploration_system.rs` | 地下城致命结果追加 `Exploration` | 默认关闭，仅显式 `with_automatic_expeditions(true)` 可达 |
| `crates/app-api/src/history.rs` | 事件标签 `being.death_cause => 死亡原因` | 至少让历史视图能显示新 kind |
| `crates/world-sim/tests/exploration.rs` | 每条探险死亡恰有一条同 subject 的 Exploration cause，payload 码正确 | 集成门 |
| `crates/world-sim/tests/military.rs` | 战死 cause 数与死亡数一致，码为 War | 集成门 |
| `tests/population/baseline.json` | `trade_off` 哈希改 `4e05c149…`，`extended_by` 追加 R16 说明；其余五臂未动 | 只有 `trade_off` 有 248 条死亡，会多 248 条 cause |
| `docs/06`、`docs/09`、`docs/13`、`docs/15`、`AGENTS.md`、`HANDOVER.md`、`README.md`、`crates/world-sim/CALIBRATION.md` | R16 状态、OPEN-44、CAP-050、S6-E7 行、批次表与校准读数 | 与实测同步；网格审计同时修正 S6-E7 行被 ASCII 逗号拆列的问题 |

## 3. 实测证据

环境：Windows 10/11 本机，PowerShell 7.6.4，Rust 1.96.0，release `target\release\worldctl.exe`；`$env:TMP`/`$env:TEMP` 指向 `%LOCALAPPDATA%\wc-test-temp`。

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---|---|---|
| `cargo build --release -p worldctl --bin worldctl` | 0 | 编译 world-sim / app-api / worldctl | release |
| `cargo build --release -p worldctl --bin census` | 0 | 六臂测量二进制 | release |
| `worldctl new --world-dir %TMP%\r16-oneshot --seed 1 --archetype realistic_earth` | 0 | 28 人默认世界，初始 `state_hash=0877c991…` | release |
| `worldctl tick --world-dir r16-oneshot --ticks 8640` | 0，20.86 秒 | 28 alive / 28 being / 0 出生 / 0 死亡 / 4,069 实时事件 / 128 species / `state_hash=cd118a8b…` / payload 472,291 B | release |
| 12×720 分块 | 0，单段 0.61 / 1.00 / 1.21 / 1.31 / 1.33 / 1.35 / 1.31 / 1.35 / 1.37 / 1.42 / 1.50 / 1.62 秒 | 同一 `cd118a8b…`、28 alive、4,069 实时事件、8,536 档案 | release |
| `compare_archives.mjs` one-shot vs chunk | 0 | `through=43746`、`records=8536`、`mismatches=0` | Node v22 |
| `worldctl replay --world-dir r16-oneshot --to 8640` | 0，41.85 秒 | `ticks_compared=8640`、`first_divergence=null`、`state_hash=cd118a8b…` | release |
| 默认年 archive 解析 `being.death_cause` | 0 条 | 无死亡世界没有 cause 事件 | Node v22 |
| 续跑第二年 `worldctl tick --world-dir r16-2y --ticks 8640` | 0，30.80 秒 | 25 alive / 28 being / 3 死 / 4,072 实时事件 / 档案 18,284 条 / `state_hash=a04b7112…` / payload 477,503 B | release |
| 第二年 archive 解析 `being.died` | 3 条 | `parsed=3`；tick 8640；actor 46；payload 长度 24 个十六进制字符 = 12B | Node v22 |
| 第二年 archive 解析 `being.death_cause` | 3 条 | `parsed=3`；payload `02`（OldAge）；sequence 54114/54116/54118，分别紧跟 death 54113/54115/54117；subject 与 death 逐条一致 | Node v22 |
| `cargo test -p world-sim --lib death::tests` | 0 | 3 passed | debug |
| `cargo test -p world-sim --lib needs_system::tests::a_starving_being_emits_a_death_event` | 0 | 1 passed（death + Hunger） | debug |
| `cargo test -p world-sim --lib aging_system::tests` | 0 | 12 passed（Natural / OldAge 两条含 cause 断言） | debug |
| `cargo test -p world-sim --test exploration --test military` | 0 | 10 + 6 passed | debug |
| `cargo test -p world-sim --lib` | 0 | 863 passed | debug |
| `cargo test --all-targets -- --skip the_child_receives_only_the_variables_the_spec_names` | 0 | 201 段 / **3,858 passed / 9 ignored / 1 filtered** | debug |
| `cargo test -p mcp-client --test permission` | 101 | 6 passed / 1 failed：`the_child_receives_only_the_variables_the_spec_names`；child 多出宿主注入的 `SBOX_SHARED_DATA_NAME`，与本批代码无关 | debug |
| `cargo clippy --workspace --all-targets -- -D warnings` | 0 | 无 warning | debug |
| `cargo fmt --all -- --check` | 0 | 无 diff | — |
| `cargo run -p boundary-check -- --rules docs/dependency-rules.json` | 0 | 848 files / 0 violations；world-sim 153 files io-free 0 hit | debug |
| `cargo run -p world-golden -- --check` | 0 | 234 vectors / 33 archetype/seed worlds | debug |
| `node jobs/grid-audit-v2/verify-grid-audit.mjs` | 0 | 15 PASS / 0 FAIL | Node v22 |
| `cargo test --manifest-path tests/population/Cargo.toml` | 0 | 8 段 baseline 全过；alive/births/deaths 逐项未变 | optimized test |

原始文件：`jobs/r16-death-cause/new-oneshot.json`、`tick-oneshot.json`、`info-oneshot.json`、`info-chunk.json`、`archive-compare.json`、`replay-oneshot.json`、`tick-2y.json`、`info-2y.json`、`deaths-2y.json`、`causes-2y.json`、`causes-oneshot.json`、`census-*.json`。门禁摘要见 `jobs/r16-death-cause/gates.txt`。

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| `CAP-050` / `S6-E7` 人口与死亡 | 仍 **D2**，不升 D3 | 显式原因码补齐；但疾病/意外概率、分年龄生育、婴儿/孕产妇、多年回放仍没有 |
| 饥饿死亡 | `NeedsSystem` 单测 1 passed | `a_starving_being_emits_a_death_event`：death 12B + cause 1B `Hunger=1`，同 subject |
| 年龄别自然死亡 | `AgingSystem` 单测 12 passed | 固定率必死用例：death + `Natural=3`，events.len=2 |
| 到寿数死亡 | 同上 | 寿终用例：death payload `tick+2500`，cause `OldAge=2` |
| 战死 | `military` 6 passed | cause 数与死亡数一致，码 `War=4` |
| 探险死 | `exploration` 10 passed | 每条死亡恰一条 `Exploration=5`；默认系统仍 0 条 |
| 默认年 | 0 死 / 0 cause | `causes-oneshot.json` parsed=0；哈希与 R15 相同 |
| 第二年 | 3 死 / 3 cause，全 OldAge | `deaths-2y.json` + `causes-2y.json`；subject 与 sequence 相邻 |
| 六臂 | 计数未变，death/cause 配对 | `trade_off` 752/0/248，`events_by_kind` 里 `being.died=248` 且 `being.death_cause=248`；其余五臂 alive 1000 / deaths 0 / 两类事件各 0；band 未动；仅 `trade_off` 哈希 `4e05c149…` |

## 5. 确定性和恢复

- **默认年**：one-shot 与 12×720 同为 `state_hash=cd118a8bd316bf92e9cc3b537fdf7101f60a57e01fa28908090a87f958b74bd8`，4,069 实时事件、8,536 档案、`mismatches=0`；初始世界仍是 `0877c9919c7a78…`。无死亡世界不因新增动态 kind 而移动哈希。
- **回放**：one-shot `replay --to 8640` 8,640 tick 无分叉；`final_hash` 与 `state_hash` 的差别是 R15 就存在的回放输出字段差异，`first_divergence=null` 且 `saves_verified` 的 `state_hash` 为 `cd118a8b…`。
- **第二年**：3 条死亡与 3 条 cause 全部在 tick 8640、actor 46；cause sequence 紧邻对应 death，subject 逐条一致；`being.died` payload 十六进制长度 24 = 12B，cause payload 2 个十六进制字符 = 1B。
- **`event_count` 的 +3**：`worldctl info` 的 `event_count` 是 `state.narrative.events.len()`，即**实时日志**，不是 archive 总记录数。`being.died` 与 `being.death_cause` 都是 durable，保存时旧前缀被搬进 `narrative-archive.bin`；因此第二年实时日志只多 3 条 death，另外 3 条 cause 在 archive 里，合计新增 6 条 durable 记录。archive 从 8,536 涨到 18,284（+9,748）与一整年其他 durable 事件一致；这不是 cause 丢失。
- **回滚**：删除 `death.rs`、五处 `append_death_cause` 调用与对应测试即可；`being.died` 12B 和 `SchemaVersion` 25 未动，已写入的 `being.death_cause` 在旧代码里是未知 kind，不会破坏读取。无需快照迁移。
- **故障注入**：未在本批重跑；沿用 R14 的 fault-harness 结果。

## 6. 偏差

- 与 contract 的文件名偏差：contract 原写 `crates/world-sim/tests/death_cause.rs` 与 `aging_calibration.rs`；实际没有新建这两个文件，原因码单测放进 `crates/world-sim/src/death.rs`，Natural/OldAge 断言放进 `aging_system.rs` 既有单测，探险/战死断言放进现有 `exploration.rs` / `military.rs`。覆盖范围不变，contract §2 已允许“实际存在的测试文件为准”。
- 与 contract 的验收命令偏差：`cargo test -p world-sim --test death_cause` 和 `--test aging_calibration` 没有对应测试目标；实际用 `--lib death::tests`、`--lib aging_system::tests` 与 `--test exploration --test military`。已在 contract §6 更新。
- 与 contract 的全量门禁偏差：`cargo test --all-targets` 完整运行在 `mcp-client` 的 host 环境用例上失败，失败点是子进程多出 `SBOX_SHARED_DATA_NAME`（宿主注入），不是 R16 代码；跳过该用例后 201 段 / 3,858 passed / 9 ignored / 1 filtered 全绿。没有改弱该断言，也没有把 skip 写成 pass。
- 与 contract 的文档范围：`docs/15` 的 S6-E7 行原有 ASCII 逗号导致网格审计按 22 列拆分；本批删去数字千位逗号、补 `文件:行` 证据并把 gap 改为 R16 口径，审计从 10 PASS / 5 FAIL 变为 15 PASS / 0 FAIL。这是文档门禁修复，不改变 D 级。

## 7. 未验证与风险

- 未运行项：第二年 replay、debug 8,640 tick、故障注入、`just verify` 全链、Python 测试与 ruff。`python -m ruff` 在本机报 `No module named ruff`，未安装；R16 不含 Python 改动。
- 推断项：六臂 `trade_off` 的 `events_by_kind` 已确认 `being.died=248` 与 `being.death_cause=248` 成对；本批没有逐条解析这 248 条的码值分布（饥饿单测覆盖了事件形状与 `Hunger` 码），因此不把“248 条全是 Hunger”写成实测。
- 未覆盖的边界：`DeathCause::Disease` 仅预留，SEIR 不写 cause；`seir.died` 仍不翻 alive、不计 chronicle deaths；年龄别表是全因年率，不能从原因码反推疾病/意外构成；第三年后死亡分布仍未做多年回放；第二年 3 条寿终同一 tick 是初始高龄者寿命被夹到 `lifespan-1` 的边界效应。
- 已知风险：新增 1 条 durable 事件/死亡会让所有发生过死亡的世界 `state_hash` 移动；本批只重钉 `trade_off`，其余五臂 0 死所以未动。若未来有世界在六臂中产生死亡，需要按实测重钉。`Narrative.history` 仍无长期容量上限。
- 读取方：`app-api` 只加了“死亡原因”标签，没有新增按 subject+tick 聚合 cause 的查询视图；需要死因构成统计时要另做查询。
- 下一 job 必须处理：疾病/意外概率通道（或明确声明永不细分）、`seir.died` 与 chronicle deaths 口径、分年龄生育率、婴儿/孕产妇死亡、多年 replay，以及 `Narrative.history` 容量。

## 8. 安全与性能

- 权限/工具/路径：只在本机仓库与 `%LOCALAPPDATA%\wc-test-temp` 读写；未改网络、密钥、权限。
- 敏感数据：无新增个人信息；死因码是枚举，不含文本。
- 性能：默认年 one-shot 20.86 秒（R15 22.38 秒同量级，差异来自运行噪声/本批无额外事件）；12×720 单段 ≤1.62 秒；第二年 30.80 秒。每条死亡只多 1 个事件、1 字节，六臂最大 248 条死亡，增量可忽略。
- 未达到：无；debug 未复测，不把 release 数字外推到 debug。

## 9. 关闭

- 是否允许后续 job 依赖本结果：yes（R16 范围）
- 标记 passed 的依据：四个生产死亡系统、五条通道都有 cause；默认年哈希不变、0 cause；第二年 3 死 3 cause 且全 `OldAge`；`being.died` 仍 12B、`SchemaVersion` 25；六臂计数不变；除宿主注入的 `SBOX_SHARED_DATA_NAME` 用例外，测试、clippy、fmt、boundary、golden、grid 全绿。
- 回滚点：`crates/world-sim/src/death.rs`、五处 `append_death_cause`、测试断言、`tests/population/baseline.json` 的 `trade_off` 哈希与 `extended_by`。
- 需要重新评估的 ADR/未决事项：`being.died` 是否最终要内嵌 cause（12B→13B + `SchemaVersion` 26 + 金样/回放迁移）；`DeathCause::Disease` 与 SEIR 的合并；死亡原因统计是否进 app-api 查询视图。
