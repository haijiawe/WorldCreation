# R47 验收：S7-E7 文明层婚姻与继承升 D2

契约：[`contract.md`](contract.md)。本文只写实际跑过什么、量到什么、哪些没验证。

## 1. 结论

`S7-E7` 从 D1 升 **D2**。R27 的婚姻/监护/继承规则从 `family.rs` 的常量与硬编码分支变成
`WorldRules.civil: CivilLaw`（schema 34→35）的七个世界字段，并有玩家命令、越界拒绝与改动事实。
默认值逐位等于旧常量：28 人与 1000 人两档真实世界的事件数、变更数、存活数、归档字节与 R46
逐位相同，只有 `state_hash` 因 schema 换新。

不是 D3：七字段的范围与取值全是业务约束，没有婚姻法/继承法的实测校准；也没有立法程序。

## 2. 代码

| 文件 | 改动 |
|---|---|
| `crates/world-sim/src/rules.rs` | `WorldRules` 末尾 `civil: CivilLaw`；`InheritanceRule`（`SpouseFirst=0`/`ChildrenFirst=1`/`EqualSplit=2`，`code`/`from_code`/`name`）；`CivilLaw` 七字段 + `validate()`（顺序固定）+ `CivilLawDefect`；`Default` 引用 `family` 常量 |
| `crates/world-sim/src/family.rs` | 常量 `MARRY_TO_YEARS_MALE=59`/`MARRY_TO_YEARS_FEMALE=49`；`is_minor`/`marriage_eligible`/`marriage_candidates` 读 `state.rules.civil`；`heirs` 拆 `extend_layer`/`spouse_layer`/`children_layer`/`household_layer`/`location_layer` 并按 `inheritance_rule` 分支 |
| `crates/world-sim/src/systems/aging_system.rs` | 继承前按 `inheritance_tax_bp` 抽税进国库，余额 `heir_shares` |
| `crates/world-domain/src/command.rs` | `COMMAND_KIND_SET_CIVIL_LAW`、`COMMAND_KINDS` 3→4、`SET_CIVIL_LAW_PAYLOAD_LEN=10`、`CivilLawField`（7 个封闭编号，`ALL`/`code`/`name`/`from_code`/`from_name`）、`CivilLawPayload` + `to_bytes`/`from_bytes` |
| `crates/world-sim/src/change.rs` | `Mutation::SetCivilLaw { law }` 追加在 `SetImmunity` 之后；6 个穷举 match 补分支（`kind`/`aggregate_kind`/`subject`/`field`/提交序号 61/`after_text`） |
| `crates/world-sim/src/error.rs` | `ApplyError::CivilLawOutOfRange { field, value }` |
| `crates/world-sim/src/applier.rs` | check 阶段 `law.validate()`；apply 阶段 `state.rules.civil = *law` |
| `crates/world-sim/src/command.rs` | `EVENT_CIVIL_LAW_CHANGED`/`CIVIL_LAW_OUT_OF_RANGE`/`UNKNOWN_REGION`；`evaluate_set_civil_law`；`encode_civil_law`（51 字节 `[schema][旧法 25][新法 25]`） |
| `crates/world-domain/src/lib.rs` | 导出 `CivilLawField`/`CivilLawPayload`/`SET_CIVIL_LAW_PAYLOAD_LEN`/`COMMAND_KIND_SET_CIVIL_LAW` |
| `crates/world-domain/src/version.rs` | `SchemaVersion::CURRENT` 34→35 + 变更说明 |
| `crates/world-store/src/snapshot.rs` | `SUPPORTED_SCHEMA_VERSIONS = &[35]`、7 处 `vec![35]`、未知版本用例挪到 36 |
| `crates/app-api/src/command.rs` | `PlayerCommandRequest` 加 `field`/`value`（`#[serde(default)]`，旧客户端仍可解析）、`set_civil_law` 分支 |
| `crates/app-api/src/materialise.rs` | `REALISTIC_EARTH_SEED_ONE_STATE_HASH` 第十八次重钉 |
| `tools/dev/worldctl/src/{cli,commands}.rs` | `command --field --value`、`info.civil_law`、usage 文本 |

