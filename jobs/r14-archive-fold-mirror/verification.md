# R14 验证记录

- 批次：`r14-archive-fold-mirror`
- 日期：2026-11-28
- 结论：**passed（R14 范围）**
  - 通过：one-shot 8,640 tick release **27.99 秒**、12×720 分块 **18.63 秒**，两者 `state_hash` 均为 `d3be17a4…`、24 alive、29 条记录、4,070 事件、8,583 条档案；两份档案逐条 `mismatches=0`。
  - 通过：one-shot `replay --to 8640` 逐 8,640 tick 无分叉；分块 `replay --to 8640` 逐代校验 7920/8640 保存，最后 720 tick 无分叉。
  - 未达成：OPEN-44（一年 5/28 死亡全是 `system:33` 探险）不在本批范围；debug 8,640 未复测；分块 replay 不覆盖全程逐 tick；`history` 镜像的长期内存未评估。

## 1. 改了什么

### 1.1 `crates/world-sim/src/state.rs`

- `Narrative` 新增 `#[serde(skip)] pub history: Arc<Vec<EventEnvelope>>`，不序列化、不进入状态哈希；手写 `PartialEq/Eq` 忽略它。
- 新增 `folded_events()`（history + live，按 sequence 升序）、`folded_events_since(since)`、`remember_archive(&[EventEnvelope])`。
- `Default` 初始化空镜像。

### 1.2 `crates/world-sim/src/retention.rs`

- `commit_archive` 在移除实时前缀后调用 `remember_archive(&plan.archived)`；归档记录不再从折叠输入中消失。
- `dropped_derived` 只统计 derived，不再用 `prefix.len() - archived.len()`（该算式在只移除 durable 时会把 derived 数算错）。
- R13 的 `exploration.*` 不归档例外已删除；本批不按事件种类开洞。

### 1.3 `crates/world-sim/src/session.rs`

- `verify_archive` 改为 `&mut WorldState`：只取 `archived_through` 之前的档案前缀校验，校验后把该前缀转换成 `EventEnvelope` 填入 `history`。
- `EventId` 使用合成 `archived_<sequence>`；折叠只依赖 kind/payload/identity，不依赖原 event id。
- 新增 `archive_read_error` 包装错误。

### 1.4 折叠读取者

所有需要完整历史的折叠/扫描改读 `folded_events()`：`DungeonLedger`、`FrontierLedger`、`QuestLedger`、`InventionLedger`、`PowerLedger`、`WorkshopLedger`、`RankLedger`、`WarLedger`、`AmbianceLedger`、`AnchorLedger`、`Bureaucracy`、`Diplomacy`、`Dynasty`、`CultureLedger`、`LifeLedger`、`Law`、`Information`、`Inflation`、`Customs`、`Religion`、`Sports`、`Underworld`、SEIR。

- `seir::fold`/`open_cases` 改为接受 iterator，并单次正向扫描（遇到新 census 重置）；`seir_system` 读 `folded_events()`。
- `nature/hazard` 与 `nature::recent_events` 仍读实时窗口（窗口 512 < `DURABLE_KEEP=2000`，实时日志始终覆盖），未改。

### 1.5 `tools/dev/worldctl/src/commands.rs`

- 分块世界的 `replay` 先逐代验证所有保存；trace 基线改为 target 之前的最新检查点（新开会话，trace 为空），避免在 7920 保存边界后拿“未归档”的实时日志与“已归档”的 trace 指纹比较。
- one-shot 仍从 tick 0 重放 8,640 tick；输出新增 `oldest_baseline_tick`。

## 2. 测试

- `cargo test -p world-sim --test retention`：**14 passed**，其中 `archive_moves_history_into_a_fold_mirror_instead_of_losing_it` 验证归档 9 条后实时日志 2,000、history 恰为 `plan.archived`、`folded_events()` 覆盖全部 2,009 条且有序。
- `cargo test --all-targets`：**201 段 / 3,853 passed / 9 ignored**，exit 0。
- `cargo clippy --all-targets -- -D warnings`：exit 0。
- `cargo fmt --all -- --check`：exit 0。
- `cargo run -p boundary-check -- --rules docs/dependency-rules.json`：847 files / 0 violations，exit 0。
- `cargo run -p world-golden -- --check`：234 向量 / 33 世界通过，exit 0。
- `cargo test --manifest-path tests/population/Cargo.toml`：9 段 / 21 passed，`baseline.json` 未移动；六臂计数仍 `trade_off 752/0/248`、其余 1000/0/0。

## 3. 默认世界一年

环境：Windows / PowerShell 7.6.4，release `worldctl`，`world_seed=1`，`archetype=realistic_earth`，默认 28 人开局。

```powershell
worldctl new --world-dir <temp>\r14-final-oneshot --seed 1 --archetype realistic_earth
worldctl tick --world-dir <temp>\r14-final-oneshot --ticks 8640
worldctl info  --world-dir <temp>\r14-final-oneshot
```

| 跑法 | 总墙钟 | alive | 记录 | 事件 | species | state_hash | 档案 |
|---|---|---|---|---|---|---|---|
| one-shot 8,640 | **27.99 秒** | 24 | 29 | 4,070 | 128 | `d3be17a4…` | 8,583 |
| 12×720 | **18.63 秒**（0.61/1.02/1.29/1.50/1.72/1.89/2.26/1.61/1.55/1.68/1.65/1.83） | 24 | 29 | 4,070 | 128 | `d3be17a4…` | 8,583 |

