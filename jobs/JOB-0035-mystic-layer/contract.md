# JOB-0035 玄幻层：修真/因果/天谴与历史 —— 移植到 fate-engine

## 1 身份与状态

| 项 | 值 |
| --- | --- |
| Job | JOB-0035-mystic-layer |
| 施工单元 | `u-mystic` |
| 仓库 | `D:\WorldCreation`（NPC World，Rust 重写） |
| 对应 CAP | CAP-070、CAP-071、CAP-072（`docs/06-feature-matrix.md`） |
| 目标 crate | `crates/fate-engine`（`docs/dependency-rules.json` 标 `io_free: true`） |
| 判定 | **partial**（理由见 `verification.md` §9；纯逻辑侧已交付，接线/UI/持久化未做） |

任务来源：主理人派单，要求把旧工程（`D:\NPC`，TypeScript，只读参照）
`apps/desktop/src/features/god-view/engines/mystic/` 下的玄幻层能力，按新仓库的
「纯逻辑 + 确定性 + 封闭错误码」纪律移植到 `fate-engine` 这一侧。

## 2 目标

### 2.1 交付的三条能力

| CAP | 域 | 验收要点（矩阵原文） | 本次落点 |
| --- | --- | --- | --- |
| CAP-070 | 修真、境界、功法、宗门、天劫 | 境界单调、突破代价上限 | `mystic/cultivation.rs` |
| CAP-071 | 武术、医药炼丹、预言占卜、因果轮回 | 消耗/收益守恒、预言不篡改历史 | `mystic/karma.rs`、`mystic/divination.rs`、`mystic/history.rs` |
| CAP-072 | 天谴、历史神化、星象历法 | 触发冷却、历史事实不可静默改写 | `mystic/backlash.rs`、`mystic/history.rs` |

### 2.2 非目标（本次明确不做）

1. **world-sim 的系统接线**：没有 `systems/cultivation_system.rs`、没有 tick 调度、没有状态布局字段。
   `SchemaVersion` 由主理人独占，本单元**一个字节都不改** world-sim 的状态。
2. **UI / god-view 面板**：`apps/**` 一律不碰。
3. **持久化**：没有 `Serialize`/`Deserialize` 派生、没有存读档往返；`Chronicle::from_parts`
   只是「重建入口 + 不变式重验」，用来给将来的持久化层当唯一入口。
4. **与 `FateChart` 的整合**：`mystic` 不写入 `FateChart`（后者仍是 `f64`-free 的整数 µ° 结构，
   本模块也不引 `f64`，但两者之间**没有**互相引用的 API）。
5. **旧 8 个 engine 的逐行移植**：`MartialArtsEngine`/`MedicineAlchemyEngine` 没有独立引擎，
   只以 `KarmaKind` 的记账类别体现（武术、丹药、炼丹、预言收费）；`AstrologyCalendarEngine`
   未移植（新仓库的历法在 `world-domain` + `fate-engine::astro`，属于另一条线）。

## 3 范围与授权

### 3.1 Owned paths（本单元可写）

- `crates/fate-engine/src/mystic/**`（新增 6 个文件）
- `crates/fate-engine/src/lib.rs`（仅 +1 行 `pub mod mystic;`）
- `crates/fate-engine/tests/mystic_{cultivation,karma,divination,backlash,history}.rs`
- `crates/fate-engine/tests/mystic_support/mod.rs`
- `jobs/JOB-0035-mystic-layer/**`

### 3.2 Forbidden paths（一个字节都没改）

`crates/world-sim/**`、`crates/world-domain/**`、`crates/world-gen/**`、`crates/app-api/**`、
`apps/**`、`tools/**`、`tests/**`、`docs/**`、`README.md`、`justfile`、`assets/**`。

### 3.3 不可逆边界

- `crates/fate-engine/src/error.rs` 的 `FateError` 四个变体（字段名/顺序）是冻结契约，
  本单元没有增删改，新错误一律走模块自有的封闭枚举。
- `kernel-vectors`（3,418 B / 44 向量）与 `world-golden`（234 向量 / 33 世界）：
  工作区状态里没有这两个路径的改动（见 `verification.md` §2）。

## 4 契约与约束

