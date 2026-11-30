# r18-fate-lifespan：命理寿元替代年龄别表，世界历改 365 天

- 批次：R18（2026-11-29）
- 状态：passed（R18 范围）
- 设计格：`S6-E7`（社会/人口/健康），CAP-050；命理内核 CAP-073；目标 D2，不升 D3
- 关联：R12 命运推动、R15 年龄别表、R16 死因账本、R17 寿数硬上限、OPEN-44

## 1. 问题

R17 把 `Life.lifespan_days` 固定成 98 岁生理硬上限，98 岁前的自然死亡全部由 UN WPP 2024 瑞士年龄别表抽 `Natural`。这解决了“70–98 均匀寿数”造成的第二死亡过程，但也把死亡时点变成了一个与个人无关的年龄表。

用户 2026-11-29 决定：

1. **命理完全替代年龄别表**：自然死亡不再按年龄别表抽签，改由四柱八字、大运、流年与事件推出个人寿元；
2. **世界历改为 365/366 天**：默认 365 天，366 天由内容包声明；不再用 12×30 的 360 天历；
3. **直接接死亡风险**：不先做只读展示，R18 首批就把命理寿元接进 `AgingSystem`。

这是一次**有意的口径反转**：R15/R17 的现实人口校准不再是默认自然死亡的依据。R18 的命理规则表是作者设定（SEEDED），不是命理典籍校准，不能声称 D3。

## 2. 方案

### 2.1 命理寿元模型（V1）

**出生投影**（`world-sim::fate_lifespan`）：

- 出生日 `birth_day = current_day - life.age_days`；因此同一个 being 在任何 tick 重算都得到同一个出生日。
- 世界年索引 `birth_year_index = floor_div(birth_day, days_per_year)`；公历投影年 `civil_year = FATE_PROXY_YEAR_BASE + birth_year_index`，`FATE_PROXY_YEAR_BASE = 2000`。初始人口可能出生在纪元前，得到 1900 年代的投影年；`year` 仍为正。
- 出生时、分由 `(world_id, world_seed, being_id, birth_day, "fate-birth-time")` 的 BLAKE3 摘要派生；稳定、不随 tick 改变。
- 经纬度固定 `(0, 0)`，时区偏移 0；`epoch_name = "fate-world-projection"`。这是**世界历投影**，不是真实天文/真太阳时。
- 用 `fate_engine::compute_chart(BirthInput)` 得到四柱与五行计数。

**命基**：

- 日主五行 `day = STEM_ELEMENT[day_pillar.stem]`；资源五行 `resource = (day + 4) % 5`。
- `support = element_counts[day] + element_counts[resource]`；`drain = 8 - support`；`balance = max(counts) - min(counts)`。
- `base_years = 84 + 2 * support - drain - balance`，夹取 `40..=95`。锚点 84 是对回 R17 的 period e0=84.07 作参照中心，不是典籍校准；首版 `65 + 3*support - 2*drain - balance` 均值约 62 岁，六臂 census（每臂 1,000 人、1,000 tick）出现 161 条 `Fate`，锚点改 84 后五臂降到 12 条。此修正在 R18 执行中记录，不在开工时预知。
- 扶抑：`support >= 5` 为强，喜 `output = (day + 1) % 5`，忌 `resource`；`support <= 3` 为弱，喜 `resource`，忌 `output`；中间取计数最少的五行（并列取编码小者）为喜，取计数最多者为忌。

**大运/流年**：

- `fate-engine::luck` 新增纯函数 API：顺逆、十年一运、逐年流年。
- 起运年龄固定 **10 岁**（V1 简化；不按出生到节气三日折算）。
- 顺逆由年干阴阳决定：阳干顺行、阴干逆行。世界没有性别字段，V1 明确**不按性别分顺逆**；这是简化，不是传统“阳男阴女顺”的完整规则。
- 大运天干五行等于喜神 `+3` 年，等于忌神 `-3` 年；大运地支与日支六冲 `-2` 年、伏吟 `-1` 年。
- 流年天干五行等于喜神 `+1` 年、忌神 `-1` 年；流年地支与日支六冲 `-1` 年、伏吟 `-1` 年。
- 事件：`AnchorLedger` 中该 being 已兑现的锚点，按原因累计：`Disaster/Plague/Conflict -2`、`Migration -1`、`Turning +2`，合计夹取 `-8..=+8`。未兑现/错过的锚点不计。
- `lifespan_years = base_years + luck + annual + events`，夹取 `1..=98`。98 仍是生理硬上限，不再固定为所有人的寿数。

**死亡**：

- `AgingSystem` 默认模式改为命理寿元；不再按 `AGE_DEATH_RATE_PER_MILLION_PER_YEAR` 抽 `Natural`。
- 第一次登记时按命理算 `lifespan_days`；每个生日（`age_days` 为 `days_per_year` 的整数倍）重算一次，事件影响在下一个生日生效。
- `age_days >= lifespan_days` 时写 `being.died` + `being.death_cause`，原因码新增 `DeathCause::Fate = 7`；`being.died` 仍 12B、cause 仍 1B、`SchemaVersion` 仍 25。
- 98 岁硬上限触发时也写 `Fate`；`OldAge` 只保留给 `with_mortality_rate_per_mille` 的固定率诊断路径与旧的生日边界测试。
- 饥饿、战争、探险、SEIR 死亡通道不改；命理只替代 `AgingSystem` 的自然死亡。否则一个饥饿的人会被命理保住，世界因果失效。

### 2.2 世界历 365 天

