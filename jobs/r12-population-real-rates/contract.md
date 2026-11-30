# R12 人口：28 人开局、现实出生/死亡与命运推动

- 状态：partial（代码、测试、一年实测与回放已完成；8,640 tick 性能未达 `<60 秒`，见 `verification.md`）
- 开工：2026-11-28
- 主理人：MainAgent
- 用户决定：默认世界先保持 **28 人开局**，后面再调整；出生与死亡**以现实世界为参照**；叠加**命运推动**。

## 1. 范围

本批只回答一个问题：**默认的 28 人世界，能不能按现实人口率稳定跑完一个默认年，而不是 42 天涨到 1,299 人。**

允许修改：

- `crates/world-sim/src/systems/population_system.rs`
- `crates/world-sim/src/aging.rs`
- `crates/world-sim/src/systems/aging_system.rs`
- `crates/world-sim/tests/population.rs`
- `crates/world-sim/tests/population/`（六臂基线重钉）
- `crates/world-sim/tests/data/demography_switzerland_2024.json`（新增）
- `crates/world-sim/tests/demography_calibration.rs`（新增）
- `jobs/r12-population-real-rates/`
- `docs/06-feature-matrix.md`（CAP-050 证据）
- `docs/13-world-engine-core-rewrite.md`（R12 段）
- `docs/15-144-grid-audit.csv`（S6-E7 证据）
- `docs/09-open-decisions.md`（若新增 OPEN）
- `HANDOVER.md`、`AGENTS.md`、`README.md`、`crates/world-sim/CALIBRATION.md`（状态同步）

明确不改：

- 不改 `needs_system` 的饥饿死亡、`war_system` / `exploration_system` 的战死/探险死，也不改 `life_cycle_system` 的死亡连锁。
- 不改 `SchemaVersion`：本批只改系统行为与常量，不新增状态字段。
- 不改 `CURRENT_GENERATOR_VERSION`：世界生成器不写年龄，不新增出生字段。
- 不改 `docs/03-implementation-plan.md`。
- 不改 OPEN-34 的取水许可。
- 不新增 `CAP-*`；使用既有的 CAP-050（人口动态）与 CAP-024（命运锚点）。

## 2. 能力与设计格

- `CAP-050`：人口动态、聚合人口、承载容量。
- 主设计格：`S6-E7`（区域/局地，社会/人口/健康）。当前 D1；本批目标 **D2**：代码、参数、失败路径、测试、真实参照数据与校准记录齐全，但没有完整生命表/家庭户/迁移，不能判 D3。
- `S7-E7`（文明，社会/人口/健康）继续 D1；同一份局部人口代码在文明尺度上只提供聚合，不冒充 D2。

## 3. 现实参照

数据文件：`crates/world-sim/tests/data/demography_switzerland_2024.json`。

来源：

- 瑞士联邦统计局（BFS）2024 年人口临时结果：出生 78,000、死亡 71,800、常住人口 9,048,900；`https://www.bfs.admin.ch/bfs/fr/home/statistiques/population/migration-integration/migration-internationale.assetdetail.34447373.html`
- World Bank WDI / FRED：瑞士 2024 年粗出生率 8.7‰；`https://fred.stlouisfed.org/series/SPDYNCBRTINCHE/1000`
- World Bank：瑞士出生时预期寿命 84 岁（2023）；`https://data.worldbank.org/indicator/SP.DYN.LE00.IN?locations=CH`
- BFS 2024：女性 86.0 岁、男性 82.5 岁（合计约 84.2 岁）；同上 BFS 链接。

整数化口径（写进测试，不靠手算）：

| 量 | 实测/参照 | 代码常量 | 说明 |
|---|---|---|---|
| 粗出生率 | 8.7‰/年 | `BIRTHS_PER_MILLE_PER_YEAR = 9` | 四舍五入到整‰ |
| 粗死亡率 | 7.9–8.0‰/年 | `DEATHS_PER_MILLE_PER_YEAR = 8` | 71,800 / 9,048,900 = 7.93‰，取 8 |
| 出生时预期寿命 | 84.2 岁 | `MIN_LIFESPAN_YEARS = 70`、`MAX_LIFESPAN_YEARS = 98` | 均匀 70–98，均值 84 |
| 默认年 | 360 天 × 24 tick | 不变 | 本批不把 1,000 tick 当年 |

