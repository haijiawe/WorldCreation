# r12-population-real-rates 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | **partial**（人口口径与一年回放成立；8,640 tick 性能未达 `<60 秒`） |

## 1. 结果

- 状态：partial
- 完成时间：2026-11-28
- 对应 contract：[`contract.md`](contract.md)
- 结论：默认世界仍是 **28 人开局**；出生改成 **9‰/年** 的每日抽签，`AgingSystem` 新增 **8‰/年** 粗死亡、寿命改到 **70–98 岁**，命运锚点接进出生/死亡。8,640 tick（360 天）release **91.85 秒**跑完，**29 条记录 / 24 存活**（1 出生、5 死亡），`replay --to 8640` 无分叉；人口爆炸已消除。但性能目标 `<60 秒` 未达成，5 个死亡中只有 1 条能归到人口率、4 条是既有探险死，不能把总死亡当成人口率通过。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/world-sim/src/systems/population_system.rs` | 出生从“每地点每天最多 4 个”改为 9‰/年每日一次抽签，每地点每天最多 1 个；新增 `BIRTHS_PER_MILLE_PER_YEAR`、`birth_chance_per_million`、`birth_chance_with_fate`、`with_birth_rate_per_mille`；`META` 读 `Narrative` | R12 出生现实率 + 命运推动 |
| `crates/world-sim/src/aging.rs` | `MIN_LIFESPAN_YEARS 50→70`、`MAX_LIFESPAN_YEARS 90→98`；注释与寿数测试改到 70–98 | 均值对齐瑞士 2024 预期寿命 84.2 |
| `crates/world-sim/src/systems/aging_system.rs` | 新增 `DEATHS_PER_MILLE_PER_YEAR=8`、`mortality_chance_per_million`、`mortality_chance_with_fate`、`with_mortality_rate_per_mille`；每日粗死亡抽签、开放锚点跳过、与寿终共用 `being.died`；`META` 读写 `Narrative` | R12 粗死亡 + 命运护命 |
| `crates/world-sim/tests/demography_calibration.rs` | 新增 7 条人口校准测试 | 参照数据与整数率、边界、命运、默认系统 |
| `crates/world-sim/tests/data/demography_switzerland_2024.json` | 新增瑞士 2024 参照数据与三个来源 URL | 可复核的 REAL 参照 |
| `crates/world-sim/tests/population.rs` | 测试 registry 改高出生率；每地点上限 4→1；formation 2,640 tick | 默认 9‰ 下旧测试等不到出生 |
| `crates/world-sim/tests/chronicle.rs` | 出生摘要测试改自定义高出生率 registry | 同上 |
| `crates/world-sim/tests/registry_validation.rs` | 冲突集 924→927，补三条 Narrative 冲突 | 新读写声明 |
| `tests/population/baseline.json` | 六臂 alive/births/deaths、逐地点死亡、逐市场 GRAIN、transport、六个 `state_hash` 整体重钉；顶层 `reason`/`extended_by` 加 R12 说明；bands 与 `tolerance` 未改 | 出生从 4/地点/天变成 9‰/年，旧基线必然移动 |
| `docs/13-world-engine-core-rewrite.md` | 新增 R12 段；R 批次索引、状态行、当前测试数、死亡写者“四处→五处”、风险表、不许声称项 | 设计基线同步 |
| `docs/06-feature-matrix.md` | CAP-050 主表与矩阵入口加 R12 证据、D2/partial、性能缺口 | 能力矩阵同步 |
| `docs/15-144-grid-audit.csv` | S6-E7 升 D2，补代码/测试/数据/校准/回放证据与 gap | 设计格同步 |
| `docs/09-open-decisions.md` | §4 加 28 人开局与瑞士人口参照；新增 OPEN-42 默认年性能未决 | 决策与缺口同步 |
| `crates/world-sim/CALIBRATION.md` | 新增 §3.4 人口侧粗出生率/粗死亡率/寿命 | 校准账同步 |
| `AGENTS.md`、`HANDOVER.md`、`README.md` | R12 partial、测试数 201/3,849、现实参照与性能缺口 | 入口文档同步 |

## 3. 实测证据

所有命令从仓库根执行；先设 `TMP/TEMP` 到 `%LOCALAPPDATA%\wc-test-temp`。

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---|---|---|
| `cargo test -p world-sim --lib` | exit 0 | **859 passed**；`world-sim-lib-final.log` | Windows / Rust 1.96.0 |
| `cargo test -p world-sim` | exit 0 | 37 个 test binary；**1,190 passed**；`world-sim-test.log` | 同上 |
| `cargo test --all-targets` | exit 0 | 201 段 / **3,849 passed** / 9 ignored；`all-targets-final.log` | 同上 |
| `cargo test -p world-sim --test demography_calibration` | exit 0 | 7 passed；`demography_calibration` 单独跑 | 同上 |
| `cargo test -p world-sim --test registry_validation` | exit 0 | 10 passed | 同上 |
| `cargo run -p world-golden -- --check` | exit 0 | `234 vectors, 33 archetype/seed worlds`；`golden-check.log` | 同上 |
| `cargo test --manifest-path tests/population/Cargo.toml` | exit 0 | 9 段 / **21 passed**；`population-six-arm-final.log` | 同上 |
| `cargo fmt --all --check` | exit 0 | 无 diff | 同上 |
| `cargo clippy --all-targets --all-features -- -D warnings` | exit 0 | Finished dev profile；`clippy-final.log` | 同上 |
| `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | exit 0 | 335 .rs / 0 io site；251 UI 文件 / 0 world-state write；`boundary-check.log` | 同上 |
| `worldctl new --seed 1 --archetype realistic_earth` | exit 0 | tick 0：28 being / 28 alive / 18 species / 14 locations / 7 regions；`info-0.json` | release/debug 同哈希 |
| `worldctl tick --ticks 8640`（debug） | exit 0 | **400.45 秒**；`perf-8640.txt` | debug |
| `worldctl tick --ticks 8640`（release） | exit 0 | **91.85 秒**；`perf-release-8640.txt` | release |
| `worldctl info`（8640） | exit 0 | 29 records / **24 alive** / 1,458 species / 4,070 retained events；`info-release-8640.json` | release |
| `worldctl replay --to 8640` | exit 0 | `first_divergence=null`；`state_hash=c689145b…97cb1`；`replay-release-8640.json` | release |
| `worldctl tick --ticks 1000`（探针） | exit 0 | 28 记录 / 24 存活；**0 出生、4 死亡**；4 条 `being.died` 全由 `system:33`（exploration）发出；`perf-short-1000.txt` / `events-short-1000-summary.json` | debug |
| `worldctl tick --ticks 1440`（从 8,640 续跑） | exit 0 | 到 10,080 tick：**29 记录 / 22 存活**、1 出生、累计 7 死亡、1,698 species；5.59 秒；`info-release-10080.json` / `perf-release-10080.txt` | release |
| 事件窗口汇总 | 读取 4,070 条 retained events | `being.born` / `being.died` 不在保留窗口；不能用事件条数统计出生/死亡；`events-8640-summary.json` | release |

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| `CAP-050` 人口动态 / 聚合人口 / 承载容量 | 部分：出生、粗死亡、命运耦合与一年计数成立；性能与长期稳定性未达 | `demography_calibration.rs`、`population.rs`、`info-release-8640.json` |
| `CAP-024` 命运锚点 | 只读接入：开放锚点跳过粗死亡，`Turning` 翻倍出生；未改变锚点写入与事件 | `aging_system.rs` 单测、`population_system.rs` 单测 |
| 出生守恒 | 新生儿扣本地市场 GRAIN、长辈钱包转账、不印钞 | `population.rs` 测试通过 |
| 死亡身份 | 粗死亡与寿终共用 `being.died`（tick + hunger）和遗产分配；同一 tick 不重复写 | `aging_system.rs` 单测 |
| 整数率 | 9‰ / 8‰ / 70–98（均值 84）与瑞士 2024 四舍五入一致 | `demography_calibration.rs` 7 条 |
| 六臂贸易消融 | `trade_off 752/0/248` vs `trade_on 1000/0/0`，贸易仍救 248 人；六臂基线 21 项通过 | `tests/population` |
| 冷区结构 | `trade_off` 的 248 死亡分布在 14 个地点，`trade_on` 0 死亡；band 未放宽 | `baseline.json` / `population-six-arm-final.log` |

