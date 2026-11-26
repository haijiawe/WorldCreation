# grid-audit-v2 验证记录

status: ready
日期：2026-11-25

## 1. 验收命令与原文输出

```
$ node jobs/grid-audit-v2/verify-grid-audit.mjs
[PASS] 0-spec-line docs/14 §5.1 第 144 行 = "cell_id,scale_id,scale,system_id,system,design_status,project_level,code_evidence,test_evidence,data_evidence,calibration_evidence,replay_evidence,gap,next_batch,updated_on"（15 列）
[PASS] 1-header-verbatim 表头与 §5.1 原文逐字一致
[PASS] 1b-field-count 每行字段数：15（应为 15）
[PASS] 2-row-count 数据行 144
[PASS] 2b-cell-coverage 144 个 cell_id 恰好覆盖 S0-E0 … S7-E17，无重复
[PASS] 3-matrix-rows 设计矩阵数据行 144
[PASS] 3b-matrix-aligned 144 格 scale_id/scale/system_id/system/design_status 与设计矩阵逐行逐字一致
[PASS] 4-level-domain project_level 取值集合 = {D1, D2, N/A}，越界值：无
[PASS] 4b-no-que 「缺」出现 0 次（必须为 0）
[PASS] 5-evidence-no-empty code/test/data/calibration/replay 五列全部非空（缺证据的写 none）
[PASS] 6-evidence-paths 379 处 文件:行 全部存在且行号在范围内
[PASS] 7-d3-zero D3 格数 = 0
[PASS] 8-gap-actionable 144 个 gap 均非空且不含「待完善」类空话
[PASS] 9-na-consistent design_status=N/A 的 44 格正好对应 project_level=N/A 的 44 格
[PASS] 10-no-overclaim 无「没有 code_evidence 却判 D2/D3」的格

project_level 分布：{"D1":76,"N/A":44,"D2":24}

合计：PASS 15 / FAIL 0
```

退出码 0，15 项检查全 PASS，0 FAIL。原文另存于 `jobs/grid-audit-v2/evidence/verify-output.txt`。

## 2. §5.1 原文（逐字）

`docs/14-execution-spec-v2.md` 第 144 行：

```text
cell_id,scale_id,scale,system_id,system,design_status,project_level,code_evidence,test_evidence,data_evidence,calibration_evidence,replay_evidence,gap,next_batch,updated_on
```

## 3. 已实测

- 表头与 §5.1 第 144 行逐字相等，每行 15 字段。
- 144 行，cell_id 恰好覆盖 S0-E0 … S7-E17，无缺、无多、无重复。
- scale_id / scale / system_id / system / design_status 与设计矩阵 CSV 逐行逐字一致（含顺序）。
- project_level 取值集合 = {D1, D2, N/A}，无「缺」，D3 = 0。
- code/test/data/calibration/replay 五列无空格子。
- 379 处 `文件:行` 全部存在且行号在文件行数范围内（脚本逐个 stat + 计行）。
- 144 个 gap 均非空，且不含「待完善 / 待补充 / TBD / 待定 / 暂无 / TODO」。
- design_status = N/A 的 44 格与 project_level = N/A 的 44 格一一对应。

## 4. 分布统计

| project_level | 格数 | 占比 |
|---|---:|---:|
| D1 | 76 | 52.8% |
| D2 | 24 | 16.7% |
| D3 | 0 | 0% |
| N/A | 44 | 30.6% |

按尺度：S0 6D1/2D2/10N/A，S1 6/2/10，S2 7/2/9，S3 8/2/8，S4 9/2/7，S5 16/2/0，S6 12/6/0，S7 12/6/0。

## 5. 从 10 列到 15 列，新增了什么

| 新增列 | 数据来源 |
|---|---|
| cell_id | `S<scale>-E<system>` 由矩阵行列直接生成 |
| test_evidence | 证据源文件的 `#[cfg(test)]` 模块行，或 `crates/*/tests/*.rs` 首个 `#[test]` 行 + 函数名 |
| calibration_evidence | `crates/world-hydro/CALIBRATION.md`（只挂 E3 三格：S5/S6/S7） |
| replay_evidence | `just test-replay`（只挂 E13 八格） |
| updated_on | 2026-11-25 |

同时：`scale_id`/`scale`/`system_id`/`system`/`design_status` 改为从设计矩阵照抄，`status_code` 改名为 `design_status`。

`code_evidence` 在第二遍里从「只有机制入口」扩成三段：机制入口 + 参数常量 + 失败路径，24 个 D2 每格至少 3 条、最多 6 条证据，详见第 7 节。

## 6. 14 个原判「缺」的格

全部改判 D1（依据 `jobs/grid-mapping-ruling/ruling.md` §1 + §5.1 第 149 行「没有代码/测试证据的格只能 D1」）。其中 9 格补到了具体证据：

