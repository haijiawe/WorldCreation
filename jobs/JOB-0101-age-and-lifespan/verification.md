# JOB-0101 验收记录：人会老，孩子不上工，老人不生育

## 1. 交付物

| 路径 | 内容 |
| --- | --- |
| crates/world-sim/src/aging.rs（新建） | `Life { age_days, lifespan_days }`、七个常量、`initial_life` / `newborn_life` / `life_of` / `is_fertile` / `can_work` / `fertile_at` / `inception_scope`，与 9 条单测 |
| crates/world-sim/src/systems/aging_system.rs（新建） | `aging_system`(46)、6 条单测 |
| crates/world-sim/src/state.rs | `Society.lives: BTreeMap<EntityId, Life>`（同位表，`Being` 一个字段没加） |
| crates/world-sim/src/change.rs | `Mutation::SetBeingLife`（ordinal 42）与六个 helper |
| crates/world-sim/src/applier.rs | 校验臂（寿数 1..=90 岁、年龄上限留一格）与落状态臂 |
| crates/world-sim/src/lib.rs | `pub mod aging;` |
| crates/world-sim/src/systems/mod.rs | `ALL_META` 42 → 43、注册、`registry.len()` 断言 |
| crates/world-sim/src/systems/population_system.rs | 生育门槛从「居民数」改成 `aging::fertile_at`（育龄人数） |
| crates/world-sim/src/systems/occupation_system.rs | 派工只数 `aging::can_work` 的人，孩子给 `Trade::IDLE` |
| crates/world-domain/src/version.rs | `CURRENT` 13 → 14 |
| crates/world-store/src/snapshot.rs | `SUPPORTED_SCHEMA_VERSIONS = &[14]`，不支持版本测试改 15 |
| crates/world-sim/tests/registry_validation.rs | 冲突表 625 → 628、`registry.len()` 42 → 43 |
| crates/world-sim/tests/chronicle.rs | 出生测试显式插成年 `lives`，不再依赖起始年龄抽签 |
| crates/app-api/src/materialise.rs | 物化哈希重钉 |
| tests/kernel-vectors/golden/kernel-vectors.txt | schema 13 → 14 的四行 |
| tests/population/baseline.json | 六组读数重钉 + job 名 + 说明 |
| tests/population/tests/coverage.rs | `CORE` 加 46 |
| tools/dev/worldctl/src/census.rs | core 22 → 23、absent `+26` → `+27` |
| docs/03、05、06、11、12、README.md | 系统表、能力矩阵、开放工作、阶段表、计划表、叙事 |

## 2. 已实测

### 2.1 年龄与寿命的刻度

`DAYS_PER_YEAR = 360`（与地块、维护同一个日闸门，24 tick 一天）：

| 量 | 值 | 出处 |
| --- | --- | --- |
| 上工年龄 | 16 岁（`WORKING_FROM_YEARS`） | `aging::can_work` |
| 育龄 | 16–50 岁（`FERTILE_FROM_YEARS` / `FERTILE_TO_YEARS`） | `aging::is_fertile` |
| 寿数 | 50–90 岁（`MIN_LIFESPAN_YEARS` / `MAX_LIFESPAN_YEARS`） | `draw_lifespan` |
| 起始年龄 | 0–60 岁（`STARTING_AGE_YEARS`），金字塔分布 | `draw_starting_age` |

**起手不能全是零岁**：若生成期的人年龄为 0，前十六年无人可生育、无人可上工，世界会停摆。所以 `aging_system` 第一次看到某人时按种子抽一条命；抽签作用域钉在 `Tick::ZERO`，同一个人在任何 tick 被第一次看到都得到同一条命（`the_first_look_is_the_same_life_whatever_the_tick`）。

起始年龄用 12 桶金字塔：桶 0–1 → 0–16 岁孩子，桶 2–9 → 16–50 岁育龄，桶 10–11 → 50–60 岁老人。实测一千抽：

| 组 | 人数 / 1000 | 期望 |
| --- | --- | --- |
| 孩子（< 16 岁） | 148 | 约 167（六分之一） |
| 育龄（16–50 岁） | 700 | 约 667（六分之四） |
| 老人（50–60 岁） | 152 | 约 167（六分之一） |

