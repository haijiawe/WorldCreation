# JOB-0114 验收记录：世界规则变成数据

## 1. 交付身份

| 项目 | 值 |
| --- | --- |
| 工单 | JOB-0114 |
| 实现提交 | `7fafe56405897942d31be7e675a1c847e5c16f96` |
| 绑定提交 | 本文件所在提交 |
| 回滚点 | `e9ad2195348c10361c1e0d5d30b54fd024eafd3b`（JOB-0113 的绑定提交） |
| 作者 | 子代理 impl-rules 落码，主理人重钉金样、复核与写记录 |

## 2. 交付物

| 文件 | 动作 | 说明 |
| --- | --- | --- |
| `crates/world-sim/src/rules.rs` | 新建（208 行） | `WorldRules` 15 字段 + `ExtractionYields` + 3 条单测 |
| `crates/world-sim/src/state.rs` | 改 | `WorldState` 末尾追加 `rules`；`Market::with_tax` |
| `crates/world-sim/src/{applier,cognition,economy,material}.rs` | 改 | 改读 `state.rules`；`repair_materials(work, step_bp, share_bp)` |
| `crates/world-sim/src/{tick,life,culture,underworld,aging}.rs` | 改 | `ticks_per_day` 与 `days_per_year` 从规则来 |
| `crates/world-sim/src/systems/` 八个系统 | 改 | `needs` / `consumption` / `movement` / `land` / `extraction` / `farming` / `maintenance` / `aging` |
| `crates/world-content/src/model.rs` | 改 | `RulesSection` / `ExtractionYieldsSection`（全 `Option`） |
| `crates/world-content/src/pack.rs` | 改 | `validate_world_rules` |
| `crates/world-content/tests/embedded.rs` | 改（+5 条） | 可选段、保留值、明显错误、拼错键 |
| `crates/app-api/src/materialise.rs` | 改 | `world_rules_from_pack` + 时钟同步 + 2 条单测 + 物化哈希重钉 |
| `crates/world-domain/src/version.rs` | 改 | `CURRENT` 17 → 18 + 变更史 |
| `crates/world-store/src/snapshot.rs` | 改 | `SUPPORTED_SCHEMA_VERSIONS = &[18]`，不支持版本样本 18 → 19 |
| `tests/kernel-vectors/golden/kernel-vectors.txt` | 重钉 | 4 行（两条信封 JSON 的 schema 号 + 两条 blake3） |
| `tests/population/baseline.json` | 重钉 | 只有六条 `state_hash` |

## 3. 十五个字段与默认值

| 字段 | 类型 | 默认值 | 取代的常量 |
| --- | --- | --- | --- |
| `ticks_per_day` | u32 | 24 | `state::DEFAULT_DAY_LENGTH_TICKS` |
| `hunger_per_tick_bp` | 基点 | 50 | `needs_system::HUNGER_PER_TICK` |
| `eat_threshold_bp` | 基点 | 2000 | `economy::EAT_THRESHOLD` |
| `satiation_bp` | 基点 | 500 | `economy::SATIATED` |
| `max_eat_grams` | 克 | 5 | `economy::MAX_EAT_GRAMS` |
| `forage_hunger_bp` | 基点 | 8000 | `cognition::HUNGER_FORAGE_THRESHOLD` |
| `move_hunger_bp` | 基点 | 2000 | `movement_system::HUNGER_MOVE_THRESHOLD` |
| `default_tax_bp` | 基点 | 500 | `economy::DEFAULT_TAX_BP` |
| `days_per_year` | u32 | 360 | `aging::DAYS_PER_YEAR` |
| `countryside_parcel_bp` | u32 | 2000 | `land_system::COUNTRYSIDE_PARCEL_BP` |
| `extraction_daily_yield` | 六种货 | TIMBER 7 / STONE 10 / ORE 5 / CLAY 8 / THATCH 6 / FISH 3 | `extraction_system::daily_yield` |
| `extraction_max_workers` | u32 | 20 | `extraction_system::MAX_WORKERS` |
| `desert_rain_bp` | 基点 | 3000 | `farming_system::DESERT_RAIN_BP` |
| `repair_threshold_bp` | 基点 | 7000 | `material::REPAIR_THRESHOLD_BP` |
| `repair_share_bp` | 基点 | 3000 | `material::REPAIR_SHARE_BP` |

