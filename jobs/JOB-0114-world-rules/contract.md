# JOB-0114 契约：世界规则变成数据

## 1. 身份

- 工单：JOB-0114（基础件：物质层与「可以自定义一切」之间的最后一道硬编码）。
- 触发：`docs/11` §26 之前反复记着同一件事——货、配方、作品、作物、畜种都已经能运行期从内容包编进世界，但**规则本身还写死在 Rust 里**：一天 24 tick、饥饿速率、进食阈值、税率、一年几天、地块面积、每日采出量、沙漠降雨、修缮阈值。`assets/content/rules/material.json` 存在，却没有任何系统读它。能换数据不能换规则，「自定义一切」就永远是半句话。
- 回滚点：JOB-0113 的绑定提交 `e9ad2195348c10361c1e0d5d30b54fd024eafd3b`。

## 2. 目标

- **A 规则跟着世界走。** 一局世界的规则数字存在 `WorldState` 里，快照自包含；重放不依赖用户此刻的内容包。
- **B 默认值等于旧常量。** `WorldRules::default()` 的每个字段逐位等于它取代的那条常量（实现里直接引用常量，不重写字面量）。因此「用默认规则跑出来的世界」与 JOB-0114 之前是同一个世界。
- **C 运行期只有一个权威。** 所有系统读 `state.rules`，常量只在造默认值时被读一次。不允许「一半读常量、一半读规则」。
- **D 内容包可以给一套自己的数字。** `rules/material.json` 增加可选的 `rules` 段，缺省即默认；明显错误的数字在载入时被拒。
- **E 格式升级。** `WorldState` 多一个字段，`SchemaVersion` 17 → 18。

## 3. 范围与所有权

### Owned

- `crates/world-sim/src/rules.rs`（新建）：`WorldRules` + `ExtractionYields` + 单测。
- `crates/world-sim/src/state.rs`：`WorldState` 末尾加 `rules`；`Market::with_tax`。
- `crates/world-sim/src/{applier,cognition,economy,material,aging,life,culture,underworld,tick,lib}.rs` 与 `systems/{needs,consumption,movement,land,extraction,farming,maintenance,aging}_system.rs`：改读 `state.rules`。
- `crates/world-content/src/{model,pack,lib}.rs` 与 `tests/embedded.rs`：`RulesSection` 与 `validate_world_rules`。
- `crates/app-api/src/materialise.rs`：`world_rules_from_pack` + 时钟同步 + 物化哈希重钉。
- `crates/world-domain/src/version.rs`、`crates/world-store/src/snapshot.rs`：schema 18。
- 金样重钉：`tests/kernel-vectors/golden/kernel-vectors.txt`、`tests/population/baseline.json`（由主理人做）。

### Forbidden

- 不动 `assets/content/**`：内置包保持「没有 rules 段」，缺省就是默认规则，等于零变化。要在内置包里显式写一份 rules，得同时重算 `assets/content/manifest.json` 与 `crates/app-api/src/content/verify.rs` 里硬钉的三个值（`content_hash`、`total_bytes`、`listed_files`），那是另一件事。
- 不新增系统、不新增 `Mutation` 变体、不改冲突表（读 `state.rules` 不是读 lens）。
- 不做规则的热更新与版本迁移：规则一局一份，改规则就是新世界。

## 4. 输入与约束

- `WorldRules` 15 个字段：`ticks_per_day`、`hunger_per_tick_bp`、`eat_threshold_bp`、`satiation_bp`、`max_eat_grams`、`forage_hunger_bp`、`move_hunger_bp`、`default_tax_bp`、`days_per_year`、`countryside_parcel_bp`、`extraction_daily_yield`、`extraction_max_workers`、`desert_rain_bp`、`repair_threshold_bp`、`repair_share_bp`。
- 单位跟语义走：份额是基点、份量是克、天数是天；不把单位塞进字段名。
- 载入时的拒绝条件（`validate_world_rules`，错误文案中文）：`ticks_per_day == 0`、`days_per_year == 0`、`days_per_year > 65535`、`extraction_max_workers == 0`、`countryside_parcel_bp > 10000`、9 个份额字段不在 `0..=10000`、`max_eat_grams <= 0`、六种日产量为负；未知键由 `deny_unknown_fields` 拒绝。
- 确定性：规则是 `Copy` 的纯数据，不参与任何抽签；它只改变系统的算术输入。

## 5. 行为提取

| 系统 | 旧行为 | 新行为 |
| --- | --- | --- |
| `needs_system` | `HUNGER_PER_TICK` 常量 | `state.rules.hunger_per_tick_bp` |
| `consumption_system` | `EAT_THRESHOLD` / `SATIATED` / `MAX_EAT_GRAMS` | `eat_threshold_bp` / `satiation_bp` / `max_eat_grams` |
| `cognition` | `HUNGER_FORAGE_THRESHOLD` | `forage_hunger_bp` |
| `movement_system` | `HUNGER_MOVE_THRESHOLD` | `move_hunger_bp` |
| `applier`（开市场、校验 `SetBeingLife`） | `DEFAULT_TAX_BP` / `DAYS_PER_YEAR` | `default_tax_bp` / `days_per_year` |
| `aging` | `DAYS_PER_YEAR` | `days_per_year`（`years`/`is_fertile`/`can_work` 多一个参数） |
| `land_system` | `COUNTRYSIDE_PARCEL_BP` | `countryside_parcel_bp` |
| `extraction_system` | `daily_yield(good)` / `MAX_WORKERS` | `extraction_daily_yield.for_good(good)` / `extraction_max_workers` |
| `farming_system` | `DESERT_RAIN_BP` | `desert_rain_bp` |
| `maintenance_system` | `REPAIR_THRESHOLD_BP` / `REPAIR_SHARE_BP` | `repair_threshold_bp` / `repair_share_bp` |
| `tick` / `life` / `culture` / `underworld` | `DEFAULT_DAY_LENGTH_TICKS` | `ticks_per_day` |

## 6. 验收命令

```
cargo test -p world-sim --lib
cargo test -p world-sim --all-targets
cargo test -p world-content
cargo test -p app-api
cargo test -p kernel-vectors
cargo test -p world-golden
just verify
just test-population
just test-replay
just test-e2e-rebuild
```

## 7. 交付物

- `crates/world-sim/src/rules.rs`（208 行）。
- 19 个 world-sim 文件改读 `state.rules`。
- 4 个 world-content 文件：`RulesSection` + 校验。
- `materialise.rs` 的 `world_rules_from_pack`。
- schema 18 两处。
- 两处金样重钉（主理人）。
- 本目录的 `contract.md` 与 `verification.md`。

## 8. 风险与回滚

- 风险：漏改一处就会「一半读常量、一半读规则」，症状是内容包给了新数字但某个系统不跟着变。缓解：`defaults_are_bit_for_bit_the_old_constants` 逐字段比对，六组读数逐位不变是最强的外证。
- 风险：默认值被无意改动会静默改世界。缓解：默认值直接引用常量，不重写字面量；改常量就同时改了默认值，一处改动两处生效，不会分叉。
- 回滚：`git revert` 实现提交即可；schema 退回 17 会让 schema 18 的存档不可读，这是预期的（没有迁移器）。