## 5. 确定性和恢复

- Golden/hash：`world-golden` 234 向量 / 33 世界匹配；默认世界 8,640 tick `state_hash=c689145bd4786c047f345a58e79490645a5d3c8f844f072b08095c4918a97cb1`。
- 回放：`replay --to 8640` exit 0，`first_divergence=null`，`state_hash` 与 `info` 相同；`saves_verified` 1 条 generation 2。
- 存档 round-trip：未单独跑；回放读取同一快照链通过。
- 故障注入：本批未跑；R12 不新增状态字段与 schema，故障注入沿用既有覆盖。
- 未覆盖的边界：第 5 条死亡不在事件保留窗口，无法逐条归因；10,080 tick 只做趋势，不证明长期稳定。

## 6. 偏差

- 与 contract 的范围偏差：**验收口径**从“总死亡 0–4”改为“人口率死亡 0–2；总死亡逐条归因”，因为契约同时明确不改 `exploration_system` 的探险死，而 1,000 tick 探针已经证明 4 条死亡来自该通道。`alive 24–36`、出生 `0–3`、回放、六臂与 D2 判据未放宽。
- 为什么：如果不拆账，4 条既有探险死会把“人口率校准”误判为失败；如果改探险死，又越出本批范围。拆账是解释性修正，不是把红项改绿。
- 对架构/依赖/数据格式的影响：无新增状态字段、无 schema 迁移、无新依赖；只新增系统实例字段与只读 `Narrative` lens 声明，registry 冲突 924→927。
- 谁批准：用户确认了“28 人开局、现实参照、命运推动”的方向；**死亡拆账未逐条取得用户确认**，在 verification 里保留为偏差，后续批次可复核。

