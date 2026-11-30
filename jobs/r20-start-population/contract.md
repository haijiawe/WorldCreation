# JOB-0200-r20-start-population 契约

## 1. 身份与状态

- job_id：`r20-start-population`
- 状态：passed（2026-11-29；verification/gates 已写）
- owner：世界引擎
- 开始日期：2026-11-29
- 依赖 job / 外部决策：R19 出生台账（未提交，工作区 `birth.rs` / `BirthRecord`）；用户确认“第一世界以现实世界为参照，人数和地区/地点由用户选，四柱由出生时刻自动生成”
- 是否可与其他 job 并行：no；R19 改动尚未提交，本批必须叠在 R19 工作区上，避免两份 `materialise.rs`
- 并行时不会触碰的其他 owned paths：不适用

## 2. 目标

`worldctl new` 可显式选择开局总人口与 Region，引擎按现实参照的年龄/性别结构生成“开局既有居民”，每人都带 `BirthRecord` 与由其出生时刻排出的四柱；不传参数时仍是 28 人、逐位保持 R19 默认世界。

### 对应 capability

- `CAP-050`：人口与开局居民规模可配置。
- `CAP-120`：开局既有居民也有先天身份账（出生时刻、四柱、性别）。

### 非目标

- 不建独立 `City` 实体；本轮“地区/城市”落到现有 `Region` / `Location`。
- 不做“外来人口名单”“逐人指定八字”“只给四柱反推出生时刻”。
- 不改 `SchemaVersion`、状态布局、RNG 域、tick 顺序、快照格式。
- 不保证任意 N 都长期不饥荒；只保证能开盘、能 tick、每人有台账。

## 3. 范围与所有权

### Owned paths

```text
crates/app-api/src/materialise.rs
crates/app-api/src/lib.rs
tools/dev/worldctl/src/cli.rs
tools/dev/worldctl/src/commands.rs
tools/dev/worldctl/src/world.rs
jobs/r20-start-population/
docs/06-feature-matrix.md
docs/09-open-decisions.md
docs/13-world-engine-core-rewrite.md
docs/14-execution-spec-v2.md
docs/15-144-grid-audit.csv
AGENTS.md
README.md
HANDOVER.md
crates/world-sim/CALIBRATION.md
```

### Forbidden paths

