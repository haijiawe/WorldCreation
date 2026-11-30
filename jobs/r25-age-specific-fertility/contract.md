# r25-age-specific-fertility 契约

## 1. 身份与状态

- job_id：`r25-age-specific-fertility`
- 状态：passed
- owner：世界引擎 / 社会人口与健康
- 开始日期：2026-11-29
- 依赖 job / 外部决策：R19（出生台账与父母）、R22（出生户号）、R23（SEIR 病死收口）、R24（出生户摘要）；OPEN-44（人口率仍不完整）
- 是否可与其他 job 并行：no；本批改 `PopulationSystem` 的母亲选择与人口基线哈希
- 并行时不会触碰的其他 owned paths：不适用

### 对应 capability

- `CAP-050`：人口动态与健康/死亡账本（追加分年龄生育证据）
- 设计格：`S6-E7` 区域/局地 社会/人口/健康，仍判 D2；本批不宣称 D3

## 2. 目标

在**不改变粗出生率总锚点**（9‰/年，参考瑞士 2024 的 8.7‰）的前提下，把“谁生孩子”从“同地点育龄女性按 id 轮流”改成“按母亲年龄的 UN WPP 2024 瑞士年龄别生育率形状加权抽签”：

- 新增 7 段年龄别生育率表（15–19、20–24、25–29、30–34、35–39、40–44、45–49），单位“每千名该年龄段女性每年活产”。
- 每次地点出生概率仍由 `birth_chance_per_million(residents, 9‰, days_per_year)` 决定，**总出生率不变**；年龄表只改变母亲被选中的相对权重。
- 没有年龄台账的 being 用显式回退权重，不伪造年龄；只有一个母亲候选时直接选她，不消耗额外随机数。
- 补参照 JSON、校准说明、单测和六臂基线；默认 28 人一年若仍 0 出生，状态哈希应保持不变。六臂 1,000 tick 没有出生，计数与六条 `state_hash` 必须逐位不变；有出生的 1,000 人一年**不承诺计数不变**：母亲 id 改变会改子女八字/性别，再改后续配对与死亡，这类变化必须由该链路解释并记录，不能当成回归。

### 非目标