## 3. 单测（已实测）

定向：

```
cargo test -p world-sim --lib          → 959 passed; 0 failed
cargo test -p world-domain -p world-sim -p world-store --lib → 113 / 959 / 108 passed
cargo test -p app-api                  → 322 passed（+ 9 个集成二进制）
```

新增 14 条（R46 的 4,016 → R47 的 4,030）：

- `rules::tests::the_civil_law_validates_every_field`：七个字段各拒一次、默认值放行。
- `rules::tests::inheritance_rules_round_trip_by_code`：0/1/2 往返，3 与 255 返回 `None`。
- `rules::tests::defaults_are_bit_for_bit_the_old_constants`：`civil` 七字段对齐 R27 常量。
- `family::tests::children_first_hands_the_estate_to_the_child`。
- `family::tests::equal_split_puts_spouse_and_children_in_one_layer`。
- `family::tests::the_adulthood_threshold_comes_from_the_law`。
- `aging_system::tests::an_inheritance_tax_lands_in_the_treasury_before_the_heirs`：300 文、10% → 国库 30 / 配偶 270。
- `command::tests::a_civil_law_command_writes_the_field_and_two_facts`：3 条变更 = `SetCivilLaw` + `command.accepted` + `civil_law.changed`。
- `command::tests::a_civil_law_value_outside_the_range_is_refused`：`adult_from_years=5` → `CIVIL_LAW_OUT_OF_RANGE`，变更集为空。
- `command::tests::an_unknown_civil_law_field_code_is_malformed`。
- `command::tests::the_inheritance_rule_is_selected_by_code`：`value=2` → `EqualSplit`。
- `command::tests::an_illegal_civil_law_is_refused_again_when_it_lands`：绕过 `evaluate` 直接落地非法法律，`applier` 仍拒绝且状态未变。
- `world-domain` 的载荷往返/未知字段/截断 3 条。

全量门禁（`test-all-final.txt`）：

```
cargo test --workspace --all-targets --no-fail-fast --jobs 2 \
  -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2
→ 207 段 / 4,030 passed / 0 failed / 9 ignored / 1 filtered，exit 0
```

`just check-generated` / `just check-repo-map` / `just check-boundaries` 全 exit 0。

## 4. 六臂重钉（已实测）

`just test-population` **179.3 秒 exit 0**，原始输出 `test-population-before-repin.txt`（重钉前）
与 `test-population-after.txt`（重钉后）。

| 臂 | R46 | R47 |
|---|---|---|
| `trade_off` | `6fcf90d4…` | `3daa1004…` |
| `trade_on` | `93978679…` | `5910a8d7…` |
| `movement_on` | `78aa940a…` | `5f8affc9…` |
| `world_live` | `c8f95092…` | `a59c8659…` |
| `forage_only` | `0897c90a…` | `9f3643c2…` |
| `nature_live` | `46cf5632…` | `2207c03e…` |

六臂的 alive/births/deaths、`deaths_by_location`（`trade_off` 165 条逐地点完全相同）、
`grain_by_location` 与 transport 四项与 R46 逐位相同 —— 说明默认法律没有改变任何一个行为。

## 5. 真实世界（已实测）

### 5.1 28 人 seed 1

```
worldctl new --world-dir .tmp/r47-world28 --seed 1 --archetype realistic_earth --beings 28
worldctl tick --ticks 8760
```

| 项 | 值 |
|---|---|
| 初始 hash | `4814b23050efc963424760f6e11bc300c4004618dc5722b85762bcab22e925e4` |
| 一年 hash | `71d64a8625c212932912b969cb85b25391a497b3f6f596f15f09f3e8d8a85327` |
| 计数 | 28 alive / 28 being / 0 出生 / 0 死 / 14 地点 / 7 城 |
| 事件与变更 | events 54,839 / mutations 1,856,564（与 R46 逐位相同） |
| 国库 | 1758（与 R46 相同） |
| 归档 | 8,674 条 / 789,080 字节（与 R46 相同） |
| 用时 | 37.2 秒（release，含 `new`） |
| replay | 8,760 tick，`first_divergence=null` |

