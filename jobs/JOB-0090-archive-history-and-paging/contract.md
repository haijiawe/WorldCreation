# JOB-0090-archive-history-and-paging 契约

## 1. 身份与状态

- job_id：JOB-0090
- 状态：completed（2026-11-22；契约与实现同批落盘，范围先定、验收在 verification 里逐条对）
- owner：mobai
- 开始日期：2026-11-22
- 依赖 job / 外部决策：JOB-0089（`event_page` 的升序快路径）；OPEN-25（耐久事件上限与归档，JOB-0073 已落地）；docs/07 §4 投影协议
- 是否可与其他 job 并行：no；原因：改的是归档文件格式（world-store）与投影取数路径（app-api），两者必须一起落
- 并行时不会触碰的其他 owned paths：`crates/world-sim` 只改 `retention.rs` 的 `archived_record` 一行字段

## 2. 目标

让「编年史」翻得过世界的第一条事件：归档不再只写不读，而是可查询。

1. 归档记录带上身份三元组（actor / subject / place），否则最老的历史读得出来却显示不出来。
2. 归档文件旁挂块索引（每 256 条一块），使「按 `(tick, sequence)` 往前翻一页」不必扫全文件。
3. `event_feed` 在活日志翻完后继续向归档要页，界面既有的「继续翻」按钮因此能一路翻到起点。
4. 归档格式从 v1 升到 v2；v1 一律拒绝，不做猜测式迁移。

### 对应 capability

- `CAP-022`：编年史、时间线、世界记忆投影——本批让它的下界从「活日志第一条」延长到「世界第一条」，wire 形状不变。
- 归档格式属 `docs/05` 的存档契约，变化记录在 `docs/09` OPEN-28。

### 非目标

- 不改 `ProjectionRequest` / `EventRow` / `ProjectionPage` 的字段与 wire 形状：游标 `Continuation::Event{tick, sequence}` 已足够表达「从归档哪一条往下翻」，所以 §5.3 的请求形状**不需要解冻**，只需记录语义扩展。
- 不做归档压缩、不换存储引擎（用户问过万亿条要不要换语言；结论是换引擎不换语言，属后续 job）。
- 不做 v1 → v2 迁移工具：全盘没有真实用户 v1 归档（只有 `.tmp` 下两个开发产物），猜身份会把假数据写进永久历史。
- 不改 `world-sim` 的保留策略阈值（`durable_keep` / `derived_keep` 不动）。

## 3. 范围与所有权

### Owned paths

```text
crates/world-store/src/archive.rs
crates/world-store/src/layout.rs
crates/world-store/src/lib.rs
crates/world-sim/src/retention.rs
crates/app-api/src/projection.rs
crates/app-api/src/workspace.rs
crates/app-api/src/lib.rs
crates/app-api/tests/projection.rs
```

### Forbidden paths