- 不把总生育率（TFR）校到 1.29；本批只取年龄**形状**，总量仍由现有粗出生率 8.7‰ 锚定，避免同时改两个自由度。
- 不做婴儿死亡、孕产妇死亡、婚姻/配偶关系、户实体、抚养与继承；这些仍属 OPEN-44/OPEN-45。
- 不做疾病发生率、接触网络、医疗资源或免疫期；R23 的 SEIR 收口口径不动。
- 不改 `SchemaVersion`、快照布局、`WorldRules`、tick/RNG 流结构、`BirthRecord` 字段或出生户规则。
- 不新增 `ProjectionView`、不改 Studio 解码器或 UI；出生记录里的母亲 id 可能变化，但线缆形状不变。
- 不把“年龄别生育率形状”说成 D3；没有分年龄出生数校准、婴儿死亡与多年回放前仍是 D2。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/world-sim/src/aging.rs
crates/world-sim/src/systems/population_system.rs
crates/world-sim/tests/data/demography_switzerland_2024.json
crates/world-sim/CALIBRATION.md
tests/population/baseline.json
docs/06-feature-matrix.md
docs/09-open-decisions.md
docs/13-world-engine-core-rewrite.md
docs/14-execution-spec-v2.md
docs/15-144-grid-audit.csv
README.md
HANDOVER.md
AGENTS.md
jobs/r25-age-specific-fertility/**
```

### Forbidden paths（即使相关也不改）

```text
crates/world-domain/**            # 不改 SchemaVersion/WorldRules
crates/world-store/**             # 不改快照格式
crates/app-api/**                 # 不改投影/物化
apps/studio/**                    # 不改 UI
packages/contracts/**             # 不改线缆
tests/kernel-vectors/**           # 本批不新增 kernel 向量
tests/world-golden/**             # 不改世界生成输出
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：no
- 若 yes：不适用。母亲选择复用“本地点本 tick 已出生”的那次条件抽签（`roll ∈ [0, chance)` 均匀，按 `total_weight/chance` 放大），不新增随机抽取；无出生 tick 的 RNG 流位置完全不变。

## 4. 输入与约束

- 必读文档：`docs/13` R19–R24、`docs/14` R19–R24、`docs/06` CAP-050、`docs/09` OPEN-44/OPEN-45、`docs/15` S6-E7。
- 相关 ADR：无新增；不触碰不可逆边界。
- 当前数据/快照版本：`SchemaVersion` 27，`GeneratorVersion` 4。
- 不可违反的不变量：同一构建、同一初始快照、同一输入日志必须同哈希；人口系统只写自己的 change buffer；出生必须同 change set 先 `AddBeing` 后 `SetBeingBirth`；不得用墙钟或全局 RNG。
- 未决事项及采用的默认：OPEN-44 的分年龄生育与婴儿死亡仍未决；本批只实现“年龄形状”，总量锚点沿用 R12 的 9‰/年，来源写 UN WPP 2024 ASFR，性质写 SEEDED/HYBRID，不写 REAL 校准通过。
- 安全能力：无模型/工具/导入导出变更。
- 禁止引入的依赖/技术：不新增 crate、不引入浮点超越函数、不引入外部数据下载。

## 5. 设计摘要

- 模块与依赖边：`world-sim::aging` 提供纯常量表与权重函数；`world-sim::systems::population_system` 读取它；不产生反向依赖。
- 状态写者：仍只有 `PopulationSystem` 通过 change set 写 `AddBeing`/`SetBeingBirth`；不新增状态字段。
- 新命令/事件/proposal：无。
- 失败与降级：年龄台账缺失时使用显式回退权重；只有一个母亲候选时不抽签；RNG 失败仍返回 `SystemError::Rng`。
- 性能规模与最坏输入：每地点每天仍一次出生抽签；只有真出生时多一次母亲加权抽签。1,000 人/1,000 tick 不增加数量级。
- 回滚方案：删除表与权重函数，恢复 `mothers` 的 id 顺序选择与旧测试；恢复六臂旧哈希与文档。

### 行为提取表（领域 job 必填）

| 来源证据（旧代码路径/测试） | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| `population_system.rs` 母亲 `[(day_index+slot+1) % mothers.len()]` | 同地点育龄女性按 id 顺序轮流，年龄无差别 | 改为按年龄别生育率权重抽签；总出生概率不变 | `weighted_mother_selection_respects_age_weights` |
| `aging.rs` `is_fertile` 16–49 岁二元窗口 | 16 岁与 35 岁同样算“可生” | 保留二元门槛；在窗口内用 7 段权重区分 | `fertility_rate_is_age_specific_and_peaks_at_thirty_to_thirty_four` |
| R12 `BIRTHS_PER_MILLE_PER_YEAR=9` 与 `birth_chance_per_million` | 地点总出生率由全体居民 × 9‰ 决定 | 保持该函数与 9‰，不用 ASFR 总量替换 | `the_crude_birth_rate_anchor_is_unchanged` |
| R19 `newborn_record` 父母必须一男一女 | 母亲 id 来自同地点女性列表 | 母亲仍来自同一列表，只改选择方式 | `a_birth_carries_a_birth_record_with_both_parents` |

若某旧行为被有意放弃，写入非目标并说明用户影响；不得默默省略。

## 6. 测试与验收

### 必须新增/更新的测试

- `aging`：年龄分段边界（16、19、20、34、35、49、50）、30–34 段最高、50 岁及以上为 0、无台账回退权重。
- `population_system`：权重选择纯函数（0 权重永不选中、累计边界正确）；只有一个母亲时不消耗额外随机数；出生记录仍带一男一女父母。
- `tests/population`：六臂 1,000 tick 重跑；`alive/births/deaths`、逐地点死亡、粮食、运输四项与 R24 基线逐位一致；仅 `state_hash` 可有变化，变化须由出生母亲不同解释。**有出生的 1,000 人一年不做计数不变断言**（见 §7 修订），只要求计数变化可沿“母亲→子女八字/性别→配对/死亡”解释。
- 校准：JSON 新字段可解析；`CALIBRATION.md` 写明“形状参照、总量锚点、仍非 D3”。

### 验收命令

```powershell
$env:TMP  = Join-Path $env:LOCALAPPDATA 'wc-test-temp'
$env:TEMP = $env:TMP
cargo test -p world-sim aging --jobs 2
cargo test -p world-sim population --jobs 2
cargo test -p world-sim --jobs 2
just test-population
cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2
cargo clippy --all-targets --all-features --jobs 2 -- -D warnings
cargo fmt --all --check
just kernel-vectors
just world-golden
just check-boundaries
just check-generated
```

### 必须成立

1. 同一输入两次运行同哈希；默认 28 人一年若 0 出生，`state_hash` 与 R24 相同。
2. 六臂 `alive/births/deaths`、逐地点死亡、粮食与运输逐位不变；否则停止并解释。
3. 年龄表 7 段、单位、来源与回退规则在代码和 JSON 中各只有一处权威。
4. 不新增 schema/快照/线缆/UI 变更。

### 回滚判据

任一六臂计数变化、默认年哈希在 0 出生时变化、或 clippy/boundary 红，先回滚本批，不重钉基线掩盖。

## 7. 契约修订（2026-11-29）

原文第 2 节写“有出生的 1,000 人 census 允许哈希变化，计数不得因本批改变”，第 6 节写六臂“仅 state_hash 可有变化”。实测 1000 人同 seed 一年从 R20 的 997 alive / 1,009 being / 9 出生 / 12 死变为 995 / 1,010 / 10 出生 / 15 死；原因是 R25 改变了母亲 id，R19 又用父母八字十六字 + 子女流年二字 + 祖德决定子女性别与八字，后续配对/死亡轨迹因此改变。要求“计数不变”等于要求母亲选择不变，和本批目标矛盾。修订为：**六臂 1,000 tick 没有出生，必须逐位不变；有出生世界允许沿这条链路变化，但必须在 verification 中给出母亲年龄分布与计数差异，不得当回归或 D3 证据。** 这不是放宽已运行断言：`tests/population` 的六臂逐位断言未改。