| 格 | code_evidence | gap |
|---|---|---|
| S3-E3 | celestial.rs:116（luminosity）、celestial.rs:122（flares） | 只有光度与布尔耀斑，无通量量级与气候耦合 |
| S3-E5 | celestial.rs:97（habitable_zone） | 有宜居带几何，无恒星尺度生态演化 |
| S4-E5 | celestial.rs:271（surface_pressure_atm） | 有大气成分与气压，无挥发分清单与磁场 |
| S5-E6 | cognition.rs:225、cognition_system.rs:93 | 无行星级聚合口径 |
| S5-E7 | population_system.rs:174、society.rs:419 | 无行星级聚合口径；有 population_total 世界口径 |
| S5-E8 | market_system.rs:80、economy.rs:74 | 无行星级聚合口径 |
| S5-E9 | logistics_system.rs:123、construction_system.rs:83 | 无行星级聚合口径；无供水/排水/电力网 |
| S5-E10 | law.rs:245、bureaucracy.rs:233 | 无行星级聚合口径 |
| S5-E11 | information.rs:169、culture.rs:358 | 无行星级聚合口径 |

剩下 5 格（S1-E1、S1-E2、S2-E5、S4-E3、S4-E4）确实一行代码都没有，code_evidence 写 `none`，判 D1，gap 写清缺什么（如 S1-E2「power_spectrum/primordial/density_field 全仓零命中」）。

## 7. D2 逐格复核（第二遍）

上一版交付时 24 个 D2 只是沿用旧判级，未逐格核对 §5.2 的四项。本轮补做，结论：**24 格全部保留 D2，没有需要降级的格**。

| 格组 | 参数（加入 code_evidence） | 失败路径（加入 code_evidence） | 单测/金样 |
|---|---|---|---|
| E13 × 8 尺度 | `session.rs:93` DEFAULT_TICK_BUDGET=10,000；`snapshot.rs:82` SUPPORTED_SCHEMA_VERSIONS | `snapshot.rs:230` 拒绝不支持的 schema_version | `determinism.rs:11`、`snapshot.rs:491` 内嵌单测 |
| E15 × 8 尺度 | `fixed.rs:95` SCALE_BITS=20；`transcendental.rs:29` 确定性超越函数 | `fixed.rs:119` QuantiseError | `frozen_vectors.rs:215` |
| S6/S7-E0 | `calendar.rs:63` SECONDS_PER_HOUR | `calendar.rs:162` CalendarError | `calendar.rs:464`、`calendar_system.rs:117` 内嵌单测 |
| S6/S7-E2 | `material.rs:169` CONSTRUCTION_STEP_BP | `material.rs:1047` 返回 SystemError::InvalidChange | `material.rs:1059`、`economy.rs:986` 内嵌单测 |
| S6/S7-E6 | `cognition.rs:101` MEMORY_CAP=32 | `applier.rs:83` 提交前校验（见下） | `cognition.rs:224`、`cognition_system.rs:166` |
| S6/S7-E8 | `economy.rs:67` MAX_PRICE_STEP_BP=1,000 | `market_system.rs:166` SystemError::InvalidChange | `economy.rs:209`、`market_system.rs:186` 内嵌单测 |

**E6 的失败路径要多说一句**：`cognition_system.rs:102` 的文档明写「Never, today：每个决策都是全函数，签名保持可失败只是因为 `System` trait 要求」。所以 E6 的失败路径不在认知系统内部，而在下游 `applier.rs:83`——所有 `Mutation` 都由它校验后才落地，并有 `tests/applier_validation.rs:17` 专门验证「先校验后变更」。这条已写进两格的 code_evidence 与 test_evidence。

**E15 的复核结论偏弱，需要下游注意**：8 个 E15 格的机制证据是 `world-math` 的确定性数学核心 + 冻结向量，这证明的是「数值可复现」，不是「校准与不确定性量化」。按 §5.2「D2 = 机制成立，未经真实数据校准」勉强站得住（gap 也写的「无真实数据校准与误差带」），但它离 D3 差的不是数据，而是整条校准链路——若下游认为 E15 应当只判 D1，需要在这 8 格统一降级，不要单格改。

## 8. 未验证

- 未运行任何 cargo / just / 测试；本批只做审计表填写。
- 379 处行号只验证「文件存在 + 行号在 1..总行数内」，未逐处验证该行确实是所声称的机制。

## 9. 剩余风险

1. **5 个非 N/A 格的 code/test 证据都是 none**：S1-E1、S1-E2、S2-E5、S4-E3、S4-E4。判 D1，符合「没有代码/测试证据的格只能 D1」。
2. **E15 的 D2 依赖「数值可复现」撑「校准与不确定性」**，见第 7 节末段。这是本次复核里唯一有降级争议的格组。
3. E13/E15 在 S0–S5 上是「跨尺度通用能力」，代码与测试是全球验证，没有在本尺度单独复验。gap 已逐格写明这一点，读者不应把它们的 D2 当成「该尺度机制成立」。
4. `docs/13` R2 段落里写的旧列名（`status,d_level`）与 §5.1 不一致，本批不在边界内，未改动。
5. 379 处 `文件:行` 只验证了「文件存在 + 行号在范围内」，没有逐处确认该行确实是所声称的机制——本轮对新加的参数/失败路径锚点做了抽样人工核对（14 处全部命中预期符号），但不是全量。
