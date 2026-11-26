# JOB-0109 验收记录：器物履历

## 1. 交付身份

- 工单：JOB-0109（按实体查履历，并让器物可以点开）
- 回滚点：`a03251c`（JOB-0107 的绑定提交）
- 实现提交：见第 8 节

## 2. 已实测

### 2.1 交付物

| 文件 | 改动 |
| --- | --- |
| `crates/app-api/src/history.rs`（新，1,044 行） | `HistoryRequest`、`EntityHistoryRow`、`EntityHistoryDto` 三个 DTO；三条来源合并；三个原因码；9 条单测 |
| `crates/app-api/src/workspace.rs` | `EntityHistoryAnswer`、`Workspace::entity_history`、`Command::EntityHistory`、`serve` 分支 |
| `crates/app-api/src/state_view/material.rs` | `MaterialEntityRow`、`LocationMaterialRow.entities`（逐件器物，可直接拿去查履历） |
| `crates/app-api/src/projection.rs` | `validate_world_id` 提为 `pub(crate)` 供复用 |
| `apps/studio/src-tauri/src/lib.rs` | `entity_history` 命令、`history_request`、`call_entity_history`、注册表测试同步 |
| `apps/studio/src/state/history/client.ts`（新，360 行） | 命令常量、解码器、原因码文案 |
| `apps/studio/src/map/EntityHistoryPanel.tsx`（新，182 行） | 履历面板：标题、逐行、两种空态 |
| `apps/studio/src/map/LocationInterior.tsx` | 居民与器物两处「看履历」入口 + 器物 Section |
| `apps/studio/src/map/MapSection.tsx`、`map.css` | 接线与样式 |
| `tools/dev/contracts-gen/src/main.rs`、`packages/contracts/**` | 导出类型 102 → 106 |
| `jobs/JOB-0109-entity-history/contract.md` | 本单契约 |

### 2.2 三条数据来源

| 来源 | 内容 | 行的标记 |
| --- | --- | --- |
| 内存事件 | `Narrative::events` 里 subject 等于该实体的事件 | `source = live`，带 tick 与 sequence |
| 归档 | 更早的、已归档事件，顺序扫并按 subject 过滤，单次最多 4096 条 | `source = archive` |
| 状态事实 | 目前只有建筑落成（`Structure::built_at`） | `source = state`，`sequence = null` |

常量：`DEFAULT_HISTORY_LIMIT = 100`、`MAX_HISTORY_LIMIT = 1000`、`ARCHIVE_SCAN_LIMIT = 4096`、`ARCHIVE_PAGE = 256`、`ORDER_NEWEST_FIRST = "newest_first"`。

### 2.3 原因码

| 原因码 | 场景 |
| --- | --- |
| `invalid-entity-id` | 实体 id 不是合法 base32 |
| `unknown-entity` | id 合法但世界里没有这个实体（**明确报错，不返回空数组**） |
| `limit-out-of-range` | `limit` 为 0 或大于 1000 |

### 2.4 单测

`cargo test -p app-api` — 全部 ok（`history::tests` **9 passed**、`state_view` **23 passed**）。

| 测试 | 断言 |
| --- | --- |
| `events_come_back_newest_first_with_chinese_kind_names` | tick 倒序 `[30,20,10]`、种类有中文名、`order == newest_first` |
| `an_absent_entity_is_a_reason_code_not_an_empty_history` | 不存在的实体给 `unknown-entity`，不是空 rows |
| `a_malformed_entity_id_has_its_own_reason_code` | `""`/`"nope"` 给 `invalid-entity-id` |
| `limit_at_the_edges_is_rejected_and_one_row_still_reports_truncation` | `0`/`1001` 拒绝；`1` 时 `truncated == true`；省略时 `limit == 100` |
| `every_dto_rejects_unknown_fields` | 三个 DTO 各塞一个多余字段都被拒 |
| `a_parcel_with_no_recorded_past_says_so_in_chinese` | 地块 0 行、`coverage == partial`、notes 说明物质层没落盘 |
| `a_finished_structure_yields_a_state_row_without_a_sequence` | 落成建筑给 `state.structure_built`、`sequence == null`、`source == state` |
| `archive_rows_are_kept_only_when_they_belong_to_the_entity` | 只留主体匹配的归档行，且真的翻了第二页 |
| `a_missing_archive_is_reported_rather_than_silently_dropped` | 归档缺失时 `coverage == partial` 且 notes 说明 |

前端：`apps/studio` **83 文件 / 1,224 条**（`EntityHistoryPanel` 5 条、`LocationInterior` 新增 4 条）；`packages/contracts` **27 passed**；`contracts-gen` **6 passed**；宿主 `cargo test --lib` **42 passed**。

### 2.5 零重钉

| 金样 | 结果 |
| --- | --- |
| `kernel-vectors --check` | **OK 4,086 B / 50 向量零 diff** |
| `world-golden --check` | **234 向量 / 33 世界零 diff** |
| 冲突集 | **不变**（726 → 733 是 JOB-0110 的消费系统声明变化，本单没动系统） |
| 物化哈希、schema、系统数、六组对照 | 全部不变 |

