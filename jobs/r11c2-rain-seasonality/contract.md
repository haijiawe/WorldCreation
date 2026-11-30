# R11c2 默认日雨季节分布 + 极端尾（r11c2-rain-seasonality）

## 1. 身份与状态

- job_id：r11c2-rain-seasonality
- 状态：done（D2；2026-11-28 收口，见 `verification.md`）
- owner：dev-agent
- 开始日期：2026-11-28
- 依赖 job / 外部决策：R11c1（`r11c-rain-persistence`，已完成）；OPEN-34 的取水许可不在本批裁决。
- 是否可与其他 job 并行：no。原因：要改 `hydrology_system`、`rain_climatology` 与六臂基线，和任何改默认世界天气的 job 冲突。
- 并行时不会触碰的其他 owned paths：R11c2 不碰 UI、AI、材料、网络与 schema。

## 2. 目标

把默认日雨从「全年一组 Markov 参数 + 1..=21 mm 均匀雨量」推进到「按月变化的湿干转移 + Alptal 湿润日经验强度分布」；模型必须仍能按 `(world_seed, planet, day)` 单独重算某一天，不把天气状态写进快照。

### 对应 capability

- `CAP-031`：第一世界现实参照与默认环境参数。
- 设计格：`S6/E3` 气候与水文（仍按 `docs/15` 的 D1 记录；本批只补 D2 证据，不越级 D3）。

### 非目标