`info.civil_law`：`adult_from_years 18 / spouse_max_age_gap 10 / max_marriages_per_day 16 /
marry_to_years_male 59 / marry_to_years_female 49 / inheritance_tax_bp 0 / inheritance_rule spouse_first`。

### 5.2 1000 人 seed 20261129

| 项 | 值 |
|---|---|
| 初始 hash | `19391dc09c8b58bccf69902c631f16cae3b10dec87d94e086d416cc38129a236` |
| 1,000 tick hash | `b851fb8604e1e7b74a184a1a5722655f98b7647948d27730bccb0328dbf0f16e` |
| 计数 | 986 alive / 1,001 being / 7 城 |
| 事件与变更 | events 7,843 / mutations 4,402,081（与 R46 逐位相同） |
| 国库 | 2655（与 R46 相同） |
| 归档 | 801 条 / 100,654 字节（与 R46 相同） |
| 健康 | 41 活跃病例（与 R46 相同） |
| 用时 | 6.2 秒 |
| replay | 1,000 tick，`first_divergence=null` |

## 6. 命令实测（已实测）

探针世界 `.tmp/r47-cmd-probe`（seed 1、28 人）。

| 命令 | 结果 |
|---|---|
| `--kind set_civil_law --field adult_from_years --value 5` | `accepted=false`、`code=CIVIL_LAW_OUT_OF_RANGE`、`detail=adult_from_years=5 is outside what the law allows`、exit 1、法律仍是 18 |
| `--field inheritance_tax_bp --value 10000 --command-id r47-tax` | `ACCEPTED`，tick 1 落地，`state_hash=189c087e…` |
| `--field inheritance_rule --value 2 --command-id r47-rule` | `ACCEPTED`，tick 2 落地，`state_hash=536d3496…` |

`info.civil_law` 读回 `inheritance_tax_bp=10000` / `inheritance_rule=equal_split` / `inheritance_rule_code=2`。

`query --view event_feed` 的 58 行里找到四条：

```
tick 0: command.accepted  (sequence 0, subject tropical_rainforest 1)
tick 0: civil_law.changed (sequence 1)
tick 1: command.accepted  (sequence 49)
tick 1: civil_law.changed (sequence 50)
```

命令世界 `replay --to 2`：`first_divergence=null`，`saves_verified` 复现
`189c087e…`（tick 1）与 `536d3496…`（tick 2）两代哈希 —— `commands.wcin` 的注入路径在 R43 之后仍然有效。

## 7. 偏差（必须读）

### 7.1 遗产税没有真实世界 A/B

契约 §5 第 6 条要求「改 `inheritance_tax_bp` 后一年，国库比默认基线多出各笔遗产 × 税率的量级」。
这条**没有做到**，原因是机制而不是懒惰：

- `world_id` 由 seed 派生，save 索引按 `world_id` 全局唯一。用同一 seed 建第二份世界目录，
  `worldctl tick` 会以 `save index failed: stale generation: the save was built for generation 2,
  but the next generation for world 421177be… is 3` 失败（`info-1000-tax-probe.json` 与
  `.tmp/r47-world1000-tax` 的失败记录）。
- 28 人一年 **0 死**，税基为 0，加了税也看不出国库差。
- 1000 人 1000 tick 只有 12 死，且死者钱包多为空，税基量级远小于国库 2655。

替代证据：`an_inheritance_tax_lands_in_the_treasury_before_the_heirs`（300 文、10% → 30 / 270）、
`info.civil_law` 读回、`civil_law.changed` 落盘、命令世界的 replay 一致。遗产税的真实世界效果**未验证**。

### 7.2 同一目录先 replay 再继续推进会撞 archive 序号

在 `.tmp/r47-world1000` 上先 `replay --to 1000` 再 `command` + `tick 999`，得到：

```
worldctl: could not persist the advanced world: narrative archive failed for
.tmp/r47-world1000\narrative-archive.bin: archive sequence 1652 does not continue from 1654
```

