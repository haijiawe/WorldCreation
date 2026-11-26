# JOB-0090-archive-history-and-paging 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | completed |

## 1. 结果

- 状态：completed
- 完成时间：2026-11-22
- 对应 contract：`jobs/JOB-0090-archive-history-and-paging/contract.md`
- 结论：归档从「只写不读」变成可查询——记录带上 actor / subject / place 身份三元组（格式 v1 → v2，旧文件一律拒绝），旁挂每 256 条一块的索引，`ArchiveFile::page_before` 能按 `(tick, sequence)` 降序往回取页；`event_feed` 在活日志翻完后继续向归档要页，于是界面上既有的「继续翻」能一路翻到世界的第一条事件。`ProjectionRequest` 的 wire 形状一个字未改。整仓门禁 `just verify` exit 0（189 段 / 3,443 passed / 0 failed / 9 ignored，比 JOB-0089 的 3,436 多 7 条 = 归档 4 条 + 投影 3 条）。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/world-store/src/archive.rs` | 整篇重写（约 60.6 KB）：`FORMAT_VERSION 1 → 2`、`ArchivedIdentity{actor, subject, place}`、`IndexEntry` + `narrative-archive.idx` 块索引（增量写 + 缺失/损坏重建）、`ArchiveFile::page_before`、新错误变体 `UnsupportedFormat{found, supported}`；测试 8 → 12 条 | 归档是历史的最老部分，原来只有 `read_all`，写得进去读不回来 |
| `crates/world-store/src/layout.rs` | 新增 `WorldPaths::archive_index()` | 索引与归档同目录，路径只在 `world-store` 决定 |
| `crates/world-store/src/lib.rs` | 导出 `ArchivedIdentity` / `IndexEntry` / `BLOCK_RECORDS` / `INDEX_FILE` 等 | 上层要给记录填身份 |
| `crates/world-sim/src/retention.rs` | `archived_record` 填 `identity: ArchivedIdentity { actor, subject, place }` | 没有身份三元组，最老的历史读得出来却显示不出来 |
| `crates/app-api/src/projection.rs` | 新增 `pub trait EventHistory`（`older_than`）与 `projection_query_with_history`；`event_page` 在活日志没翻满时向归档要 `need + 1` 条；新增 `archived_row`；计数缝搬进新函数，旧入口保持一行转发 | 投影必须保持纯函数：归档由宿主递进来 |
| `crates/app-api/src/workspace.rs` | `project()` 只在 `event_feed` 视图打开归档并当 `&mut dyn EventHistory` 传下去；新增 `open_event_archive`（`NotFound` → `Ok(None)`，其它 IO 错误 → `INTERNAL`） | 归档路径需要 `data_dir` + `world_id`，只有宿主同时握着两者 |
| `crates/app-api/src/lib.rs` | 再导出 `EventHistory` / `projection_query_with_history` | 宿主与测试用 |
| `crates/app-api/tests/projection.rs` | 新增 3 条测试 + 4 个辅助（临时归档、翻完全部页、坏归档） | 钉住「活日志 + 归档」拼接的行序与字段 |
| `docs/09-open-decisions.md` | 决策表加 OPEN-28 一行 + 新 §2.5「归档升到 v2，旧文件一律拒绝，不做迁移」 | 格式变更是要有人签字的那类事 |
| `docs/07-studio-ui-and-projection.md` §4.1 | 新增一条：`event_feed` 的下界是世界第一条事件，投影在活日志翻完后继续向归档要页，请求形状不变 | 语义扩展必须写进投影协议 |
| `docs/03-implementation-plan.md` | JOB-0089 两行之后加 JOB-0090 两行 | 惯例 |
| `README.md` | 在 JOB-0089 叙述段与「下一批优先级」之间加 `### 编年史现在翻得到世界的第一条：归档有索引了（JOB-0090，2026-11-22）` 七段 | 惯例 |
| `jobs/JOB-0090-archive-history-and-paging/{contract,verification}.md` | 新建 | 惯例 |

