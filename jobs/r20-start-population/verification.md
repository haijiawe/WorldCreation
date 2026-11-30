# R20 开局人口：验证记录

- job：`r20-start-population`
- 日期：2026-11-29
- 结论：**passed（R20 范围），带 1 条宿主环境偏差**：`cargo test` 全工作区、clippy、fmt、boundary、world-golden、kernel-vectors、grid、generated、repo-map、assets、UI 类名均绿；人口六臂 **release 全绿**，但同一命令的 **debug** 在 `many_worlds_stop_shuttling_too` 的第 8 个世界 `high_fantasy` 前 OOM（`memory allocation of 1310720 bytes failed` / exit `-1073740791`）。debug 单跑同一测试仍复现；release 用同一份代码、同一组六臂哈希全过。

## 1. 目标与口径

第一世界的开局居民不是“从外面搬进来的人口”，而是世界开始时就已有的居民。用户只选择：

- 总人口 `--beings N`（默认 28，范围 `1..=100000`）；
- 可选 Region `--region NAME[,NAME...]`（不传 = 全部 14 个 Location）。

年龄结构按 `aging::initial_life` 的现实参照金字塔；性别由确定性摘要约 50/50；出生日由起始年龄反推，时/分沿用 R18 的 `fate-birth-time/1` 投影；四柱由 `birth::bazi_for_day` 从出生时刻排出。**本批不接收外部八字，不逐人挑命，也不建外来人口名单。**

## 2. 代码落点

| 文件 | 改动 |
|---|---|
| `crates/app-api/src/materialise.rs` | `DEFAULT_START_BEINGS=28`、`MAX_START_BEINGS=100000`、`REASON_START_POPULATION`、`StartPopulation{total,regions}`；`materialise_with_population` / `materialise_with_pack_population`；`populate_default` 保留 R19 的 28 人逐位路径；`populate_start` 按 Region 分配；`start_locations` 校验 0/超上限/未知 Region/空 Location；`insert_birth_record` 只调 `founder_record`，不接收八字 |
| `crates/app-api/src/lib.rs` | 导出 R20 符号 |
| `tools/dev/worldctl/src/cli.rs` | `new --beings`、`--region`，逗号分隔、去重、空项 usage error；USAGE 同步 |
| `tools/dev/worldctl/src/commands.rs` | `new` 只在显式参数时走 `StartPopulation`；输出 `beings` / `beings_by_region` / `beings_by_location` |
| `tools/dev/worldctl/src/world.rs` | `materialise_with_population` 包装 |
| `crates/world-sim/src/birth.rs` | `is_external_migrant` 改名 `has_no_parent_record`；注释统一为“开局既有居民 / 父母没有进入本世界人口表” |
| `crates/world-sim/src/systems/population_system.rs` | 测试断言同步改名 |

状态/schema/RNG/tick 顺序/快照格式均未改；`SchemaVersion=26`、`GeneratorVersion=4` 与 R19 相同。

## 3. 实测读数

全部为 `seed=1`、`realistic_earth`、release `target\release\worldctl.exe`。完整证据在同目录 `new-*.json`、`tick-*.jsonl`、`info-*.json`、`replay-28-8760.json`。

| 场景 | 初始 `state_hash` | 1,000 tick | 一年 8,760 tick | 存活 | 备注 |
|---|---|---|---|---|---|
| 不传参数 / `--beings 28` | `8356c4135b7b4da9df658fdf5f6740476e1f002c8d06e750720c3e13943d7894` | `066d971cc2c23807545b256027febe741f08fc8bfe944b5bacb080e676886a1e` | `e3d413501e81fb75b617b4abd49c8ef9039ad14801fdd69a0aac12cd5e82957f` | 28 | 与 R19 逐位一致；14 个 Location 每处 2 人 |
| `--beings 3` | `f408829fff8c0f22d33049b13d508f52fc2b22195e5ed063f24fb8d112bc7c11` | `9d7ab0619649eeccb282a5dc6dc403e5b62aa79db1a752ed197d27bce9812e13` | `e43258a70e29bfd7bf89ce6fc5de0c12a5fc4fe1bcba11f62bdb03ed6a222609` | 3 | 默认落在 `tropical_rainforest site 1/2` 与 `ice_cap site 1` |
| `--beings 3 --region "tropical_rainforest 1"` | `0e7af74e984ef9b81bec434c45a336e97efadf36650c3e90ebdf1d6a42548cf5` | `b9615c99134c41b508dd49625aa92533d58bc0311c74b701bf5f9af4ad8da064` | — | 3 | 3 人全在该 Region 的 2 个 Location（2+1） |
| `--beings 1000` | `739789798b0940ee41f775117c3a6bf7fe19f7b5a985ae31442982c9c68fb0d7` | `110ce6addcba6c71c515b04d6a2b001e7e2362954fd7a33e88dc3ee262dc21c4` | `a3f5e81720e61b846f035d0a44f754970102ad409198c970b64c22cb0afa2b02` | 1,000 tick 988；一年 997 | 一年 1,009 being（9 出生、12 死）；6 个地点 72 人、8 个地点 71 人；1,000→8,760 tick **123.07 秒** |

