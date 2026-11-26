# 契约：R2 · 144 格审计矩阵（带代码证据的实际矩阵）

## 1. 本批要回答的问题

设计包 `docs/design/world-engine-20261124/设计矩阵.csv` 给出 144 格计划（8 尺度 × 18 系统），回答"当初打算做到什么程度"。
它没有回答"现在代码里实际是什么"。本批把计划矩阵变成**逐格可点击的实际矩阵**：每格给出 d_level、文件:行号级代码证据、数据证据、缺口和下一批。

## 2. 归属

- 批次目录：`jobs/r2-144-grid-audit/`（新批次命名规则，不带 `JOB-` 前缀）。
- 对应 `docs/13-world-engine-core-rewrite.md` §7.1 R2 的"设计账"一项。
- 设计格：本批**不实现**任何系统，只登记 S0–S7 × E0–E17 共 144 格的实际证据。

## 3. 允许修改的路径

| 路径 | 用途 |
|---|---|
| `docs/15-144-grid-audit.csv` | 本批唯一产出（144 数据行 + 表头） |
| `jobs/r2-144-grid-audit/contract.md` | 本文件 |
| `jobs/r2-144-grid-audit/verification.md` | 收口记录 |
| `jobs/r2-144-grid-audit/evidence/**` | 验证脚本的真实输出 |
| `.tmp/**` | 临时脚本与中间产物（不入选） |

## 4. 明确不改的路径

`docs/design/**`（设计包原件只读）、`docs/13-world-engine-core-rewrite.md`、`crates/**`、`tests/**`、`apps/**`、`packages/**`、`services/**`、`Cargo.toml`、`justfile`、`AGENTS.md`、其他任何 `docs/*.md`。**生产代码零改动。**

## 5. 列定义

`scale_id,scale,system_id,system,status_code,d_level,code_evidence,data_evidence,gap,next_batch`

- 前 5 列从设计包 CSV 逐行照抄，顺序照抄，不增删格。
- `d_level` ∈ {`D1`, `D2`, `D3`, `缺`, `N/A`}，是**实际代码状况**，不是设计包 `D`/`P` 的转写。
- `code_evidence`：`文件:行号`，多条用分号；判 `缺` 时为空。
- `data_evidence`：真实数据/校准证据；没有写 `无`，不留空、不编。
- `gap`：一句话说清还差什么；`N/A` 格照抄设计包 note 的不适用理由。
- `next_batch` ∈ {`R3`,`R4`,`R5`,`R6`,`R7`,`后续`,`-`}，取自 `docs/13` §7 的批次计划。

## 6. 判定标准（写死在契约里，避免事后放宽）

- `D3`：代码 + 真实数据校准 + 回放三件套。**本批要求全仓 D3 = 0**；判出任何一格必须单独举证。
- `D2`：有代码、有参数、有失败路径、有测试（测试文件或内联 `#[cfg(test)]`）。
- `D1`：只有字段/卡片/UI/单测，或机制明显不完整。
- `缺`：该尺度下这一格没有对应实现。
- `N/A`：设计包标 N/A 且理由成立。

## 7. 验收标准

1. 144 数据行 + 1 行表头；`scale_id × system_id` 与设计包逐格一致（脚本比对）。
2. `code_evidence` 中每个 `文件:行号` 经脚本验证存在（文件存在、行号在范围内、非空行）。
3. `d_level` 仅 5 种取值，分布写进 `verification.md`。
4. `D3` 为 0。
5. `data_evidence` 无空格子。
6. 生产代码零改动。

## 8. 回滚

删除 `docs/15-144-grid-audit.csv` 与 `jobs/r2-144-grid-audit/` 即完全回滚；不触碰任何生产文件。

## 9. 约束

- 不运行 `just`（本机无 PowerShell 7）；`cargo` 命令上限 2 次，本批实际 0 次。
- 不新增依赖；不跑 release 构建、不跑 `cargo test --all-targets`。