- `DEFAULT_DAYS_PER_YEAR` 360 → **365**；`WorldRules::default().days_per_year` 随之为 365。
- 366 天世界仍由内容包声明；`fate-engine` 的 365/366 双支持保留。
- 修正所有把“360 天/90 天季”写死为世界历的消费点：学年窗口、创伤上限、季节、外交季界、地下城期限、`FALLBACK_DAYS_PER_YEAR` 等。测试世界显式设 360 的保留，不用默认值去测 360 特例。**R18 实际未全部统一**：`customs_system` 仍按 90 天窗口、`underworld::season_of` 仍 91 天除、`is_season_start` 仍按 `days_per_year/4` 的整数边界，与 `economy::season_of` 的 floor 在 365 天边界可差一天；这条残差记在 `verification.md` §8.3，不能据此说“所有季节消费点都已统一”。
- `hydrology_system` 已有 365 默认月映射，不改其整数月投影。

## 3. 非目标

- 不做真实星历/真太阳时/经纬度；出生投影固定 `(0,0)`，`epoch_name` 明示。
- 不新增 `Sex`/`birth_tick`/`fate` 状态字段；`SchemaVersion` 仍 25。
- 不做疾病/意外概率、分年龄生育、婴儿/孕产妇死亡、`seir.died` 合并。
- 不做命盘 UI、命盘导入、批量导出；先做死亡模型。
- 不声称命理模型是现实校准或 D3；`CAP-050`/`S6-E7` 维持 D2，`CAP-073` 只扩纯函数 API。
- 不改六臂的 band 宽度、不改默认 28 人开局；只重钉实际变化的哈希与计数。

## 4. 拥有路径

```text
crates/fate-engine/src/luck.rs
crates/fate-engine/src/lib.rs
crates/world-sim/src/fate_lifespan.rs
crates/world-sim/src/lib.rs
crates/world-sim/src/aging.rs
crates/world-sim/src/death.rs
crates/world-sim/src/state.rs
crates/world-sim/src/systems/aging_system.rs
crates/world-sim/src/life.rs
crates/world-sim/src/economy.rs
crates/world-sim/src/politics/diplomacy.rs
crates/world-sim/src/underworld.rs
crates/world-sim/src/stage/anchor.rs
crates/world-sim/Cargo.toml
docs/dependency-rules.json
crates/world-sim/tests/demography_calibration.rs
tests/population/baseline.json
docs/06-feature-matrix.md
docs/09-open-decisions.md
docs/13-world-engine-core-rewrite.md
docs/15-144-grid-audit.csv
AGENTS.md
HANDOVER.md
README.md
crates/world-sim/CALIBRATION.md
jobs/r18-fate-lifespan/
```

不改 `being.died` 的 12B payload，不改 `being.death_cause` 的 1B payload；若测试需要新增断言，优先放 `fate_lifespan.rs` 与 `aging_system.rs` 单测。

## 5. 验收

```text
cargo test -p fate-engine --all-targets
cargo test -p world-sim --lib aging
cargo test -p world-sim --lib fate_lifespan
cargo test -p world-sim --test demography_calibration
cargo test --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cargo run -p boundary-check -- --rules docs/dependency-rules.json
cargo run -p world-golden -- --check
node jobs/grid-audit-v2/verify-grid-audit.mjs
```

真实入口（release `worldctl`）：

1. `new --seed 1 --archetype realistic_earth`；
2. one-shot 8,760 tick（365×24）；12×730 分块；
3. 第二年续跑 8,760 tick，解析 `being.died` 与 `being.death_cause`；
4. 五年探针（契约外补充）；
5. 六臂 `census` 重测并只重钉实际变化的哈希/计数。

## 6. 完成定义

- 默认 `AgingSystem` 不再产生 `Natural`；自然死亡只由命理寿元产生 `Fate`。
- 每个 being 的命盘、寿元、大运/流年可由纯函数重算；同一 state 任何 tick 重算逐位相同。
- `being.died` 仍 12B、cause 仍 1B、`SchemaVersion` 仍 25；`DeathCause::Fate` 码 7。
- 默认 365 天世界的季节、学年、创伤、外交季界、地下城期限都按 365 天工作；显式 360 测试世界仍可跑。
- 默认年/第二年/五年/六臂/golden/grid/全量测试全部重跑；每个变化有原始 JSON。
- `verification.md` 记录已实测、推断、未验证、偏差、剩余风险；不把命理规则表写成现实校准。
- 文档明确：R17 的现实年龄别表已不在默认自然死亡路径；R18 是作者设定的命理规则表，D2 不是 D3。

## 7. 风险与回滚

- **风险**：初始人口年龄 0–85 与命理寿元可能冲突，一部分人在第一次登记后的下一天死亡；这是“命限已过”的规则结果，不是 bug。若实测出现大规模同 tick 死亡，先检查是否寿元公式把 base 压得过低，而不是放宽断言。
- **风险**：365 天历会改变所有默认年的 `state_hash`、年龄天数、季节边界与农业读数；只重钉实测值，不放宽 band。若六臂 alive/births/deaths 大幅移动，停在 band 前查季节/年龄消费点。
- **风险**：命理寿元公式是作者设定，不是典籍校准；不能用“八字说”包装成 D3，也不能说“现实寿命 98”。
- **风险**：`world-sim -> fate-engine` 是新的 crate 依赖边；必须同步 `docs/dependency-rules.json` 与边界检查，不能靠相对路径绕。
- **回滚**：恢复 `AgingSystem` 的年龄别表路径、`DEFAULT_DAYS_PER_YEAR=360`、删除 `DeathCause::Fate` 与命理寿元模块，并恢复 R17 的 `OldAge/Natural` 基线。
- **重新评估信号**：若默认 28 人世界在命理模型下连续多年 0 死或首日大量死亡，先报告实际分布，再决定改命基公式/起运年龄/事件权重；不为了“看见死亡”抬高概率。
