# R29 疾病与医疗 契约

## 1. 身份与状态

- job_id：`r29-disease-medical`
- 状态：passed（2026-11-29，D2）
- owner：MainAgent（用户委托）
- 开始日期：2026-11-29
- 依赖 job / 外部决策：R23（`seir.died` 收口）、R25（分年龄生育形状）、R28（schema 30）、`docs/09` OPEN-44
- 是否可与其他 job 并行：no；原因：本批改 `WorldState` schema、SEIR 裁决、死亡原因与人口基线

## 2. 目标

把 SEIR 从“一次引入、日志即免疫、全年龄同一个 CFR”的 facts-only 模型，推进到**可持久化免疫、分年龄病死、医疗容量约束与真实出生死亡通道**：

1. 免疫写入 `WorldState.health`，不再用“所有历史转移”永久挡传播；免疫期 180 天后可再次感染。
2. CFR 按年龄分五档（0–4、5–17、18–49、50–64、65+），不再全年龄 0.1%。
3. 每个地点按既有 `life::medical_level` 得到治疗容量；容量内病例按 40% CFR 计，容量外按基线 CFR 计。治疗不是自动全愈。
4. 感染会即时压低精力，恢复后由既有进食/休息路径回升；疾病第一次真的改变世界行为。
5. 出生后的下一天按 MMR 抽孕产妇死亡；一岁内儿童按 NMR 每日风险抽婴儿死亡，两条都进入 `being.death_cause`。
6. `worldctl info` 报 `health` 摘要（免疫人数、活跃病例、治疗容量、疾病/孕产妇/婴儿死亡数）。

### 对应 capability

- `CAP-050`：人口动态中的疾病/死亡；`CAP-053`：健康与医疗部分
- 设计格 `S6-E7` / `S7-E7`：区域与文明层的健康、医疗与死亡

### 非目标

- 不建医院/医生实体、医疗财政、药品供应链、接触网络图或家庭内传播；接触仍是同地点人口。
- 不建多种疾病并行；仍是单一季节性流感样疾病。
- 不建疫苗、隔离政策、口罩、行为反应。
- 不把 0.1% CFR 或 MMR/NMR 说成 D3 校准；它们是公开参照下的 D2 参数。
- 不做多年分块 replay；R30 负责档案上限与 5–10 年回放。

## 3. 范围与所有权

### Owned paths

```text
crates/world-sim/src/health.rs（新增）
crates/world-sim/src/state.rs
crates/world-sim/src/lib.rs
crates/world-sim/src/change.rs
crates/world-sim/src/applier.rs
crates/world-sim/src/death.rs
crates/world-sim/src/seir.rs
crates/world-sim/src/systems/seir_system.rs
crates/world-sim/src/systems/aging_system.rs
crates/world-sim/src/systems/population_system.rs（仅出生后事件/不新增写者）
crates/world-domain/src/version.rs
crates/world-store/src/snapshot.rs
crates/world-store/src/agent.rs（仅测试夹具 scratch：先清同名残留目录）
crates/world-store/src/narrative.rs（同上）
crates/world-store/README.md
crates/app-api/src/materialise.rs（由 WorldState::default() 提供空 health）
crates/app-api/src/state_view/health.rs（新增只读投影）
crates/app-api/src/state_view/mod.rs
crates/app-api/tests/state_view.rs
tools/dev/contracts-gen/src/main.rs
tools/dev/worldctl/src/commands.rs
tools/dev/worldctl/tests/cli.rs
tests/kernel-vectors/golden/kernel-vectors.txt
tests/population/baseline.json（验证阶段重钉）
jobs/r29-disease-medical/**
docs/05-domain-runtime-contracts.md
docs/06-feature-matrix.md
docs/09-open-decisions.md
docs/10-performance-budgets-and-transport.md
docs/13-world-engine-core-rewrite.md
docs/14-execution-spec-v2.md
docs/15-144-grid-audit.csv（S6-E7/S7-E7）
docs/16-remaining-work-queue.md
docs/agent-map.md
README.md
HANDOVER.md
AGENTS.md
crates/world-sim/CALIBRATION.md
```

### Forbidden paths

```text
crates/world-ai/**、crates/agent-runtime/**
apps/studio/**（R29 不做新 UI；只允许更新受 `health` 契约影响的夹具，若存在）
services/**、sidecars/**
docs/03-implementation-plan.md
jobs/r28-city-hierarchy/**（只读对照）
```

### 共享契约变更

- `SchemaVersion` 30→31；`WorldState` 末尾追加 `health: Health`。
- `Health { immunity_until: BTreeMap<EntityId, u32> }`；`u32` 是本地日，语义为“该日之前免疫，该日当天起可再感染”。
- `DeathCause` 追加 `Maternal=8`、`Infant=9`；既有 0–7 不变。
- 新增 `ChangeSet::SetImmunity`，放在 `SetBeingLife` 附近；applier 只允许活人/存在的人。
- `worldctl info` 追加 `health` 对象；`state_view` 追加 `HealthView`。
- 不改 tick 顺序、不改 RNG 流类型；SEIR 增加年龄查表与医疗容量判断。