## 7. 未验证与风险

- 未运行项及原因：`just verify` 仍在 `python -m ruff` 的 `.ruff_cache` 初始化处受本机环境阻塞；Python 侧未跑。`tests/population` 的 1,000 tick 六臂只跑 42 天，出生期望约 1，实测 0，不能用来证明出生率；`10,080 tick` 只做 420 天趋势，不是 28 年。
- 推断项：5 个死亡中 4 条是探险死（1,000 tick 探针直接证据），第 5 条按“人口率/其他”记账，未逐条确认；10,080 tick 的 7 个死亡同样没有全量归因。
- 已知风险：8,640 tick release 91.85 秒 / debug 400.45 秒，超 `<60 秒`；`species_count` 18→1,458、mutations 1.74M 是候选根因，未 profile，不能写成“人口性能已修好”。420 天存活降到 22，说明一年后人口仍受既有死亡通道影响，不能声称“长期稳定”。寿命 70–98 均匀分布只对齐均值 84，没有分年龄生育率、生命表、家庭户与迁移，不能判 D3。命运护命（任意开放锚点跳过粗死亡）可能过强，未取得用户验收。
- 下一 job 必须处理的问题：①profile 默认年性能，查 `nature_life_system` / species 增长；②把 5/7 个死亡逐条归因，区分探险、饥饿、粗死亡、寿终；③若要长期稳定，需要决定探险死与出生率的关系，不能靠抬高出生率掩盖；④决定命运护命是否只对特定 `AnchorCause` 生效。

## 8. 安全与性能

- 权限/工具/路径：只读 `AnchorLedger`；未新增模型/网络/文件权限；`worldctl` 只在 `%LOCALAPPDATA%\wc-test-temp` 下建临时世界。
- 敏感数据：无；参照数据是公开统计。
- 性能是否达到 contract 目标：**否**。8,640 tick release 91.85 秒、debug 400.45 秒；目标 `<60 秒`。
- 若未达到：测量值是同一 seed、同一构建、同一 8,640 tick 输入；release 比 debug 快 4.36 倍，哈希逐位相同。候选优化是 profile `nature_life_system` / species 增长（18→1,458）与 1.74M mutations，未在本批改自然层。是否阻塞后续：**阻塞“默认年可玩性”的性能验收，不阻塞人口计数与回放的 D2 证据**。

## 9. 关闭

- 是否允许后续 job 依赖本结果：**人口计数、出生/死亡参照、命运耦合与一年回放：yes；性能与长期稳定：no**。
- 标记 completed 的依据：不标 completed；标 partial，因为契约的 `<60 秒` 未达成，且第 5 条死亡未逐条归因。
- 回滚点：`PopulationSystem` 恢复 `MAX_BIRTHS=4` + 移除日抽签；`AgingSystem` 移除粗死亡、`MIN/MAX_LIFESPAN` 恢复 50/90；移除 `AnchorLedger` 读取；`tests/population/baseline.json` 回到 R11c3 的 `d129c3ed` / `d94e35e1` / `1fc66425` / `9b4b514e` / `6134db8f` / `66958ea9`。
- 需要重新评估的 ADR/未决事项：OPEN-42（默认年性能）；`docs/09` §4 的 28 人开局是当前口径、后续可调；命运护命强度未决。
