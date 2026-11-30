# R11c3 36 天长期连旱尾（r11c3-drought-tail）

## 1. 身份与状态

- job_id：r11c3-drought-tail
- 状态：done（D2；2026-11-28 收口，见 `verification.md`）
- owner：dev-agent
- 开始日期：2026-11-28
- 依赖 job / 外部决策：R11c2（`r11c2-rain-seasonality`，已提交 `f5a89a0`）；OPEN-34 的取水许可不在本批裁决。
- 是否可与其他 job 并行：no。原因：要改默认日雨的干段持续与 `rain_climatology` 生成物，任何改默认世界天气的 job 都会与它冲突。
- 并行时不会触碰的其他 owned paths：本批不碰 UI、AI、材料、网络、schema 与人口计数。

## 2. 目标

把默认日雨的干段从“全年/逐月二态 Markov 最长只能碰出约 28 天”推进到“能按 Alptal 实测风险出现 36 天长旱尾”；仍必须按 `(world_seed, planet, day)` 单独重算某一天，不把天气状态写进快照。

### 对应 capability

- `CAP-031`：第一世界现实参照与默认环境参数。
- 设计格：`S6/E3` 气候与水文（D2；本批只补 D2 证据，不越级 D3）。

### 非目标

- 不做逐日 Alptal 序列回放；不做“每一天都能对应到 1978–2025 某一天”的索引。
- 不做跨块干段继承；块首不知道上一块干了几天，仍按第 1 天起算，接受块边界截断这一近似。
- 不对 26–35 天的 0‰ 做平滑或加下限；保留“该 48 年样本里没有干段在这些长度结束”的经验值，并由 36 天 1,000‰ 强制封顶。该选择带来的过拟合风险写进 `verification.md`，不在本批用假设替换数据。
- 不改取水许可 13,699 m³/日、流域面积、人均需求与库容锚点。
- 不改 `SchemaVersion`、`calibration_digest`、RNG 算法、tick 顺序或快照格式。
- 不为非 `realistic_earth` 原型设计独立气候参数；后续世界仍继承这套默认参照。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/world-sim/src/systems/hydrology_system.rs
crates/world-sim/src/systems/rain_climatology.rs        （生成物，只由生成器改）
crates/world-sim/tests/rain_calibration.rs              （新增连旱风险表校验）
crates/world-sim/tests/rain_persistence.rs              （240,000 天 + 30–36 天尾断言）
crates/world-sim/tests/data/alptal_daily_stats.json
jobs/r11b-rain-calibration/derive_daily_stats.py        （追加 dry_run_hazard_per_mille）
jobs/r11c2-rain-seasonality/generate_rain_climatology.mjs（把风险表生成成 Rust 常量）
jobs/r11c3-drought-tail/**                              （契约、脚本、读数、验收）
docs/06-feature-matrix.md、docs/11-open-work.md、docs/13-world-engine-core-rewrite.md、docs/14-execution-spec-v2.md、docs/15-144-grid-audit.csv
AGENTS.md、HANDOVER.md、README.md
crates/world-sim/CALIBRATION.md
```

### Forbidden paths（即使相关也不改）

```text
crates/world-domain/**、crates/world-rng/**、crates/world-hydro/**
crates/world-sim/src/state.rs
crates/world-sim/src/systems/farming_system.rs（生产逻辑与测试断言都不动；水账签名只读核对）
tests/population/src/**（只读基线，不改断言的 tolerance/bands）
tests/population/baseline.json（本批六臂实测与 R11c2 逐位相同，不重钉）
docs/design/world-engine-20261124/**
apps/**
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：**否**。`rain_on` 的公开签名不变；天气仍由种子、行星、世界日重算。
- 新增静态常量与私有函数 `dry_to_wet_per_mille`，不改变 `WorldState` 字节。
- 若风险表改变，所有同 seed 天气序列会移动；本批实测 1,000 tick 六臂哈希未移动，因为长旱尾尚未在首批 1,000 天触发，原因写进验证。

## 4. 输入与约束

- 必读文档：`docs/13` §R11、`docs/14` §6、`docs/05` §5.1、`docs/06` CAP-031、`docs/09` OPEN-34/OPEN-41、`docs/10` 确定性要求、本契约。
- 相关 ADR：ADR-0004（核心重写）。
- 当前数据/快照版本：`SchemaVersion` 25、`GeneratorVersion` 4；R11c2 已收口。
- 不可违反的不变量：
  1. 同一构建、同一 `(seed, planet, day, clock.days_per_year)` 必须得到同一天气；
  2. 同步 tick 不等待 IO；`rain_on` 不写状态；
  3. 不新增浮点裁决；所有概率与雨量是整数千分比 / 微米；
  4. 六臂 `tolerance` 与 `bands` 不得放宽；
  5. 最大连旱必须由数据表的 36 天封顶，不能手写 `if day > 36` 之外的无来源分支；
  6. 风险表必须由 `alptal_daily_stats.json` 生成，不能手改生成物。
- 未决事项及采用的默认：26–35 天 0‰ 保留经验值，不平滑；块首 `dry_run=1`，不跨块继承；两者都写进风险与未验证。
- 安全能力：无模型、无网络、无文件读取进入运行路径；数据表编译进静态常量。
- 禁止引入的依赖/技术：不引入新 crate、不引入运行时 JSON 解析、不使用浮点随机数。

## 5. 设计摘要

- 模块与依赖边：`hydrology_system` 读 `rain_climatology` 的月度表、强度直方图与连旱风险表；`rain_climatology` 只含整数常量与来源注释，不依赖状态/IO。
- 状态写者：仍是 `HydrologySystem` 写 `Physical`；天气本身不落状态。
- 新命令/事件/proposal：无。
- 失败与降级：`days_per_year` 为 0 时按 365 处理；风险表长度与 `tail_start/max_run` 不符时生成器/测试红；块边界不 panic；如果 36 天桶不是 1,000‰，测试红。
- 性能规模与最坏输入：每天重算最多 256 步；每步一次转移 + 一次直方图累计（最多 160 桶）；干段只多一个整数计数与一次数组索引。24 万天持续测试实测 10.06s，季节测试 12.40s。
- 回滚方案：还原 `hydrology_system` 的 R11c2 二态 Markov，删除风险表常量与 `dry_run` 跟踪，还原 JSON 新字段、生成器与测试；缓存基线未动，无需回滚哈希。

### 行为提取表

| 来源证据（数据/旧代码） | 可观察行为 | 新契约/规则 | 测试 |
|---|---|---|---|
| `alptal_daily_stats.json` 的干段：2,541 段、最大 36 天；15–36 天风险 `[308,222,143,167,100,333,0,333,250,333,500,0,0,0,0,0,0,0,0,0,0,1000]` | 长旱不是单一转移概率能碰出的；15 天后转湿风险随已干天数变化 | 干段前 14 天用月度 `dry_to_wet`；第 15 天起用 `DRY_RUN_HAZARD_PER_MILLE`；变湿清零，继续干加一；36 天强制结束 | 24 万天最大连旱 30–36；风险表长度/末项校验 |
| R11c2 的 256 天分块 | 同一天可重算、块边界重置 | 保留分块；块首干日按 `dry_run=1`，不继承上一块 | 块边界、同日重现 |
| R11c2 的逐月湿日 48.59–67.86%、年雨 2,320.4 mm | 季节与年总量不能因长旱尾崩掉 | 风险表只替换 15 天以后的转湿概率；前 14 天仍受月度表控制 | 逐月湿日 ≤3pp；年雨 ±3%；湿润日均 ±0.3 mm |
| R11c2 六臂 `state_hash` 六条与计数 | 1,000 tick 内人口/粮食/运输不应因罕见长旱移动 | 本批不改 band；若测量移动，先查触发条件，不先重钉 | 六臂 JSON 与 baseline 逐位比较 |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：`rain_persistence.rs` 跑 240,000 天，最大连旱落在 **30–36 天**（实测 36）；湿日比例 0.5620、平均连旱 3.01 天、平均湿段 3.86 天、年雨 2,313.6 mm 仍在 R11c2 的容差内。
- 季节：`rain_seasonality.rs` 仍跑 240,000 天，逐月湿日与 JSON 差 ≤3pp（实测最大 1.11pp）；360 天默认年 ≤4pp（实测 1.00pp）；湿润日 134,974、P99 60 mm、最大 160 mm、年雨 2,320.1 mm。
- 边界/失败：风险表 `tail_start=15`、`max_run=36`、22 个桶、每项 ≤1,000‰、末项必须 1,000‰；`days_per_year=0` 不 panic；块边界（255/256/257）不 panic。
- 确定性/golden：同一天两次 `rain_on` 逐位相同；`world-golden --check`。
- 回放/存档：不新增状态；`cargo test -p world-sim` 全量通过。
- 权限/安全：不涉及。
- UI/E2E：不涉及。
- 性能：24 万天持续 10.06s、季节 12.40s；不新增热路径 IO。

### 验收命令（从仓库根运行）

```text
cargo test -p world-sim --test rain_seasonality
cargo test -p world-sim --test rain_persistence
cargo test -p world-sim --test rain_calibration
cargo test -p world-sim
cargo test --all-targets
cargo test --manifest-path tests/population/Cargo.toml
cargo run -p world-golden -- --check
cargo clippy -p world-sim --tests -- -D warnings
cargo fmt --all --check
node jobs/grid-audit-v2/verify-grid-audit.mjs
node jobs/docs-r8-r10-sync/check-docs-sync.mjs
git diff --check
```

每项记录真实退出码；`just verify` 若仍受本机 ruff 缓存阻塞，按环境问题记录，不改断言。

### 完成定义

- 36 天长旱尾有代码、数据、生成器、测试与读数；
- 六臂若移动，先查 band，不得放宽；若未移动，明确写出“1,000 tick 未触发长旱尾”而非声称“人口没受影响”；
- 文档只写实测，不把 R11c3 说成 D3；
- `verification.md` 写清实测/推断/未验证/偏差。

## 7. 风险与恢复

- 主要风险：
  1. 26–35 天风险为 0 是 48 年样本的经验值；小样本可能过拟合，使到达 26 天的干段几乎必然走到 36 天。
  2. 块首 `dry_run=1` 会截断跨块干段；长旱尾频率可能被块边界轻微压低。
  3. 1,000 tick 六臂不触发长旱尾，容易误以为“模型没生效”；必须用 24 万天读数证明。
- 失败检测：最大连旱 <30 或 >36；风险表末项不是 1,000‰；逐月湿日 >3pp；年雨 >3%；六臂 band 破。
- 回滚步骤：见 §5。
- 备份/数据恢复：数据源只读；派生 JSON 可从脚本重跑；生成物从生成器重跑；基线未改。
- 需要人工确认的门：若未来决定平滑 26–35 天风险，或改为跨块继承，必须新开 job 并重测人口/水账，不在本批顺手改。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`rain_climatology.rs` 的 `DRY_RUN_HAZARD_PER_MILLE` / `DRY_RUN_TAIL_START` / `DRY_RUN_TAIL_END`、`rain_persistence.rs` 的 24 万天读数、`jobs/r11c3-drought-tail/verification.md`。
- 下一 job 入口：若继续气候，可做“跨块干段继承 / 风险表平滑”或 OPEN-34 许可重标；若转别的领域，保留本批静态表。
- 若阻塞：blocker / evidence / unblock_condition / resume_trigger / owner_gate。
