# JOB-0120 世界规则再搬八项 — 契约

## 1. 身份

- 工单号：JOB-0120
- 标题：世界规则再搬八项（规则集编译收尾）
- 回滚点：JOB-0118 / JOB-0119 的绑定提交（a25437c8b67aedb656f903b60aa4255bb547d032）
- 前置：JOB-0114 已把十五条规则搬进 `WorldState.rules`，本单把剩下的八类搬完。

## 2. 目标

A. 生育率与育龄：`breeding_residents`、`fertile_from_years`、`fertile_to_years`（天数按 `days_per_year` 现算）。
B. 职业权重：十个职业的基数权重与五个 `hands_for` 原料阈值。
C. 工资份额：底薪权重与每日手艺增长。
D. 贸易抽成与损耗：每跳抽成、每跳损耗、跳数上限。
E. 迁徙门槛：富裕倍数、回流冷却天数、压力阈值与迁移规模上下限。
F. 贪污额度：概率、被查获概率、单笔上下限、每 tick 上限。
G. 赈济阈值：饥饿线、钱包下限、单人额度、预算份额。
H. 畜群承载：每份额头数的分母、开群头数、开群口粮、开群体况。

**不做**：`assets/content/` 仍然不写这些字段（否则要连带重算 manifest 与 `verify.rs` 里硬钉的三个值），默认值生效。

## 3. 范围与所有权

**Owned**：

- `crates/world-sim/src/rules.rs`（新增字段与嵌套结构体）
- `crates/world-sim/src/{aging,labour,material}.rs`、`crates/world-sim/src/nature/race.rs`、`crates/world-sim/src/politics/bureaucracy.rs`
- `crates/world-sim/src/systems/{population,occupation,consumption,trade,relief,husbandry,nature_life,bureaucracy}_system.rs` 等调用点
- `crates/world-content` 的 `RulesSection` 与 `validate_world_rules`
- `app-api/src/materialise.rs` 的 `world_rules_from_pack`

**Forbidden**：

- 不改 `assets/content/`（manifest 与 content_hash 必须不变）
- 不改冲突集（不给系统加镜头），`registry_validation.rs` 一字不动
- 不动六组对照的语义（读数应逐位不变）

## 4. 输入与约束

1. `WorldRules::default()` 必须逐位复刻现状：每个新字段的默认值直接引用被搬走的旧常量，不重写字面量。
2. 纯函数（`wage_weight`、`gain_skill`、`herd_capacity_heads`、`worth_migrating`、`moved_into_recently`、`should_migrate`、`migration_size`）改签名传 `&WorldRules`，所有调用点一起改。
3. 育龄存年、不存天；天数用 `rules.days_per_year` 现算，否则换日长会把育龄一起改错。
4. 内容包里的份额类字段必须在 0..=10000，人数/年数不能为 0，金额不能为负，概率不能超 10000，畜群分母不能为 0。
5. 确定性：规则只影响判定阈值，不引入新的随机源。

## 5. 行为提取

| 规则族 | 旧常量 | 新字段 |
| --- | --- | --- |
| 生育 | `BREEDING_RESIDENTS = 2` | `breeding_residents` |
| 育龄 | `FERTILE_FROM_YEARS = 16` / `FERTILE_TO_YEARS = 50` | `fertile_from_years` / `fertile_to_years` |
| 职业权重 | `weights` 表（农夫 3、牧民 2、林夫 2、矿工 2、工匠 2） | `occupation` 嵌套结构体 |
| 工资 | `wage_weight = 1000 + skill`、`SKILL_GAIN_PER_DAY = 200` | `wage_base_weight` / `skill_gain_per_day_bp` |
| 贸易 | `LOSS_PER_HOP_BP = 400`、`LEVY_PER_HOP_BP = 200` | `trade_loss_per_hop_bp` / `trade_levy_per_hop_bp` |
| 迁徙 | `MIGRATION_MIN_GAIN = 2`、`MIGRATION_RETURN_COOLDOWN_DAYS = 4`、`MIGRATION_PRESSURE_BP` | `migration_min_gain` / `migration_return_cooldown_days` / `migration_pressure_bp` |
| 贪污 | `CORRUPTION_PROBABILITY_BP = 3000`、`CORRUPTION_CAUGHT_BP = 1000`、`CORRUPTION_MIN_AMOUNT = 10`、`CORRUPTION_MAX_AMOUNT = 50` | `corruption_*` |
| 赈济 | `RELIEF_HUNGER_BP = 6000`、`RELIEF_PURSE_FLOOR = 30`、`RELIEF_GRANT = 20`、`RELIEF_BUDGET_BP = 2000` | `relief_*` |
| 畜群 | `herd_capacity_heads = area_bp / 500`、`HERD_START_HEAD = 3`、`HERD_FOUND_FEED_GRAMS = 25`、`HERD_START_CONDITION_BP = 8000` | `herd_*` |

## 6. 验收命令

- `cargo test -p world-sim --all-targets`
- `cargo test -p world-content` 与 `cargo test -p app-api`
- `cargo clippy -p world-sim -p app-api --all-targets --all-features -- -D warnings`
- `cargo test -p world-sim --test registry_validation`（应仍 10 passed、冲突集 887 不变）
- `cargo run -q -p world-golden -- --check`（应零 diff，因为内置包不写这些字段）
- 四条仓库门禁：`just verify`、`just test-population`、`just test-replay`、`just test-e2e-rebuild`

## 7. 交付物

1. `WorldRules` 八类新字段（含 `OccupationRules` 等嵌套结构体）与内容包读入校验
2. 所有调用点改读 `state.rules` / 传 `&WorldRules`
3. 每个规则族至少一条「改了规则行为就变」的单测
4. `SchemaVersion` 19 → 20 与全部金样重钉（物化哈希、kernel-vectors 两条 blake3、六组 `state_hash`）
5. 本条契约与本单 verification

## 8. 风险与回滚点

- 风险一：纯函数改签名会牵出很多调用点，漏一处就是编译错（比运行错好，但不许靠 `#[allow]` 掩盖）。
- 风险二：育龄若存成天数，换日长时育龄会跟着变，是隐蔽的行为错误——所以规定存年。
- 风险三：默认值若重写字面量，就失去了「默认复刻旧世界」的保证；因此要求直接引用旧常量。
- 回滚点：a25437c8b67aedb656f903b60aa4255bb547d032。