## 3. 实测证据

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---|---|---|
| `cargo test -p world-store archive` | exit 0 | 12 passed / 0 failed（原有 8 条适配 + `every_actor_and_place_shape_survives_a_round_trip`、`a_version_one_file_is_refused_rather_than_guessed`、`page_before_walks_backwards_across_blocks_and_then_stops`、`a_missing_or_corrupt_index_is_rebuilt_from_the_archive`） | Windows 11 x64，debug |
| `cargo test -p app-api --test projection` | exit 0 | 24 passed / 0 failed（原 21 + 3） | 同上 |
| `cargo test -p app-api` | exit 0 | 全部通过 | 同上 |
| `cargo clippy -p world-store -p world-sim -p app-api --all-targets` | exit 0 | 无 warning（第一轮死在 `manual_is_multiple_of` 两处、第二轮死在 `needless_option_as_deref` 一处，均已修） | clippy 1.96 |
| `just verify` | exit 0 | 189 段 / **3,443 passed** / 0 failed / 9 ignored；contracts **27**；studio **79 文件 / 1,161**；python **689 passed in 14.90 s**；`setup-check / check-generated / check-boundaries / check-assets` 全 OK；`kernel-vectors: OK (3418 bytes, 44 vectors)`；`world-golden: 234 vectors, 33 archetype/seed worlds` 零 diff；`ui-class-check: OK (858 css classes, 736 jsx tokens, 0 orphans, 0 dead blocks)` | 日志 `.tmp/verify-0090b.log`（4,700+ 行，末行 `VERIFY_EXIT=0`） |
| `just test-replay` | exit 0 | `session_persistence` **16 passed**；`worldctl golden` **4 passed**；末行 `REPLAY_EXIT=0` | 日志 `.tmp/replay-0090.log` |

### 归档格式与索引（实现事实，便于复现排查）

- 文件头仍是 70 字节：`world_id(16) + through(4) + digest(32) + records(8) + magic/version`（`MAGIC = "WCARCH01"`、`FORMAT_VERSION = 2`）。
- 记录编码（v2）：`sequence u32 LE` → `tick u64 LE` → `kind_len u32 + kind` → `actor_tag u8 (+ `u16` 或 16 字节)` → `subject 16 字节 LE` → `place_flag u8 (+ 16 字节)` → `payload_len u32 + payload`。
- 索引文件 `narrative-archive.idx`：头 38 字节（`INDEX_MAGIC "WCARCHIX"` + `version u16` + `world_id 16` + `block_records u32` + `records u64`），之后每条入口 20 字节（`first_sequence u32 + first_tick u64 + offset u64`）。
- `page_before` 用 `partition_point` 定位起始块，往前逐块 `read_range` 解码，块内反向、过滤 `(tick, sequence) >= before`，凑满 `limit` 即返回；结果降序。

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| CAP-022（编年史投影） | 下界从活日志第一条延到世界第一条 | `event_feed_pages_past_the_live_log_into_the_archive`：无归档 4 行收尾；有归档 9 行，全序列 `("2500","3"),("2500","2"),("2500","0"),("2490","1"),("500","104"),("400","103"),("300","102"),("200","101"),("100","100")` |
| 归档行与活日志行同形 | 字段一致 | `an_archived_row_renders_the_same_fields_as_a_live_one`：tick 100 / kind `being.born` / summary `being.born by system:1` / place_name `River Camp` / subject base32 |
| 归档读坏不得静默收尾 | 报 `INTERNAL` 且 message 含 `archive cannot page history` | `a_broken_archive_is_an_error_not_an_early_end_of_history`（`BrokenArchive` 返回 `ArchiveError::BadMagic`） |
| 旧格式拒绝而非猜测 | `UnsupportedFormat{found:1, supported:2}` | `a_version_one_file_is_refused_rather_than_guessed`（手写 v1 头） |
| 索引是派生数据 | 删掉/写坏都能重建且页相同 | `a_missing_or_corrupt_index_is_rebuilt_from_the_archive` |
| 三种 actor / place 形状 | 逐字段往返 | `every_actor_and_place_shape_survives_a_round_trip`（user 无 place / system+region / entity+location） |
| 界面可达性 | 无需改界面：`useProjectionPanel.ts:100-154` 的 `more` 模式用 `nextCursorOf(current)` 取下一页；`EventFeedPanel.tsx:137` 渲染 `PanelPager` 的「继续翻」 | 代码路径核对；studio 79 文件 / 1,161 条零变化 |

## 5. 确定性和恢复

- Golden/hash：`kernel-vectors` 44 向量、`world-golden` 234 向量（33 个 archetype/seed 世界）零 diff——本批不碰 RNG、tick 顺序与快照编码。
- 回放：`just test-replay` exit 0——`session_persistence` 16 passed、`worldctl golden` 4 passed；归档不参与回放哈希，所以本批的格式变化不影响重放确定性。
- 存档 round-trip：归档 12 条测试覆盖空载荷、64 KiB 大载荷、乱序拒绝、跨世界拒绝、截断、水位线、索引重建；快照与 SQLite 索引未改。
- 故障注入：本批未跑 `just test-fault-injection`（归档不在保存事务的崩溃窗口里——它在 `saves/sqlite.rs` 写完快照后单独 `append` + `sync_all`；这与既有行为相同）。
- 未覆盖的边界：真实世界跑满保留窗口后「活日志恰好翻完、归档接手」的端到端场景（测试用 9 条合成语料覆盖顺序与字段，但没有真实 10,000 tick 世界的归档）。

