# r33-real-calendar 契约：真实公历投影 v1

## 1. 身份与状态

- job_id：r33-real-calendar
- 状态：in_progress
- owner：MainAgent
- 开始日期：2026-11-29
- 依赖 job / 外部决策：无；用户已确认“日历先参考现实世界，现实世界为主”
- 是否可与其他 job 并行：no；本批要改 `world-domain` 与 `worldctl`，与 R32 恢复存在文件重叠风险
- 并行时不会触碰的其他 owned paths：不适用

## 2. 目标

`worldctl info` 与 `world-domain::civil` 提供真实 Gregorian 公历投影：tick 0 = 1978-01-01，闰年、月长、星期按公历规则；不改 `WorldClock`、不升 schema、不改任何 `state_hash`。

### 对应 capability

- `CAP-017` 历法投影（时间系统）

### 非目标

- 不做天文时间（星历、日出日落、节气）、不做多速率时间轴；`S6-E0` 的“天文时间未接”保持。
- 不做 UI 展示（Studio 日期列留到后续批次）。
- 不做多世界各自配纪元（`WorldMeta` 加字段要升 schema，本批明确不动）。
- 不改 `WorldClock.days_per_year`、不引入闰年进 `WorldClock`：那会让 400+ 处 `days_per_year` 消费者改变行为，属于不可逆边界，留给 ADR。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/world-domain/src/civil.rs        （新建）
crates/world-domain/src/lib.rs          （只加 pub mod civil;）
tools/dev/worldctl/src/commands.rs      （只改 info 输出，加 civil_date 等字段）
jobs/r33-real-calendar/**               （契约、证据、比对脚本）
docs/05-domain-runtime-contracts.md     （§2.2 补公历投影段）
docs/15-144-grid-audit.csv              （只改 S6-E0、S7-E0 两行证据）
docs/13-world-engine-core-rewrite.md    （只加 R33 一行）
```

### Forbidden paths（即使相关也不改）

```text
crates/world-sim/src/state.rs           （WorldClock / WorldMeta / schema）
crates/world-domain/src/calendar.rs     （现有 WorldClock 语义）
crates/app-api/**                       （投影与 TS 契约）
apps/studio/**                          （UI）
crates/world-sim/src/systems/**         （任何系统行为）
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：**no**
- 理由：`civil` 是只读投影，不写状态；`worldctl info` 是命令行 JSON，不是跨进程 DTO。

## 4. 输入与约束

- 必读文档：`docs/05` §2.2、`docs/14` §7、`docs/13` §R18（365 天世界历）、`docs/09` OPEN-07（天文/历法后端）
- 相关 ADR：无新增；公历规则是规范不是观测
- 当前数据/快照版本：`SchemaVersion=31`、`GeneratorVersion=4`
- 不可违反的不变量：tick 是唯一权威；投影不写回；纯整数、无浮点、无平台 `libm`；同一 `(clock, tick)` 在所有平台投影相同
- 未决事项及采用的默认：纪元固定 1978-01-01（Alptal 数据起点）；公历规则用 Gregorian（4/100/400）
- 安全能力：无
- 禁止引入的依赖/技术：`chrono`、`time`、`icu`、任何依赖系统时区数据库的库

## 5. 设计摘要

- 模块与依赖边：`world-domain::civil` 只依赖 `crate::Tick` 与 `crate::calendar::WorldClock`；无新 crate 依赖。
- 状态写者：无。`civil` 不产生 mutation、不进快照。
- 新命令/事件/proposal：无。
- 失败与降级：非法日期（月/日越界）、年份超出 `i32`、tick 早于纪元 → 显式错误，不回绕。
- 性能规模与最坏输入：O(1)；`i64::MAX` 天也必须不 panic。
- 回滚方案：删除 `civil.rs` 与 `info` 三行；无状态迁移。

### 行为提取表（领域 job 必填）

| 来源证据（旧代码路径/测试） | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| `calendar.rs:266` 的 `tick_to_local_datetime` | tick 0 → year 1 / day 0 | 不改；civil 另行投影 | 现有单测保持 |
| Python `datetime.date(1978,1,1)` | 周日，距 1970-01-01 2922 天 | `civil_from_days(0) == 1978-01-01`，ISO 星期 7 | `civil.rs` 单测 |
| Python `date(1980,2,29)` | 周五，距纪元 789 天 | 闰年存在 2 月 29 日 | `civil.rs` 单测 |
| Python `date(2100,2,28)` | 周日；2100-03-01 周一 | 百年不闰：2100-02-28 后直接 3 月 1 日 | `civil.rs` 单测 |
| `date(2026,11,29)` | 周日，距纪元 17,864 天 | 默认 28 人世界第 17,864 天投影为 2026-11-29 | `civil.rs` + `worldctl info` |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：8 个公历锚点（1978-01-01 周日 … 2100-03-01 周一）
- 边界/失败：`days_in_month(2023,2)==28`、`(2024,2)==29`、`(2100,2)==28`、`(2000,2)==29`；非法月 0/13、非法日 0/32、平年 2 月 29 日 → `None`
- 确定性/golden：1978-01-01 至 2026-12-31 共 17,897 天逐日 `civil_from_days(days_from_civil(d)) == d`，且每日 `days_in_month` 求和等于年长
- 回放/存档：不涉及状态；`worldctl info` 输出 `civil_date`
- 权限/安全：不涉及
- UI/E2E：本批不做
- 性能（如有）：不涉及

### 验收命令（从仓库根运行）

```text
cargo test -p world-domain civil
cargo build -p worldctl
target\debug\worldctl.exe new --dir .tmp\r33-world
target\debug\worldctl.exe info --dir .tmp\r33-world
target\debug\worldctl.exe tick --dir .tmp\r33-world --ticks 8760
target\debug\worldctl.exe info --dir .tmp\r33-world
python jobs\r33-real-calendar\compare_with_python.py
cargo test --workspace --all-targets --jobs 2 -- --test-threads=2   （门禁，记录退出码）
```

### 完成定义

- `worldctl info` 在 tick 0 打 `civil_date=1978-01-01`、在 8,760 tick 打 `1979-01-01`。
- 17,897 天全量 round-trip 通过；Python 比对差异 0。
- `state_hash` 与改动前一致（只读投影不改状态）。
- `verification.md` 写实测/推断/未验证/偏差。
- `docs/15` 的 `S6-E0`/`S7-E0` 证据列更新，D 级不擅自升。

## 7. 风险与恢复

- 主要风险：公历算法边界（负年、i64 极值）算错；用锚点 + 全量 round-trip + Python 比对兜底。
- 失败检测：单测红、`worldctl info` 日期不符、`state_hash` 变化。
- 回滚步骤：`git revert` 本批提交；无数据迁移。
- 备份/数据恢复：不涉及。
- 需要人工确认的门：D3 判定。公历是规范不是观测，本批不声称 D3。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`world_domain::civil::{CivilDate, civil_from_days, days_from_civil, civil_date_at}`；`worldctl info.civil_date`
- 下一 job 入口：`S6-E3` 的分布级回放（用 `civil_date` 给模拟序列一个真实日期坐标）；`S6-E0` 的天文时间（OPEN-07）
- 若阻塞：blocker / evidence / unblock_condition / resume_trigger / owner_gate。
