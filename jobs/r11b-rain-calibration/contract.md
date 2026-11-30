# r11b-rain-calibration 契约

## 1. 身份与状态

- job_id：r11b-rain-calibration
- 状态：in_progress
- owner：主 Agent（用户授权本轮直接在本地 git 收口）
- 开始日期：2026-11-28
- 依赖 job / 外部决策：R11a（`jobs/r3-alptal-calibration-readback`，已收口）；OPEN-41（默认日雨重标，本批取「B：按 Alptal 年均总量 + 湿润日频率」）
- 是否可与其他 job 并行：no；原因：会移动 `hydrology_system.rs` 默认常数、六臂粮食读数与可能的文档基线，属于全局校准批
- 并行时不会触碰的其他 owned paths：不适用

## 2. 目标

把默认日雨的两个参数从设计默认改成 Alptal 48 年日序列标定的整数解：`RAIN_CHANCE_PER_MILLE = 572`、`MAX_DAILY_RAIN_UM = 21_000`，并让新的日雨统计测试、六臂人口基线与设计文档同步到这一版。

### 对应 capability

- `CAP-012`：L3 气候层与行星气候；本批只改世界默认日雨，不改生成器的气候带。
- `CAP-031`：气候、天气、环境退化；日雨频率与幅度是天气层的默认参数。

### 非目标