### 2.6 四条门禁

四条门禁都是在 **0109 与 0110 同时在同一个工作树里** 的状态下跑的（两单合并验证，未分树），结果如下：

| 门禁 | 结果 |
| --- | --- |
| `just verify` | **exit 0**：189 段 / **3,605 passed** / 0 failed / 9 ignored；contracts 27；studio 83 文件 / 1,224 条；python 689 in 26.97s；ui-class 904 css / 783 jsx（0 orphans / 0 dead blocks）；kernel-vectors 4,086 B / 50 向量（零 diff）；world-golden 234 向量 / 33 世界（零 diff） |
| `just test-population` | **exit 0**：9 段 / **21 passed**（各段耗时合计约 85.8 s） |
| `just test-replay` | **exit 0**：2 段 / **20 passed**（16 + 4） |
| `just test-e2e-rebuild` | **exit 0**：`E2E SMOKE: PASS exe=studio-host.exe ready_in=0.66s`，`list_worlds` 往返一次，干净退出 |

注：`just verify` 的「N 段」是日志里所有 `test result:` 行求和；3605 相对 JOB-0107 的 3586 增加 19 条 = 履历 9 条 + 物质读模型新增 2 条 + 宿主/契约侧若干（宿主单测不进 cargo 段）。

## 3. 推断（未直接测量）

- 推断一：归档扫描顺序与事件写入顺序一致，所以「从新到旧扫、攒够就停」得到的行集与全量扫描的前 N 条相同。依据是归档块按 `(tick, sequence)` 单调索引，但**没有做全量与增量对拍测试**。
- 推断二：`entities` 的固定顺序（地块→建筑→田块→畜群→矿脉→载具，同种按 id 升序）足以支撑界面稳定，不需要额外排序键。
- 推断三：物质实体履历为空不是本读口的缺陷，而是内核结构决定的（见 §4）。

## 4. 未验证与取不到的部分（如实记录）

- **物质层没有时间线**：内核 `Mutation::AppendEvent` 会拒掉 subject 不在 `WorldState::has_entity` 里的事件，而 `has_entity` 不含物质六张表；十个物质系统也一条事件都不发。所以地块/建筑（除落成）/田块/畜群/矿脉/载具的履历**结构上必然接近空**。本单没有为凑数编造任何一行。
- 没有分页游标：只有 `limit + truncated`。
- 没有按种类或时间段过滤。
- 没测真实 WebView 里点开履历的交互效果。
- 没测归档超过 4096 条时的表现（只有 `coverage = partial` 的单元断言）。

## 5. 偏差

1. **器物只在地点面板里可点**，物质总览页仍是聚合视图（`MaterialPanel.tsx` 没改成可点）。
2. **`projection.rs` 的 `place_name` 没改**：它在查不到时拿 id 冒充名字，与本单「取不到给 null」的承诺冲突，所以履历自带 `place_display`，没去动公共函数的既有输出。
3. **前端解码不深校验 `entities`**：`state/client.ts` 只校验八张表与十三项总量，`LocationInterior` 容忍旧宿主缺字段（向后兼容，不是漏改）。
4. **原因码没新增 `ErrorCode` 变体**：十个 `ErrorCode` 是冻结的契约，所以复用 `INVALID_ARGUMENT` 并带 `reason` 明细。

## 6. 剩余风险

- 用户点开地块看到「还没记到它做过什么事」的落差；这句话是对的，但体验上是空的。
- 归档扫描是 O(扫过的条数)，上限 4096 条是硬编码的。
- 履历的「地点」只是事件发生地，不代表「这件东西经历过」，恒定 note 已写明。

## 7. 复核入口

- `crates/app-api/src/history.rs` 的模块文档与三个原因码。
- `crates/app-api/src/state_view/material.rs` 的 `entities` 排序。
- `apps/studio/src/map/EntityHistoryPanel.tsx` 的两种空态文案。

## 8. 绑定

| 项 | 值 |
| --- | --- |
| 实现提交 | `08d56b3f94fedadd8d468ce680772fadcd4974b0`（JOB-0109：一件东西也记得自己做过什么） |
| 绑定提交 | 本文件所在提交 |
| 回滚点 | `a03251c`（JOB-0107 的绑定提交） |

一句话结论：**器物可以被点开、被追问**，读口把三条来源如实合并并按 tick 倒序给出，「取不到」与「没记到」说的是两句不同的话；物质层当前确实没有落盘时间线，这一点写进了返回值和界面，没有编造任何历史。

说明：本单与 JOB-0110 在同一工作树里合跑四条门禁（见 §2.6），因此门禁数字是两单共同的结果；单看本单的落点，是 app-api 加一个只读读口、物质读模型加 entities、前端加履历面板，四个金样与六组对照一位未动。