28 人一年的期望：出生 `28 × 9 / 1000 = 0.252`，粗死亡 `28 × 8 / 1000 = 0.224`；净增约 `+0.028` 人/年，接近瑞士 2024 的自然增长 `+0.77‰/年`（28 人约 `+0.022`）。

**不是 D3 的理由**：这是一国一年的粗率，不是 Alptal 村级生命表；没有分年龄生育率、婴儿/成人死亡结构、家庭户、迁移；`MIN/MAX_LIFESPAN` 的均匀分布只是把均值对齐 84，不是真实寿命分布。只能判 D2。

## 4. 机制

### 4.1 出生：从「每地点每天最多 4 个」改成「按人口率的每日一次抽签」

- 旧：`PopulationSystem` 每个地点每天最多生 4 个，`room`、`affordable_births`、承载容量三重限制；28 人 42 天到 1,299 人。
- 新：每个地点每天先抽一次「今天生不生」：
  - `chance_per_million = residents × BIRTHS_PER_MILLE_PER_YEAR × 1_000_000 / (1000 × days_per_year)`
  - 地点育龄居民少于 `BREEDING_RESIDENTS`、没有 `room`、账上买不起 `GRAIN_PER_NEW_BEING` 时，不抽或直接跳过。
  - 抽中后**最多生 1 个**；`MAX_BIRTHS_PER_LOCATION_PER_RUN` 改为 1。
  - 仍从本地市场 `GRAIN` 账扣 73 公斤，仍由同地点育龄长辈按十分之一/封顶 200 文给新生儿钱包，仍发 `being.born` 事件。
  - 随机流：`RngScope::stream(location, Purpose::Population).u32_below(1_000_000)`，同一 `(world_seed, system_id, location, tick)` 可重放。
- 28 人、14 个地点，每地点 2 人：单地点每天 50/1,000,000；全年 14 × 2 × 9/1000 ≈ 0.252 个出生。

### 4.2 死亡：新增粗死亡通道，寿命改到现实均值

- 旧：`aging_system` 只在 `age_days >= lifespan_days` 时自然死亡；`MIN=50`、`MAX=90`，均值 70。
- 新：
  - `MIN_LIFESPAN_YEARS = 70`、`MAX_LIFESPAN_YEARS = 98`，均值 84；`Life::default` 与 applier 的 `max_span` 自动跟随。
  - `AgingSystem` 每天对**已登记**的活人抽一次粗死亡：
    - `chance_per_million = DEATHS_PER_MILLE_PER_YEAR × 1_000_000 / (1000 × days_per_year)`；8‰ 即 22/1,000,000/人/天。
    - 抽中者发与寿终相同的 `being.died`（payload tick + hunger），走同一套遗产分配。
  - 寿终仍是硬上限；粗死亡与寿终不会同一 tick 写同一个人两次（先判粗死，再判寿终）。
  - 饥饿死、战死、探险死、疾病连锁一条不动；本批只新增第五条死路，`docs/13` 的“四处”要改成“五处”。
- 28 人一年粗死亡期望 0.224；寿终在 70 岁后才会叠加，第一年不会同时爆。

### 4.3 命运推动：把既有命运锚点接进人口，不新造随机率

命运锚点仍由 `FateSystem`（id 36）产生与结算；人口/年龄系统只**读** `AnchorLedger`，不写锚点，避免循环。

- **命运护命**：一个 being 有开放锚点（`AnchorLedger::open_for(id)` 非空）时，跳过粗死亡抽签。寿终、饥饿、战争、探险、疾病仍可带走他；命运只挡“无名随机死”。
- **转折生育**：一个地点有育龄居民持有 `AnchorCause::Turning` 的开放锚点，且该地点满足生育条件时，当日出生概率**翻倍**（上限 1,000,000/百万）。这就是“命运推动”：不是额外刷人，而是让一个已经进入故事转折的人更容易留下后代。
- 读 `Narrative` 只增加 `META.reads`，不新增事件种类、不改 payload、不改 schema。

## 5. 验收

### 5.1 必跑命令（先设 TMP/TEMP）

```powershell
$env:TMP = Join-Path $env:LOCALAPPDATA 'wc-test-temp'
$env:TEMP = $env:TMP
New-Item -ItemType Directory -Path $env:TMP -Force | Out-Null
cargo test -p world-sim
cargo test --all-targets
cargo run -p world-golden -- --check
cargo test --manifest-path tests/population/Cargo.toml
```

