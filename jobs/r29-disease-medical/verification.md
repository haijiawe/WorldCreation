# R29 疾病与医疗 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | completed（R29 范围，疾病/医疗 D2；真实医院/医生/多种疾病/接触网络仍缺） |

## 1. 结果

- 状态：completed
- 完成时间：2026-11-29
- 对应 contract：`jobs/r29-disease-medical/contract.md`
- 结论：SEIR 从“一次引入、日志即免疫、全年龄同一 CFR”的 facts-only 模型，推进到**有状态的 v1**：免疫 180 天写入 `WorldState.health`（schema 30→31），SEIR 的易感集合改为“当前 E/I + 未免疫者”，无活跃病例的日界按 0.5%/日抽引入；病死率按五个年龄段取值，每地点按 `life::medical_level(food_capacity)` 给 1–5 个治疗位，在治病例 CFR ×40%；暴露同一 change set 减精力 1,500bp；孕产妇死亡（`Maternal=8`）与婴儿死亡（`Infant=9`）由 `AgingSystem` 进死亡账本。真实 28 人一年仍 28 alive / 0 死、`health` 全零（小样本无病例），1000 人 1,000 tick 拿到 41 个活跃病例、98 个免疫者、1 个在治病例与 0 疾病死亡，两档 `replay` 均 `first_divergence=null`；六臂门禁的六组计数、逐地点死亡、粮食与运输逐位未变，只有 `state_hash` 因 schema 31 与空 `health` 换新。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/world-sim/src/health.rs`（新增） | `Health { immunity_until }`、`IMMUNITY_DAYS=180`、`TREATED_CFR_FACTOR_BP=4000`、`DISEASE_ENERGY_COST_BP=1500`、`MATERNAL_MORTALITY_PER_100_000=5`、`INFANT_MORTALITY_PER_10_000=24`、`CASE_FATALITY_BP_BY_AGE=[10,2,5,15,60]` 与折叠函数 | 让免疫、分年龄 CFR、医疗容量与两类死亡概率只有一个权威来源 |
| `crates/world-sim/src/state.rs` | `WorldState` 末尾追加 `health`（第 15 字段，`water` 之后） | 免疫期必须持久化，否则回放与续跑无法一致 |
| `crates/world-sim/src/lib.rs` | `pub mod health;` | 暴露模块 |
| `crates/world-sim/src/change.rs` | 新增 `Mutation::SetImmunity { id, until_day }`，ordinal 60，`aggregate_kind="being"`，`field="immunity_until"` | 免疫是状态，只能由类型化 mutation 写 |
| `crates/world-sim/src/applier.rs` | `SetImmunity` 校验：subject 必须是仍活着的 being，`until_day` 必须大于今天 | 拒绝给死者/未知者写免疫，也拒绝写入已过期的期限 |
| `crates/world-sim/src/death.rs` | `DeathCause::Maternal=8`、`Infant=9`，0–7 不变 | 死因码只能追加，不能重排 |
| `crates/world-sim/src/seir.rs` | `INTRODUCTION_PROBABILITY_BP=50`；模块头说明免疫语义与 R23 死亡收口；`CASE_FATALITY_BP=10` 保留为总体锚 | 引入从 5%/日降到 0.5%/日；注释不再声称“chronicle 不含感染死亡” |
| `crates/world-sim/src/systems/seir_system.rs` | 易感判定读免疫、治疗位按地点容量与 id 序、年龄别 CFR、暴露写精力、恢复写 `SetImmunity(day+180)`；新增 10 条测试 | 疾病第一次真的改变世界行为 |
| `crates/world-sim/src/systems/aging_system.rs` | 日界扫描“昨日出生”的母亲按 MMR 抽孕产妇死亡、`age_days < 365` 按 NMR 折日抽婴儿死亡；新增诊断构造器与 2 条测试；模块头补步骤说明 | 两条出生相关死亡通道进账本 |
| `crates/world-sim/tests/applier_validation.rs` | 免疫写入/清除/未知 being 拒绝测试 | 真实 applier 入口的边界 |
| `crates/world-sim/tests/registry_validation.rs` | 冲突集 964→993，注释说明新增 29 对的来源 | `SeirSystem` 多读 `Physical`、多写 `Society`，与同 stage 系统成对 |
| `crates/world-domain/src/version.rs` | `SchemaVersion` 30→31 | 快照格式是不可逆边界 |
| `crates/world-store/src/snapshot.rs`、`README.md` | 只支持 31；未知版本夹具改 32；旧版本拒绝循环加入 30，新增 `a_written_schema_30_file_is_refused_by_the_public_reader` | 无迁移器时旧快照必须被拒绝 |
| `crates/world-store/src/agent.rs`、`narrative.rs` | 测试夹具 `scratch` 在 `create_dir_all` 前先 `remove_dir_all`（与 `archive.rs` 既有做法一致） | Windows 复用进程 id 时，旧临时目录会让“外部库被拒绝”变成“建表冲突”、让叙事插入报重复键；这是门禁可重复性缺陷，不涉及产品代码 |
| `crates/app-api/src/materialise.rs` | 初始状态哈希常量重钉为 `e94e0d14…`，注释写明 R29 空免疫表 | schema 31 与空 `health` 改变初始字节 |
| `crates/app-api/src/state_view/health.rs`（新增）、`state_view/mod.rs` | `HealthView`/`ClinicRow`/`build`：免疫人数、活跃病例、E/I、每地点容量与占用、三类死亡计数 | 只读投影，不新增 `StateLayerKind` 层 |
| `tools/dev/worldctl/src/commands.rs` | `info` 追加 `health` | 真实命令行入口可观测 |
| `tools/dev/contracts-gen/src/main.rs`、`packages/contracts/src/generated/**` | 登记 `ClinicRow`、`HealthView`（字母序在 `CivilizationView` 之后）并重生成 | 生成物必须覆盖新 DTO |
| `tests/kernel-vectors/golden/kernel-vectors.txt` | schema 31 重生成（50 向量 / 4,086 字节） | 内核向量跟着 schema 走 |
| `tests/population/baseline.json` | 重钉六条 `state_hash`，`job=r29-disease-medical`，`reason`/`measured_from` 追加 R29 | 只换字节，不改计数 |
| `crates/world-sim/CALIBRATION.md`、`docs/05`、`06`、`09`、`10`、`13`、`14`、`15`、`16`、`README.md`、`HANDOVER.md`、`AGENTS.md`、`docs/agent-map.md` | schema 31、15 字段、R29 状态、CAP-050/053、OPEN-44 收窄、网格 D2 | 文档回填，避免旧 schema/旧读数继续流通 |

一次性诊断例程 `crates/world-store/examples/archive_kinds.rs` 在取完归档计数后已删除，不留可复用位置；重钉脚本 `repin-baseline.mjs`、`repin-conflicts.mjs` 与网格回填脚本 `update-grid.mjs` 留在 job 目录。

## 3. 实测证据

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---:|---|---|
| `cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2` | 0 | **201 段 / 3,933 passed / 0 failed / 9 ignored / 1 filtered** | Windows，`TMP/TEMP=%LOCALAPPDATA%\wc-test-temp` |
| `just test-population` | 0 | `test-population: 170.4 s wall, exit 0`；六臂计数不变，重钉六条 hash | 同上，debug |
| `cargo fmt --all --check`（最终） | 0 | 无 diff | 同上 |
| `cargo clippy --workspace --all-targets --all-features --jobs 2 -- -D warnings`（最终） | 0 | `Finished dev profile ... in 25.81s`，无 warning | 同上 |
| `just check-generated` | 0 | `check-generated: OK` | 同上 |
| `just check-boundaries` | 0 | 28 模块 / 25 包 / 856 文件 / 0 violation；9 io-free 模块 343 `.rs` / 0 io | 同上 |
| `just check-assets` | 0 | 15 JSON / 117,280 字节 / 0 violation | 同上 |
| `cargo run --quiet -p kernel-vectors -- --check` | 0 | 50 向量 / 4,086 字节 / schema 31 | 同上 |
| `cargo run --quiet -p world-golden -- --check` | 0 | 234 向量 / 33 世界，生成器未动、未重钉 | 同上 |
| `cargo run --quiet -p repo-map -- --check docs/agent-map.md` | 0 | 159 行，与生成器字节一致 | 同上 |
| `node .tmp/verify-grid-audit.mjs` | 0 | PASS 15 / FAIL 0；D1=77、D2=23、N/A=44 | 同上 |
| 真实 28 人 seed 1，`worldctl new` | 0 | 初始 `e94e0d1480323d7e3f7dde9f254a06dd7e8b4b07c9c3d1342c221f8f630f8e70`、`world_id=cd2a6558ef097276249197751a22a9d7`、payload 475,356 | `new-28.txt` |
| 真实 28 人 seed 1，`worldctl tick 8760` | 0 | `state_hash=e15625d4edda00546529bcb22e20c3cb365448d6887e0f55213818b42983555d`；事件 54,839 / mutations 1,856,564 | `tick-28-year1.txt` |
| 真实 28 人 `worldctl info` | 0 | 28 alive / 28 being / 7 region / 7 city / 14 location / schema 31；`health` 全零，14 个 clinic 均 `capacity=1/active=0/treated=0` | `info-28.txt` |
| 真实 28 人 `worldctl replay` | 0 | `ticks_compared=8760`、`first_divergence=null`、`final_hash=eff1fc90…` | `replay-28-year1.txt` |
| 真实 28 人归档实读 | 0（诊断例程） | 8,674 条事件，无 `seir.*` 记录 | `archive-28.txt` |
| 真实 1000 人 seed 20261129，`worldctl new` | 0 | 初始 `666e6d89cdf2526c72106d339db2f877413844fbbf6a539c5aed8575def3cd3b`、`world_id=421177beb0fec07906f9ee0d66527956`、payload 916,495 | `new-1000.txt` |
| 真实 1000 人 `worldctl tick 1000` | 0 | `state_hash=645f9d1fd81badd8d0b64f241a77820906a0c40c8dde9786464654a2f5f7caad`；事件 7,843 / mutations 4,402,081 | `tick-1000.txt` |
| 真实 1000 人 `worldctl info` | 0 | 1001 being / 986 alive / schema 31；`active_cases=41`（33 E + 8 I）、`immune_count=98`、`disease_deaths=0`；仅 `tropical_savanna site 2` 有 `active=41/treated=1/untreated=40/capacity=1` | `info-1000.txt` |
| 真实 1000 人 `worldctl replay` | 0 | `ticks_compared=1000`、`first_divergence=null`、`final_hash=dabb340f…` | `replay-1000.txt` |
| 真实 1000 人归档实读 | 0（诊断例程） | 249 条：`seir.exposed=139`、`seir.infectious=17`、`seir.recovered=8`、`being.died=15`（疾病死亡 0） | `archive-1000.txt` |

完整门禁清单与解释见 `gates.txt`；早期失败/中间输出保留在 `test-all-pre.txt`、`test-population-pre.txt`、`fmt-check.txt`（未格式化时的 diff）与 `clippy.txt`（早期通过的正式日志），不覆盖最终记录。

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| `CAP-050`：疾病死亡仍由 `AgingSystem` 收口，`being.died` 载荷不变 | passed | `aging_system` 既有收口测试在全量中通过；R23 语义不变 |
| `CAP-053` / `S6-E7`：免疫到期日边界“到期当天即可再感染” | passed | `health.rs::immunity_is_exclusive_at_the_expiry_day` |
| 免疫写入/清除/未知 being 拒绝 | passed | `tests/applier_validation.rs::immunity_is_written_cleared_and_rejected_for_unknown_beings` |
| 恢复写 180 天免疫期限 | passed | `seir_system.rs::recovery_writes_an_immunity_deadline`（16 个种子里至少一个康复的概率夹具，见 §7） |
| 免疫挡住候选直到到期日 | passed | `seir_system.rs::immunity_blocks_a_candidate_until_its_expiry_day` |
| 治疗位按 id 升序占用、按地点容量截断 | passed | `seir_system.rs::treatment_slots_take_the_lowest_ids_first` |
| 暴露减精力、最低到 0 | passed | `seir_system.rs::exposure_costs_energy_without_going_below_zero` |
| 孕产妇死亡进 `Maternal=8` | passed | `aging_system.rs::a_mother_who_gave_birth_yesterday_can_die_of_maternal_cause`（诊断概率 100%） |
| 婴儿死亡进 `Infant=9` | passed | `aging_system.rs::an_infant_under_one_can_die_of_infant_cause`（诊断概率 100%） |
| 医疗档位与 `life::medical_level` 同源 | passed | `health.rs::treatment_slots_follow_the_existing_medical_level` |
| 投影免疫人数只算存活且未到期 | passed | `state_view/health.rs::immune_count_only_counts_living_and_unexpired` |
| 三类死亡计数读 1 字节原因事件 | passed | `state_view/health.rs::death_counts_read_the_one_byte_cause_events` |
| `worldctl info` 报 `health` | passed | 两档真实 `info` 均有 `health` 块；CLI 既有测试在全量中通过 |
| schema 30 快照被公开读取器拒绝 | passed | `world-store/src/snapshot.rs::a_written_schema_30_file_is_refused_by_the_public_reader` |
| 疾病不改变默认 28 人一年的人口账 | passed | 28 alive / 28 being / 0 出生 / 0 死；`health` 全零；归档无 `seir.*` |
| 疾病在 1000 人世界真实发生并可观测 | passed | `active_cases=41`、`immune_count=98`、`treated=1/untreated=40`、归档 164 条 SEIR 转移（139 E + 17 I + 8 R） |

测试增量：R28 的 201 段 / 3,918 passed → R29 的 201 段 / 3,933 passed，新增 15 条（`health` 2、`seir_system` 10、`aging_system` 2、`applier_validation` 1；`world-store` 用一条替换一条，净增 0）。段数不变是因为删除了 `archive_kinds` 这个零测试的 example 段。

## 5. 确定性和恢复

- Golden/hash：`kernel-vectors` 50 向量 / 4,086 字节，schema 31 重生成；`world-golden` 234 向量 / 33 世界，生成器未变，逐字节匹配。
- 回放：28 人一年 `ticks_compared=8760`、1000 人 1,000 tick `ticks_compared=1000`，两档 `first_divergence=null`。
- 存档 round-trip：`world-store` 的 round-trip、坏版本拒绝、write-read-write 逐字节相同等既有测试在全量中通过；本批新增 schema 30 拒绝用例并把未知版本夹具改为 32。
- 故障注入：本批无新外部入口；沿用既有 fault-harness 测试。
- 未覆盖的边界：没有 schema 30→31 迁移器，按设计直接拒绝旧快照；没有覆盖“运行中把免疫表写坏”的恢复路径（免疫表只有单一写者且 applier 全量校验）。

## 6. 偏差

- 与 contract 的范围偏差：**一处措辞偏差，已回改 contract**。contract 原文写“`state_view` 追加 `HealthView`”，实现是 `state_view::health` 模块级投影 + `worldctl info.health`，**没有**加入 `StateLayerKind` 第六层；contract 也已写明原因（本批 forbid `apps/studio/**`，加层会触碰 `StatesView` 与 Studio 契约）。contract 的 capability 原写 `CAP-030`（地质/地形），已改为 `CAP-050`/`CAP-053`；owned path 里 `materialise.rs` 的“初始化 health”已改为“由 `WorldState::default()` 提供空 `health`”。
- 为什么：`materialise` 本来就 `WorldState::default()` 起步，显式再写一次空表只是重复；把“默认即空”写清楚比加一行假装初始化更诚实。
- 对架构/依赖/数据格式的影响：schema 31 是显式格式变更，旧快照失效；新增一个 mutation 变体（`SetImmunity`，ordinal 60）与两个死因码；无新依赖、无新系统、无 tick/RNG 语义变化。
- 谁批准：contract 已记录 schema 变更与基线在验证阶段重钉；用户“顺序把他们做了”的批次授权覆盖 R29。

## 7. 未验证与风险

- **未验证**：本批 contract forbid `apps/studio/**`，Studio `tsc --noEmit` 与 `vitest run` 未在本批复跑；84 文件 / 1,280 tests 是 R28 的实测值，本批投影只在 Rust 侧与 `worldctl` 验证。`HealthView` 没有 UI 消费者。
- **未验证**：`just verify` 未跑——本机 ruff/pnpm 环境仍可能在 `.ruff_cache` 与 `pnpm` 处阻塞（见 `AGENTS.md` §4.1）；本批用等价的逐条门禁替代，但没有一整条 `just verify` 的 exit 0 记录。
- **未验证**：多年回放（5–10 年）与 `Narrative.history` 容量上限未做，属 R30。
- **偏离预期**：28 人 seed 1 一年**没有**任何 SEIR 病例（归档 8,674 条无 `seir.*`），而 R28 同 seed 有 6 条 SEIR 转移。原因是引入概率从 5%/日降到 0.5%/日，小样本里一年不触发是合法结果，不是“没实现”；真实 SEIR 路径由 1000 人世界（41 活跃病例）与 10 条 `seir_system` 测试证明。
- **偏离预期**：1000 人 1,000 tick 的 mutations 比 R28 少 1,384（4,402,081 vs 4,403,465），events 多 14（7,843 vs 7,829）。尚未逐系统归因；可能是 SEIR 转移序列不同导致下游行为差异，也可能只是 RNG 流位移。**保留为待解释，不写成“疾病让人少干活”的结论。**
- **推断（已部分实测）**：六臂计数不变的原因之一是 census 夹具的 `ABSENT_SYSTEM_IDS` 仍排除 `SeirSystem`(52)，疾病不进入这一测量；已由实测六组计数与逐地点死亡/粮食/运输逐位相同复现，不只是推断。
- **已修的门禁缺陷**：同一天第三次跑全量时 `world-store` 有 2 条失败——`agent::tests::a_foreign_database_is_refused_rather_than_adopted` 报 `table saves already exists`、`narrative::tests::an_on_disk_store_survives_reopening` 报 `Duplicate { tick: 7, sequence: 0 }`。根因不是 R29 代码：这两个夹具的临时目录名只有 `进程 id + 进程内计数器`，Windows 复用了上午 12:23 那次运行的进程 id（11176），旧目录里的 `agent.sqlite`/`narrative.sqlite` 被再次打开；`archive.rs` 的同类夹具早已有 `remove_dir_all`，这两处漏了。已在两处补上同一句并清空 `%LOCALAPPDATA%\wc-test-temp` 后复跑（记录见 `gates.txt` 说明 8）。这不是改弱断言，断言一条未动。
- **已知风险**：`recovery_writes_an_immunity_deadline` 依赖 16 个种子中至少一个康复，属于概率夹具；若未来 RNG 或参数变动可能变红。要更硬需要显式 CFR=0 的诊断构造，本批未做。
- **已知风险**：孕产妇/婴儿死亡在默认 28 人年不触发（无出生、无 <1 岁者），真实路径只由诊断夹具（概率 100%）证明；MMR 5/100000 与 NMR 2.4/1000 是公开参照下的 D2 参数，不是年龄别真实校准。
- **已知风险**：治疗位按 being id 升序分配，不建模“谁更该被治”；容量只有 1–5 位，1000 人世界出现 40 个未治病例，这是设计内结果，不是 bug。
- **性能说明**：contract 未设新性能目标；`test-population` 170.4 秒是 debug 六臂门禁墙钟，不是疾病系统性能数据。28 人/1000 人 tick 墙钟包含 cargo 启动，不引用为性能结论。
- **下一 job 必须处理**：R30 多年回放/档案上限/性能；R31 玩家闭环；医院/医生/医疗财政/药品/疫苗/隔离/接触网络仍留 OPEN-44，不自动进入 R30。

## 8. 安全与性能

- 权限/工具/路径：无新增网络、模型、文件或世界写入口；`SetImmunity` 是唯一新 mutation，经 applier 校验；免疫表只有 `SeirSystem` 一个写者。
- 敏感数据：无敏感数据；疾病参数只有整数 bp/百万分与公开参照名。
- 性能是否达到 contract 目标：contract 未设新性能目标。新增工作量为：每 tick 对活跃病例做一次治疗位分配（按地点、按 id 排序）、每个日界一次引入抽签与免疫清理、每次恢复写一条 mutation；1000 人世界 1,000 tick 的墙钟与 R28 同量级，没有引入新系统。
- 若未达到：不适用；未把包含编译的墙钟当作性能证据。

## 9. 关闭

- 是否允许后续 job 依赖本结果：yes（`WorldState.health`、`Mutation::SetImmunity`、`DeathCause::Maternal/Infant`、`HealthView`/`ClinicRow`、`worldctl info.health`、schema 31 可作为 R30+ 的只读输入）。
- 标记 completed 的依据：contract 的验收命令全部有 exit 0 记录（`just verify` 除外，原因见 §7）；两档真实世界 replay 无分叉；旧 schema 拒绝有测试；`verification.md` 与 `gates.txt` 已写；文档已回填；144 格审计 PASS 15 / FAIL 0。
- 回滚点：回退 R29 提交并恢复 `SchemaVersion=30`、生成物、`WorldState.health`、`SetImmunity`、两个死因码与六条基线哈希；旧快照不迁移。
- 提交：R29 代码/证据/文档 `ad5d4c3`（feat(r29)：疾病与医疗 v1）；本文件与 `docs/16` 的 HEAD 记录见随后一个 docs 提交。
- 需要重新评估的 ADR/未决事项：OPEN-44（疾病发生率、接触网络/家庭内传播、医院与医护、医疗财政、药品/疫苗/隔离、多种疾病、年龄别真实 CFR/MMR/NMR 校准、多年回放）；`StateLayerKind` 是否要在 R31/R32 增第六层健康层；婴儿/孕产妇死亡在 28 人默认年的可观测性。
