# R44 契约：长跑内存与分层归档（OPEN-47，裁决型批次）

- 状态：待用户确认裁定（本批不写产品代码，只出证据与建议）
- 设计格：`S7/E2`（运行时与存档）、`S7/E4`（性能预算）
- 目标 D 级：不升 D 级（`CAP-047` 的归档能力不变）
- 关联：`docs/09` OPEN-47、`docs/15` §6（W3 克隆归因）、`docs/10`（快照与传输）、R30

## 1. 问题

`Narrative.history` 是归档镜像（`#[serde(skip)]`，加载时全量重建），30 多个折叠读取者
用 `folded_events()` 做全历史扫描。R30 用 28 人十年实测：归档 100,835 条 / 9.13 MB，
一次进程跑十年峰值 146.7 MB，分块跑十年峰值 48.5 MB。

OPEN-47 问两件事：长跑内存要不要有界、怎么有界；归档要不要分层（热/温/冷 +
跨段链 + `FORMAT_VERSION` 变更）。

## 2. 本批要做的

1. 用 R30 与 W3 的既有实测把内存归因写清楚：长跑峰值的主因是 `advance` 的
   `WorldState::clone()`，不是 `history`。
2. 给出三个候选方案的成本/收益，明确推荐与不推荐的理由。
3. 把建议写进 `docs/09` OPEN-47 与 `docs/13`，等用户拍板；**不擅自关闭**。

## 3. 明确不做

- 不改 `Narrative.history` 的类型或截断策略（截断会改变折叠结果、破坏 one-shot 与分块的哈希一致）。
- 不改快照格式、不升 `SchemaVersion`、不改 `FORMAT_VERSION`。
- 不动 38 处 `folded_events()` 读取者。

## 4. 验收

- 归因数据能从 `jobs/r30-multi-year/` 与 `jobs/w3-clone-attribution/` 直接查到。
- `docs/09` OPEN-47 状态改为「待确认裁定」，写明建议与剩余未知。
- 不产生代码改动，因此不触发全量门禁；`just check-repo-map` / `check-generated` 仍须 OK。

## 5. 回滚

无代码改动，回滚只需还原文档。