| 约束 | 落实方式 |
| --- | --- |
| `io_free: true` | 无 `std::fs`/`std::net`/`SystemTime`/`env::var`；boundary-check 的 io-free 扫描 34 个 `.rs`、0 hit |
| 无新外部依赖 | `crates/fate-engine/Cargo.toml` 未改，仍是 `world-domain` + `serde` + `thiserror` |
| 无 `unsafe` | crate 级 `#![forbid(unsafe_code)]` 继续生效 |
| 无系统时间/随机 | 全部推导只吃调用方传入的 `u64` seed 与 `tick`；混合器是常量 `splitmix64` 终混 |
| 无 `f64` | 比例一律「毫」（1/1000）与「bp」（1/10000）整数定点；`to_canonical_bytes()` 全小端整数 |
| 封闭错误码 | 5 个模块各自 `enum ...ErrorCode` + `pub const ALL: [Self; N]`，每条都有可达性测试 |
| 测试不得钉死 `SchemaVersion` | 本单元测试完全不触碰 `SchemaVersion` |
| 确定性 | 同输入 100 轮逐字节相同（divination 用 77 字节规范编码比对） |

## 5 设计摘要

### 5.1 模块树

```
crates/fate-engine/src/mystic/
├── mod.rs          185 行  共享 MysticError<C>、MysticCode trait、splitmix64 fold
├── cultivation.rs  716 行  CAP-070：境界阶梯、突破报价、跌落事件
├── karma.rs        440 行  CAP-071：双分录业力账本、六道轮回
├── divination.rs   482 行  CAP-071：确定性占卜（复用 yijing::cast_hexagram）
├── backlash.rs     322 行  CAP-072：天谴概率 + 冷却
└── history.rs      630 行  CAP-071/072：append-only 编年史、神化、预言、审计
```

### 5.2 行为抽取表（旧 TS → 新 Rust）

| 旧语义 | 新落点 | 移植决定 |
| --- | --- | --- |
| `CultivationRealm` 7 档（练气…大乘） | `Realm` **8 档**（+`Mortal` 凡人） | 加底档，否则「未入门」无法表达，`realm_of` 需要一个恒真下界 |
| 突破概率 `0.3 + scholar/200 + era + karma*0.05` | 不移植 | 概率需要时代/角色上下文（world-sim 才有），fate-engine 只给**确定性门槛 + 代价表** |
| 跨境界代价落气血、不致死下限 1 | `BreakthroughCost` 三轴（气血/气运/神识）+ `MIN_VITAL_AFTER_BREAKTHROUGH_MILLI = 1` | 保留「不致死」；同时把气运/神识也纳入代价（旧实现刻意不扣，这里作为上限内的显式选择） |
| 走火入魔 `health-30`、`layer-1` | `Fall`/`FallCause::QigongDeviation` + 显式代价毫数 | 跌落**只能**走 `fall()`，数值回退不能改境界（编译期 + 测试双证） |
| `karmaScore: number` | `KarmaLedger` 双分录（debit/credit 各自存额） | 旧工程无守恒可言；CAP-071 要求守恒，必须做成账本 |
| `REBIRTH_REALMS` 5 道 | `RebirthRealm` 5 道 + `rebirth_realm_for(net_milli)` | 阈值化：< −100 万畜生道，< 100 万饿鬼道，< 100 万阿修罗…（见 §5.3 常量） |
| `PROPHECY_CONTENTS` 8 条固定文案 + 全局 `nextRandom` | 不移植文案；`(seed, moment, question)` → `fold` → `cast_hexagram` | 全局随机是禁项；结果与旧工程不可比，但可复现 |
| `DIVINE_WRATH_THRESHOLD = 15`（近 30 日神迹 >15） | `BacklashRule { trigger_bp: 150, cooldown_ticks: 2_592_000 }` | 窗口计数**折算**为 1.5% 单次概率 + 30 日冷却；见 §6 偏差 |
| `WRATH_MULTIPLIER = 2` 衰减 30 日 | `severity_at()`：基准 1000 毫 → 最高 `rule.severity_milli`，线性衰减到冷却结束 | 保留「倍率期」语义，用整数插值 |
| `DISTORTION_AGE_THRESHOLD = 100`、`MAX_DISTORTIONS_PER_TICK = 3` | 不移植 | 年龄阈值与每 tick 上限属于**调度**，world-sim 才有 tick 与年龄 |
| `world.distortedLegends` 另存 | `Chronicle` 的 `myths: Vec<MythRecord>` 追加，事实 `facts` 只读 | 「只追加、不改写」用 `&[..]`（零 `&mut` 访问器）+ `FactEcho` 审计表达 |

