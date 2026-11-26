# JOB-0007 自然与经济 —— 第一批切片验收记录

| 项 | 值 |
| --- | --- |
| 判定 | **partial**（第一批切片交付并通过，跨区贸易等明确留给后续切片） |

> **绑定提交：`e78b3e4`**（"Land nine batches: model sidecar, universe, economy, society, cognition, fate, agent, training, release"）。
> §3 的数字是在该提交的工作树上跑出来的；四条收口门禁 —— `just verify`（exit 0）、`just test-replay`（exit 0，4 条金样）、`just test-fault-injection`（exit 0，3/3 窗口 PASS）、`just test-e2e-rebuild`（exit 0，新鲜度门禁通过、真实窗口 `list_worlds` 往返）—— 均在该提交上通过；整仓 `cargo test --workspace --all-targets` 为 1743 passed / 0 failed / 4 ignored。
> 若要在别的提交上引用本文数字，先在那个提交上重跑同一组门禁。任何后续改动（尤其 `crates/world-sim/**`、`crates/world-gen/**`、`crates/world-domain/**`、`assets/content/**`）都要求重跑并把新输出贴回来。

状态：partial（2026-11-16；第一批切片交付并通过，跨区贸易等明确留给后续切片）

## 1. 结果

**第一批切片通过。** 商品账本、整数定价、生产/消费/市场/农业四个系统、以及市场税入 `Polity.treasury` 都已落地，
`world-sim` 的出货注册表从 6 个系统扩到 10 个。

同时交付了一条**产品级结论**（见 §3.2）：在完整的 10 系统注册表下跑 1,000 being × 1,000 tick，人口从 1,000 衰到
**673**（首死 tick 190），比 JOB-0004 的 88 好得多，但**仍然是衰减**——而且原因被定位到结构性错配：
全图食物过剩 1.71 倍，死亡 100% 集中在 6 个低容量/严寒地点，因为没有跨区贸易（CAP-046 不在本切片）。

## 2. 变更清单

| 文件 | 变更 |
|---|---|
| `crates/world-sim/src/economy.rs` | 新增（582 行）：`GoodId`/`RecipeId`/`GoodLedger`/`Market`/`Recipe` 定义、整数定价 `step_price`、季节/气候/生态因子、收获与消费、17 单测 |
| `crates/world-sim/src/systems/agriculture_system.rs` | 新增（447 行）：id 7，`ResolveDomains`，cadence 12 |
| `crates/world-sim/src/systems/production_system.rs` | 新增（400 行）：id 8，cadence 12 |
| `crates/world-sim/src/systems/consumption_system.rs` | 新增（374 行）：id 9，每 tick |
| `crates/world-sim/src/systems/market_system.rs` | 新增（359 行）：id 10，每 tick |
| `crates/world-sim/tests/economy.rs` | 新增（568 行 / 13 集成测试，含四条变异哨兵） |
| `crates/world-sim/src/state.rs` | 610 → 682：`Economy.markets`/`.recipes`、`Polity.treasury`、`STATE_SCHEMA_VERSION` 改为派生 |
| `crates/world-sim/src/change.rs` | 284 → 387：4 个新变异（ordinal 9..12），既有 8 个的名称/顺序/语义未动 |
| `crates/world-sim/src/applier.rs` | 345 → 546：4 个新变异的校验与落地、`market_mut`/`ledger_mut`、treasury `checked_add` |
| `crates/world-sim/src/systems/mod.rs` | 97 → 136：注册 10 个系统 |
| `crates/world-sim/tests/registry_validation.rs` | 6 → 10 个系统，冲突集 2 → 14 条 |
| `crates/world-domain/src/version.rs` | `SchemaVersion::CURRENT` 2 → **3**（主理人改，见 §6-1） |
| `crates/world-store/src/snapshot.rs`、`tests/saves_sqlite.rs` | `SUPPORTED_SCHEMA_VERSIONS = &[3]` + 测试改用 `schema()` 助手 |
| `tests/kernel-vectors/golden/kernel-vectors.txt` | 重生成，**5 行变化 / 44 向量不变** |

## 3. 实测证据

以下命令我（主理人）在 `D:\WorldCreation` 亲自跑过：