平均寿数 70.9 岁，平均起始年龄 32.2 岁（临时探针 `crates/world-sim/tests/tmp_aging_dist.rs` 实测，取证后已删）。

### 2.2 年龄不进 `Being`，用同位表

`Being` 在全仓有约一百五十处字面量构造，加字段等于改一百五十处、升 `SchemaVersion` 并让所有金样重生成。改成 `Society.lives: BTreeMap<EntityId, Life>` 后，新增的是**另一张表**，`Being` 不动；`SetBeingLife` 一次写「年龄 + 寿数」两个绝对值，不写增量——分开写会出现「长了一岁但寿数还是旧的」半条记录，写绝对值重放也不会加两遍。

### 2.3 谁写、谁读

`aging_system` 只写 `Society`（`lives` 与 `alive`），两条判断交给读者：

- `occupation_system` 用 `aging::can_work` 过滤：孩子拿到 `Trade::IDLE`、不领工资、不计入 `workers.len()`（职业名额按上工人数算）；
- `population_system` 用 `aging::fertile_at` 数育龄人数，门槛仍是 `BREEDING_RESIDENTS = 2`。

一个系统只写一张表，冲突图才小；改规则也只改一处。**死者的年龄记录不删**（`the_dead_are_left_alone`），编年史仍能查到他活了多少岁。

### 2.4 寿终事件与饿死逐字节一致

`SetBeingAlive { value: false }` 与 `AppendEvent(being.died, 12 B = tick(8) + hunger(4))` 成对出现，负载与 `needs_system` 饿死时写的完全一样，所以下游（编年史、丧亲、法律、体育）不需要知道这个人是怎么死的。

### 2.5 十五条单测（全部通过）

`crates/world-sim/src/aging.rs`（9 条）：

| 测试 | 断言 |
| --- | --- |
| a_life_grows_a_day_and_keeps_its_lifespan | `aged()` 只加一天，寿数不变 |
| the_fertile_window_is_sixteen_to_fifty | 15 岁不生育、16 岁与 49 岁生育、50 岁不生育 |
| children_do_not_work_and_the_dead_do_not_work | 15 岁不上工、16 岁上工、死者不上工 |
| reaching_the_lifespan_spends_the_life | 到寿数 `is_spent()` 为真 |
| starting_ages_look_like_a_pyramid_not_a_uniform_band | 千抽：育龄 > 55% 且 < 78%、孩子 > 50、老人 > 50、寿数在 50–90 岁、起始年龄未到寿 |
| the_same_being_gets_the_same_life_every_time | 同流同身份同一条命；换种子换一条命 |
| a_newborn_starts_at_zero_years_with_a_drawable_lifespan | 新生儿零岁、寿数在 50–90 岁 |
| an_unknown_being_counts_as_a_working_adult | 表里没有按成年人算（否则开局谁都不能生育） |
| fertile_at_counts_only_the_living_fertile_on_that_land | 只数同一地点活着的育龄人 |

`crates/world-sim/src/systems/aging_system.rs`（6 条）：

| 测试 | 断言 |
| --- | --- |
| a_stranger_gets_an_age_and_is_not_aged_twice_on_the_same_day | 第一次见到只登记、当天不再加一天 |
| a_known_being_grows_exactly_one_day | 登记过的人一天正好加一天 |
| reaching_the_lifespan_kills_and_files_a_death_event | 到寿数翻 `alive` 并发 12 B `being.died` |
| the_dead_are_left_alone | 死者不再被写 |
| the_first_look_is_the_same_life_whatever_the_tick | 第一次被看见是哪天都不影响这条命 |
| the_meta_describes_one_write_to_society | `meta` 读 Society、写 Society、`DecideLocal`、24 |

- `cargo test -p world-sim --lib` → **725 passed**（JOB-0100 时 710，+15 = 9 + 6）。
- `cargo test -p world-sim --lib -- "aging::tests"` → 9 passed；`-- "systems::aging_system"` → 6 passed。
- `cargo test -p world-sim --test registry_validation` → 10 passed；`--test chronicle` → 10 passed。
- `cargo test -p worldctl --lib` → 34 passed。

### 2.6 冲突表 625 → 628