默认 28 人 `replay --to 8760`：exit 0，`ticks_compared=7760`，`first_divergence=null`，保存哈希 `066d971c…` / `e3d41350…`，`final_hash=e033f33f…`（`replay-28-8760.json`）。

错误输入（`--beings 0`、`--beings 100001`、`--region not-a-region`）：exit 2，stdout 为空，不创建世界目录；错误文本分别点明“至少一人”“超过 materialise cap 100000”“unknown region ... available regions ...”（`errors.txt`）。

性能旁证：3 人 debug 1,000 tick 6.65 秒；28 人 release 1,000 tick 1.39 秒、一年 25.35 秒；3 人 release 一年 12.01 秒；1000 人 release 1,000 tick 5.70 秒。debug 28 人 1,000 tick 曾在 `memory allocation of 1481088 bytes failed`（exit `-1073740791`）失败，release 成功；与 §5 的人口 debug OOM 同一类宿主内存现象，但本条未单独复现。

## 4. 新增/更新测试

`app-api`（4 条）：

- `start_population_defaults_to_the_r19_twenty_eight`：默认仍 28 人、初始哈希 `8356c413…`。
- `start_population_places_the_requested_number_in_the_chosen_region`：3 人、只选 1 个 Region；每人有台账、`bazi` 可由 `bazi_for_day` 复算。
- `start_population_rejects_zero_unknown_region_and_over_cap`：0、未知 Region、超上限都被拒。
- `start_population_scales_to_one_thousand_with_birth_records`：1000 人、1,000 人有台账、地点分布为 71/72。

`worldctl` CLI（2 条）：`new_accepts_start_population_and_regions`、`a_blank_region_is_a_usage_error`。

`world-sim`：`population_system` 的 `a_birth_carries_a_birth_record_with_both_parents` 改用 `has_no_parent_record` 断言；`birth.rs` 改名不改变行为。

## 5. 门禁读数

命令均在 `E:\GitHub\我的项目\WorldCreation-main` 下执行；日志在 `jobs/r20-start-population/gates/`。

| # | 命令 | 退出码 | 读数 |
|---|---|---|---|
| 1 | `cargo test --workspace --all-targets -- --skip the_child_receives_only_the_variables_the_spec_names` | 0 | **201 段 / 3,892 passed / 9 ignored / 1 filtered**；跳过项是宿主注入 `SBOX_SHARED_DATA_NAME` 的 `mcp-client` 环境白名单用例，与 R20 代码无关 |
| 2 | `cargo clippy --workspace --all-targets -- -D warnings` | 0 | 无 warning |
| 3 | `cargo fmt --all -- --check` | 0 | 无 diff |
| 4 | `just check-boundaries` | 0 | 28 modules / 25 packages / 56 dependency edges / 851 files / 0 violations；deterministic scan 0 命中 |
| 5 | `just world-golden` | 0 | 234 向量 / 33 个 archetype/seed 世界，与生成器一致 |
| 6 | `just kernel-vectors` | 0 | 4,086 B / 50 向量，`--check` 通过 |
| 7 | `node jobs/grid-audit-v2/verify-grid-audit.mjs` | 0 | 15/15 PASS；144 数据行；417 处文件:行全部存在且在范围内；D3=0 |
| 8 | `just check-generated` | 0 | `contracts-gen` 输出与仓库一致 |
| 9 | `just check-repo-map` | 0 | `docs/agent-map.md` 158 行，与生成器字节一致 |
| 10 | `just check-assets` | 0 | 15 个 JSON / 117,280 B，manifest/bytes/sha256 全过 |
| 11 | `just check-ui-classes` | 0 | 923 CSS classes / 802 JSX tokens / 0 orphans / 0 dead blocks |
| 12 | `cargo test --release --manifest-path tests/population/Cargo.toml -- --nocapture` | 0 | **21 passed / 0 failed**：baseline 8、budget 3、coverage 4、migration 2、money 1、movement 1、stages 2；六臂哈希与 R19 逐一相同 |
| 13 | `just test-population`（debug） | **-1073740791** | **偏差**：`migration::many_worlds_stop_shuttling_too` 在第 7 个世界 `jungle_world` 之后、第 8 个 `high_fantasy` 前 `memory allocation of 1310720 bytes failed`；单独 `--test-threads=1` 重跑仍复现于同一世界。debug 在失败前已跑完 baseline 8、budget 3、coverage 4、regions 1，均 pass；失败后 cargo 未继续到 money / movement / stages |