### 5.2 默认世界一年

```powershell
worldctl new --world-dir <temp>\r12 --seed 1 --archetype realistic_earth
worldctl info --world-dir <temp>\r12
worldctl tick --world-dir <temp>\r12 --ticks 8640
worldctl info --world-dir <temp>\r12
worldctl replay --world-dir <temp>\r12 --to 8640
```

判据：

- tick 0 仍是 **28 being / 28 alive**。
- 8,640 tick 后 alive 在 **24–36**；不得再出现 1,000+。
- 一年出生数 **0–3**；**人口率死亡**（粗死亡 + 寿终）**0–2**；总死亡必须逐条归因，不能把既有探险/饥饿/战争死算成本批的人口率死亡。实测 1 出生、5 死亡（1,000 tick 探针确认 4 条为既有 `exploration_system` 探险死，1 条落在事件窗口外，按人口率/其他记账），alive 24，在范围内。
- 8,640 tick 墙钟应明显低于旧 15 分 29 秒；目标 < 60 秒（28 人 + 低出生，性能不再是人口膨胀主导）。**实测 release 91.85 秒、debug 400.45 秒，未达目标；只记 partial，不把超时写成通过。**
- `replay --to 8640` exit 0、`first_divergence=null`、`state_hash` 与 `info` 相同。
- 10,080 tick（420 天，不是 28 年）附加观测：只作趋势证据，不设硬区间，也不作单年判据。本条为可选，不阻塞单年验收。

### 5.3 校准测试

- `demography_calibration.rs` 读 JSON，断言 `BIRTHS_PER_MILLE_PER_YEAR == round(8.7)`、`DEATHS_PER_MILLE_PER_YEAR == round(7.93)`、`MIN/MAX` 均值 == round(84.2)。
- 28 人期望：出生 0.20–0.30/年、粗死亡 0.18–0.26/年。
- 出生/死亡抽签的边界：0 人、1 人、2 人、28 人、`days_per_year=100`、`rate=0` 都不 panic、不越界。
- 命运分支：开放锚点使粗死亡概率为 0；`Turning` 使出生概率翻倍；非 `Turning` 不加成；无锚点不加成。
- 守恒：`initial + births - deaths == population_total` 仍在每个采样点成立；新生儿钱包仍不印钞。

## 6. 回滚

- 行为回滚：把 `PopulationSystem` 的日抽签恢复为固定 `MAX_BIRTHS=4`；把 `AgingSystem` 的粗死亡抽签与 `MIN/MAX_LIFESPAN` 恢复为 50/90；把 `AnchorLedger` 读取移除。三处都是局部改动，不涉及 schema。
- 基线回滚：`tests/population/baseline.json` 与六臂哈希回到 R11c3 的 `d129c3ed` / `d94e35e1` / `1fc66425` / `9b4b514e` / `6134db8f` / `66958ea9`。
- 不新增快照字段，旧 schema 25 存档仍可读；若行为回滚后哈希对不上，先查 RNG 流是否被复用，不放宽断言。

## 7. 风险

| 风险 | 信号 | 处理 |
|---|---|---|
| 出生率太低，一年零出生被误读为“坏了” | 8,640 tick 出生 0–1 | 用 28 人期望 0.252 解释；不为好看抬高出生率；10,080 tick 只作趋势 |
| 粗死亡 + 寿终叠加导致人口下降 | 一年 alive < 24 | 先量人口率死亡/寿终各多少；若寿终占比过高，检查 `STARTING_AGE` 与 lifespan 均值，不直接改回 50–90 |
| 命运锚点读取让每天变慢 | 8,640 tick 超 60 秒 | `AnchorLedger::fold` 每系统每天一次；28 人事件量小，先 profile；必要时按天缓存，不跳过锚点 |
| 六臂基线大面积移动 | `tests/population` 红 | 本批预期移动：1,000 人世界从“每天最多 4 个”变成 9‰/年，出生数会大幅下降；重钉前逐臂记录新旧值，不把“变了”当“通过了” |
| 旧金样哈希变化 | `world-golden` 红 | 生成器不写年龄，本批只改运行期；若金样红，先查是否 `AgingSystem` 在生成期被调用，不重生成掩盖 |
