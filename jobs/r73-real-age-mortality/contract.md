# R73 — 默认自然死亡切回真实年龄别路径

> 状态：passed（E7a 未升 D3：85+ 粗带未过门禁）  
> 日期：2026-12-01  
> 上游：R72 已证明“命理寿元 + 合计 CDR 接近瑞士”不成立：自然 CDR 7.59‰，但 5–69 岁自然死亡几乎为 0、75+ 为瑞士的 1.8–2.4 倍，SMR 1.469。  
> 本批回答：把默认自然死亡从命理寿元切回 UN WPP 2024 瑞士年龄别表，能否让 E7a 的年龄别形状成立，并达到 D3 证据门槛。

## 1. 范围

允许改：

- `crates/world-sim/src/aging.rs`：低年龄年率折日精度、年龄别表说明与单测；
- `crates/world-sim/src/systems/aging_system.rs`：默认模式、命理模式、日概率与单测；
- `crates/world-sim/tests/demography_calibration.rs`：默认路径断言；
- 新增 `jobs/r73-real-age-mortality/` 与相关文档；
- 为适配默认死亡路径变化所需的测试金样、六臂锚点与文档数字。

不允许改：

- `SchemaVersion` 38、`GeneratorVersion` 4、快照/归档/命令日志格式；
- `WorldState` 字段、`DeathCause` 编码、`Life` 字段；
- `AgingSystem` 之外的概率系统（疾病、战争、饥饿、探险）；
- Studio/DTO 字段；
- 不新增“死亡模型”内容包字段；本批只改默认系统，命理寿元保留为显式构造器。

## 2. 语义

- `AgingSystem::new()`：默认使用 22 段 UN WPP 2024 瑞士男女合计年龄别年率；`Life.lifespan_days` 只表示 98 岁生理硬上限。
- `AgingSystem::with_fate_lifespan()`：保留 R18 命理寿元路径，供诊断、测试与未来变化轴世界显式使用；不再默认。
- `AgingSystem::with_mortality_rate_per_mille(rate)`：保留固定率诊断路径。
- 年龄 0 岁不抽年龄别表，继续由 R29 的 `Infant` 通道负责；1 岁及以上按年龄别表抽 `Natural`。
- 年率折日必须保留低年龄段的非零概率：例如 5–9 岁 50/百万/年不能因为整数除法变成 0。
- 到期 98 岁仍写 `OldAge`；年龄别抽中写 `Natural`；`Fate` 只在显式命理模式出现。

## 3. 证据

1. 参照表与瑞士 2024 JSON 逐段一致（已有测试）。
2. 新增低年龄日概率非零测试、默认模式断言、命理显式模式断言。
3. 用 release `worldctl` 在 `.tmp/r73/` 跑 28 人 × 3 年 × 8 seed 与 1000 人 × 3 年 × 8 seed；采集 `demography.period` 的 18 带死亡/暴露、死因、CDR、CBR。**不是 10 年矩阵**：本机 4 并发保存锁把 10 年矩阵拖到一次会话之外；R71 的 10 年命理基线保留作历史对照，R73 的 3 年矩阵只回答“默认路径是否已切到真实表、5–39 是否仍有自然死亡、老年段是否仍异常放大”。
4. 按 22 段瑞士率乘世界暴露人年算期望与 SMR；18 带按 R72 的 `reference-weights.json` 合并；报告逐带比值与 Poisson 区间。
5. 与 R71/R72 的命理矩阵对照，明确哪些改善、哪些仍是样本量限制。
6. 门禁：全量测试、六臂、clippy/fmt/check-*、144 格审计。

## 4. 验收

- 默认 `AgingSystem` 不再写 `Fate`，`uses_fate_lifespan()==false`、`uses_age_specific_mortality()==true`。
- 5–9、10–14、20–24 等低年龄段日概率严格大于 0。
- 16/16 世界 `demography.period` 对账通过，`birth_tick_inferred=0`、`death_tick_missing=0`。
- 年龄别自然死亡率与瑞士 2024 同带率在 Poisson 区间内（至少 0–4、5–39、40–64、65–74、75–84、85+ 六组粗带；18 带逐带报告但不把低暴露带当硬门禁）。
- E7a 是否升 D3：只有年龄别形状成立、且 16 世界回放可复现时才升；否则维持 D2 并写明缺口。
- 全量测试全绿、六臂六条 hash 重钉并记录、144 格审计 PASS 16 / FAIL 0。

结果：前 4 条通过；第 5 条六组粗带中 0–4、5–39、40–64、65–74、75–84 含 1，`85+` 16 vs 26.32（0.608，0.347–0.987）不含 1，按本条**不升 D3**，E7a 维持 D2；第 6 条通过。85+ 缺口按要求写入 `verification.md` §5/§8，不事后改门禁。

## 5. 回滚

删除 `jobs/r73-real-age-mortality/`，还原 `aging.rs`、`aging_system.rs`、`demography_calibration.rs` 与文档。`SchemaVersion` 不变，旧快照仍按原 `lifespan_days` 读取。