```text
packages/contracts/**（含 generated/bindings.ts）
apps/studio/**（界面不需要改：分页按钮早就在）
crates/world-domain/**（EventEnvelope 已有 actor/subject/place 访问器）
docs/05-*.md（§5.3 正文不动，语义扩展记在 docs/07 §4）
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：**归档文件格式变**（`FORMAT_VERSION 1 → 2`），DTO 与快照格式不变。
- 说明：`ArchivedEvent` 增加 `identity: ArchivedIdentity`；记录编码在原有 `sequence/tick/kind/payload` 之后插入 actor 标签、subject 16 字节、place 标志与可选 16 字节。归档是派生数据（可从活日志重算？不——已被裁掉的事件只存在于归档），所以格式升级必须显式拒绝旧文件，不能静默解读。

## 4. 输入与约束

- 必读文档：`docs/07` §4（投影协议）、`docs/09` §2.2（OPEN-25 归档）、`docs/05` §5.3（冻结契约）
- 当前数据/快照版本：SchemaVersion 9（本批不动）
- 不可违反的不变量：
  1. 归档行序仍是 `(tick, sequence)` 降序，与活日志拼接后不重不漏。
  2. 块索引是**派生数据**：缺失、损坏、条数与头不符都必须能重建，且重建结果与增量维护的一致。
  3. 归档读失败必须是错误，不能当成「历史到此为止」——少给几行就是骗人。
  4. 投影仍是纯函数：`projection.rs` 不碰文件，归档由宿主 `workspace.rs` 递进来（`EventHistory` trait）。
- 未决事项及采用的默认：查询走「活日志 + 归档」还是「归档 + 活日志」——取前者，因为活日志总是更新的那段，且分页是从新到旧。
- 安全能力：无权限面变更；归档路径仍由 `WorldPaths` 唯一决定。
- 禁止引入的依赖/技术：不引入新 crate；索引就是手写的定长条目文件。

## 5. 设计摘要

- 模块与依赖边：`app-api` → `world-store::archive`（新增 `EventHistory` 实现）；`world-sim::retention` → `world-store::archive`（填身份）。
- 状态写者：归档仍只有 `crates/world-store/src/saves/sqlite.rs` 写（`ArchiveFile::open_or_create` + `append`）；索引由 `archive.rs` 在 `append` 时增量写、在读时按需重建。
- 新命令/事件/proposal：无。
- 失败与降级：archive 文件不存在 → `Ok(None)`，活日志就是全部历史；archive 存在但读坏 → `ApiError::internal("archive cannot page history: …")`；索引坏 → 静默重建（派生数据）。
- 性能规模与最坏输入：块索引把「取一页」从 O(文件大小) 降到 O(块大小 + 跳过的块)；最坏是每块都要解码以满足 `before` 过滤（只有当 `before` 落在很早的位置时才发生）。
- 回滚方案：`git revert` 单条提交；回滚后新写的 v2 归档会被旧代码判 `BadMagic`（旧代码只认 v1 头），需删归档重建——可接受，因为归档可由活日志重新积累。

### 行为提取表

| 来源证据（旧代码路径/测试） | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| `ArchiveFile::read_all` 是唯一读法（整文件 + 线性解码） | 归档只写不读，历史翻不过去 | 新增 `page_before(before, limit)` 走块索引 | `page_before_walks_backwards_across_blocks_and_then_stops` |
| `ArchivedEvent{sequence, kind, payload, tick}` | 归档行没有 actor/subject/place | 加 `identity: ArchivedIdentity` | `every_actor_and_place_shape_survives_a_round_trip` |
| `retention::archived_record` 只填四个字段 | 归档行读回来显示不出「谁对谁做了什么」 | 填 `actor()` / `subject()` / `place()` | `cargo test -p world-sim` |
| `event_page` 只扫 `state.narrative.events` | 活日志翻完就没了 | 没翻满时向 `EventHistory` 要 `need + 1` 条 | `event_feed_pages_past_the_live_log_into_the_archive` |
| `ArchiveHeader::decode` 对未知版本返回 `BadMagic` | 版本变化报错但说不清 | 新变体 `UnsupportedFormat{found, supported}` | `a_version_one_file_is_refused_rather_than_guessed` |
| 索引旁挂文件可被删 | 删了索引就读不了归档 | `ensure_index` 扫一遍重建并写回 | `a_missing_or_corrupt_index_is_rebuilt_from_the_archive` |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：`cargo test -p world-store archive` 12 条（含 v2 往返、三种 actor/place 形状、块索引翻页）。
- 边界/失败：v1 文件被拒；索引缺失/损坏可重建；归档读坏在投影层是错误而非提前收尾。
- 确定性/golden：归档不参与 `kernel-vectors` / `world-golden`，应零变化。
- 回放/存档：`just test-replay`（`session_persistence`、`worldctl golden`）必须仍绿。
- 权限/安全：无。
- UI/E2E：不改界面；界面分页按钮由既有 `PanelPager` 承担，`apps/studio` 测试应零变化。
- 性能：不设硬门禁；块索引的意义在 verification 里用「跳过的字节数」说明。

### 验收命令（从仓库根运行）

```text
just check-generated
just check-boundaries
just lint
just test
just verify
just test-replay
```

### 完成定义

- 六条验收命令真实退出码记入 verification。
- `bindings.ts` 无 diff；golden 无 diff。
- 归档页与活日志拼接后逐条对齐（`event_feed_pages_past_the_live_log_into_the_archive` 用 9 条混合语料断言全序列）。
- 未完成项保留为后续（v1 迁移、归档压缩、万亿条分层）。

## 7. 风险与恢复

- 主要风险：v2 记录编码有隐式长度假设（例如把 `EntityId` 当 8 字节），读到旧字节时静默错位。
- 失败检测：`every_actor_and_place_shape_survives_a_round_trip` 逐字段比对；`a_version_one_file_is_refused_rather_than_guessed` 断言拒绝而非猜测；截断文件仍报 `ShortFile`。
- 回滚步骤：`git revert <commit>`；随后删除 `narrative-archive.bin` 与 `narrative-archive.idx` 让世界重新积累（会丢已归档的最老历史，活日志不受影响）。
- 备份/数据恢复：归档是历史的最老部分，回滚需接受丢失；`.tmp` 下的演示世界可整体删除重建。
- 需要人工确认的门：无（用户已批准按「单世界」推进）。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`EventHistory` trait 可换实现（例如将来的分层归档、对象存储）；`IndexEntry` / `page_before` 是「按范围读历史」的基座。
- 下一 job 入口：若要支持「按时间窗查历史」或「按地点查历史」，在 `EventHistory` 上加方法即可，不必再改投影的请求形状。
- 若阻塞：不适用。
