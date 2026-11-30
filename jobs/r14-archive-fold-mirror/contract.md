# R14 归档折叠镜像：让分块保存与 one-shot 看到同一段历史

- 状态：passed（R14 范围：OPEN-43 的分块/一次性人口与档案一致；不分块 replay 的逐 tick 覆盖见 §4 偏差）
- 开工：2026-11-28
- 上游：R13（`jobs/r13-species-cap-and-default-year/verification.md`，partial：one-shot 24.47 秒，12×720 为 8 alive / 20 死，OPEN-43）
- 用户方向：继续推进；默认世界保持 28 人开局，出生/死亡以现实为参照，叠加命运推动。

## 1. 范围

- **允许修改**
  - `crates/world-sim/src/state.rs`：`Narrative` 的归档折叠镜像与折叠读取 API。
  - `crates/world-sim/src/retention.rs`：归档时把 `plan.archived` 记入镜像；`dropped_derived` 只数 derived。
  - `crates/world-sim/src/session.rs`：加载旧保存时按 `archived_through` 校验档案前缀并填充镜像。
  - `crates/world-sim/src/seir.rs`、`crates/world-sim/src/systems/seir_system.rs` 与所有从事件日志折叠账本的模块（探索、工业、军政、政治、习俗、宗教、体育、地下、文化、生命、法律、信息、通胀、SEIR）。
  - `crates/world-sim/tests/retention.rs`、`tools/dev/worldctl/src/commands.rs`。
  - `jobs/r14-archive-fold-mirror/**` 与 R14 相关文档。
- **明确不改**
  - 不改 `SchemaVersion`（仍 25）与 `CURRENT_GENERATOR_VERSION`（仍 4）；镜像字段 `#[serde(skip)]`，不进入快照、不进入状态哈希。
  - 不改出生/死亡/命运语义，不改探险发现与深入频率，不改 `MAX_SPECIES_IN_WORLD`，不改六臂基线。
  - 不把“分块与 one-shot 相同”写成“默认年人口率校准通过”或“默认年完全稳定”；OPEN-44 的 5/28 探险死亡仍是未决项。

## 2. 根因与设计

### 2.1 根因：所有折叠读取者都只扫实时日志

R13 把差异归到 `DungeonLedger`/`QuestLedger`，但 R14 的对照显示同一份种子在 12×720 分块下还会反复出现 `life.education`、`politics.exam`、`underworld.*`。保存时 `archive_before_save` 把旧 durable 事件搬进档案，任何“从日志折叠账本”的系统在保存后都失去这段输入；探险只是最早暴露、最致命的一个。只给 `exploration.*` 做“不归档”例外会重新推大实时日志，也已实测不够（分块仍 23 alive，差 1 个出生）。

### 2.2 设计：进程内归档镜像，折叠读取器读 `history + live`

- `Narrative` 新增 `#[serde(skip)] pub history: Arc<Vec<EventEnvelope>>`，不序列化、不进入状态哈希；手写 `PartialEq/Eq` 忽略它。
- `folded_events()` 返回 `history + live`，按 sequence 升序；`folded_events_since(since)` 只返回窗口；`remember_archive(&[EventEnvelope])` 追加归档记录。
- `retention::commit_archive` 在移走实时前缀后调用 `remember_archive(&plan.archived)`；`dropped_derived` 只统计 derived，不再用 `prefix.len() - archived.len()`。
- 所有需要完整历史的折叠/扫描改读 `folded_events()`；仍只读近窗且窗口小于 `DURABLE_KEEP=2000` 的 `nature/hazard` 保持原样。
- 加载历史保存时，`verify_archive` 只校验 `archived_through` 之前的档案前缀，并把该前缀转换成 `EventEnvelope` 填入 `history`；合成 event id `archived_<sequence>`，折叠只依赖 kind/payload/identity。
- `worldctl replay` 在分块世界从最后一段之前的最新检查点重放逐 tick 轨迹；所有保存的状态哈希仍从最旧保留存档逐代校验。

## 3. 验收口径

- 同一 seed、同一 `realistic_earth`、28 人开局，one-shot 8,640 tick 与 12×720 tick 必须得到同一 `state_hash`、同一 `event_count`、同一 `alive_count`、同一档案条数与逐条内容。
- 分块与 one-shot 的档案逐条比较 `mismatches=0`。
- one-shot 全年 release 墙钟仍 `<60 秒`；分块总墙钟记录实际值。
- `replay --to 8640`：one-shot 逐 8,640 tick 无分叉；分块逐代校验所有保存，最后一段逐 tick 无分叉。
- 全量 Rust 测试、clippy、fmt、boundary、golden、六臂全绿；`SchemaVersion` 与生成器版本不变。

## 4. 已知边界

- 分块 replay 的 `ticks_compared` 只覆盖最后一段（720 tick），不是 8,640 tick 的逐 tick 轨迹；原因见 `verification.md` §5。所有保存的状态哈希仍由 checkpoint 循环逐代校验。
- `history` 保留全部 durable 历史，长跑内存随档案增长；R14 未做容量/淘汰策略，记剩余风险。
- OPEN-44 未解决：一年 5/28 死亡全是 `system:33` 探险，不是现实粗死亡率；R14 不声称人口率通过。

## 5. 回滚

- 删除 `Narrative.history` 及 `folded_events*`/`remember_archive`，把各折叠读取者改回 `state.narrative.events`，恢复 `commit_archive` 的 `dropped_derived` 旧算式。
- 删除 `session::verify_archive` 的前缀切片与 hydration，恢复整份档案校验。
- 恢复 `worldctl replay` 的 `oldest` trace 基线；分块 replay 会重新在中间保存边界分叉，但不影响存档读取。
- 不新增持久字段；旧 schema 25 存档仍可读。

## 6. 风险

| 风险 | 触发信号 | 处理 |
|---|---|---|
| 镜像内存随档案增长 | 长跑 RSS 持续上涨 | R14 只记录；下一批评估容量/前缀索引 |
| 分块 replay 不覆盖全程逐 tick | `ticks_compared=720` | 明确写入验收偏差；保存哈希仍逐代校验 |
| 仍有读取者绕过 `folded_events` | 分块与 one-shot 再次出现差异 | 本批已改 23 个读取点；新增读取者必须走折叠 API |
| 把一致误写成“完全稳定” | 5/28 探险死亡仍在 | OPEN-44 保持未决，不升级 D3 |
