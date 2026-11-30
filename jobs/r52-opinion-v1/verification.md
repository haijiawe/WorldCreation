# R52 舆论与信息失真 v1 验证（r52-opinion-v1）

## 1. 结论

- 结论：`S6-E11` / `S7-E11` 从 D1 升 D2。信息层第一次有了三个可持久化刻度（信任、传言、失真）、一条真实命令（`set_censorship`）、一条有失败路径的日频闭环（传言越 7,000 写一次性事实），以及一条反向耦合（平均信任经 `apply_trust` 修正合法性）。28 人一年与 1000 人 1,000 tick 都跑了真实入口，两档 replay 都是 `first_divergence=null`；七区满格审查世界与饥荒+重税世界分别复现了「失真上升、信任下降、合法性下降」与「七区各一条传言四起」。
- 与契约的偏差：无功能范围偏差。数据证据里增加了一个契约没要求的「七区满格审查 30 天」对照实验（同一 tick 的未审查世界），用来证明变化来自审查而不是时间。

## 2. 改动清单

| 文件 | 改了什么 | 为什么 |
|---|---|---|
| `crates/world-sim/src/opinion.rs` | 新建：`PublicOpinion`/`Opinion`、5 个纯函数、11 条单测 | 舆论状态与公式的唯一权威 |
| `crates/world-sim/src/systems/opinion_system.rs` | 新建：`OpinionSystem`（id 55，日频 `CommitFacts`）、9 条单测 | 每日把饥饿/死亡/危机/审查折成三刻度，越阈写事实 |
| `crates/world-sim/src/state.rs` | `WorldState` 末尾追加 `public_opinion` | schema 37→38 的状态段 |
| `crates/world-sim/src/change.rs` | `SetOpinion`（序数 66）/`SetCensorship`（67）与全部 match 分支 | 变更必须先过 applier |
| `crates/world-sim/src/applier.rs` | 两个变体的校验与落地（四值 ≤10,000、归零删键） | 失败路径在这里，不在系统里 |
| `crates/world-sim/src/systems/mod.rs` | `ALL_META` 51→52、注册表登记 | 系统真的在跑 |
| `crates/world-sim/src/systems/polity_system.rs` | `average_trust` + `apply_trust` | 信任→合法性唯一耦合点 |
| `crates/world-sim/src/politics/legitimacy.rs` | `TRUST_TERM_DIVISOR=100`、`TRUST_TERM_CAP_BP=50`、`apply_trust` + 1 条单测 | 纯函数，便于证明中性信任不改变 R51 |
| `crates/world-domain/src/command.rs` | `COMMAND_KIND_SET_CENSORSHIP` + `SetCensorshipPayload`（19 字节）+ round-trip 单测 | 命令载荷是领域契约 |
| `crates/world-sim/src/command.rs` | `evaluate_set_censorship`、审计事实、`information.censorship_changed` | 玩家命令的唯一裁决点 |
| `crates/app-api/src/command.rs` | 请求字段 `region`/`censorship_bp` 与载荷分支 | 真实入口 |
| `tools/dev/worldctl/src/{cli.rs,commands.rs,census.rs}` | `--region`/`--level`、`info.opinion`、核心系统 31 | 真实入口 |
| `crates/world-store/src/snapshot.rs` | `SUPPORTED_SCHEMA_VERSIONS=[38]`、探测 39 | 旧快照拒绝 |
| `crates/app-api/src/materialise.rs` | 初始哈希重钉 `a5a1d13b…` | 格式变化 |
| `tests/population/{baseline.json,tests/coverage.rs}` | 六臂重钉、`CORE` 加 55 | 门禁跟着系统数走 |
| `tests/performance/{src/measure.rs,tests/harness.rs}` | 52 系统、`CommitFacts` 5 | 性能门禁跟着注册表走 |
| `crates/world-sim/tests/registry_validation.rs` | 52 系统、冲突集 1005 | 并行冲突必须显式 |

## 3. 实测（真实入口，release build）

### 3.1 默认 28 人 seed 1

