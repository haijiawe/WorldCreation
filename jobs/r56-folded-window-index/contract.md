# R56 折叠窗口扫描改二分

- job_id: `r56-folded-window-index`
- 状态: passed
- owner: dev-agent
- 开始: 2026-11-30
- 设计格: 无新增；`S6-E10`/`S6-E11` 仍 D2，本批只修 R55 留下的扫描成本
- CAP: 无新增

## 目标

`Narrative::folded_events_since` 当前对 `history` + `events` 做全量线性过滤。R55 把它接进
`PolitySystem` 与 `OpinionSystem` 的日频窗口后，十年世界每天都要扫几十万条历史。把起点改为
二分查找，只遍历窗口内的事件；行为、顺序、边界与 R55 完全一致。

## 非目标

- 不改 schema、快照、归档格式、`history` 的内容或 `folded_events()`。
- 不新增系统、命令、DTO、UI。
- 不把 `S6-E10`/`S6-E11` 升 D3；不声称十年性能已达标，只证明扫描复杂度从 O(全历史) 降到
  O(log n + 窗口大小)。
- 不改 `remember_archive` 的“按序号追加”契约。

## Owned paths

- `crates/world-sim/src/state.rs`
- `crates/world-sim/src/retention.rs`（只加等价性测试）
- `docs/13-world-engine-core-rewrite.md`、`docs/14-execution-spec-v2.md`、`docs/16-remaining-work-queue.md`
- `AGENTS.md`、`README.md`
- `jobs/r56-folded-window-index/**`

## 验收

1. 等价性测试覆盖：起点早于全部事件、正好落在 history/live 边界、落在窗口中间、晚于全部事件；
   返回顺序仍是序号升序。
2. `cargo test -p world-sim --lib retention` 与 `polity_system`/`opinion_system` 定向测试通过。
3. 28 人一年 `3c35c000…`、1000 人 1,000 tick `d56a88d5…` 与 R55 逐位相同。
4. 六臂六条 `state_hash` 与 R55 逐位相同（`e5729176` / `ec4eaf57` / `014663d3` / `eb9f7123` /
   `a606e5c0` / `9abc1b6d`），计数/逐地点/粮食/运输不变。
5. 全量、fmt、clippy、格审计通过；`verification.md` 记录实测、推断、未验证与偏差。
