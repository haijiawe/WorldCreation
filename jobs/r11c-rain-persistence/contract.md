# r11c-rain-persistence 契约

## 1. 身份与状态

- job_id：r11c-rain-persistence
- 状态：done（2026-11-28 收口；验收见 `verification.md`）
- owner：主 Agent（用户授权本轮直接在本地 git 收口）
- 开始日期：2026-11-28
- 依赖 job / 外部决策：R11b（`jobs/r11b-rain-calibration`，已收口）；OPEN-41 已取 B，本批只补「湿干持续」，不改年均总量口径
- 是否可与其他 job 并行：no；原因：会换掉同 seed 的天气序列，六臂人口基线、水账与哈希都要重测
- 并行时不会触碰的其他 owned paths：不适用

## 2. 目标

把「每天独立抓阄」的默认日雨改成**按 256 天分块的二态 Markov 链**：湿→湿 743‰、干→湿 333‰，让湿日比例仍约 56.4%，同时把真实数据的平均连旱 3 天、平均湿段 3.9 天带进默认世界。

### 对应 capability

- `CAP-012`：L3 气候层；本批不改生成器气候带，只改世界天气过程的默认参数。
- `CAP-031`：气候、天气、环境退化；日雨的湿干持续性属于天气层。

### 非目标

- **不做极端尾分布**。真实 P99 59.9 mm、最大 160.4 mm；本批仍用 `1..=21 mm` 均匀雨量（按整毫米抽再换算成微米），尾部截平留给 R11c2。
- 不做季节分布（月湿润比例 0.48–0.68、5–8 月最湿）；本批的链全年同参数。
- 不改 `DEFAULT_WATERSHED_CAP_M3_PER_DAY`（13,699 m³/日）；不改 `calibration_digest`；不升 `SchemaVersion`。
- 不声称 D3：没有逐日回放，也没有极值/季节证据。

## 3. 范围与所有权

### Owned paths

```text
crates/world-sim/src/systems/hydrology_system.rs
crates/world-sim/tests/rain_persistence.rs          # 新增，跨日统计
crates/world-sim/CALIBRATION.md
tests/population/baseline.json                      # 重钉计数/哈希/粮食，band 不动
jobs/r11c-rain-persistence/**
docs/06-feature-matrix.md                           # CAP-031 补 R11c1 证据
docs/11-open-work.md                                # §3.0c
docs/13-world-engine-core-rewrite.md                # R11c1
docs/14-execution-spec-v2.md                        # R11c1 手册
docs/15-144-grid-audit.csv                          # S6-E3 证据
AGENTS.md
HANDOVER.md
README.md
```

### Forbidden paths

