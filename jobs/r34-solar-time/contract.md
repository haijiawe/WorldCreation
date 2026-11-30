# r34-solar-time 契约：太阳时间投影 v1

## 1. 身份与状态

- job_id：r34-solar-time
- 状态：passed（2026-11-29，见 `verification.md`）
- owner：MainAgent
- 开始日期：2026-11-29
- 依赖 job / 外部决策：R33（`CivilDate` 公历投影）已完成；`docs/09` OPEN-07（天文/历法后端）
- 是否可与其他 job 并行：no；改 `world-sim` 与 `worldctl`
- 并行时不会触碰的其他 owned paths：不适用

## 2. 目标

给定公历日期、经纬度与时区，算出当地日出、日落、太阳正午、昼长与指定时刻太阳高度；极昼/极夜显式返回状态而不是假时间。只读投影，不写状态。

### 对应 capability

- `CAP-017` 历法投影（时间系统）/ 天文时间部分

### 非目标

- 不做星历、月相、行星位置、潮汐；不做 24 节气（需要太阳黄经的高阶项，留给 v2）。
- 不做世界内经纬度：v1 的坐标来自调用方（`worldctl astro --lat --lon`）或 R28 的参照城市，明确“不是世界坐标”。
- 不改 `WorldClock`/schema/快照/RNG/tick。
- 不改 `geo.rs` 的 15 个参照城市数据。
- 不做 UI。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/world-sim/src/astro.rs          （新建）
crates/world-sim/src/lib.rs            （只加 pub mod astro;）
tools/dev/worldctl/src/commands.rs     （只加 astro 子命令）
tools/dev/worldctl/src/cli.rs          （只加 Astro 变体）
jobs/r34-solar-time/**                 （契约、证据、比对脚本）
crates/world-sim/tests/data/solar_anchors.json  （Python astral 参照）
crates/world-sim/tests/solar_anchors.rs         （集成测试）
docs/05-domain-runtime-contracts.md    （§2.2 补太阳时间段）
docs/15-144-grid-audit.csv             （只改 S6-E0/S7-E0）
docs/13-world-engine-core-rewrite.md   （R34 一行）
```

### Forbidden paths（即使相关也不改）

```text
crates/world-domain/**                 （不加天文依赖；CivilDate 已够用）
crates/world-sim/src/state.rs          （状态与 schema）
crates/world-sim/src/systems/**        （系统行为）
crates/world-sim/src/geo.rs            （参照城市数据）
apps/studio/**                         （UI）
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：**no**
- 理由：天文是只读函数，不写状态；`worldctl astro` 是命令行工具。

## 4. 输入与约束

- 必读文档：`docs/05` §2.2、`docs/09` OPEN-07、R33 的 `civil.rs`
- 相关 ADR：无
- 当前数据/快照版本：`SchemaVersion=31`、`GeneratorVersion=4`
- 不可违反的不变量：不写状态；不用平台 `libm`，三角函数走 `world_math`（内部 `libm` crate）；浮点只用于展示投影，不进入裁决；极区不 panic
- 未决事项及采用的默认：太阳高度阈值用 NOAA 的 90.833°（含大气折射与日面半径）；时区由调用方给分钟偏移
- 安全能力：无
- 禁止引入的依赖/技术：`chrono`、`time`、`icu`、`astral`（只在 Python 比对脚本里用，不进 Rust）

## 5. 设计摘要

- 模块与依赖边：`world-sim::astro` 依赖 `world-domain::civil`（日期）与 `world-math`（sin/cos/asin/acos/atan）。
- 状态写者：无。
- 新命令/事件/proposal：`worldctl astro --lat --lon --date [--tz-minutes] [--minute]`。
- 失败与降级：纬度超出 ±90、经度超出 ±180、日期非法 → 显式错误；极昼/极夜 → `PolarState`，日出/日落为 `None`。
- 性能规模：O(1)，一次调用几十次三角运算。
- 回滚方案：删除 `astro.rs` 与 CLI 分支；无状态迁移。

### 行为提取表

| 来源证据 | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| NOAA Solar Calculator 简化算法 | 赤道春分日出约 6:00 当地太阳时 | `daylight` 在纬度 0、经度 0、UTC 偏移 0、春分附近日出 ≈ 360 分钟 | 单测 ±5 分钟 |
| Python `astral` | 15 城市 × 12 日期日出日落 | 与 astral 比对，容差 3 分钟 | `solar_anchors.json` + 集成测试 |
| 伊卢利萨特 69.22°N 夏至 | 极昼 | `PolarState::PolarDay`，日出/日落 `None` | 单测 |
| 伊卢利萨特 69.22°N 冬至 | 极夜 | `PolarState::PolarNight` | 单测 |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：宿州 2026-11-29 日出/日落与 astral 一致（±3 分钟）
- 边界/失败：极昼、极夜、纬度 ±91、经度 ±181、日期非法
- 确定性/golden：同一输入重复调用逐位相同
- 回放/存档：不涉及状态
- 权限/安全：不涉及
- UI/E2E：不涉及

### 验收命令

```text
cargo test -p world-sim astro
cargo test -p world-sim --test solar_anchors
cargo build -p worldctl
target\debug\worldctl.exe astro --lat 33.63 --lon 116.98 --date 2026-11-29 --tz-minutes 480
python jobs\r34-solar-time\compare_with_astral.py
cargo test --workspace --all-targets --jobs 2 -- --test-threads=2
```

### 完成定义

- `worldctl astro` 输出宿州 2026-11-29 的日出/日落/正午/昼长，与 astral 差 ≤3 分钟。
- 极昼/极夜不 panic、不编时间。
- 全量门禁通过，`state_hash` 不变。
- `verification.md` 记录实测/推断/未验证/偏差。

## 7. 风险与恢复

- 主要风险：NOAA 简化算法在极区误差大；用 astral 在 15 城市 × 12 日期上量化，超差就写进偏差而不是调容差。
- 失败检测：单测红、与 astral 差 >3 分钟、极区 panic。
- 回滚步骤：`git revert`；无数据迁移。
- 需要人工确认的门：D3 判定。天文是物理规律 + 公开算法，仍不声称 D3（没有“真实观测站数据”入库）。

## 8. 交接

- 完成后路径：`world_sim::astro::{GeoPoint, Daylight, PolarState, daylight, sun_altitude_deg}`
- 下一 job 入口：`S6-E0` 的节气/星历（v2）、`S6-E3` 的天气-日照联动、Studio 日出日落显示