## 6. 偏差

- 与 contract 的范围偏差：两处**收窄**，不是扩张。(1) 原计划「解冻 `docs/05` §5.3 请求形状」，落码时确认游标 `Continuation::Event{tick, sequence}` 已足够表达「从归档哪一条往下翻」，于是 `ProjectionRequest` / `EventRow` / `ProjectionPage` 一字未改，`bindings.ts` 无 diff；(2) 索引没有做「追加时也维护已存在的旧索引」之外的复杂一致性协议，而是把它定义为派生数据，读时校验条数与头不符即重建。
- 为什么：改 wire 形状会让 `packages/contracts` 的生成物、冻结视图清单与界面同时漂移，而收益（同样的翻页能力）并不存在。
- 对架构/依赖/数据格式的影响：归档文件格式 v1 → v2（`docs/09` OPEN-28 记录）；无新依赖；`world-store` 仍是全仓唯一持文件句柄的 crate。
- 谁批准：用户 m03933 明确批准 JOB-0090 并接受「为翻全量历史可以正式解冻 §5.3」；落码证明了不需要解冻，属对用户授权的更窄实现。

## 7. 未验证与风险

- 未运行项及原因：`just test-fault-injection` / `test-population` / `test-e2e` 未跑——本批不动 tick 顺序、人口与经济系统、宿主进程模型；`just verify` 已覆盖内核向量、金样、边界、资产、lint 与全部工作区测试。真实 Tauri 宿主里对着活世界翻最老历史未跑（本机没有安装包运行环境时只做了代码路径核对）。
- 推断项：「界面无需改动即可翻到归档」是代码路径推断（`PanelPager` → `loadMore` → `useProjectionPanel` 把 `next_cursor` 当 `cursor` 发回），没有在浏览器里对着真实世界点到底。
- 已知风险：
  1. **v1 归档的世界会报 `INTERNAL`**。全盘只有 `.tmp/demo-data/worlds/4e33382bb1348449683ff3ea3a67b8f3/narrative-archive.bin`（338,711 B）与 `.tmp/money-check/w1/narrative-archive.bin`（279,532 B）是 v1，都是开发产物，可删可重建；没有真实用户存档。删掉归档后世界从活日志继续积累，已归档的最老历史会丢。
  2. 归档一条记录未压缩（约 60–100 B），万亿条即 60–100 TB；这是存储引擎问题，不在本批。
  3. 索引与归档不是原子写入的两个文件：崩在「归档已 sync、索引未写」之间，下次读会重建索引（正确）；崩在索引写一半，`read_index` 的长度/递增校验会拒绝并重建（正确）。但若归档本身写一半，`read_all`/`page_before` 报 `ShortFile`——与 v1 行为相同，不新增窗口。
  4. `page_before` 在 `before` 很靠前时要逐块解码，页大小 500、块 256 条，最坏跨 2 块，实际开销可忽略；但如果将来把 `BLOCK_RECORDS` 调大，需要重钉这条。

## 8. 安全与性能

- 权限面：无变更。归档路径仍由 `WorldPaths::under_data_dir` 唯一决定，不接受来自 UI 的路径。
- 资源上限：`page_before` 的 `limit` 由投影的 `effective_limit`（页 100、上限 500）约束；索引是 `Vec<IndexEntry>`，每 256 条 20 字节，100 万条归档仅 78 KB 内存。
- 性能：块索引把「取一页历史」从 O(文件大小) 降到 O(块数定位 + 至多两块解码)。本批没有设硬性能门禁——归档页只在活日志翻完后才被访问，活日志正常有几千条，用户点到底才会触达。
- 数据完整性：记录的 chain digest 仍逐条累加并写进文件头，`verify` / `load_verified` 行为未变。

## 9. 关闭

- 关闭时间：2026-11-22
- 绑定提交：`795065b（14 个文件，+1333 / −74（14 files changed, 1333 insertions(+), 74 deletions(-)））`
- 遗留项：v1 → v2 迁移；归档压缩；万亿条的分层存储（换引擎不换语言）；真实 Tauri 宿主里翻最老历史；「按时间窗/地点查历史」若要做，在 `EventHistory` 上加方法即可。