- 两者 `payload_len=472,911`、`output_blake3=cd2a6558…`、`world_id=cd2a6558…`；`info` 的 `latest_save.snapshot` 文件名也相同。
- tick 0 仍 28 being / 28 alive / 18 species；`state_hash=0877c991…` 未变。
- 档案：`through=43,676`、`records=8,583`；两份逐条 `mismatches=0`，各 kind 计数完全相同。
- 一年 5 条 `being.died` 仍是 tick 216/720/816/840/1008，actor 全 `system:33`；`being.born=1`。**这不是现实粗死亡率通过**，OPEN-44 保持未决。
- 但 actor 只是发布系统，不能单独当死因。进一步用 `death_audit.mjs` 把 5 条 `being.died` 与同 tick 的 `exploration.dungeon_delved` 对照：每条死亡都有 subject 相同的 `DelveOutcome::Perished`（outcome=2）事件，payload 的 `hunger=0`；没有 actor 46（寿终）、31（战死）或 2（饿死）发过 `being.died`，档案里也没有 `seir.died`。所以这一年的 5 条 `being.died` 可以确认是地下城深入致死，不是饿死、寿终、战死或 SEIR 病死。
- 这仍不等于事件模型能自动给出死因：`being.died` 的 payload 目前只有 `tick(8) + hunger(4)`，饿死、寿终、战死、探险共用同一 kind 和同一长度；actor 是唯一通道标记。若以后有系统复用 actor 或事件链变化，单看 actor 会误判。要彻底消除歧义，需要给死亡事件加显式 cause code 或因果链接，这会改 payload/快照/金样，另立批次。

## 4. 回放

### 4.1 one-shot

```text
worldctl replay --world-dir <temp>\r14-final-oneshot --to 8640
exit 0, 51.88 秒
baseline_tick=0, baseline_generation=1
ticks_compared=8640, first_divergence=null
saves_verified[0] generation 2 / tick 8640 / state_hash=d3be17a4…
state_hash=d3be17a4…
```

### 4.2 分块

```text
worldctl replay --world-dir <temp>\r14-final-chunk --to 8640
exit 0, 6.17 秒
baseline_tick=7920, baseline_generation=12, oldest_baseline_tick=7200
ticks_compared=720, first_divergence=null
saves_verified: generation 12 / tick 7920 / 8dd2314c…；generation 13 / tick 8640 / d3be17a4…
state_hash=d3be17a4…
```

- checkpoint 循环从最旧保留存档 7200 起，跨过 7920/8640 两次归档边界，逐代校验两个保存的状态哈希。
- 最后 720 tick 的 trace 从 7920 保存（归档后状态）重放；`ticks_compared=720` 是**已知偏差**，不是全程 8,640 tick 逐 tick。

## 5. 偏差与解释

- **R13 根因描述不完整**：R13 只写 `DungeonLedger`/`QuestLedger`；R14 对照显示 `life.education`、`politics.exam`、`underworld.*` 等在分块世界也反复出现。根因是所有从实时日志折叠账本的读取者，不只是探索。
- **只给探索开例外不够**：R14 中间对照 `r14-chunk-history` 仍有 23 alive、4,068 事件；改为通用镜像后才到 24 alive / 4,070 事件。
- **分块 replay 不是全程逐 tick**：`WorldSession::replay_to` 从基线重放时不重建中间保存的归档；分块 trace 在保存边界后记录的是“已归档”实时日志。命令改为从最后一个检查点起记录 trace，并逐代校验保存哈希。这个边界写在契约 §4，不能写成“8,640 tick 全部逐 tick 通过”。
- **`archive_digest` 只覆盖前缀**：历史保存的 digest 只到其 `archived_through`，而档案文件现在含后续记录；`verify_archive` 必须按前缀切片校验，否则加载 tick 7200 会报 digest mismatch。这是 R14 修分块 replay 的第一处。

## 6. 未验证 / 剩余风险

- **未验证**：debug 8,640 tick 墙钟；`history` 镜像在更长历史（多默认年）下的内存增长；128 上限对各营养级物种数、捕食/粮食/人口的长期影响。
- **未验证**：分块 replay 全程 8,640 tick 逐 tick；当前只逐代校验保存哈希 + 最后 720 tick trace。
- **风险**：`history` 无容量/淘汰策略，长期运行会保留全部 durable 事件；R14 只证明默认一年一致，不证明无限长跑内存有界。
- **风险**：新增读取者若仍直接扫 `state.narrative.events`，会重新引入分块差异；本批改了 23 个读取点，但没有编译期强制。
- **未决**：OPEN-44 探险死亡压缩、命运护命强度、`MAX_SPECIES_IN_WORLD` 的存活/名册语义、是否把镜像改成持久化前缀索引。

## 7. D 级

- `CAP-050` / `S6-E7` 仍 **D2**：本批补齐会话/归档一致性与回放证据，但没有真实多年人口校准，不升 D3。
- `CAP-032` / `S6-E5` 仍 **D1**：本批只保证归档不改变生态/生命折叠输入，不是演替、食物网或真实多样性。
- 全仓 D3 仍 0。

## 8. 证据文件

- `info-r14-final-oneshot.json`、`info-r14-final-chunk.json`
- `archive-oneshot.json`、`archive-chunk.json`、`archive-compare.json`（`mismatches=0`）
- `deaths-final.json`（5 条，全 `system:33`）；`death-audit.json`（5 条死亡均匹配同 tick 的 `dungeon_delved` outcome=2，hunger=0）
- `replay-final-oneshot.json`、`replay-final-chunk.json`
- `perf-final.txt`（墙钟与分块计时）
- `retention.log`、`all-targets.log`、`clippy.log`、`boundary.log`、`golden.log`、`six-arm.log`
- 解析/比较脚本：`jobs/r13-species-cap-and-default-year/parse_archive.mjs`（沿用）与 `jobs/r14-archive-fold-mirror/count_archive.mjs`、`compare_archives.mjs`