### 5.3 常量（本单元自定，全部 pub const）

| 模块 | 常量 | 值 | 含义 |
| --- | --- | --- | --- |
| cultivation | `REALM_COUNT` | 8 | 凡人/练气/筑基/金丹/元婴/化神/渡劫/大乘 |
| cultivation | `REALM_THRESHOLDS` | `[0, 1_000, 10_000, 100_000, 1_000_000, 10_000_000, 100_000_000, 1_000_000_000]` | 每档门槛（严格递增） |
| cultivation | `MAX_BREAKTHROUGH_COST_MILLI` | 600 | **突破代价上界**（三轴合计） |
| cultivation | `MAX_REALM_LAYER` | 9 | 每档 9 层 |
| cultivation | `VITAL_FULL_MILLI` / `MIN_VITAL_AFTER_BREAKTHROUGH_MILLI` | 1000 / 1 | 三轴满值 / 不致死下限 |
| cultivation | `BREAKTHROUGH_COSTS` | 合计 20/40/80/160/300/450/**600** | 末档恰好等于上界，被测试钉住 |
| karma | `MAX_KARMA_ENTRIES` | 256 | 账本上限，满则拒收（不静默丢弃） |
| karma | `MAX_KARMA_AMOUNT_MILLI` | 1_000_000 | 单笔金额上限 |
| karma | `REBIRTH_ANIMAL_BELOW_MILLI` / `REBIRTH_ASURA_AT_MILLI` / `REBIRTH_HEAVEN_AT_MILLI` | −1_000_000 / 1_000_000 / 3_000_000 | 轮回门槛 |
| divination | `CANONICAL_BYTES` | 77 | 规范编码定长 |
| divination | `CONFIDENCE_QUIET_BP` / `CONFIDENCE_PER_CHANGING_BP` | 9000 / 1000 | 置信度 bp |
| backlash | `DEFAULT_COOLDOWN_TICKS` | 2_592_000（30 × 86_400） | **冷却 tick** |
| backlash | `MAX_TRIGGER_BP` | 10_000 | bp 满值 |
| backlash | `SEVERITY_BASE_MILLI` / `MAX_SEVERITY_MILLI` | 1000 / 3000 | 天谴强度基准/上限 |
| backlash | `BacklashRule::standard()` | `trigger_bp=150`（1.5%）、`severity_milli=2000` | 默认规则 |
| history | `MAX_FACTS` / `MAX_MYTHS` / `MAX_PROPHECIES` | 4096 / 1024 / 512 | 容量上限 |
| history | `MAX_TEXT_BYTES` | 256 | 题名/预言文本字节上限 |
| mod | `MAX_DETAIL_BYTES` | 160 | 错误 detail 截断上限 |

### 5.4 封闭错误码（共 30 条，全可达）

| 模块 | 条数 | 码 |
| --- | --- | --- |
| cultivation | 9 | `InvalidLayer`、`RealmAheadOfUnits`、`VitalsOutOfRange`、`LayerNotAtPeak`、`RealmPeak`、`NotEnoughUnits`、`VitalsTooLow`、`FallNotDownward`、`FallNotCosted` |
| karma | 5 | `AmountOutOfRange`、`SelfDealing`、`LedgerFull`、`UnbalancedEntry`、`TickWentBackwards` |
| divination | 2 | `InvalidMoment`、`InvalidQuestion` |
| backlash | 3 | `RuleInvalid`、`CooldownActive`、`TickWentBackwards` |
| history | 11 | `TextEmpty`、`TextTooLong`、`DuplicateFact`、`ChronicleFull`、`TickWentBackwards`、`UnknownFact`、`DuplicateMyth`、`MythCapReached`、`DuplicateProphecy`、`ProphecyCapReached`、`FactRewritten` |

## 6 验收与门禁

### 6.1 必须新增/更新的测试

新增 5 个测试文件（46 个测试）+ 1 个共享断言模块：

| 文件 | 测试数 | 覆盖 |
| --- | --- | --- |
| `tests/mystic_cultivation.rs` | 12 | 阶梯封闭/严格递增、`realm_of` 单调（0..=2000 全扫 + 每个门槛 ±1 + `u64::MAX`）、代价上界与末档恰好 600、突破只升一档且单位不减、门槛拒绝顺序、非法状态不可构造、跌落必须向下且带代价、9 条错误码可达 |
| `tests/mystic_karma.rs` | 8 | 64 笔借贷两侧恒等（测试侧独立重算）、各方净额合计为 0、满仓拒收且不丢条目、金额/同方/时序校验、`from_entries` 抓 5 类篡改、轮回阈值单调 + `i64::{MIN,MAX}`、5 条错误码可达 |
| `tests/mystic_divination.rs` | 8 | 7 seed × 4 时刻 × 3 问卜各 100 轮逐字节相同、77 字节规范编码回显输入、每个输入分量都改变派生种子、非法时刻/问事被拒、五行生克全表、吉凶与赔率是纯查表、字段互相一致、6 类问事覆盖 ≥4 种五行 |
| `tests/mystic_backlash.rs` | 10 | 规则区间校验、默认规则在界内、同 seed 100 轮一致、**冷区内每次重掷都被拒**、冷区恰好在 `cooldown_ticks` 结束、tick 倒退被拒、伪造事件在冷区内被拒、概率极性（0 恒静/10000 恒触发）、强度衰减到基准、3 条错误码可达 |
| `tests/mystic_history.rs` | 8 | 事实 append-only（神化 100 条后逐字段 + digest 不变）、审计抓「事实被改写」、`from_parts` 抓 11 类持久化缺陷、重复 id/倒退 tick、神化/预言门槛、三项容量上限、echo 在创建时冻结、11 条错误码可达 |
| `tests/mystic_support/mod.rs` | — | `assert_code_inventory`（无重复/拼写唯一/前缀正确）、`assert_all_codes_reachable`（真实触发的码集合 == `ALL`） |

### 6.2 门禁命令

```powershell
$env:CARGO_TARGET_DIR='D:\WorldCreation\.tmp\target-mystic'
cargo test    -p fate-engine --all-targets
cargo clippy  -p fate-engine --all-targets --all-features -- -D warnings
cargo fmt     -p fate-engine -- --check
cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json
```

变异台：

```powershell
python jobs\JOB-0035-mystic-layer\run_mutations.py
```

### 6.3 完成定义

- [x] 四道门禁退出码全 0（tests 134 passed，基线 88 未降）
- [x] `io-free scan fate-engine: 34 .rs file(s), 0 io hit(s)`
- [x] 8 条变异全部被杀死，且逐字节还原（SHA-256 核对）
- [x] 30 条错误码每条都有可达性测试
- [ ] world-sim 接线 / UI / 持久化 / `FateChart` 整合（**不做，见 §2.2**）

## 7 回滚与指回

回滚方式：删除 `crates/fate-engine/src/mystic/` 与 5 个 `tests/mystic_*.rs`、
`tests/mystic_support/`，并回退 `crates/fate-engine/src/lib.rs` 的 `pub mod mystic;` 一行
（`git diff --numstat` 显示该文件唯一改动是 `1 0`）。除此之外没有任何既有文件被改。

## 8 交接

| 项 | 内容 |
| --- | --- |
| blocker | 无 |
| evidence | `verification.md` §3（门禁原始退出码）、§5（变异原始失败文本）、`_mutations/` 目录 |
| unblock_condition | 不适用（本 job 自身无阻塞） |
| resume_trigger | 主理人要做 world-sim 接线、持久化或 `FateChart` 整合时，从 `Chronicle::from_parts` / `KarmaLedger::from_entries` 两个入口接 |
| owner_gate | `SchemaVersion`、`docs/03`、`docs/06` 由主理人独占；本单元只提供「需同步的条目」清单 |
