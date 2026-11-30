# R42 取水许可裁决：OPEN-34 关闭

- 状态：进行中（2026-11-30）
- 上游：R9（8,000→13,699）、R11a/R11b（产流与降雨参照）、R41（基线收口）
- 依赖 job / 外部决策：无（裁决依据在仓）
- 对应 `CAP-*`：`CAP-016`（水）/ `CAP-031`（气候水文）；不新增 CAP
- 目标 D 级：不变（水账仍 D2）

## 1. 范围

### 做

1. **答掉 OPEN-34 的问题**：`watershed_cap_m3` / `watershed_share` 是实测还是业务约束。答案：**业务约束**，cap 有 1:1 量级参照的推导链，share 是 25 块均分的占位；两者都不是实测。
2. **修一处标签漂移**：`water.rs` 的 OPEN-34 报表测试里写死 `"默认许可 8000 m³/日"`，而常量自 R9 起是 13,699。改成读常量生成标签。
3. **重跑报表并留证**：`cargo test -p world-sim --lib a_full_year_reports_the_open_34 -- --nocapture`，把三档「约束前/约束后」原始输出存进 job。
4. **关闭 OPEN-34**：`docs/09` 的 OPEN-34 行改为「**已关闭**」，写明结论与证据位置。
5. **同步文档**：`docs/13` 加 R42 段与 R 表行；`docs/16` 基线一行；`AGENTS.md` §0 一句。

### 不做

- 不改 `DEFAULT_WATERSHED_CAP_M3_PER_DAY`（13,699）、`DEFAULT_SHARE_PPM`、`PER_CAPITA_ML_PER_DAY`、`AREA_BP_PER_ML_DAY` 任何一个数。
- 不改 `advance_day` 的取水/供水/漏损算法。
- 不声称水账升 D3：需求侧与 cap 都是量级参照，没有真实取水许可或灌区定额数据。
- 不做 UI 水账面板。

## 2. 裁决内容

| 参数 | 值 | 性质 | 推导/来源 |
|---|---|---|---|
| `watershed_cap_m3` | 13,699 m³/日 | **业务约束 + 量级参照** | 10 km² × 年径流 500 mm = 5,000,000 m³/年 ÷ 365 |
| `watershed_share` | 40,000 ppm（25 块均分） | **业务约束（占位）** | 没有真实水权制度，OPEN-35 同口径 |
| 人均生活用水 | 150 L/人/日 | 设计默认 | 本仓无真实用水统计 |
| 耕地需水 | 297,619 mL/bp/日 | 量级参照 | 71.43 m²/bp × 0.5 m ÷ 120 天 |

默认世界（1,000 人 + 14 块 2,000 bp 耕地）的日需求 = 150 + 14 × 595.24 = **8,483 m³/日** < 13,699，所以默认世界的 cap 不咬需求；只有单日产流低于取水需求时才会出现 `water.shortage`。

## 3. 允许修改的路径

- `crates/world-sim/src/water.rs`（只改报表测试的标签生成，不改常量与算法）
- `docs/09-open-decisions.md`（OPEN-34 一行）
- `docs/13-world-engine-core-rewrite.md`（加 R42 段与 R 表行；第 55 行补现状指针）
- `docs/16-remaining-work-queue.md`、`AGENTS.md`
- `jobs/r42-water-permit/**`

## 4. 验收命令

- `cargo test -p world-sim --lib a_full_year_reports_the_open_34` exit 0
- `cargo fmt --all -- --check`、`cargo clippy -p world-sim --all-targets -- -D warnings`
- `cargo test -p world-sim --lib` exit 0（改的是 lib 里的测试标签）

## 5. 回滚

只改一个测试标签 + 文档，`git revert` 无副作用。

## 6. 判定

OPEN-34 的结论是「业务约束，不是实测」，**不是**「补上了实测」。水账 D 级不动。若将来要升 D3，需要真实取水许可或灌区定额数据，另立批次。