| 步骤 | 命令 | 结果 |
|---|---|---|
| 初始 | `worldctl new --seed 1 --archetype realistic_earth` | `a5a1d13b9925872c22ce4086b321ba45e2816ff9d2a6900f558a2491e2c7feaa`，与 `materialise` 单测一致 |
| 首日 | `worldctl tick --ticks 24` | 七区全中性 5000/0/0、treasury 268、`treasury_at_last_day` 25、payload 46,217 字节 |
| 一年 | `worldctl tick --ticks 8736`（共 8,760） | `3c35c0002e76e91873983029fafb1187bbb2e274b60031c9e55374cc9a77ec66`；28 alive / 28 being / events 4,106 / archive 6,212 条 572,669 字节 / treasury 1,750 / polity 5000·7500·3000·1750 / payload 488,095 字节 / 19.4 秒 |
| 分块一致 | 先 24 再 8,736 | 与一次跑完同 `state_hash` |
| 回放 | `worldctl replay --to 8760` | `first_divergence=null`、`ticks_compared=8736`、`state_hash=3c35c000…` |
| 旧快照 | `worldctl info` 打开 schema 37 世界 | exit 1：`snapshot schema 37 is not supported (supported: up to 38)` |

与 R51 对照：events 4,106、archive 6,212 / 572,669、treasury 1,750、polity 5000·7500·3000·1750、28 alive 全部逐项相同；只有 `state_hash` 因 schema 38、空 `public_opinion` 段与第 52 个系统的 `SetLastRun` 换新。tick summary 的 `mutations` 比 R51 少 365（新增系统每日一条 `SetLastRun` 与旧记账口径的差值），不影响任何状态值。

### 3.2 审查命令与七区满格审查

| 步骤 | 命令 | 结果 |
|---|---|---|
| 单区审查 | `worldctl command --kind set_censorship --region AI…AB --level 10000`（tick 8760） | `accepted: true`；下一 tick `5d3b073e…`；该区 distortion 200、trust 4,998、其余六区仍中性 |
| 七区审查 | 对七个 region 各发一条同命令 | 7 条 `command.accepted` + 7 条 `information.censorship_changed`（tick 8760–8766，每区一条）；命令日志写入 `inputs/commands.wcin` |
| 30 天后 | 推进到 tick 9480（与未审查对照组同 tick） | 七区 censorship 10,000、distortion **3,104–3,149**、trust **4,508–4,530**；polity legitimacy **4,980**、compliance **7,490**、unrest **3,012**、treasury 1,679；`state_hash=1ac83ca2…` |
| 对照组 | 同一份 tick 8760 世界不审查，推进到 tick 9480 | 七区仍 5000/0/0；polity 5000·7500·3000、treasury 1,679；`state_hash=dd5e727a…` |

结论：审查把失真推高、信任压低，信任再经 `apply_trust` 把合法性从 5,000 拉到 4,980；同一 tick 的对照组证明这不是时间本身造成的。注意单区审查（七分之一）时平均信任只降约 74bp，`(4926−5000)/100` 整数除为 0，所以单区审查在 30 天内没有可观测的合法性变化——这是整数刻度的真实边界，不是失败。

### 3.3 传言高峰（饥荒 + 重税）

| 步骤 | 命令 | 结果 |
|---|---|---|
| 建世界 | `worldctl new --seed 1 --beings 1000 --region 'ice_cap 2'` | 1,000 人挤两个冰原站点 |
| 重税 | 对 `AJ…AD`、`AJ…AE` 两个市场各 `set_market_tax 10000`（tick 400） | 两条命令 accepted |
| 跑到 tick 902 | `tick --ticks 500` | legitimacy 0、compliance 5,000、treasury 100、传言 4,715–5,011、信任 3,661–3,763 |
| 跑到 tick 1,402 | `tick --ticks 500` | 七区传言 **10,000**、信任 **1,703–1,785**、legitimacy 0 |
| 事实计数 | `query --view event_feed` 翻页 | 恰 **7 条** `information.rumor_surge`：ice_cap 2 在 tick **1,056**，其余六区在 tick **1,080**；每区一条，无重复 |

### 3.4 1000 人 seed 20261129

| 步骤 | 命令 | 结果 |
|---|---|---|
| 初始 | `worldctl new --seed 20261129 --beings 1000` | `7df47d8a9d2cc3ccf47a67693b45c01c8dee2a960aefee9e89944b79cebf1279` |
| 1,000 tick | `worldctl tick --ticks 1000` | `d56a88d54e6903409fc3f19cc573f9734bec1385cca25d41cba86460b0cf85ed`；986 alive / 1,001 being / treasury 2,371 / legitimacy 5,010 / compliance 7,505；七区传言 77–267、信任 4,909–5,001 |
| 回放 | `worldctl replay --to 1000` | `first_divergence=null`、`ticks_compared=1000` |

## 4. 六臂对照与注册表