```text
crates/world-sim/src/state.rs
crates/world-sim/src/birth.rs（只读复用，不新增字段）
crates/world-domain/src/version.rs
crates/world-store/src/snapshot.rs
tests/kernel-vectors/
tests/population/
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：no
- 新增的是 `app-api::materialise::StartPopulation` 与 `worldctl new --beings/--region`；默认路径不传 `StartPopulation`，状态与哈希不变。

## 4. 输入与约束

- 必读文档：`docs/03`、`docs/04`、`docs/05`、`docs/06`、`docs/13` R19 段、`docs/14`、R19 `jobs/r19-birth-fate/`。
- 相关 ADR：无新增；沿用 R12/R15/R19 的“现实参照 + 确定性出生台账”。
- 当前数据/快照版本：`SchemaVersion::CURRENT=26`，`GeneratorVersion=4`。
- 不可违反的不变量：
  - 每个 `Being` 必须有且只有一条 `BirthRecord`；四柱只从出生时刻派生，不接受外部输入。
  - 开局居民无父母（`father=None`、`mother=None`）；性别由 `birth::founder_sex` 决定，祖德为 0。
  - 默认 28 人路径逐位保持 R19：同 ID 顺序、同 age 流、同 hunger/energy、同 `state_hash=8356c413…`。
  - 人口总数守恒、钱总数守恒仍由既有门禁验证。
- 未决事项及采用的默认：
  - “默认 3”按“可用 `--beings 3` 跑三人民族”落地，默认仍 28；用户上一轮已确认“默认 28 不变、支持 `--beings 3`”。
  - 地区选择用 `Region.name` 精确匹配；未指定时使用全部 14 个地点。没有 `City` 实体，不把 Location 改名成城市。
  - 现实参照使用 `aging::initial_life` 的年龄金字塔（0–15 约 1/6、16–49 约 7/12、50–64 约 1/12、65–84 约 2/12）；性别由哈希约 50/50，不另造性别比表。
- 安全能力：不适用（无 UI/网络/凭据）。
- 禁止引入的依赖/技术：不新增 crate；不引入 `rand`；不把人口清单写进内容包。

## 5. 设计摘要

- 模块与依赖边：`worldctl new` → `app_api::materialise_with_population` → 既有 `world_gen` / `BirthRecord` / `aging::initial_life`；不新增系统、不改 `world-sim` 状态。
- 状态写者：仍只有 `materialise` 在 tick 0 写 `society.beings` / `society.births` / `economy.purses`；系统运行时没有新写者。
- 新命令/事件/proposal：无新事件；只扩 CLI 与 API 参数。
- 失败与降级：
  - `total=0`、`total>100000`、空/未知 Region、选中 Region 没有 Location → `INVALID_ARGUMENT`，退出码 2。
  - 不静默退回 28 人；用户给了参数就必须按参数生成，否则报错。
- 性能规模与最坏输入：N=3、28、1000 必须能开盘并 tick；1000 人不保证一年内不饥荒，需记录读数。
- 回滚方案：删除 `StartPopulation` 分支与 CLI flag，恢复固定 `BEINGS_PER_LOCATION`；默认路径未改，回滚无状态迁移。

### 行为提取表

| 来源证据 | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| `materialise.rs:419-455` | 默认 14 地点 × 2 = 28 人，ID 连续，每人 `BirthRecord` | 不传 `StartPopulation` 时逐位不变 | 既有 `every_founder_carries_a_birth_record_without_parents` + `new.json` 哈希 |
| `aging.rs:266-297` | 起始年龄按 12 桶金字塔抽 | 自定义人口复用同一 `initial_life`，不另造年龄表 | 新测试：3 人都有 `birth_day` 且年龄在 0..85 |
| `birth.rs:founder_record` | 由 `age_days` 反推出生日/时，四柱从出生时刻排 | 自定义人口同样只调 `founder_record`，不接收外部八字 | 新测试：每人的 `bazi` 等于 `bazi_for_day` 复算 |
| `worldctl new` | 只有 seed/archetype/name | 新增 `--beings N`、`--region NAME[,NAME]` | CLI 单测 + 实跑 |
| `population_system` | 按地点配对育龄男女 | 人口分布按地点连续生成，配对不受影响 | 3 人/1000 人 tick 不崩 |

## 6. 测试与验收

### 必须新增/更新的测试

- `app-api`：`start_population_places_the_requested_number_in_the_chosen_region`（3 人、只选 1 个 Region；每人一个地点、有台账、八字复算一致）。
- `app-api`：`start_population_defaults_to_the_r19_twenty_eight`（不传参数仍 28、哈希 `8356c413…`）。
- `app-api`：`start_population_rejects_zero_unknown_region_and_over_cap`。
- `worldctl` CLI：`--beings` 解析、`--region` 解析、非法值退出码 2。
- 实测：`worldctl new --beings 3`、`--beings 28`、`--beings 1000`，各 `tick` 后读 `info` / `query being_list`，确认人数、地点分布、每人都有出生台账（通过 `query` 或临时 `explain` 验证）。

### 必跑命令

```powershell
$env:TMP = Join-Path $env:LOCALAPPDATA 'wc-test-temp'; $env:TEMP=$env:TMP
cargo test --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
```

## 7. 交付与交接

- 交付：`StartPopulation` API、`worldctl new --beings/--region`、3/28/1000 实测、R20 verification/gates、CAP/OPEN/文档同步。
- 交接：下一批可做真实城市/地区命名层、家庭/婚姻、出生台账投影；本轮不建 `City`。
- 风险：1000 人默认地点承载不足会饥荒；这是“能运行”不是“能繁荣”。需要在 verification 明写。
