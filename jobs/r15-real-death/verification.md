# r15-real-death 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | passed（R15 范围） |
| 完成时间 | 2026-11-28 |
| 对应 contract | [contract.md](contract.md) |
| 结论 | 默认 `ExplorationSystem` 不再自动发现/深入地下城，`lowest_living` 替人送死的路径退出默认世界；`AgingSystem` 改用 UN WPP 2024 瑞士年龄别死亡率，开局年龄金字塔扩到 0–85。默认年 one-shot 22.38 秒、12×720 同一 `state_hash=cd118a8b…`、28 alive / 28 being / 0 出生 / 0 死亡；第二年 3 条 `being.died` 全 actor 46（年龄/自然），无 actor 33。OPEN-44 的“自动下探”部分关闭；显式死因码、`seir.died` 口径、分年龄生育/婴儿/孕产妇死亡仍 OPEN。 |

## 1. 结果

- 状态：passed（R15 范围）
- 完成时间：2026-11-28
- 对应 contract：[`jobs/r15-real-death/contract.md`](contract.md)
- 结论：用户问的“他们为什么去地下城”有代码级答案：旧 `write_delves` 直接取区域内 `lowest_living`，没有职业、年龄、意愿、装备或家庭责任；每个有人区域每天 8% 发现、一天一次深入，5 条死亡是规则造成的。R15 把默认自动远征关闭，并把全年龄 8‰ 平线换成 22 段年龄别年率；默认年不再出现 `system:33` 死亡，第二年出现 3 条 `system:46` 寿终。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/world-sim/src/systems/exploration_system.rs` | `ExplorationSystem` 增加 `automatic_expeditions: bool`；`new()` 默认 false，`with_automatic_expeditions(true)` 显式启用；`run()` 关闭时直接返回 | 不再由系统替人决定下探 |
| `crates/world-sim/src/aging.rs` | 新增 `AGE_DEATH_RATE_PER_MILLION_PER_YEAR`（22 段）、`age_band_index`、`annual_death_rate_per_million`、`daily_death_chance_per_million`；`STARTING_AGE_YEARS` 60→85；`draw_starting_age` 改为 2/7/1/2 桶 | 年龄别死亡率 + 老年段 |
| `crates/world-sim/src/systems/aging_system.rs` | `AgingSystem` 改为 `Option<u32>` 固定率；`new()` 走年龄表，`with_mortality_rate_per_mille` 只给测试；`run()` 按 `Life::years` 取分年龄年率 | 默认不再全年龄同一个 8‰ |
| `crates/world-sim/tests/data/demography_switzerland_2024.json` | 增加 `age_specific_death_rates`，保留 female/male 原始列与 URL | 可复核的参照数据 |
| `crates/world-sim/tests/demography_calibration.rs` | 新增表逐段比对、边界、默认/固定率模式测试；旧 28 人 0.224 改名为“全年龄固定率参照” | 区分参照与默认路径 |
| `crates/world-sim/tests/exploration.rs` | 测试注册表显式 `with_automatic_expeditions(true)`；新增默认关闭不产生 discovered/delved/being.died 的测试 | 旧行为仍需测试，默认关闭也要有门 |
| `tests/population/baseline.json` | 六个 `state_hash` 重钉，`extended_by` 记 R15；band 未动 | 默认注册表与年龄抽取改变哈希；六臂 alive/births/deaths 逐项未变 |
| `docs/06-feature-matrix.md`、`docs/09-open-decisions.md`、`docs/13-world-engine-core-rewrite.md`、`docs/15-144-grid-audit.csv`、`AGENTS.md`、`HANDOVER.md`、`README.md`、`crates/world-sim/CALIBRATION.md` | 状态、OPEN-44、R15 段、CAP 证据、测试数 | 文档与实测同步 |

## 3. 实测证据

环境：Windows 10/11 本机，PowerShell 7.6.4，Rust 1.96.0，release `target\release\worldctl.exe`；`$env:TMP`/`$env:TEMP` 指向 `%LOCALAPPDATA%\wc-test-temp`，避免 `%TEMP%` 执行假红（AGENTS §4.1）。

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---|---|---|
| `cargo build --release -p worldctl` | 0 | 编译 world-sim / app-api / worldctl | 本机 |
| `worldctl new --world-dir %TMP%\r15c-oneshot --seed 1 --archetype realistic_earth` | 0 | 生成 28 人默认世界，初始 `state_hash=0877c9919c7a78…` | release |
| `worldctl tick --world-dir … --ticks 8640` | 0，22.38 秒 | 28 alive / 28 being / 4,069 事件 / 128 species / `state_hash=cd118a8bd316bf92e9cc3b537fdf7101f60a57e01fa28908090a87f958b74bd8` | release |
| 12×720 分块 | 0，单段 1.10 / 0.98 / 1.23 / 1.24 / 1.20 / 1.25 / 1.25 / 1.30 / 1.31 / 1.37 / 1.43 / 1.51 秒 | 同一 `state_hash=cd118a8b…`、28 alive、4,069 事件、8,536 档案 | release |
| `compare_archives.mjs` one-shot vs chunk | 0 | `aThrough=43746`、`bThrough=43746`、`aRecords=8536`、`bRecords=8536`、`mismatches=0` | Node v22 |
| `worldctl replay --world-dir r15c-oneshot --to 8640` | 0，51.09 秒 | `ticks_compared=8640`，`first_divergence=null`，重构 8,536 durable events | release |
| `worldctl replay --world-dir r15c-chunk --to 8640` | 0，5.35 秒 | 从 tick 7920 重放最后 720 tick，逐代校验 7920/8640 保存；`ticks_compared=720` | release |
| 存档解析 `being.died` | 0 条 | 默认年没有任何 `being.died` | Node v22 |
| 存档解析 `exploration.dungeon_delved` / `dungeon_discovered` | 各 0 条 | 默认系统不再自动发现/深入 | Node v22 |
| 续跑第二年 `worldctl tick --ticks 8640` | 0，37.55 秒 | 25 alive / 28 being / 3 死；3 条 `being.died` 全在 tick 8640、actor 46（aging），无 actor 33；同一 tick 是初始高龄者寿命上限被夹到 `lifespan-1` 的边界效应 | release |
| `cargo test --all-targets` | 0 | **201 段 / 3,856 passed / 9 ignored** | debug |
| `cargo clippy --all-targets -- -D warnings` | 0 | 无 warning | debug |
| `cargo fmt --all -- --check` | 0 | 无 diff | — |
| `cargo run -p boundary-check -- --rules docs/dependency-rules.json` | 0 | 847 files / 0 violations；world-sim 152 files io-free 0 hit | debug |
| `cargo run -p world-golden -- --check` | 0 | 234 vectors / 33 archetype/seed worlds | debug |
| `cargo test --manifest-path tests/population/Cargo.toml` | 0 | 8 段 baseline / 其余 budget 3、coverage 4、migration 2、money 1、movement 1、stages 2；全 passed | optimized test |

原始文件：`jobs/r15-real-death/check2.log`、`all-targets2.log`、`clippy.log`、`fmt.log`、`boundary.log`、`golden.log`、`six-arm.log`、`info-oneshot3.json`、`info-chunk3.json`、`replay-oneshot3.json`、`replay-chunk3.json`、`archive-compare3.json`、`deaths-2y.json`、`death-audit.json`、`tick-oneshot3.json`、`tick-2y.json`。

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| `CAP-050` / `S6-E7` 人口与死亡 | 仍 D2，不升 D3 | 年龄别表 + 寿终已有参照与回放；但无显式死因码、分年龄生育、婴儿/孕产妇、多年回放 |
| `CAP-032` / `S6-E5` 生态 | 仍 D1 | R15 不动生态；R14 归档镜像仍成立 |
| 默认自动远征关闭 | 0 条 discovered/delved/being.died | `the_default_exploration_system_does_not_send_anyone_to_a_dungeon` 通过 |
| 显式启用旧地下城路径 | 旧 10 条探索测试全过 | `crates/world-sim/tests/exploration.rs` 10 passed |
| 年龄别表与参照一致 | 9 条人口测试全过 | `demography_calibration.rs` 9 passed，逐段 female/male 平均取整比对 |
| 寿终/自然死亡不再被探险遮蔽 | 第二年 3 条 actor 46 | `deaths-2y.json`：tick 8640 / actor 46 / hunger 120–150 |
| 六臂人口计数 | 逐项未变 | trade_off 752/0/248；其余 1000/0/0；band 未动 |

## 5. 确定性和恢复

- **Golden/hash**：默认年 one-shot 与 12×720 同为 `state_hash=cd118a8bd316bf92e9cc3b537fdf7101f60a57e01fa28908090a87f958b74bd8`；初始世界仍 `0877c9919c7a78f8701dccfb19c03d300ba73532a55b27c29037625c2a3dd385`。
- **回放**：one-shot `replay --to 8640` 8,640 tick 无分叉；分块从 tick 7920 重放最后 720 tick 无分叉，保存 generation 7920/8640 逐代校验。分块仍不覆盖全程逐 tick。
- **存档 round-trip**：12×720 每段保存/加载，archive through 43,746、8,536 条；两份档案逐条 `mismatches=0`。
- **故障注入**：未在本批重跑；沿用 R14 的 `fault-harness` 结果。
- **未覆盖的边界**：`being.died` 12 字节 payload 没有死因码；`seir.died` 不翻 alive、不计 chronicle deaths；默认关闭自动远征使地下城玩法在默认世界不可达；年龄表只到 100+，没有婴儿/孕产妇死亡通道；`Narrative.history` 镜像仍无容量上限。

## 6. 偏差

- 与 contract 的范围偏差：contract 原先写“不改出生模型”；R15 实际改了开局年龄金字塔（育龄占比 8/12→7/12），因此出生期望随结构小幅变化。已在 contract §2 第 3 条与 §3.3 明写；这是为让年龄别死亡率有老年对象，不是抬高出生率。
- 为什么：0–60 岁金字塔没有 65+，年龄别表再真实也永远没有老年死亡对象；只改死亡表而保留 0–60，会让“现实死亡”只剩年轻段极低概率。
- 对架构/依赖/数据格式的影响：**没有 SchemaVersion 变化**；`ExplorationSystem` 开关是系统配置，不是世界状态；`being.died`/档案格式未动；六臂只重钉哈希，计数与 band 未动。
- 谁批准：本批由用户“继续推进 / 做成真实世界死亡逻辑”的明确要求启动；年龄金字塔的具体桶数由本批决定并记录，属于可逆实现细节。

## 7. 未验证与风险

- 未运行项：debug 8,640 tick 未复测；Python 侧未在本批重跑（R12 记录 704 passed / 1 skipped）；故障注入未重跑；`just verify` 仍受本机 ruff `.ruff_cache` 阻塞。
- 推断项：年龄别表来自 UN WPP 2024 瑞士 2024 年死亡页，男女合计取整；它是全因年率，不代表已拆分疾病/意外/母婴。
- 已知风险：
  - 28 人一年 0 死是正常小样本结果（全国 8‰ 含老年结构），不能据此说“死亡逻辑没跑”；第二年 3 条 actor 46 是反证。
  - `ExplorationSystem` 默认关闭是全局默认；未来要地下城玩法必须显式 `with_automatic_expeditions(true)` 或世界规则/命令，否则默认世界没有地下城内容。
  - 年龄金字塔改变出生期望；不接受时回滚 `STARTING_AGE_YEARS`/`draw_starting_age`，保留关闭下探与年龄表。
  - 没有显式死因码：actor 46 是“年龄/自然死亡”的通道，不是疾病/意外分类；`seir.died` 仍是独立事件且不改 alive。
- 下一 job 必须处理：显式 death cause（payload 或 cause 事件，属不可逆边界，需要单独金样/快照决策）；`seir.died` 与 chronicle deaths 口径；分年龄生育率、婴儿/孕产妇死亡；`Narrative.history` 容量；分块全程逐 tick replay；地下城玩法的显式入口。

## 8. 安全与性能

- 权限/工具/路径：只在本机仓库和 `%LOCALAPPDATA%\wc-test-temp` 读写；未改网络、密钥、权限。
- 敏感数据：参照数据为公开统计，不含个人信息。
- 性能是否达到 contract 目标：one-shot 22.38 秒 <60 秒；12×720 单段 ≤1.51 秒；replay one-shot 51.09 秒（R14 51.88 秒同量级）。
- 若未达到：无。debug 未复测，不把 release 数字外推到 debug。

## 9. 关闭

- 是否允许后续 job 依赖本结果：yes（R15 范围）
- 标记 passed 的依据：默认年 one-shot/分块同哈希同档案、0 条探险死亡、第二年 3 条 actor 46；全量门禁与六臂全绿；OPEN-44 自动下探部分关闭。
- 回滚点：`ExplorationSystem::with_automatic_expeditions` 与 `aging.rs` 年龄表/金字塔；不涉及 schema，回滚不需要快照迁移。
- 需要重新评估的 ADR/未决事项：`being.died` 死因编码（payload/金样/快照边界）；`seir.died` 口径；年龄结构是否应进一步按真实人口金字塔校准；地下城玩法是否需要显式规则。