`aging_system`(46) 在 `DecideLocal` 写 `Society`，与同在 `DecideLocal` 写 `Society` 的三个系统各多一条 `WriteWrite`，共 3 条：3（`movement_system`）、15（`cognition.rs` 的 `SYSTEM_COGNITION`）、44（`occupation_system`）。三条都在 `crates/world-sim/tests/registry_validation.rs:437-471` 附近。表是用临时 dumper 从 `parallel_conflicts()` 重新生成后整段替换的，没有手改；`the_shipped_registry_has_no_parallel_safe_system` 的 `registry.len()` 断言 42 → 43。

### 2.7 金样：kernel-vectors 动四行，world-golden 一行未动

`cargo run --quiet -p kernel-vectors -- --write` 重写 3,642 B / 46 vectors，diff 只有四行：`domain.envelope.command.json` 与 `proposal.json` 的 `schema_version` 13 → 14，以及对应的两个 blake3（command `9ddd3a93…` → `434e37aa…`，proposal `f30919d5…` → `3e8b7e53…`）。**world-golden 零 diff**（234 vectors / 33 worlds，`--check` ok）：它钉的是生成器的可观察输出，本 job 没有改生成器，改的是运行期。这是实测，不是推断——`just world-golden` 在重钉物化哈希之后仍然零 diff。

物化哈希：`REALISTIC_EARTH_SEED_ONE_STATE_HASH` 从 `6e00bb57…` 改为 `669b317c2ad96c83113b0fd73f690ab39de5f0c461e3f069737516cbacd0904c`。物化时 `Society.lives` 还是空表，变的是 `postcard` 的格式（多一个长度前缀 0）而不是人口，注释里写清了这一点。

### 2.8 六组对照：孩子退出劳动力，运输降约 8%

| 组 | 存活 / 出生 / 死亡（旧 → 新） | 运出量 shipped（旧 → 新） |
| --- | --- | --- |
| trade_off | 691 / 20 / 329 → 691 / 20 / 329 | 0 → 0 |
| trade_on | 933 / 65 / 132 → **939 / 65 / 126** | 35,498 → 32,544 |
| movement_on | 937 / 65 / 128 → **941 / 65 / 124** | 35,601 → 32,540 |
| world_live | 984 / 12 / 28 → **987 / 12 / 25** | 36,256 → 31,991 |
| forage_only | 980 / 36 / 56 → **982 / 36 / 54** | 35,792 → 32,388 |
| nature_live | 867 / 75 / 208 → **895 / 70 / 175** | 32,009 → 31,153 |

逐条机制：①孩子从劳动力退出，工资不再发给他们，因此同样的人口能养活更多人（存活普遍微升）；②`population_system` 只数育龄成年人，生育门槛更难达到，出生数在 `nature_live` 从 75 降到 70；③死亡数普遍下降，因为孩子不再挨饿、不再被派去干活；④运输量降约 8%，因为产出的人少了。`trade_off` 的计数逐位不变（没有任何系统被打开，年龄只影响派工与生育，而这两条在该臂里都不跑）——这是「改动只落在应当落的地方」的证据。

`cargo test --test baseline`（在 tests/population）8 passed：determinism、bands、trade_slice、market_only_hashes、ablation 文档、settlement、band 宽度、pile-up 全绿（28.5 s）。

### 2.9 门禁

- `just verify` **exit 0**：189 段 / **3,507 passed / 0 failed / 9 ignored**；contracts 27（1 文件）、studio **79 文件 / 1,166**、python **689 passed in 16.19s**、ui-class OK 865/743、check-generated OK、kernel-vectors OK、world-golden OK（零 diff）。
- `just test-population` **exit 0**（70.4 s wall）。
- `just test-replay` **exit 0**（16 + 4）。
- `just test-e2e-rebuild` **E2E SMOKE: PASS**（`exe=studio-host.exe ready_in=0.65s exit=0`）。

## 3. 推断

- **平均寿命看起来偏高**：年龄分布是抽出来的，不是「从零岁跑过来」的历史，所以没有婴儿死亡率、没有瘟疫、没有战乱折损。千抽平均寿数 70.9 岁是期望值，不是这个世界的实际平均死亡年龄。
- **金字塔比例（4/6 育龄、1/6 孩子、1/6 老人）是估算**：取自现实农业社会的粗形状，不是这个模型任何参数推导出来的。
- **六组读数变化的归因**是读代码加读计数器得出的（关掉对应系统后差值消失），不是逐人追踪出来的。
- **寿命对经济的影响**：老人仍按正常技能上工、拿全额工资，没有体力衰退。真实世界老人产出更低，这里没有建模。