- 不做 36 天长旱尾的显式半 Markov / 重尾持续模型；本批仍用二态 Markov，长旱尾继续记为 D2 缺口。
- 不做逐日 Alptal 序列回放；只做统计对齐。
- 不改取水许可 13,699 m³/日、流域面积、人均需求与库容锚点。
- 不改 `SchemaVersion`、`calibration_digest`、RNG 算法或 tick 顺序。
- 不为非 `realistic_earth` 原型设计独立气候参数；后续世界仍继承这套默认参照，原型变化是后续批次。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/world-sim/src/systems/hydrology_system.rs
crates/world-sim/src/systems/rain_climatology.rs        （新增，静态表）
crates/world-sim/src/systems/mod.rs                     （只加模块声明）
crates/world-sim/src/systems/farming_system.rs          （只改年度读数测试的起动期断言，不改生产逻辑）
crates/world-sim/tests/rain_seasonality.rs              （新增）
crates/world-sim/tests/rain_persistence.rs              （只更新受强度模型影响的断言）
crates/world-sim/tests/rain_calibration.rs              （只更新受强度模型影响的断言）
crates/world-sim/tests/data/alptal_daily_stats.json
jobs/r11b-rain-calibration/derive_daily_stats.py        （追加月度转移与强度直方图）
jobs/r11c2-rain-seasonality/**                          （契约、生成器、读数、验收）
jobs/docs-r8-r10-sync/check-docs-sync.mjs               （只更新 D 分布期望 81/19 → 80/20）
tests/population/baseline.json                          （只重钉哈希，若计数移动则停在 band 前）
docs/06-feature-matrix.md、docs/11-open-work.md、docs/13-world-engine-core-rewrite.md、docs/14-execution-spec-v2.md、docs/15-144-grid-audit.csv
AGENTS.md、HANDOVER.md、README.md
crates/world-sim/CALIBRATION.md
```

### Forbidden paths（即使相关也不改）

```text
crates/world-domain/**、crates/world-rng/**、crates/world-hydro/**
crates/world-sim/src/state.rs
crates/world-sim/src/systems/farming_system.rs 的生产逻辑（只允许年度读数测试的起动期断言）
docs/design/world-engine-20261124/**
apps/**、tests/population/src/**（只读基线，不改断言）
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：**否**。`rain_on` 的公开签名不变；天气仍由种子、行星、世界日重算。
- 新增静态常量与私有函数，不改变 `WorldState` 字节。
- 若月份表或直方图改变，所有同 seed 天气序列与六条基线哈希会移动；这是本批预期，不是兼容性变更。

## 4. 输入与约束

- 必读文档：`docs/13` §R11、`docs/14` §6、`docs/05` §5.1、`docs/06` CAP-031、`docs/09` OPEN-34/OPEN-41、`docs/10` 确定性要求、本契约。
- 相关 ADR：ADR-0004（核心重写）。
- 当前数据/快照版本：`SchemaVersion` 25、`GeneratorVersion` 4；R11c1 已收口。
- 不可违反的不变量：
  1. 同一构建、同一 `(seed, planet, day, clock.days_per_year)` 必须得到同一天气；
  2. 同步 tick 不等待 IO；`rain_on` 不写状态；
  3. 不新增浮点裁决；所有概率与雨量是整数千分比 / 微米；
  4. 六臂 `tolerance` 与 `bands` 不得放宽；
  5. 极端尾必须由真实湿润日分布推导，不能手填一个“最大 160 mm”的假参数。
- 未决事项及采用的默认：季节按 `clock.days_per_year` 映射到 365 天年；非 365 天世界按比例缩放。OPEN-34 不改。
- 安全能力：无模型、无网络、无文件读取进入运行路径；数据表编译进静态常量。
- 禁止引入的依赖/技术：不引入新 crate、不引入运行时 JSON 解析、不使用浮点随机数。

## 5. 设计摘要

- 模块与依赖边：`hydrology_system` 读 `rain_climatology` 的静态表；`rain_climatology` 只含整数常量与来源注释，不依赖状态/IO。
- 状态写者：仍是 `HydrologySystem` 写 `Physical`；天气本身不落状态。
- 新命令/事件/proposal：无。
- 失败与降级：`days_per_year` 为 0 时按 365 处理并记录；直方图总数与常量不符时测试红；月份索引用 `min(11)` 兜底，不允许除零。
- 性能规模与最坏输入：每天重算最多 256 步；每步一次转移 + 一次直方图累计（最多 160 桶）。比 R11c1 的 1..=21 均匀抽多一个常数级循环；48,000 天测试仍应在秒级。
- 回滚方案：还原 `hydrology_system` 的 R11c1 实现，删除 `rain_climatology.rs`，还原 JSON 新字段与基线哈希，删除 `rain_seasonality.rs`。

### 行为提取表

| 来源证据 | 可观察行为 | 新契约/规则 | 测试 |
|---|---|---|---|
| `alptal_daily_stats.json` 月度 wet_fraction 0.4826–0.6806 | 湿日频率随季节变化 | 每月一组初始湿日概率与转移概率，源日期所在月决定转移参数 | 48,000 天逐月湿日比例 |
| `wet_day_rain_mm_p99=59.903`、`max=160.356` | 湿润日强度有极端尾 | 用 Alptal 湿润日 1 mm 直方图按计数抽样，含 160 mm 桶 | P99、最大、年均 |
| R11c1 的 256 天分块 | 同一天可重算、块边界重置 | 保留分块；块首按当月初始概率，块内按当月转移 | 块边界、同日重现 |
| R11b 的 1..=21 mm 均匀 | 年雨 2,265.7 mm、最长旱 21 天 | 强度改为经验分布，年均仍应≈2,297.73 mm；长旱尾仍缺 | 年雨 ±3%、最大连旱≥15 |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：`rain_seasonality.rs` 跑 240,000 天（48,000 天时月度抽样噪声会让 2 月偏 3.8pp；加密到 24 万天后各月均落回 3pp 内），逐月湿日比例与 JSON 差 ≤3pp；年均雨 2,297.73 mm ±3%；湿润日均 11.14 mm ±0.3；P99 与实测差 ≤10%；最大 ≥150 mm；最大连旱 ≥15 天。
- 默认时钟：另测 360 天默认年，月度湿日比例与 JSON 差 ≤4pp（360 天年把公历月按比例压缩，边界不完全重合）。
- 边界/失败：`days_per_year=0` 不得 panic；块边界（255/256/257）不 panic；直方图总数必须等于湿润日数。
- 确定性/golden：同一天两次 `rain_on` 逐位相同；`world-golden --check`。
- 回放/存档：不新增状态；六臂基线重钉后 21 项全过。
- 权限/安全：不涉及。
- UI/E2E：不涉及。
- 性能：240,000 天季节测试整组 6 条实测 12.74s，可接受；不新增热路径 IO。

### 验收命令（从仓库根运行）

```text
cargo test -p world-sim --test rain_seasonality
cargo test -p world-sim --test rain_persistence
cargo test -p world-sim --test rain_calibration
cargo test -p world-sim
cargo test --manifest-path tests/population/Cargo.toml
cargo test --all-targets
cargo run -p world-golden -- --check
cargo clippy -p world-sim --tests -- -D warnings
cargo fmt --all --check
node jobs/grid-audit-v2/verify-grid-audit.mjs
node jobs/docs-r8-r10-sync/check-docs-sync.mjs
git diff --check
```

每项记录真实退出码；`just verify` 若仍受本机 ruff 缓存阻塞，按环境问题记录，不改断言。

### 完成定义

- 月度季节与经验强度分布都有代码、数据、测试与读数；
- 六臂计数若移动，先查 band，不得放宽；
- 文档只写实测，不把 R11c2 说成 D3；
- `verification.md` 写清实测/推断/未验证/偏差。

## 7. 风险与恢复

- 主要风险：月度转移与块首重置叠加后，逐月湿日比例可能偏 1–3pp；经验直方图可能让年雨偏离；六臂人口/粮食可能移动。
- 失败检测：逐月比例 >3pp、年雨 >3%、P99 >10%、最大 <150、六臂 band 破。
- 回滚步骤：见 §5。
- 备份/数据恢复：数据源只读；派生 JSON 可从脚本重跑；基线可从 git 恢复。
- 需要人工确认的门：若六臂计数移动且 band 解释不了，停止并回到用户/设计，不自行放宽。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`rain_climatology.rs` 的月度表与直方图、`rain_seasonality.rs` 读数、`jobs/r11c2-rain-seasonality/verification.md`。
- 下一 job 入口：36 天长旱尾 / 半 Markov 持续（若继续），或 OPEN-34 许可重标。
- 若阻塞：blocker / evidence / unblock_condition / resume_trigger / owner_gate。
