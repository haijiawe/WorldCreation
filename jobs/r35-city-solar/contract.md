# r35-city-solar 契约：城市坐标与当地太阳时间

## 1. 身份与状态

- job_id：r35-city-solar
- 状态：in_progress
- owner：MainAgent
- 开始日期：2026-11-29
- 依赖 job / 外部决策：R28（`City` 实体）、R33（`CivilDate`）、R34（`astro`）；用户 2026-11-29 定顺序“1 城市坐标 → 2 节气月相 → 3 Studio”
- 是否可与其他 job 并行：no；升 schema
- 并行时不会触碰的其他 owned paths：不适用

## 2. 目标

让 `City` 携带可用的地理坐标与时区，从而能对“世界当前 tick + 某个城市”算出当地公历日期与日出/日落/昼长；`worldctl astro` 在给 `--world-dir --city` 时走这条路径。

### 对应 capability

- `CAP-017` 历法投影（时间系统）/ 城市坐标部分
- `S6-E0` / `S7-E0` 时间格补证据（仍 D2）

### 非目标

- 不做真实地形/高程/边界，不把 5×5 抽象网格换成经纬度网格。
- 不做夏令时（`utc_offset_minutes` 是标准时固定偏移）。
- 不做城市间距离/运输改算（运输仍是曼哈顿距离）。
- 不改任何系统行为、RNG、tick 顺序；只加只读字段与只读投影。

## 3. 范围与所有权

### Owned paths

```text
crates/world-domain/src/version.rs        （SchemaVersion::CURRENT 31→32）
crates/world-sim/src/geo.rs               （CityReference 加 utc_offset_minutes）
crates/world-sim/src/state.rs             （City 文档：坐标可用于太阳投影）
crates/world-sim/src/astro.rs             （加 city_solar）
crates/world-sim/src/lib.rs               （如需导出）
tools/dev/worldctl/src/cli.rs             （astro 加 --world-dir --city）
tools/dev/worldctl/src/commands.rs        （城市路径）
tests/world-golden/golden/world-golden.txt（重生成）
crates/*/tests/** 中固定 schema/hash 的断言（只改数字）
jobs/r35-city-solar/**
docs/05、docs/13、docs/15、docs/16、AGENTS.md
```

### Forbidden paths

```text
crates/world-sim/src/systems/**           （行为）
crates/world-domain/src/calendar.rs       （世界历）
apps/studio/**                            （UI 留给 R37）
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：**schema 31→32**（`CityReference` 多一个字段）；RNG/tick/系统顺序不变。
- 理由：坐标是开局事实，必须随快照持久化；旧快照（31）显式拒绝，不静默补默认值。

## 4. 输入与约束

- 必读：`docs/05` §7.1、`docs/13` R28/R33/R34、`crates/world-sim/src/geo.rs`
- 当前版本：`SchemaVersion=31` → 32，`GeneratorVersion=4` 不变
- 不变量：坐标只读、不参与裁决；`state_hash` 会变，但事件/变更计数必须逐位不变
- 未决事项默认：时区用标准时固定偏移（不做 DST）；坐标沿用 15 个参照城市的公开中心点
- 禁止引入依赖：`chrono`/`tzdata`/`icu`

## 5. 设计摘要

- `CityReference` 加 `utc_offset_minutes: i16`（15 城各一个标准时偏移）。
- `City` 的 `reference` 从“只展示”升级为“可参与太阳投影的坐标来源”；文档明确它仍是 SEEDED（作者选取的 15 个气候代表城市）。
- `world_sim::astro::city_solar(clock, tick, city)`：`civil_date_at(clock, tick)` → `daylight(date, GeoPoint, tz)`；城市无 `reference` 时返回显式错误。
- `worldctl astro`：`--world-dir --city <id>` 与 `--lat --lon --date` 二选一，同时给报错。
- 失败路径：未知城市、城市无参照、经纬度越界、日期越界都显式报错。

### 行为提取表

| 来源证据 | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| 宿州参照城市 33.63N/116.98E/+480 | 世界 tick 0 = 1978-01-01，日出约 07:00 | `city_solar` 对 28 人世界的宿州城给出 1978-01-01 的日出日落 | 单测 |
| R33 `civil_date_at` | tick 8,760 = 1979-01-01 | 投影随 tick 前进 | 单测 |
| R28 7 城 | 每城都有 `reference` | 7 城都可投影 | 真实世界查询 |

## 6. 测试与验收

- 正向：28 人 seed 1 世界，7 城 × tick 0 的 `city_solar`；宿州城日出/日落与 R34 单点一致
- 边界：城市无 `reference`、未知城市 id、纬度越界
- 版本：schema 31 快照拒绝，32 可读
- 重钉：`just world-golden`、`just test-population` 六臂、28/1000 人 hash
- 真实入口：`worldctl astro --world-dir <dir> --city <id>`

### 验收命令

```text
cargo test -p world-sim astro
cargo test -p world-sim --test solar_anchors
cargo test -p world-store
cargo test --workspace --all-targets --jobs 2 -- --test-threads=2
just world-golden
target\debug\worldctl.exe astro --world-dir .tmp\r35-world --city <id>
```

## 7. 风险与恢复

- 主要风险：升 schema 使所有旧世界不可读（预期）；`state_hash` 全部重钉（预期，行为不变）
- 失败检测：事件/变更计数变化、系统测试红、golden 不一致
- 回滚：`git revert`；旧快照仍被 R34 之前版本读取

## 8. 交接

- 完成后路径：`world_sim::astro::city_solar`、`CityReference::utc_offset_minutes`
- 下一 job：R36 节气/月相、R37 Studio 显示