## 4. 输入与约束

- 必读 `docs/13`、`docs/14`、`docs/05`、`docs/06` CAP-030、`docs/09` OPEN-44、`docs/10`、`docs/16` R29。
- 现实参照：
  - 季节性流感总体 CFR 0.1%（Taubenberger & Morens 2006，R7a 已用）。
  - 分年龄 CFR 梯度是作者量化：0–4 10bp、5–17 2bp、18–49 5bp、50–64 15bp、65+ 60bp；不是直接抄某国年龄别 CFR。
  - 孕产妇死亡比 5/100,000 活产（WHO 2020 瑞士估计附近），仅作 D2 参照；年龄倍数（<18 2×、35+ 2×、40+ 5×）是作者规则。
  - 婴儿死亡率 2.4/1,000 活产（UN IGME 2023 瑞士附近），折成每日风险；不是直接年龄别表。
  - 免疫期 180 天是“一个流感季”的设计默认；没有同株血清学数据。
- 不可违反：整数日、BTreeMap 顺序、不得用浮点、不得让 SEIR 直接写 `Being.alive`（疾病死亡仍由 Aging 收口）。
- 未决事项默认：OPEN-44 只收窄疾病/医疗 v1；接触网络、疫苗、政策、多种疾病仍 OPEN。

## 5. 设计摘要

- `Health` 只存免疫到期日；医疗容量按地点活人和既有医疗档位**派生**，不复制一份会漂移的占用表。
- SEIR 的“已感染”集合改为 `open_cases` 的 E/I，而不是全部历史转移；免疫由 `Health` 判。
- 引入：没有活跃病例且当天日界时，按 0.5%/日抽一次零号病例。按 28 人世界一年期望约 1.8 次，对齐 R23 档案里 2 例轻症的观测。
- 暴露：写 `seir.exposed`，同 change set 把精力降 1,500bp（不低于 0）。
- 恢复：写 `seir.recovered`，同 change set 设免疫到 `day + 180`。
- 传染期结束：计算年龄别 CFR；若该地点活跃病例序号 < 医疗容量，则 CFR × 40%。抽中则写 `seir.died`，由 Aging 下一日收口为 `Disease(6)`。
- 孕产妇死亡：Aging 在日界扫描 `birth_day == current_day - 1` 的出生记录，对仍活着的母亲按 MMR 抽一次；命中写 `Maternal(8)`。
- 婴儿死亡：Aging 对 `age_days < 365` 的活人每日按 NMR 折日风险抽一次；命中写 `Infant(9)`。
- 投影：模块级 `HealthView` 报免疫人数、活跃病例、地点容量/占用、三种死亡计数；`worldctl info` 只报摘要，不复制全部行。**不加入 `StateLayerKind` 第六层**，本批 forbid `apps/studio/**`。

## 6. 测试与验收

- 新增单测：
  - `health` 免疫到期语义；`age_cfr` 五档；治疗容量与 CFR 折减；MMR/NMR 日风险换算。
  - `seir` 免疫期内不再暴露、到期后可再暴露；恢复写免疫；治疗内/外 CFR 分歧的确定性夹具。
  - `applier` `SetImmunity` 写入/清除/拒绝未知人。
  - `aging` 孕产妇死亡（高 MMR 诊断夹具）、婴儿死亡（高 NMR 诊断夹具）与死因码。
  - `state_view` health 行/计数；`worldctl info` health 字段。
- 确定性/golden：kernel-vectors schema 31；world-golden 234 向量按生成器不变；28 人/1000 人真实 replay。
- 存档：schema 30 拒绝、31 round-trip。
- 真实世界：28 人一年、1000 人 1,000 tick，观察 health 计数与事件；若有疾病/出生死亡，记录实际 hash 与原因计数。
- 人口六臂：允许计数改变（这是行为改动），但必须解释每个变化；不能为了保住旧计数削弱模型。

### 验收命令

```text
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --jobs 2 -- -D warnings
cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2
just check-generated
just check-boundaries
just check-assets
cargo run --quiet -p kernel-vectors -- --check
cargo run --quiet -p world-golden -- --check
cargo run --quiet -p repo-map -- --check
node jobs/grid-audit-v2/verify-grid-audit.mjs
just test-population
```

## 7. 风险与恢复

- 主要风险：免疫状态让 28 人默认年 hash 变化并可能多病例；医疗容量阈值让 CFR 变得非线性；MMR/NMR 概率低，默认世界可能多年不触发，必须用诊断夹具证明路径。
- 失败检测：SEIR 免疫测试、Aging 诊断夹具、schema 31 拒绝测试、两档 replay、人口六臂逐项对照。
- 回滚：回退本批提交并恢复 schema 30；旧快照不迁移。

## 8. 交接

- 后续 R30 可用 `Health` 与 `health` 投影做多年回放；R31 可把医疗资源接到玩家命令。
- 仍 OPEN：接触网络、医院/医生实体、疫苗/隔离、多种疾病、真实年龄别 CFR 校准。