**偏差解释**：`tests/population/tests/migration.rs` 的 `pressurize_for_migration` 给 7 个贫瘠地点各加 400 人，8 个世界在同一测试进程内串行跑 600 tick；debug 构建下进程内存随世界累积，宿主当前可用 commit 约 6.4 GB，跑到第 8 个世界时拒绝 1.31 MB 分配。R20 不改 tick 逻辑、状态布局或 RNG，release 同代码同六臂哈希全部通过；因此这不是 R20 行为回归，而是**宿主内存/调试构建的执行环境偏差**。要消掉这条偏差，需要在可用 commit 更大的机器上重跑 `just test-population`（debug），或把该 8 世界用例拆进程；本批不把 release 结果冒充 debug 结果。

## 6. 文档与证据同步

- `docs/06-feature-matrix.md`：`CAP-050` 加 R20 段；`CAP-120` 加 R20 段；`CAP` 总数仍 96（未新增 CAP）。
- `docs/09-open-decisions.md`：`OPEN-42` 加 1000 人一年 123.07 秒；`OPEN-45` 改为 R19/R20 并说明台账未进 UI；新增 `OPEN-46`（城市/地区层级与真实地名未建）；§4 补 R20 口径。
- `docs/13-world-engine-core-rewrite.md`：新增 R20 段；§9 加 4 条 R20 禁语；R16/R19 段保留历史读数。
- `docs/14-execution-spec-v2.md`：当前状态改 R20 / 3,892 / 1 filtered。
- `docs/15-144-grid-audit.csv`：`S6-E7` / `S7-E7` 证据行号按 `birth.rs` 改名与 `materialise.rs` 新行更新；`S6-E7` 摘要补 R20。
- `README.md`、`AGENTS.md`、`HANDOVER.md`、`crates/world-sim/CALIBRATION.md`：补 R20 接口与读数；把“外来移民”统一为“开局既有居民”。

## 7. 未验证 / 不能声称

- 1000 人只跑了一年；没有 5 年、10 年或 10 万人读数。1000 人一年 997 alive 是“能开盘、能 tick、有出生/死亡”，**不是“能繁荣”**，也没有调承载参数。
- `MAX_START_BEINGS=100000` 只做了拒绝边界测试，没有真正跑 10 万人。
- `BirthRecord` 仍未进投影/UI；`worldctl new` 只报人数与地点分布，不能逐人查看性别/四柱。
- 没有独立 `City` 实体、行政区划、经纬度或真实地名映射；`--region` 只能写引擎生成的 Region 名，不能写“宿州”。
- 性别仍由 `founder_sex` 的 BLAKE3 摘要约 50/50，不是现实出生性别比；年龄金字塔只有 12 桶，不是完整生命表。
- 出生时刻仍是 `fate-world-projection` 民用投影，没有真太阳时、经纬度、真实星历；四柱不是现实天文排盘。
- `census` 诊断路径仍不经过 `materialise_with_population`，不能当正式开局；正式开局必须走 `worldctl new` 或 `materialise_with_population`。
- 1000 人 release 一年 123.07 秒不是默认可接受性能；更大 N 的 tick 成本仍未测。

## 8. 风险

1. **debug 人口门禁未绿**：见 §5 第 13 行；release 全绿，但正式 `just test-population` 在 debug 下仍会 OOM。下批在更大内存机器上复跑，或拆分 `many_worlds_stop_shuttling_too`。
2. **承载未调参**：1000 人超过 14 个 Location 的现实承载，12 死/9 出生是这组参数的读数；不能把“997 alive”当“人口规模已校准”。
3. **空间语义过窄**：`--region` 只是内容包生成名；没有城市层级，UI 无法显示“宿州”这类真实地理。
4. **出生台账未读出来**：用户能看到“这里多少人”，还看不到“这个人的四柱是什么”；OPEN-45 仍开。
5. **性能**：1000 人一年 123.07 秒；100,000 人只做了参数校验，没有实测。
6. **默认 28 人 debug OOM**：与 §5 同类的宿主内存现象，release 正常；不能把 debug 失败说成世界逻辑失败，也不能把 release 成功说成 debug 已通过。
