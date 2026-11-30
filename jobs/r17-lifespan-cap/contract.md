# r17-lifespan-cap：寿数改为硬上限，死亡只由年龄别表驱动

- 批次：R17（2026-11-28）
- 状态：passed（2026-11-28，见 [verification.md](verification.md)）
- 设计格：`S6-E7`（社会/人口/健康），CAP-050；目标 D2，不升 D3
- 关联：R15 年龄别死亡率、R16 死因账本、OPEN-44

## 1. 问题

R15 把全年龄 8‰ 换成 UN WPP 2024 瑞士年龄别全因死亡率，但 `aging::draw_lifespan` 仍独立均匀抽 **70–98 岁**的 `lifespan_days`，`initial_life` 再把年龄夹到 `lifespan_days - 1`。这相当于在年龄别表之外又放了一条“到期必死”的死亡过程：

- 第二年 3 条 `being.died` 全在 tick 8640、actor 46，原因全是 `OldAge`；不是三个人在同一天真实寿终，而是初始 84 岁的人抽到 85 岁寿数后被夹到 84，满一年一起到期。
- 年龄别表本身从出生算的 period life expectancy 是 **84.07 岁**（用 `demography_switzerland_2024.json` 的 22 段男女合计 q 值逐日累加），已经对齐 BFS 的 84.2；再叠一个 70–98 均匀寿数只会把死亡时点提前并制造边界效应。
- 用户要求“死亡以现实年龄别死亡率为参照”；当前模型有两个死亡写者（年龄别抽签 + 寿数到期），不满足这个口径。

## 2. 方案

- `Life.lifespan_days` 保留，但只作为**生理硬上限**：所有初始人与新生儿都设为 `MAX_LIFESPAN_YEARS = 98` 年，不再从 70–98 均匀抽。
- 为了不移动 `BeingTraits` 随机流后续抽签的位置，`initial_life` / `newborn_life` 仍消耗一次原来的 `draw_starting_age` + 一次寿数抽签；寿数抽签结果丢弃，只用于保持流位置。改名 `consume_lifespan_draw`，避免“抽了却不用”的误解。
- `initial_life` 不再把年龄夹到 `lifespan_days - 1`；起始年龄上限 85，低于 98 的硬上限，不需要夹。
- `AgingSystem`：
  - 每日先对已登记者按 `AGE_DEATH_RATE_PER_MILLION_PER_YEAR` 抽 `Natural`；抽中即死，抽不中才继续；
  - 存活者年龄加一天，加完若 `age_days >= lifespan_days`（98 岁硬上限）才写 `being.died` + `OldAge`；
  - 98 岁前绝大多数人已被年龄别表抽走，`OldAge` 变成稀有硬上限，不再是第二死亡过程；98 岁当天仍可能先被 `Natural` 抽走。
- 不改 `being.died` 12B、不改 `being.death_cause` 1B、不改 `SchemaVersion=25`、不改 `DeathCause` 码。

## 3. 非目标

- 不引入疾病/意外概率、分年龄生育率、婴儿/孕产妇死亡、SEIR 实际死亡。
- 不改 `being.died` 的 12B payload，不改 `SchemaVersion`，不新增状态字段。
- 不改默认 28 人开局、出生率、六臂 band 宽度；只重钉受初始寿命变化影响的 `state_hash` 与必要的人口计数。
- 不把 R16 的“第二年 3 条 OldAge”继续当 R17 的结果；那是 R16 的边界证据，R17 必须给出新的跨年读数。

## 4. 拥有路径

```text
crates/world-sim/src/aging.rs
crates/world-sim/tests/demography_calibration.rs
crates/world-sim/CALIBRATION.md
docs/06-feature-matrix.md
docs/09-open-decisions.md
docs/13-world-engine-core-rewrite.md
docs/15-144-grid-audit.csv
AGENTS.md
HANDOVER.md
README.md
tests/population/baseline.json
jobs/r17-lifespan-cap/
```

不改 `crates/world-sim/src/systems/aging_system.rs` 的死亡事件布局；若测试需要新增断言，优先放在 `aging.rs` 单测与 `demography_calibration.rs`。

## 5. 验收

```text
cargo test -p world-sim --lib aging
cargo test -p world-sim --test demography_calibration
cargo test -p world-sim --lib
cargo test --manifest-path tests/population/Cargo.toml
cargo test --all-targets -- --skip the_child_receives_only_the_variables_the_spec_names
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cargo run -p boundary-check -- --rules docs/dependency-rules.json
cargo run -p world-golden -- --check
node jobs/grid-audit-v2/verify-grid-audit.mjs
```

真实入口（release `worldctl`）：

1. `new --seed 1 --archetype realistic_earth`；
2. one-shot 8,640 tick；12×720 分块；
3. 第二年续跑 8,640 tick，解析 `being.died` 与 `being.death_cause`；
4. 记录 alive/births/deaths、`state_hash`、`event_count`、archive、死因码；
5. 六臂 `census` 重测并只重钉实际变化的哈希/计数。

## 6. 完成定义

- 初始与新生 `lifespan_days` 都等于 98 年上限，RNG 流位置不变；默认年/次年不再出现“同 tick 集中寿终”的 `OldAge` 群。
- 默认年、第二年、六臂、golden、grid 全部重跑；每个变化的哈希/计数都有原始 JSON。
- `being.died` 仍 12B，`SchemaVersion` 仍 25；R16 的四系统五通道 cause 不受影响。
- 文档明确：98 是硬上限，不是“人均寿命 98”；period life expectancy 仍由年龄别表算得 84.07。
- `verification.md` 记录已实测、推断、未验证、偏差、剩余风险；无未说明的范围偏差。

## 7. 风险与回滚

- **风险**：去掉 70–98 均匀寿数后，默认 28 人世界可能多年 0 死；这是 28 人小样本和真实低死亡率的结果，不是“死亡逻辑没跑”。不能用抬高死亡率来换可见死亡。
- **风险**：所有初始 `Society.lives` 的 `lifespan_days` 改变，默认年/六臂/金样 `state_hash` 必然移动；只重钉实测值，不放宽 band。
- **回滚**：恢复 `draw_lifespan` 返回 70–98 均匀值、`initial_life` 的 `min(lifespan-1)` 夹取，以及相应测试与基线。
- **重新评估信号**：若 98 岁硬上限在多年回放中几乎不触发，保留 `OldAge` 作为稀有原因即可；若未来引入真实生命表/疾病模型，再决定是否删除硬上限。