## 4. 未验证

- **寿终路径在真实世界里几乎不触发**：千人世界 1,000 tick ≈ 42 天，寿数最短 50 年，所以六组对照里「寿终」一次也没发生。该路径只有 `reaching_the_lifespan_kills_and_files_a_death_event` 一条单测覆盖，没有跑过长世界。
- **没有跑过超过 1,000 tick 的世界**，所以「人会老」的长期效应（人口年龄结构演化、老人比例上升、劳动力下降）全未实测。
- **没有验证 14 号 schema 的向后兼容**：只支持 `[14]`，13 号快照读不进来（与历次升版一致）。
- **年龄没有进投影与界面**：`GeographyView` / `PopulationView` 都还不显示年龄，排 JOB-0107。

## 5. 偏差

- **`chronicle.rs` 的出生测试一度变红**（`640 g of grain and room to spare must produce births`）：原因是 `aging_system` 在 `DecideLocal` 先给两个居民抽了起始年龄，均匀 0–60 分布下有近一半不在育龄。修法是把起始年龄改成 12 桶金字塔（让育龄占多数），并让该测试显式插入成年 `lives`，不再依赖抽签。
- **起始年龄的抽签顺序**：`initial_life` 与 `newborn_life` 都是三次抽签（桶 / 年龄 / 寿数），新生儿虽然丢弃年龄，仍消耗那一次抽签，否则同一条流上「新生儿」与「生成期的人」会拿到不同的寿数。
- **`age_days` 上限留一格**：applier 允许 `age_days <= max_span + DAYS_PER_YEAR`，因为越过寿数的那一天还要被 `aging_system` 看到才能死，卡死在 `max_span` 会让最后一个 tick 写不进去。
- **`worldctl` census 的层计数被动变化**：`aging_system`(46) 不在 `ABSENT_SYSTEM_IDS` 里，所以它进了 census 注册表，`the_layers_add_exactly_what_they_name` 的 core 从 22 改成 23、`the_census_registry_is_the_shipped_batch_minus_this_list` 从 `+26` 改成 `+27`。
- **`tests/population/tests/coverage.rs` 的 `CORE` 从 20 改成 21**：不加 46 的话，`the_census_registry_never_contains_a_layer_system` 会红（它检查 census 注册表恰好是 CORE 加开关）。

## 6. 剩余风险

- **起始年龄是抽的，不是长的**：世界里每个人的年龄历史是假的，只有「今后每天长一天」是真的。若将来要做家谱、继承、代际财富，这条假历史会露出来。
- **没有婴儿死亡率，人口会偏长寿**：长期跑下去老人比例会高于现实农业社会，劳动力结构会偏老。
- **死者年龄记录永不删除**：`Society.lives` 只增不减，长世界里会随死亡人数线性增长（每人 8 字节，千人世界可接受，十万人世界要重新考虑）。
- **年龄与文化/法律/军事系统没有耦合**：成人礼、退休、服役年龄、继承顺序都还没有读者。

## 7. 交付物与复核

- 契约：`jobs/JOB-0101-age-and-lifespan/contract.md`（回滚点 JOB-0100 的提交 `4f25307`）。
- 复核入口：`cargo test -p world-sim --lib -- "aging"`、`cargo test -p world-sim --test registry_validation`、`cargo run --quiet -p kernel-vectors -- --check`、`just test-population`。
- 证据日志：`.tmp/verify-0101b.log`、`.tmp/pop-0101b.log`（本地临时目录，未入库）。

## 8. 绑定

实现提交 **5f6dc18**（`JOB-0101：人会老，孩子不上工，老人不生育`）包含本契约、实现、金样重钉与本文档的第一次版本；本记录自身的绑定提交是它的子提交，信息为 `JOB-0101：把验收记录绑定到 5f6dc18`。四个门禁（`just verify`、`just test-population`、`just test-replay`、`just test-e2e-rebuild`）都在 5f6dc18 之前的工作区上跑过并全绿，日志见第 7 节。
