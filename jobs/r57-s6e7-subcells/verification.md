# R57 验证：S6-E7 子格结构

- job_id: `r57-s6e7-subcells`
- 状态: passed
- 日期: 2026-11-30
- 依据: `contract.md`、`docs/14` §5.1、`docs/15`、`jobs/grid-audit-v2/verify-grid-audit.mjs`

## 1. 已实测

### 1.1 CSV 结构

`node jobs/r57-s6e7-subcells/add-subcells.mjs`：

```text
wrote 144 cells, 16 columns
```

- `docs/15-144-grid-audit.csv` 145 行（表头 + 144 格），每行 **16** 字段；
- 表头第 16 列为 `subcells`，与 `docs/14` §5.1 逐字一致；
- 只有 `S6-E7` 的 `subcells` 非空，值：

```text
E7a 人口率:D2;E7b 命理寿命:D2;E7c 性别与祖德:D2;E7d 婚姻与家庭:D2;E7e 疾病与健康:D2
```

- `S6-E7` 的 `project_level=D2`，等于五个子格最低等级；其余 143 行 `subcells` 为空；
- `S6-E7` 的 `updated_on` 改为 `2026-11-30`；`gap` 与 `next_batch` 事实未改（`next_batch` 仍是
  历史的 `R30/R31`，本批不伪造后续批次号）。

### 1.2 审计

`node jobs/grid-audit-v2/verify-grid-audit.mjs`，输出见 `grid-audit.txt`：

```text
[PASS] 1c-subcells 只有 S6-E7 有 5 个子格，格式正确且整格 D2 = 最低子格等级
...
project_level 分布：{"D1":63,"N/A":44,"D2":36,"D3":1}
合计：PASS 16 / FAIL 0
```

新增的 `1c-subcells` 检查四件事：只有 `S6-E7` 非空、`E7a`–`E7e` 五个 id 与名称齐全、等级只取
`D1/D2/D3`、整格等级等于最低子格。`6-evidence-paths` 仍 565 处指针全部有效；`7-d3-evidence` 仍
只认 `S6-E3` 一个 D3。

### 1.3 文档

- `docs/14` §5.1 列定义改为 16 列，并补“`subcells` 格式 + 整格取最低子格”规则；§5.3 审计条数
  改为 16 PASS / 0 FAIL。
- `docs/13` 加 R57 小节，顶部状态改 R0–R57（R58 另加）。
- `docs/16` 加 R57 队列条，更新到 R57。
- `docs/18` §3.2 从“等矩阵结构决策”改为“R57 已落地结构”；§5 第 2 条同步。
- `jobs/r41-d3-s6e3/s6-e7-split-proposal.md` 顶部加“已被 R57 采纳”的指针，原文不改。
- `README.md` / `AGENTS.md` 追加 R57 段。

## 2. 推断

- 子格结构只改矩阵与审计，不改 `S6-E7` 整格等级；在 E7a/E7e 的 D3 证据落地前，整格必须保持
  D2。这是 `docs/14` §5.2 的口径，不是本批实测。
- 五个子格当前都 D2：E7a 有 UN WPP 2024 瑞士 ASFR 与真实世界回放但缺多 seed 多年；E7b/E7c/E7d
  是作者规则；E7e 的 CFR/MMR/NMR 仍是手设参数。详见 `jobs/r41-d3-s6e3/s6-e7-split-proposal.md`。

## 3. 未验证 / 未做

- **未跑世界**：本批不动代码、schema、快照、RNG、命令、UI，不需要真实世界读数。
- **未跑全量 `cargo test`**：R57 是文档/CSV 变更，不触碰 Rust；全量由 R56 门禁统一核验（见
  `jobs/r56-folded-window-index/verification.md`）。
- **未升 D3**：E7a 的“8 seed × 10 年、28 人与 1000 人两档”回放未做；E7e 的真实年龄别
  CFR/MMR/NMR 未接；E7c 的性别比 105:100 是否对齐未决。
- **未改 `S7-E7`**：文明层文明法仍是整格 D2，不参与本次子格拆分。

## 4. 偏差与剩余风险

- 偏差：`S6-E7` 的 `next_batch` 仍是 `R30/R31`，没有改成未来的 E7 批次号。这是有意保留历史字段，
  避免台账出现未立项的批次；`updated_on` 已反映本次结构变更。
- 风险：`subcells` 是自由文本列，审计只校验 `S6-E7` 的固定格式；如果以后给其他格加子格，必须
  同步扩展 `1c-subcells`，否则新子格不会被最低值规则约束。
- 风险：子格等级与整格等级目前只靠 `1c-subcells` 的“最低值”检查；没有校验子格自身的证据列，
  子格 D3 仍需沿用整格的五列 D3 证据包口径。