`replay` 会重建 archive 边界（写入 1,654 条），而 state 的下一序号仍是 1,652。
这是 R30/R43 就存在的边界行为（replay 之后应当只读），本批没有修，只记录；
它也是 §7.1 里税世界无法继续推进的直接原因。

### 7.3 契约里「拒绝也写事实」没有实现

契约 §4.4 写「新增拒绝码 `CIVIL_LAW_OUT_OF_RANGE`（字段或值越界）」，实现里越界拒绝走
`refuse`（不写事件），与 `MALFORMED_COMMAND`、`PERMISSION_DENIED` 等顶层拒绝同一口径 ——
法律没有实体，拒绝事件没有可寻址的主体。只有 `UNKNOWN_REGION` 与越界共用这条路径。
这比契约更保守，不影响任何已声明的验收项。

## 8. 未验证

- 遗产税在真实世界里的效果（§7.1）。
- `ChildrenFirst` / `EqualSplit` 在真实世界里的长期人口后果（只有单测与 2 tick 探针）。
- `spouse_max_age_gap` / `max_marriages_per_day` 改动后的婚姻数量变化（没有做真实世界对照）。
- Studio 命令面板：`PlayerCommandRequest` 加了两个可选字段，Tauri 侧未改也未跑桌面端到端；
  Studio 面板本身没有新增 `set_civil_law` 的输入控件（契约明确不改 UI）。
- 旧 schema 34 的快照被拒绝：`SUPPORTED_SCHEMA_VERSIONS = &[35]` 有单测覆盖，
  但没有用 R46 的真实 `.wcsnap` 文件做过拒绝验证。

## 9. 剩余风险

- **默认可变性**：七个字段都是世界状态的一部分，任何一条 `set_civil_law` 都会永久改变那个世界
  的婚姻/继承行为；`commands.wcin` 记录了输入，但如果日志丢失，世界无法从快照反推「为什么是这套法律」——
  只有 `civil_law.changed` 事件能回答，而事件在归档里。
- **税率与继承顺序会改货币分布**：`inheritance_tax_bp > 0` 把死者钱包的一部分转给国库，
  总货币仍守恒（单测覆盖），但「国库占比」会随税率上升，没有做财政平衡分析。
- **`EqualSplit` 是新语义**：只在显式设为 2 时生效；默认世界不受影响，但同一 seed 的两次实验
  如果一条设了 2、一条没设，人口轨迹会分叉，不能互相对照。
- **`inheritance_rule` 的 `from_name` 只认 `spouse_first`/`children_first`/`equal_split`**，
  CLI 用户写错名字会得到 `unknown civil-law field`，不会静默退回默认值。

## 10. 复现

```powershell
$env:TMP = Join-Path $env:LOCALAPPDATA 'wc-test-temp'; $env:TEMP = $env:TMP
cargo test --workspace --all-targets --no-fail-fast --jobs 2 `
  -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2
just test-population
cargo run -q -p kernel-vectors -- --write

$wc = 'target\release\worldctl.exe'
& $wc new --world-dir .tmp\r47-world28 --seed 1 --archetype realistic_earth --beings 28
& $wc tick --world-dir .tmp\r47-world28 --ticks 8760
& $wc info --world-dir .tmp\r47-world28
& $wc replay --world-dir .tmp\r47-world28 --to 8760

& $wc new --world-dir .tmp\r47-cmd-probe --seed 1 --archetype realistic_earth --beings 28
& $wc command --world-dir .tmp\r47-cmd-probe --kind set_civil_law --field adult_from_years --value 5 --ticks 1
& $wc command --world-dir .tmp\r47-cmd-probe --kind set_civil_law --field inheritance_tax_bp --value 10000 --ticks 1 --command-id r47-tax
& $wc command --world-dir .tmp\r47-cmd-probe --kind set_civil_law --field inheritance_rule --value 2 --ticks 1 --command-id r47-rule
& $wc info --world-dir .tmp\r47-cmd-probe
& $wc replay --world-dir .tmp\r47-cmd-probe --to 2
```