默认值**直接引用**这些常量，不重写字面量：改常量就同时改了默认值，两处不会分叉。

## 4. 内容包里的 rules 段

- 位置：`rules/material.json` 的 `rules` 段，全部字段可选（`Option`），缺省即默认。
- 校验：`validate_world_rules`（中文报错）拒绝 `ticks_per_day == 0`、`days_per_year == 0`、`days_per_year > 65535`、`extraction_max_workers == 0`、`countryside_parcel_bp > 10000`、9 个份额字段不在 `0..=10000`、`max_eat_grams <= 0`、六种日产量为负。
- 未知键由 `deny_unknown_fields` 拒绝（`ContentError::Parse`）。
- **内置包故意没有 rules 段**：缺省就是默认规则，等于零变化；要显式写一份，得同时重算 `assets/content/manifest.json` 与 `crates/app-api/src/content/verify.rs` 里硬钉的三个值，那是另一件事（见 §9）。

## 5. 单测

| 位置 | 条数 | 断言 |
| --- | --- | --- |
| `rules.rs` | 3 | 默认值逐字段等于旧常量；字面量形态；`ExtractionYields::for_good` 六种货各取对字段、其余为 0 |
| `world-content/tests/embedded.rs` | +5 | 没有 rules 段时用默认；有 rules 段时保留给的值；`ticks_per_day = 0` 被拒；份额超 10000 被拒；拼错键被拒 |
| `materialise.rs` | +2 | 内置包物化出默认规则且时钟跟随 `ticks_per_day`；带 rules 段的自定义包物化后规则与时钟都跟着变 |
| 已有单测 | 改实参 | `aging.rs` 的育龄/可工作/抽样/`aged()` 与 `needs_system` 的一条，都只是补 `days_per_year` 或 `&WorldRules::default()` 实参，**断言值一字未动** |

## 6. 金样重钉

| 金样 | 旧 | 新 | 原因 |
| --- | --- | --- | --- |
| `REALISTIC_EARTH_SEED_ONE_STATE_HASH` | `a41e05b6…` | **`4b9013030d6a7c351e7243352f66fd8a79f1686114411f434e27491a6685ca36`** | `WorldState` 多一个字段，postcard 字节必然变 |
| `kernel-vectors` | command blake3 `b330ae1d…`、proposal blake3 `ba1af1a5…` | command **`676552980ad687e9835fdcd331bb3cfaf636b9abbff1a1b16a152a10e8d8a4ad`**、proposal **`c1c20c64ad70c50b089f54d92acf88660ef856bc4b13e75365c6484171b564c6`** | 信封里的 `schema_version` 17 → 18，两条 JSON 只改这一个数字，两条 blake3 随之变 |
| `kernel-vectors` 其他 46 行 | — | 零 diff | 只有信封带 schema 号；`store.snapshot.*` 用固定合成 payload，不含 `WorldState` |
| `world-golden` | — | **零 diff**（234 向量 / 33 世界） | 生成器输出里没有 schema 号，也没有 `WorldState` |
| 冲突表 | 767 | **767 未变** | 读 `state.rules` 不是读 lens，没有新系统 |
| 注册表系统数 | 47 | **47 未变** | 本单不加系统 |

## 7. 六组对照：只有 `state_hash` 换，数值逐位不变

| 臂 | alive/births/deaths | levy | 旧 hash 前 8 | 新 hash 前 8 |
| --- | --- | --- | --- | --- |
| trade_off | 691/20/329 | 0 | `e99e60ea` | `e7cb2200` |
| trade_on | 929/65/136 | 1,480 | `454dd568` | `5977724d` |
| movement_on | 932/65/133 | 1,410 | `718cf431` | `54249896` |
| world_live | 980/12/32 | 167 | `ef3cb82c` | `0dfbba6e` |
| forage_only | 976/36/60 | 328 | `a02d05b5` | `6d9576e4` |
| nature_live | 913/65/152 | 1,354 | `712ab709` | `00543387` |

