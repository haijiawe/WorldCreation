# R72 E7a 死因 × 年龄交叉账本 — 验证

> 契约：`jobs/r72-e7a-cause-age/contract.md`
> 日期：2026-12-01
> 状态：`passed`（交叉账本、16 世界取证、测试与门禁均已实测）
> 变更边界：只改 `crates/app-api/src/state_view/demography.rs`、`state_view/mod.rs` 的模块注记、本 job 目录与文档；不改 `WorldState`、schema 38、快照格式、`Fingerprint`、RNG、tick、系统调度、死亡概率、`AgingSystem`、Studio/DTO。

## 1. 结论

R72 把 R71 缺的“死因 × 18 年龄带”交叉补上了。对 `.tmp/r71/` 的 16 个十年世界只读 `worldctl info`，16/16 ok，逐世界 `cause_reconciled=true`、`natural_reconciled=true`、`unknown_death_causes=0`、`death_age_missing=0`。

合计仍是 **79,953.17 暴露人年 / 742 出生 / 941 死亡 / CBR 9.28‰ / 全因 CDR 11.76‰**。自然口径（只排除 `War`/`Exploration`）死亡 **607**、自然 CDR **7.59‰**；War 334 全部在千人档 seed 6/7。

自然死亡的年龄结构不成立：0–4 岁 4 人（0.95‰）、5–59 岁各带 0（60–64 仅 1 人，0.43‰）、70–74 14 人（4.66‰）、75–79 137 人（44.50‰）、80–84 254 人（111.27‰）、85+ 197 人（263.09‰）。用瑞士 2024 年龄别率乘本世界暴露人年，期望自然死亡 **413.26**，实测 **607**，**SMR 1.469**；75–79 / 80–84 / 85+ 分别是瑞士同带率的 1.85 / 2.36 / 1.84 倍，5–69 除 60–64 外全为 0。

**所以 E7a 仍 D2。** 合计自然 CDR 与瑞士 7.93‰ 只差 −0.34‰，但这是老年段过度死亡与中年段几乎零死亡相互抵消后的合计巧合，不能当作年龄别校准成立。R72 不自行升 D3，也不把瑞士年龄别率写进世界状态。

## 2. 实现

`crates/app-api/src/state_view/demography.rs`：

- `PeriodCauseRow`（`:79`）：`cause`、`code`、`deaths`、长度 18 的 `age_bands`。
- `PeriodView`（`:92`）追加 `natural_deaths`、`natural_cdr_per_1000_x100`、`unknown_death_causes`、`death_age_missing`、`deaths_by_cause`。
- `period_view`（`:284`）：对每条 `being.died` 按 subject 关联 `being.death_cause`，按 `Life.years` 归入 18 带；没有 `Life` 的死亡进 `death_age_missing`，没有可用原因的死亡进 `unknown_death_causes`，不伪造年龄或原因。
- `is_natural_cause`（`:469`）：计入 `Hunger`、`OldAge`、`Natural`、`Disease`、`Fate`、`Maternal`、`Infant`，排除 `Unknown`、`War`、`Exploration`。这是分析口径，不是医学死因分类。
- 对账式：`deaths == 死因合计 + 未知原因 + 缺年龄`；`natural_deaths == 18 带自然死亡合计`。

`crates/app-api/src/state_view/mod.rs:3` 只改 R72 模块注记。`worldctl info` 自动序列化新字段，没有改 CLI 参数、schema、快照或系统调度。

## 3. 测试与构建

- 新增 3 条单测（`demography.rs:820`、`:887`、`:927`）：交叉表按年龄带拆分并给自然率；未知原因/缺年龄对账；自然口径是分析约定而不是医学声明。
- 首版测试把 10 岁写成 5–9 带，实际 `band_index(10)=2` 即 10–14；改成 index 2 后通过。失败没有通过放宽断言绕过。
- `cargo test -p app-api --lib state_view::demography`：**11 passed / 0 failed**（`targeted-demography.txt`）。
- `cargo test -p app-api`：全绿，lib 368 passed，全部集成测试 0 failed（`test-app-api.txt`）。
- `cargo clippy -p app-api --all-targets -- -D warnings`：exit 0（`clippy-app-api.txt`）。
- `cargo build --release -p worldctl`：成功（`build-worldctl.txt`），取证用的 release 二进制包含新字段。

## 4. 16 世界取证

`collect-cross.mjs` 只对 `.tmp/r71/` 的 16 个世界各跑一次 `worldctl info`，不 tick、不 new、不删目录。`cross.json` 16 行，`collect.txt` 为 `{"ok":16,"total":16}`。

| 臂 | 世界 | 暴露人年 | 出生 | 死亡 | CBR | 全因 CDR | 自然死亡 | 自然 CDR |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| small-10y | 8 | 2,149.06 | 7 | 20 | 3.25‰ | 9.30‰ | 20 | 9.30‰ |
| thousand-10y | 8 | 77,804.11 | 735 | 921 | 9.44‰ | 11.83‰ | 587 | 7.54‰ |
| 合计 | 16 | 79,953.17 | 742 | 941 | 9.28‰ | 11.76‰ | 607 | 7.59‰ |