- 不做季节分布、湿干持续（Markov）、极端尾分布（P99 59.9 mm、最大 160.4 mm）——当前模型是逐日独立抓阄 + 均匀雨量，超出本批的 D2 边界。
- 不改 `DEFAULT_WATERSHED_CAP_M3_PER_DAY`（`crates/world-sim/src/water.rs:109` 的 13,699 m³/日）。改雨会让「许可 / 物理日均」从约 100% 掉到约 29.6%，但这是 OPEN-34 的业务约束，不在本批擅自改。
- 不把雨参数塞进 `calibration_digest`。当前摘要只覆盖 `world-hydro` 的 `CATALOG`，改它需要定义 `world-sim` 参数编码并移动全部快照哈希，是独立的一批。
- 不声称 D3：没有用真实逐日序列驱动同一模型并回放。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/world-sim/src/systems/hydrology_system.rs
crates/world-sim/src/water.rs                  # 只改注释里的 35% 口径
crates/world-sim/tests/rain_calibration.rs      # 新增
crates/world-sim/tests/data/alptal_daily_stats.json  # 新增，派生数据
tests/population/baseline.json                  # 只重钉六臂粮食与必要哈希，不动 band
jobs/r11b-rain-calibration/**
docs/06-feature-matrix.md                    # CAP-031 补 R11b 证据
docs/09-open-decisions.md                       # OPEN-41
docs/11-open-work.md                            # §3.0c
docs/13-world-engine-core-rewrite.md            # R11b
docs/14-execution-spec-v2.md                    # R11b 手册
docs/15-144-grid-audit.csv                      # S6-E3 证据
jobs/r3-alptal-calibration-readback/contract.md    # 只在末尾追加 R11b 后记，不改原文
jobs/r3-alptal-calibration-readback/verification.md # 只在末尾追加 R11b 后记，不改判定
AGENTS.md                                       # 当前值 / R11b 状态
HANDOVER.md                                     # 当前值 / R11b 状态
README.md                                       # 当前值
crates/world-sim/CALIBRATION.md                 # 默认日雨的新出处
```

### Forbidden paths（即使相关也不改）

```text
crates/world-hydro/**                           # 产流系数与暴雨情景已由 R11a 收口
crates/world-gen/**                             # 生成器气候层不在本批
crates/app-api/**                               # 不动物化哈希与 UI 投影
tests/world-golden/**                           # 只钉 world-gen；本批预计不动，实测确认
crates/world-sim/src/state.rs                   # 不升 SchemaVersion，不改 calibration_digest
docs/design/world-engine-20261124/**            # 只读参照
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：no。`WorldState` 不新增字段，`SchemaVersion` 保持 25；只改同一 RNG 流里「下不下」的阈值与「下多少」的上限，因此同 seed 的雨序列会变，但抽取顺序不变。
- 若 yes：不适用。

## 4. 输入与约束

- 必读文档：`AGENTS.md`；`docs/13` §R11b；`docs/14` §R11；`docs/09` OPEN-41；`docs/05`；`docs/06` CAP-012/031；`docs/10`（确定性）。
- 相关 ADR：ADR-0004（核心重写）。
- 当前数据/快照版本：`SchemaVersion` 25、`GeneratorVersion` 4。
- 不可违反的不变量：同步 tick 不读时钟；同一 seed 同一 command 日志得到同一快照哈希；除零雨分支外，雨天仍在 `1..=MAX_DAILY_RAIN_UM` 均匀抽；不得把 SEEDED 写成 REAL。
- 未决事项及采用的默认：OPEN-41 取 B（年均总量 + 湿润日频率）；OPEN-34 保持 13,699 m³/日，只记录比例变化；极端尾与持续干旱明确保留为 D2 缺口。
- 安全能力：无模型、无网络、无文件写入世界；只读测试数据。
- 禁止引入的依赖/技术：不新增运行时依赖；`serde_json` 已是 `world-sim` dev-dependency。

## 5. 设计摘要

- 模块与依赖边：`world-sim::systems::hydrology_system` 读 `RAIN_CHANCE_PER_MILLE` 与 `MAX_DAILY_RAIN_UM`；新测试在 `crates/world-sim/tests/` 读派生 JSON，不反向依赖生产代码。
- 状态写者：`HydrologySystem` 仍是唯一写 `WorldState.hydro` 的系统；本批不改写者。
- 新命令/事件/proposal：无。
- 失败与降级：参数与数据不一致时测试直接失败；模型上限低于真实 P99 是已记录缺口，不静默通过。
- 性能规模与最坏输入：不变；365 天 × 1,000 格的水账路径不新增循环。
- 回滚方案：还原 `hydrology_system.rs` 两个常数与 `water.rs` 注释，删除新测试与派生 JSON，恢复 `tests/population/baseline.json` 的六个 `grain_by_location`。

### 行为提取表（领域 job 必填）

| 来源证据（旧代码路径/测试） | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| `hydrology_system.rs:55-62` 旧常数 350 / 40,000 | 年均 2,618.875 mm、湿润日 35%、湿润日均 20.5 mm | 572 / 21,000；年均 2,296.58 mm、湿润日 57.2%、湿润日均 11 mm | `rain_calibration.rs` 三条 |
| `jobs/r11b-rain-calibration/derive_daily_stats.py` 实测 | Alptal 48 年：湿润日比例 0.564922、年均 2,297.73 mm、湿润日均 11.1428 mm | 由数据反解整数参数，不手填 | 同上 |
| `tests/population/baseline.json` 六臂 | 雨参数改变后 alive/births/deaths 逐位不变；只有粮食与部分哈希移动 | 只重钉粮食与哈希，band 不动 | `just test-population` |

若某旧行为被有意放弃，写入非目标并说明用户影响；不得默默省略。

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：`crates/world-sim/tests/rain_calibration.rs` 三条——48 年数据形状、参数由数据反解、尾部缺口被记录。
- 边界/失败：参数不一致时测试红；先以旧常数跑出红，再改常数转绿。
- 确定性/golden：`cargo test -p world-sim`；`cargo run -p world-golden -- --check`；六臂 census 两次同参跑同哈希。
- 回放/存档：本批不改 schema；用 `worldctl` 的既有 replay 测试或不额外新增。
- 权限/安全：无。
- UI/E2E：无。
- 性能（如有）：不改循环，不新增性能声明。

### 验收命令（从仓库根运行）

```text
cargo test -p world-sim --test rain_calibration
cargo test -p world-sim
cargo test -p world-hydro
cargo clippy -p world-sim --tests -- -D warnings
cargo fmt --all --check
cargo run -p world-golden -- --check
cargo test --manifest-path tests/population/Cargo.toml
just test
```

每项必须记录真实退出码；不能只写“全绿”。

### 完成定义

- 对应 CAP 有真实入口和证据。
- 无越界依赖，生成物无 diff。
- 涉及状态时 golden/replay/round-trip 通过。
- 涉及 AI 时离线和坏输出不会阻塞 tick（本批不涉及）。
- `verification.md` 已写实测/推断/未验证/偏差。
- 未完成项明确保留为后续 job，不隐藏在注释/TODO。

## 7. 风险与恢复

- 主要风险：雨参数改变粮食产量，六臂 `grain_by_location` 与基线不一致；`MAX_DAILY_RAIN_UM` 从 40 mm 降到 21 mm 会让 `world-hydro` 的暴雨情景与日雨模型更不一致，但两者本是不同入口，需在文档里写清。
- 失败检测：`rain_calibration.rs` 红、`cargo test -p world-sim` 红、population 六臂任意 band 红。
- 回滚步骤：见 §5。
- 备份/数据恢复：派生 JSON 可由脚本重生成；原始 XLSX 只读不动。
- 需要人工确认的门：无；用户已授权本地 git 收口。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`crates/world-sim/tests/data/alptal_daily_stats.json`、`jobs/r11b-rain-calibration/measure_arms.mjs`（六臂重测脚本）。
- 下一 job 入口：R11c（若要做湿干持续 / 极端尾分布）或 OPEN-34（取水许可重标）。
- 若阻塞：blocker / evidence / unblock_condition / resume_trigger / owner_gate。