| 命令 | 结果 |
|---|---|
| `cargo test -p world-sim --all-targets` | **126 lib + 13 economy + 4 + 3 + 3 + 10 + 10 + 3 + 16 + 2 + 4 = 194 passed / 0 failed** |
| `cargo test -p world-domain -p world-store -p world-sim --no-fail-fast` | 全绿（含 world-domain 78 lib、world-store 62 lib + 13 + 17 + 1 doctest） |
| `cargo run --quiet -p kernel-vectors -- --write` 后两次 `--check` | `(3418 bytes, 44 vectors)`，两次 exit 0（幂等） |
| `git diff --stat tests/kernel-vectors/golden/kernel-vectors.txt` | `1 file changed, 5 insertions(+), 5 deletions(-)` |
| `cargo run --quiet -p world-golden -- --check` | `ok: ... (234 vectors, 33 archetype/seed worlds)` —— **金样未动**（`WorldOutput` 不含 `SchemaVersion`） |
| `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | exit 0，`modules=24 ... violations=0` |
| `python jobs/JOB-0000B-doc-fixes/tools/rerun-checks.py` | 六项全 PASS（json modules=24 / cap 95 / headings / 13.x / links / markers 17/17） |

### 3.1 定价

```
target = clamp(base * target_stock / max(stock,1), min, max)      // 全程 i128，无浮点
step   = max(|prev| * MAX_PRICE_STEP_BP / 10_000, 1)             // MAX_PRICE_STEP_BP = 1_000
next   = clamp(clamp(target, prev - step, prev + step), min, max)
prev <= 0（从未报价）→ 直接取 target
```

商品：`grain` base 20 / min 10 / max 200 / 目标存量 600 g；`meal` base 50 / min 25 / max 500 / 目标存量 300 g。
单 tick ±10% 有独立函数与独立单测（100→110 允许、111→110 截断、89→90）。价格 < 10（最小货币单位）时退化为
"至少动 1 单位"，这是整数单位的性质，已在 `step_price` 文档写明。

### 3.2 人口曲线（我独立复跑确认）

harness 在 `.tmp/e1/poprun/`（独立 workspace，path 依赖 world-sim/world-gen/perf-baseline，走的是 C1 基线的真实
生成路径），我用释放模式重跑，原始输出：

```
MAIN tick=1000 alive=673 deaths=327 grain=55459 meal=29802 physical_food=0 treasury=528605
MAIN first_death_tick=190 events=5042 mutations=1242664 final_tick=1000 revision=1000
DIAG per_day grain_produced=3347 grain_consumed=1995 meal_produced=1359 meal_consumed=755 total_food_consumed=2750
```

| | JOB-0004 基线 | JOB-0007 本切片 |
|---|---|---|
| tick 1000 存活 | 88 / 1000（8.8%） | **673 / 1000（67.3%）** |
| 首死 tick | 234 | **190** |
| 衰减是否停止 | 否，持续到结束 | **是，tick≈400 后完全平** |
| 总产出 vs 总消费 | 未测 | **4,706 g/日 vs 2,750 g/日 = 1.71×** |

逐地点原始输出（节选）显示死亡 100% 集中在 6 个地点：

```
climate=13   alive=13 dead=59    ← 冰盖，产量 0 bp
climate=13   alive=13 dead=59
climate=10   alive=32 dead=39    ← 5 000 bp
climate=10   alive=31 dead=40
climate=12   alive=6  dead=65    ← 1 500 bp
climate=12   alive=6  dead=65
```

`59+59+39+40+65+65 = 327`，与总死亡数相等。同时 8 个良田的粮仓在暴涨（tick 1000 时 55,459 g 粮、29,802 g 餐闲置）。

**结论（必须这样陈述）**：仍衰减，但原因不是"食物总量不足"，而是"没有把食物运到冷区的路"——CAP-046（跨区贸易）不在
本切片。旧的物理通道 `Location.food_stock` 仍在 tick≈200 被抽干（`resource_system` 每 beign 每 tick 采集 1 g，
`regen` 只有 6 g/tick），JOB-0004 的崩溃机制没有消失，是被新的市场通道兜住了。

### 3.3 变异证据

子代理在 `.tmp/e1/mut/` 私有副本 + 私有 target 上做，真树未改（还原后 SHA-256 与真树逐个相等）：

| 变异 | 失败断言（原始文本节选） |
|---|---|
| M1 定价不看存量（`target = spec.base`） | 集成 `a tenth of the target stock must quote above base: Money(20) vs Money(20)`；lib `left: Money(20) right: Money(22)` |
| M2 农业不看季节（`season_bp = 10_000`） | 集成 `150 g of quarter-capacity at 9 000 bp of spring, left: 150 right: 135` |
| M3 税不进 treasury | 集成 `100 g traded at 20 per gram, taxed at 5 %, left: Money(0) right: Money(100)`；lib `left: []` |
| M4 消费不扣存量 | 集成 `three grams left the shelf, left: Grams(100) right: Grams(97)` |

每轮都做了「还原 → SHA-256 相等 → `cargo clean -p world-sim` → 复跑全绿」。

## 4. 行为覆盖

**CAP 号取自 `docs/06-feature-matrix.md` §2 注册表**（第一版填错过一位，见 §6-8）。

| CAP | 能力（注册表原文） | 判定 | 证据 / 缺口 |
|---|---|---|---|
| CAP-040 | 资源流、库存、生产、工坊 | **部分** | `GoodLedger{stock, produced_last, consumed_last, price}` 四种字段由四条变异分别钉住；配方生产（研磨 10 g 粮 → 7 g 餐）在 `production_system`。**缺**：工坊/作坊实体（生产是隐式产能，没有建筑）、多条产业链、资源损耗规则 |
| CAP-041 | 农业、收成、饥荒 | **部分** | `agriculture_system` 按季节（由 `meta.clock` 推导）× 气候带 × 生态产出把粮食入账，季节依赖有变异证明。**缺**：灾害/歉收事件与"饥荒"这个显式状态——本批次的人口死亡是逐 tick 饿死，不是一次性饥荒事件 |
| CAP-042 | 市场、供需、价格、消费 | **部分** | 单市场报价 + `±10%` 单 tick 步进 + 按存量反向定价（`target = base × target_stock / stock`），价格响应与消费扣减各有变异证明。**缺**：跨市场供需耦合、价格预期、订单簿、需求弹性（需求目前只由饥饿度驱动） |
| CAP-043 | 税收、财政、经济周期 | **部分** | 5% 交易税入 `Polity.treasury`（`checked_add`，溢出报错不 saturating），税进入财政有变异证明。**缺**：支出侧（财政只进不出）、经济周期、预算约束 |
| CAP-044 | 商业公会、贸易、运输、货币通胀 | **未交付** | **这就是 §3.2 局部饿死的直接原因**：没有跨区贸易路线，冷区守着 0 产量饿死，良田的粮仓涨到 55,459 g。商业公会、运输成本、货币通胀全部为零 |
| CAP-045 | 节庆经济效果 | **未交付** | 无节庆、无临时增益、无多增益叠加 |
| CAP-048 | 聚落实体：场所、物资、个体、器物履历 | **未交付** | 注册表 Job 列写 `0007`；本批次只有 `Location` 与市场账本，**没有聚落实体、没有器物履历**。这条登记需要更正（见 §6-8） |
| CAP-023 | 跨尺度投影、世界尺度、资源账本 | **部分** | 本地市场账本成立（资源守恒、容量钳制、非负价格都有测试）；**跨尺度聚合与"世界尺度"视图没有** |
| CAP-013 | 物种、食物网、栖息地、智慧种（生态侧补口） | **未交付** | JOB-0003 的记录写「被物化的食物网属 JOB-0007 生态域」，本批次**没有**物化食物网：`Economy` 只有商品与配方，没有物种间捕食关系。这条欠账仍然挂着 |

## 5. 确定性和恢复

- 所有金额/质量/价格是整数（`Money`/`Grams`/`BasisPoints`），定价中间量用 i128，全程无浮点。
- `market_system` 与 `consumption_system` 每 tick 运行，`agriculture`/`production` cadence 12；`STATE_SCHEMA_VERSION`
  由 `SchemaVersion::CURRENT` 派生，故存档版本不会与领域 wire 漂移。
- **存档布局变了**：`Economy.markets`/`.recipes`、`Polity.treasury` 是新建段字段，`SchemaVersion` 已由 2 升到 3，
  旧存档被**拒绝**（`SNAPSHOT_VERSION_UNSUPPORTED`）而不是误读——postcard 是位置编码，误读比拒绝更糟。
- applier 的重复写检测键加宽为 `(ordinal, aggregate_kind, subject, field)`，8 个旧变异仍 1:1，落地顺序键未动。

## 6. 偏差

1. **`SchemaVersion::CURRENT` 2 → 3 由主理人改**（本单元被禁止改 `world-domain`/`world-store`）。同时把
   `SUPPORTED_SCHEMA_VERSIONS` 改为 `&[3]`、重生成 kernel-vectors（5 行变化）、确认 world-golden 不受影响。
2. **`STATE_SCHEMA_VERSION` 从字面量改为派生**（`SchemaVersion::CURRENT.get()`），消灭"两个数字两个家"。
3. **`market_system` 的 `writes` 含 `Polity`**：契约 §4.2 的表只写 `Economy`，实现写了 `Economy` + `Polity`。**实现是对的，
   表是错的**——税确实落在 `Polity.treasury`，而 `docs/05` §9.5 的规则是"按 `run()` 实际访问的段声明"。已写进
   `docs/05` 的系统表与 JOB-0007 契约 §8.1。
4. **applier 重复写键加宽一维**：见 §5 末。
5. **`GoodId`/`RecipeId` 用 u16 稳定数值码**，字符串只作显示常量。理由：postcard 对 u16 定长，对字符串可变长，
   数值码让存档布局与 `BTreeMap` 排序都稳定。
6. **市场惰性创建**：`Economy::default()` 不含市场，第一次写入时由 applier 建。故"空世界也有市场"不成立；
   如果将来 `worldctl`/金样需要，要另开一刀。
7. **第一版 §4 的 CAP 号整体错位一位，已按注册表重写**：初稿把 CAP-041 当「生产与配方」、CAP-042 当「消费」、
   CAP-043 当「价格」、CAP-044 当「农业」、CAP-045 当「财政」，全部错位；注册表的真值是
   040=资源流/库存/生产/工坊、041=农业/收成/饥荒、042=市场/供需/价格/消费、043=税/财政/经济周期、
   044=公会/贸易/运输/货币、045=节庆经济。**这正是我在 JOB-0003 审计里批评过的同一个错误**，所以记在这里而不是悄悄改掉。
   同时注册表把 CAP-048（聚落实体）的 Job 列写成 `0007`，本批次并未交付，需要更正注册表。
8. **`Location.food_stock` 与市场账本并存**：旧的物理采集通道没有被移除，于是同一份食物在两个地方。
   §3.2 的 DIAG 运行正是为了量出"到底谁在喂人"，结论是市场通道在兜底。**这是技术债，不是设计**。

## 7. 未验证与风险

1. **跨平台确定性无取证**（无 WSL/docker/remote）。
2. **人口曲线 harness 不在仓库、不在 CI**（在 `.tmp/e1/poprun/`）。要常驻得像 `tests/performance` 那样新开
   workspace member，超出本单元可改范围。
3. **性能未测**：本切片没有性能预算要求，1,000×1,000 在 debug 下跑完不到十秒量级，未做 release 计时。
4. **跨区贸易缺失导致的产品结论会随世界规模变化**：673/1000 是 seed 1 / realistic_earth / 14 个地点的结果，
   换 seed 或地点数会变；没有做成"跨 seed 统计"。
5. **`can_be_sapient` 与人口**：`sapient_species_count` 只影响智人数量，不影响 total being 数；本曲线用 1,000 个
   铸 beings，与 JOB-0004 基线同口径。
6. **四个系统的 cadence 组合只测了这一套**（12/12/1/1），没有测其它组合的稳定性。

## 8. 安全与性能

- 所有写入都过 applier 的校验（location 存在、good 在码表内、stock/price 非负、treasury 不溢出），失败整 tick 回滚。
- 无新增 Tauri 权限；无 IO、无墙钟（`deterministic-code scan matched 0 red-line token(s)`，world-sim 有 36 个 .rs 全部 0 命中）。
- 快照体积受 `Economy` 增长影响：本批次没有重测 C1 的 571 KB 基线，1,000 being × 1,000 tick 的快照字节需在 JOB-0013
  全量验收时重测。

## 9. 关闭

- 回滚点：`05a1593`（JOB-0004 收口）。
- 遗留技术债：物理食物与市场账本双通道（§6-7）、配方只有一条（§4 CAP-040）、无支出侧财政（§4 CAP-043）、
  人口 harness 未入库（§7-2）。
- **明确的下一步**：CAP-044（贸易路线/运输/货币）是让 §3.2 的 673 变成"稳定人口"的唯一结构解，优先级高于继续调参；
  CAP-013 的食物网物化与 CAP-048 的聚落实体是同一片生态/聚落区域的两半，应一起做。
- 后续切片：CAP-044、CAP-045、CAP-048、CAP-013（生态侧）、CAP-023（跨尺度聚合）。