死因合计：War 334、Disease 5、Fate 598、Infant 4、Maternal 0；`334 + 5 + 598 + 4 = 941`，未知原因 0、缺年龄 0。War 的 334 人全部落在千人档 seed 6（124）与 seed 7（210）。

`cause-age.csv` 是死因 × 18 带矩阵；`aggregate.json` / `summary.md` 保存分臂与合计读数。

## 5. 瑞士 2024 对照

参照是 `crates/world-sim/tests/data/demography_switzerland_2024.json`（BFS 2024：CBR 8.7‰、CDR 7.93‰、出生预期寿命 84.2 岁；年龄别率来自 UN WPP 2024 瑞士 2024，男女两列取合计）。22 段到 18 段的合并权重显式写在 `reference-weights.json`：0–4 用 `0` / `1-4` 的 0.20 / 0.80，85+ 用 `85-89` / `90-94` / `95-99` / `100+` 的 0.63 / 0.29 / 0.075 / 0.005（2024 人口金字塔近似占比，只用于合并参照率，不进入世界状态）。

期望值用“本世界暴露人年 × 瑞士同带率”直接标准化，不做率平均：

| 口径 | 实测自然死亡 | 期望自然死亡 | SMR |
|---|---:|---:|---:|
| small-10y | 20 | 11.85 | 1.688 |
| thousand-10y | 587 | 401.42 | 1.462 |
| 合计 | 607 | 413.26 | 1.469 |

逐带比值（实测自然死亡率 ÷ 瑞士同带率）：0–4 1.32；5–9 至 55–59 全 0；60–64 0.08；65–69 0；70–74 0.33；75–79 1.85；80–84 2.36；85+ 1.84。明细见 `swiss-comparison.json` / `swiss-comparison.md`。

这组数只能得出一个结论：**合计自然 CDR 接近瑞士，但年龄别形状不成立**。当前自然死亡率由命理寿年主导，模型在中年段几乎不产生自然死亡，再把死亡集中到 75+；即使合计接近，也不能判 D3。

## 6. 门禁

- 全量：`cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1` **exit 0，207 段 / 4,161 passed / 9 ignored / 1 filtered**（`test-all.txt`；`test result: FAILED` 0 条）。R71 为 207 段 / 4,158 passed，本批新增 3 条。
- `just test-population`：**186.7 秒 exit 0**（`test-population.txt`）。六条 `state_hash` 与 R71 逐位相同：`e5729176…` / `ec4eaf57…` / `014663d3…` / `eb9f7123…` / `a606e5c0…` / `9abc1b6d…`；alive/births/deaths、逐地点死亡、粮食与运输均未变。
- `cargo clippy --workspace --all-targets -- -D warnings`：exit 0（`clippy-workspace.txt`）。
- `cargo fmt --all -- --check`：exit 0（`fmt-check.txt`）。
- `git diff --check`：exit 0（`git-diff-check.txt`；只有 `docs/16` 的既有 CRLF 提示）。
- `just check-generated` / `check-boundaries` / `check-repo-map` / `check-assets`：全部 exit 0（对应 `.txt`）。
- 144 格审计：`node jobs/grid-audit-v2/verify-grid-audit.mjs` **16 PASS / 0 FAIL**，分布仍是 **D1 63 / D2 36 / D3 1 / N/A 44**（`grid-audit.txt`）。`docs/15` 的 `S6-E7` 行已补本批代码/测试/数据/校准证据与行号，审计的 `6-evidence-paths` 首跑因测试证据文件没有行号失败，补 `targeted-demography.txt:4` 与 `test-app-api.txt:5` 后通过。

## 7. 边界与未决

- `natural` 是“非战争、非探险”的分析口径，不是医学分类；瑞士 CDR 含外部原因但不含战争，两边仍有小口径差。
- 回放仍只有 R71 的最近保存段（tick 78,840 → 87,600，`ticks_compared=8,760`），不是从创世重放 87,600 tick；R72 没有新增回放。
- 本批不改 `AgingSystem`，也没有把真实年龄别死亡路径写进默认世界。若 E7a 要走 D3，下一步必须先把真实年龄别死亡做成可回放机制（替换或混合命理寿元），这是核心设计决策，需用户裁定；不能靠继续调合计率。
- War 334 是否归 E7a、E7a 用全因还是自然口径，仍待用户裁定。E7e 仍 D2：缺年龄别 CFR/MMR/NMR 与真实疾病发生率。
- 16 个世界仍是 `.tmp/r71/` 的临时目录，不进入仓库；`run-matrix.mjs` 会删除该目录，不能误跑。

## 8. 回滚

删除 `jobs/r72-e7a-cause-age/`，还原 `crates/app-api/src/state_view/demography.rs`、`state_view/mod.rs` 与文档即可。本批不改世界状态与快照，`.tmp/r71/` 不受影响。
