# R40 欠账清账：R12/R13 收口、文档基线与六臂重钉

- 状态：进行中（2026-11-30）
- 上游：R38（schema 33）、R39（`S6-E3` 回放证据）
- 依赖 job / 外部决策：无。本批只做复核、文档与基线重钉，不改任何裁决
- 对应 `CAP-*`：不新增 CAP；收口 `CAP-050`（人口动态）的历史证据链
- 目标 D 级：不变（`S6-E7` 仍 D2）

## 1. 范围

### 做

1. **`just test-population` 六臂重钉**：R35（`CityReference.utc_offset_minutes`，schema 31→32）与 R38（`Physical.celestial`，schema 32→33）都改快照字节，六条 `state_hash` 必然换新，但 R35/R38 未复跑六臂。本批实测一次，**先逐位核对** `alive/births/deaths`、`deaths_by_location`、`grain_by_location`、`transport` 四项与基线一致，只重钉六条 `state_hash`，并在 `baseline.json` 的 `reason` 追加一段说明。**band 一个数不改**。
2. **R12 收口复核**：读 `jobs/r12-population-real-rates/verification.md`，逐项确认未达成项已被后续批次承接：性能 91.85 → R13 24.47 秒、分年龄生育形状 → R25、疾病/孕产妇/婴儿死亡 → R29、死亡归因 → R13 完整档案。在 `docs/13` 的 R12 段追加「收口复核（R40）」，状态从 `partial` 改 `passed`，剩余缺口转 `OPEN-44`。**不改 R12 的历史正文**。
3. **R13 收口复核**：补一次 debug 8,760 tick 实测（契约遗留「debug 未复测」），与 release `5ddcfcc0…` 对照；状态从 `partial` 改 `passed`，引用 R14 已关闭的 `OPEN-43`。
4. **`docs/14` 顶部状态行**：schema 31 → 33、测试基线 `205 段 / 4,002 passed / 9 ignored / 1 filtered`、R 批次到 R39。
5. **`docs/16`**：核对 HEAD、schema、测试基线、`just test-population` 状态描述。

### 不做

- 不改任何 `world-sim` / `world-domain` / `world-store` 裁决代码。
- 不放宽任何 band 或 tolerance；计数若变化，停下来查根因，不重钉。
- 不碰 R12/R13 的历史正文，只追加复核段。
- 不改 `docs/design/**` 与 `docs/03`。

## 2. 口径

| 项 | 口径 |
|---|---|
| 重钉前提 | 六臂 `alive/births/deaths`、逐地点死亡、逐市场粮食、运输四项与基线逐位一致 |
| 基线值 | `746/0/254`（trade_off）、`988/0/12`（其余五臂），R18 起沿用 |
| R12 收口范围 | 人口口径与出生/死亡参照；性能与分年龄生育按「已由 R13/R25 承接」记，不在 R12 名下 |
| debug 实测 | `cargo run -p worldctl` 8,760 tick，记录哈希与墙钟，不写性能声明 |

## 3. 允许修改的路径

- `tests/population/baseline.json`（只改 6 条 `state_hash` 与 `reason` 追加）
- `docs/13-world-engine-core-rewrite.md`（R12/R13 段追加复核，不改历史）
- `docs/14-execution-spec-v2.md`（只改顶部状态行）
- `docs/16-remaining-work-queue.md`
- `jobs/r40-ledger-cleanup/**`

## 4. 验收命令

- `just test-population` exit 0
- `cargo test --workspace --all-targets --no-fail-fast --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2`
- `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`
- `just check-generated`、`just check-repo-map`

## 5. 回滚

`git revert` 本批两个文件（baseline.json + 文档），无 schema 与代码变化。

## 6. 判定

六臂 exit 0 且计数逐位一致才算通过；只换哈希、不动 band。R12/R13 的 `passed` 是「范围收口」，不是「所有人口现实率问题解决」——剩余项必须写明转给 `OPEN-44`。