```text
crates/world-hydro/**          # 产流系数 / 暴雨情景不在本批
crates/world-gen/**            # 生成器气候层不在本批
crates/app-api/**              # 不动物化
crates/world-sim/src/state.rs  # 不升 schema，不加天气状态字段
docs/design/**                 # 只读参照
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：**no schema**；但同 seed 的天气序列会变（这是本批的目的），因此所有 `state_hash`、粮食与人口计数要重新测量。
- 若 yes：不适用。

## 4. 输入与约束

- 必读文档：`AGENTS.md`、`docs/13` §R11、`docs/14` §R11、`docs/05` §5.1、`docs/06` CAP-012/031、`docs/09` OPEN-41、`docs/10`。
- 相关 ADR：ADR-0004。
- 当前数据/快照版本：`SchemaVersion` 25、`GeneratorVersion` 4。
- 不可违反的不变量：整数、无浮点、无墙钟；同 seed 同 day 必得同一天气；不新增全局 RNG；不跳过 tick。
- 未决事项及采用的默认：极端尾与季节分布明确留给 R11c2；取水许可保持 OPEN-34。
- 安全能力：无模型、无网络、无文件写入世界。
- 禁止引入的依赖/技术：不新增运行时依赖。

## 5. 设计摘要

- 模块与依赖边：只改 `world-sim::systems::hydrology_system` 的降雨入口；`world-hydro` 不动。
- 状态写者：仍是 `HydrologySystem` 唯一写 `WorldState.hydro`。
- 天气状态：**不落世界状态**。用 256 个世界日一块的确定性分块 Markov 链；给定 `(world_seed, planet, day)` 可重算当天天气，`rain_on` 仍可单独解释某一天。
- 分块起点：`block = day / 256`，`offset = day % 256`；块内先抽初始湿日（572‰），之后按 `WET_TO_WET_PER_MILLE=743` / `DRY_TO_WET_PER_MILLE=333` 转移；每湿日再抽 `1..=21 mm`。雨量按整毫米抽再乘 1,000 换算成微米；R11b 当时在 `1..=21_000 µm` 上半开区间抽，均值是 10.5 mm，不是反解用的 11 mm，本批一并修正。
- 边界：每块第 0 天重置初始状态；这是已知 D2 限制，块长 256 天远大于真实最大连旱 36 天，边界重置概率约 1/256 天。
- 失败与降级：时钟日长为 0 时返回系统错误；RNG 错误照旧返回 `SystemError::Rng`。
- 回滚：还原 `rain_on_planet` 的独立抓阄实现，删除新测试，恢复 `tests/population/baseline.json`。

### 行为提取表

| 来源证据 | 可观察行为 | 新契约/规则 | 测试 |
|---|---|---|---|
| R11b `rain_on_planet` 两次抽取：抓阄 + 均匀雨量 | 湿日比例 57.2%、平均连旱约 1.5 天 | 二态 Markov：743/333，稳态 564‰ | `rain_persistence.rs` |
| `alptal_daily_stats.json` 的 `transitions_per_mille` / `consecutive_dry_days` | 真实湿→湿 743、干→湿 333；连旱均值 3、P90 6、最大 36 | 用同一组整数转移概率；块长 256 | 同上 |
| 真实湿段均值 3.9、P90 8、最大 30 | 独立模型湿段约 1.75 天 | 743/333 使湿段均值约 3.9 | 同上 |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：`rain_persistence.rs` 用 `rain_on` 跑 **48,000 天**，断言湿日比例 56.4%±1pp、平均连旱 3.0±0.3、平均湿段 3.9±0.3、最大连旱 ≥15、湿润日均 11 mm±0.1、年雨与实测差 <2%。原写 10,000 天，分块链有效样本少、湿日比例偏差可到 1.5pp，加长只为压抽样误差，不是放宽判据。
- 边界/失败：旧独立模型下该测试必须红（平均连旱约 1.5）；改实现后转绿。
- 确定性：同一 world/tick 两次 `rain_on` 逐位相同；相邻块边界不 panic。
- 回放/存档：不改 schema；现有 replay 测试必须全过。
- 人口：六臂 census 重测，逐字段比较，只重钉锚点，不放宽 band。
- 性能：`rain_on` 最坏 256 次循环，单日 512 次 RNG 抽取；不新增性能声明。

### 验收命令

```text
cargo test -p world-sim --test rain_persistence
cargo test -p world-sim
cargo test --manifest-path tests/population/Cargo.toml
cargo test --all-targets
cargo run -p world-golden -- --check
cargo clippy -p world-sim --tests -- -D warnings
cargo fmt --all --check
node jobs/grid-audit-v2/verify-grid-audit.mjs
node jobs/docs-r8-r10-sync/check-docs-sync.mjs
```

### 完成定义

- 对应 CAP 有真实入口和证据；D 级仍为 **D2**。
- 六臂基线重钉后全过，band 未改。
- `verification.md` 写实测/推断/未验证/偏差。
- 极端尾与季节分布明确留给 R11c2。

## 7. 风险与恢复

- 主要风险：Markov 链让连旱变长，作物/人口可能移动；若移动超过 band，不能放宽，先查明是模型合理后果还是参数错。
- 失败检测：`rain_persistence.rs` 红、`cargo test -p world-sim` 红、population 任一 band 红。
- 回滚：见 §5。
- 备份：派生 JSON 可重生成；原始 XLSX 只读。
- 人工确认：无；用户已授权本地 git 收口。

## 8. 交接

- 完成后路径：`crates/world-sim/tests/data/alptal_daily_stats.json`（新增连续段/转移字段）、`jobs/r11c-rain-persistence/verification.md`。
- 下一 job：R11c2（极端尾分布）或 R11d（季节分布）。
- 阻塞：无。
