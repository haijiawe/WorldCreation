# R15 现实死亡：停止自动下地下城，改按年龄别死亡率

- 状态：passed（R15 范围）
- 开工：2026-11-28
- 收口：2026-11-28
- 主理人：MainAgent
- 用户问题：默认世界一年 5 个死者为什么全是探险？他们为什么去地下城？能不能做成真实世界的死亡逻辑？

## 1. 先回答事实：他们不是“决定”去的

现状不是人物选择，而是系统代派：

- `ExplorationSystem` 在每个本地日首 tick 运行；
- 每个至少住着 2 个活人的区域每天按 8% 概率发现一座地下城；
- `write_delves` 对每座未尝试地下城，直接取该区域 `lowest_living`（标识符最小的活人）作为深入者；
- 没有职业、年龄、意愿、装备、家庭责任或风险评估；掷骰由地下城 tier 的 `lethal_bp()` 决定，死了就翻 `alive=false` 并写 `being.died`。

所以“5 个死者全是探险”是**规则造成的必然**，不是世界里的因果。这条旧游戏规则必须退出默认现实世界。

## 2. 本批范围

本批只做三件事：

1. **默认关闭自动地下城远征**。`ExplorationSystem` 默认不再自动发现/深入地下城，也不再由系统挑选 `lowest_living` 送死；需要地下城玩法的世界或测试必须显式启用。
2. **把“无名粗死亡”从全年龄同一个 8‰ 改成年龄别死亡率**。使用 UN WPP 2024 瑞士分年龄死亡率的整数化表；寿终仍按个人 `lifespan_days`，饥饿、战争、SEIR 通道不动。
3. **让年龄金字塔有老年段**。开局年龄从 0–60 扩到 0–85，12 个桶变成「2 孩子 + 7 育龄 + 1 成熟 50–64 + 2 老年 65–84」。生育模型本身不动（仍是 9‰/年），但育龄占比从 8/12 变成 7/12，出生期望会随开局结构变化；这是为了让年龄别死亡率有老年对象，不是为了制造死亡。

允许修改：

- `crates/world-sim/src/systems/exploration_system.rs`
- `crates/world-sim/src/systems/aging_system.rs`
- `crates/world-sim/src/aging.rs`
- `crates/world-sim/tests/exploration.rs`
- `crates/world-sim/tests/demography_calibration.rs`
- `crates/world-sim/tests/data/demography_switzerland_2024.json`
- `jobs/r15-real-death/`
- `docs/06-feature-matrix.md`、`docs/13-world-engine-core-rewrite.md`、`docs/09-open-decisions.md`、`docs/15-144-grid-audit.csv`
- `AGENTS.md`、`HANDOVER.md`、`README.md`、`crates/world-sim/CALIBRATION.md`

明确不改：

- 不改 `SchemaVersion`：本批不新增状态字段；`ExplorationSystem` 的开关是系统配置，不是世界状态。
- 不改地下城/任务/边疆的事件 payload 与归档格式。
- 不改出生率算法（`BIRTHS_PER_MILLE_PER_YEAR` 与抽签公式）、人口承载、迁移、SEIR 的 `seir.died` 口径；只改开局年龄结构（见 §2 第 3 条）。
- 不改 `being.died` 的 12 字节 payload；本批仍用 actor 区分通道（46=年龄/自然，2=饥饿，31=战争，33=探险）。显式死因码留作 OPEN。
- 不改默认 28 人开局；不把默认世界改成 1,000 人。
- 不改 `docs/03-implementation-plan.md`。

## 3. 机制

### 3.1 自动下探默认关闭

`ExplorationSystem` 增加 `automatic_expeditions: bool`：

- `ExplorationSystem::new()` = `false`：默认注册表不生成地下城发现、不下探、不写探险死亡；任务/边疆由各自系统负责的部分不在此列。
- `ExplorationSystem::with_automatic_expeditions(true)`：只有测试或显式启用地下城玩法的注册表才走旧路径。
- 关闭时 `run()` 直接返回，不写任何探索事实；因此也不会再出现“系统替人决定去死”。

这是**副作用开关**，不是世界状态；重放同一世界若注册表配置不同会不同，因此 `worldctl` 仍使用默认注册表，测试单独启用。该边界写进文档。

### 3.2 年龄别死亡率

`aging.rs` 新增：

- `AGE_DEATH_RATE_PER_MILLION_PER_YEAR: [u32; 22]`：按 0、1–4、5–9、…、100+ 的分段年死亡率，取自 UN WPP 2024 瑞士男女合计的整数化值；
- `annual_death_rate_per_million(age_years)` 与 `daily_death_chance_per_million(age_years, days_per_year)`；
- `AgingSystem::new()` 使用年龄别表；`AgingSystem::with_mortality_rate_per_mille(rate)` 保留旧的**全年龄固定率**，只给测试与诊断，默认注册表不用。

`AgingSystem` 对每个已登记的人按 `Life::years(days_per_year)` 取对应年率；寿终仍先看 `lifespan_days`。开放命运锚点仍只挡“无名随机死”。

### 3.3 年龄金字塔

`STARTING_AGE_YEARS` 从 60 提到 85，`draw_starting_age` 的 12 个桶改为：

| 桶 | 年龄 | 占比 |
|---|---|---|
| 0–1 | 0–15 | 2/12 |
| 2–8 | 16–49 | 7/12 |
| 9 | 50–64 | 1/12 |
| 10–11 | 65–84 | 2/12 |

65+ 占 16.7%，让年龄别表有老年对象；育龄占比从 8/12 降到 7/12，出生期望随之小幅下降。若不愿接受出生变化，回滚这一条即可，保留前两条。

### 3.4 默认年的预期

- 28 人、年龄金字塔 0–85：年龄别表给出的年粗死亡期望低于 8‰ 的全年龄固定率；一个 28 人的聚落一年 0 死是正常的（全国 8‰ 含 20% 以上 65 岁人口）。
- 因此验收不再拿“一年必须有死亡”当成功；要看 `being.died` 的 actor/年龄是否合理，以及跨年、老年段是否按表上升。R15 实测：第一年 0 死、第二年 3 条 `being.died`，全部 actor=46（年龄/自然），没有 actor=33（探险）。

## 4. 测试与验收

- `exploration.rs`：显式启用自动远征时旧行为仍通过；默认关闭时断言 0 条 `dungeon_discovered` / `dungeon_delved` / 探险 `being.died`。
- `demography_calibration.rs`：表长度、年龄分段边界、男女合计取整、28 人年轻聚落期望、固定率测试实例不污染默认构造。
- `cargo test -p world-sim`、`cargo test --all-targets`、`cargo clippy --all-targets -- -D warnings`、`cargo fmt --all --check`、boundary、golden、六臂。
- 默认年 one-shot 8,640 tick 与 12×720 分块：记录 alive/being/出生/死亡 actor 分布、事件数、archive、state_hash；确认无 `system:33` 死亡。
- `worldctl replay --to 8640`：one-shot 与分块各自 exit 0、无 first_divergence。

## 5. 回滚

- 回滚 `ExplorationSystem` 的 `automatic_expeditions` 与 `aging.rs` 的年龄表即可回到 R14 行为；不涉及 schema，不需要快照迁移。
- 若年龄别表导致六臂/金样不可接受，保留“关闭自动下探”，把年龄表拆到 R15b，不把两件事绑成不可回滚的一步。