分地点死亡表、分地点粮食、运输四项（shipped/delivered/burned/levy）全部逐位相同。

**这是本单最重要的证据**：规则搬进状态、默认值复刻旧常量，判据就是「六组读数一位不差、只有哈希位移」。哪一天有人手改某个默认值，这张表会立刻动。

## 8. 四条门禁

四条门禁全部 exit 0（与 JOB-0114 同树合跑——工作区只有一份树，两单的改动同时在）：

| 门禁 | 结果 |
| --- | --- |
| `just verify` | exit 0：**189 段 / 3,644 passed / 0 failed / 9 ignored**；contracts 29、studio 83 文件 / 1,236、python 689 in 19.39s、ui-class 909 css / 788 jsx、kernel-vectors 4,086 B / 50 向量、world-golden 234 向量 / 33 世界 |
| `just test-population` | exit 0：**9 段 / 21 passed**（baseline 45.51 + budget 29.86 + coverage 0.82 + migration 10.73 + money 1.51 + movement 1.48 + 其余 0.00） |
| `just test-replay` | exit 0：**16 + 4** |
| `just test-e2e-rebuild` | exit 0：`E2E SMOKE: PASS exe=studio-host.exe ready_in=0.66s freshness=ok exit=0` |

日志：`.tmp/verify-0114.log`、`.tmp/pop-0114.log`、`.tmp/replay-0114.log`、`.tmp/e2e-0114.log`。

## 9. 偏差与已知缺口

| 项 | 现状 | 影响 |
| --- | --- | --- |
| 内置包没有 rules 段 | 缺省＝默认规则 | 内置世界与旧世界完全一样；用户在 `assets/content/rules/material.json` 里写不了自己的值（得在用户包里写） |
| 只有 15 条规则 | 人口生育率、职业权重、工资份额、贸易抽成、迁徙门槛等仍是常量 | 这些都还是「改不了」的，见 docs/11 §27 |
| 没有规则迁移器 | schema 17 的存档读不进 schema 18 | 预期行为；跨版本只能新建世界 |
| 规则不可热改 | 一局一份，改了就是新世界 | 刻意设计：可重放优先 |

## 10. 未验证

- 没测「用户包给了一套极端规则」的完整世界（例如 `ticks_per_day = 1` 或 `hunger_per_tick_bp = 10000`）跑一千 tick 会怎样；只测了单条规则被正确读取。
- 没测规则与内容包其它段同时覆盖时的相互影响（例如改了 `ticks_per_day` 又改了作物 `grow_ticks`，季节与生长期的比例会失真）。
- 没测旧存档（schema 17）被打开时的报错文案是否对用户友好。
- 六组读数不变是**实测**（8 条带宽测试全过），但「为什么不变」只有一条外证：默认值等于旧常量（有一条单测逐字段比对）。没有做「故意改一个默认值看六组是否跟着变」的反向实验。

## 11. 风险

- 漏改一处会形成「一半常量一半规则」的暗分叉，症状是内容包给了新数字而某个系统不跟。缓解是最强外证（六组逐位不变）+ 单测逐字段比对。
- 参数化的地方越多，单测里补实参的噪音越大；这一单已经改了 6 处测试实参，但没有改任何断言值。
- `days_per_year > 65535` 的上限是随手定的，真实世界用不到。

## 12. 复核入口

```
cargo test -p world-sim --lib rules
cargo test -p world-content
cargo test -p app-api --lib materialise
cargo test -p kernel-vectors
cargo test -p world-golden
cargo test --manifest-path tests/population/Cargo.toml --test baseline
```

## 13. 绑定

- 实现提交：`7fafe56405897942d31be7e675a1c847e5c16f96`（「JOB-0114：世界规则也能写进数据了」）。
- 绑定提交：本文件所在提交。
- 回滚：`git revert` 实现提交会同时退回 schema 18 → 17、物化哈希与两条信封 blake3；六组哈希会跟着换回去。
- 一句话结论：规则终于跟着世界走了，而默认规则复刻的正是今天这个世界——六组读数一位没动就是这句话的证据。