- `just test-population`：**259.3 秒，exit 0**，原始输出 `jobs/r52-opinion-v1/test-population.txt`。
- 六臂 alive/births/deaths、逐地点死亡、`grain_by_location` 与 transport 四项与 R51 **逐位相同**（746/0/254、988/0/12 六组复现）。
- 六条 `state_hash`：`trade_off 5a20f502`、`trade_on ec4eaf57`、`movement_on 014663d3`、`world_live eb9f7123`、`forage_only a606e5c0`、`nature_live 9abc1b6d`（完整值在 `census-six-arms.json`）。
- 没有一条 band 被放宽或收紧；`repin-baseline.mjs` 只写回读数与两条说明。
- 注册表：`ALL_META` 51→52；冲突集 996→**1005**（`OpinionSystem` 与 1/6/16/54 各一条 `Narrative` `WriteWrite`，共 4 条；另加 `(1,55)`/`(6,55)`/`(16,55)`/`(54,55)` 的 Society 与 `(54,55)` 的 Polity 共 5 条 `WriteRead`）。

## 5. 测试

- `cargo test -p world-sim --lib -- opinion`：19 passed（`opinion.rs` 10 条 + `opinion_system.rs` 9 条）。
- `cargo test -p world-sim --lib -- legitimacy`：13 passed（含 `trust_moves_legitimacy_by_a_capped_hundredth`）。
- `cargo test -p world-domain --lib -- command`：12 passed（含 `the_censorship_payload_round_trips_and_only_checks_the_layout`）。
- `cargo test -p world-sim --test registry_validation`：10 passed（1005 条精确集）。
- `cargo test -p world-store --lib`：108 passed；`--test snapshot_container`：17 passed。
- 全量：**207 段 / 4,106 passed / 9 ignored / 1 filtered**（`jobs/r52-opinion-v1/test-all.txt`；比 R51 的 4,084 多 22 条：opinion 10 + opinion_system 9 + apply_trust 1 + 载荷 round-trip 1 + 注册表总数断言换钉 1）。
- `cargo fmt --all -- --check` exit 0；`cargo clippy --workspace --all-targets --jobs 2 -- -D warnings` exit 0（`clippy.txt`）。

## 6. 实测 / 推断 / 未验证

**已实测**

- 28 人一年、1000 人 1,000 tick 的状态、计数、归档、两档 replay。
- 七区审查命令的接受、审计事实、30 天后的失真/信任/合法性变化，以及同 tick 未审查对照。
- 饥荒+重税世界七区传言高峰与恰好 7 条事实。
- 六臂计数不变、只换哈希；`just test-population` exit 0。
- 旧 schema 37 快照被拒绝。

**推断（未单独实测）**

- 单区审查 30 天没有合法性变化，是 `(平均信任−5,000)/100` 整数截断导致的；已用公式与读数对齐，但没有逐日打印合法性。
- `mutations` 比 R51 少 365 是「每区每天少一条/多一条 `SetLastRun`」的记账差，不影响状态；没有逐条 diff mutation。

**未验证 / 已知边界**

- 死亡压力只读 `Narrative.events` 实时窗口（约最近数千条），长跑折叠后不会统计全历史；这是契约写明的取舍，未做压力测试。
- 没有真实民调、审查强度或传播学实验校准；全部系数 SEEDED。
- 没有媒体/出版/教育机构实体、跨文明传播、语言与文字状态化；文化/节日/宗教仍是折叠账本。
- 没有 Studio 面板；`worldctl info.opinion` 是唯一 UI 入口。
- 传言只影响信任→合法性，不影响迁徙、生产率、犯罪或市场。

## 7. 偏差与剩余风险

- **偏差**：①`SetOpinion` 的 `ChangeSet` 变体带 `large_enum_variant` 风险（既有 `SetWaterDay` 已 allow，本批未新增 allow）；②审查命令的 `--level` 与 `--censorship-bp` 两个名字并存，CLI 帮助只列主名；③七区审查实验需要 7 条命令、每条推进 1 tick，所以对照组与审查组用「同 tick」对齐而不是同命令数。
- **风险**：①低信任→低合法性→低遵从→税少→国库低的正反馈仍无阻尼（R51 遗留）；②传言与失真都能到 10,000，长期饱和后失去分辨力；③审查命令是全局单区写入，没有冷却、预算或权限分级（OPEN-48 遗留）。

## 8. 回滚

- 回滚本批提交，`SchemaVersion` 38→37；删 `public_opinion` 段与 `OpinionSystem`；恢复 R51 的六臂哈希与物化哈希。
- 旧世界（schema 38）在回滚后会被拒绝，这是预期行为。
