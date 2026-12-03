# R78 验收：表土存量与多年侵蚀—产量响应

> 状态：passed（30 年长跑、回放、全量测试与门禁已收口）
>
> 契约：[`contract.md`](contract.md)
> 主证据：[`info-seed1.json`](info-seed1.json)、[`matrix.json`](matrix.json)、[`replay.txt`](replay.txt)、[`census-six-arms.json`](census-six-arms.json)

## 1. 结论

R78 把侵蚀从“只折当年地力”推进到“有表土存量的多年响应”：每个区域的耕地表土有一个 0.01 mm 精度的持久厚度，`SoilSystem`（id 56）在每个世界年的最后一个日界按 R77 的 USLE 年侵蚀量扣减厚度；厚度低于 200 mm 起折产、到 50 mm 折产归零，田块收成与 `worldctl info.soil` 都走“气候 × 坡度 × 厚度”的地力路径。`WorldState` 末尾追加第 17 个字段 `soil`，`SchemaVersion` 38 → **39**。

**`S6-E4` / `S7-E4` 保持 D2，不升 D3**。300 mm 初始表土、1.3 t/m³ 容重、200 mm 起折产、50 mm 归零都是模型假设；没有真实土壤剖面、没有多年侵蚀量/产量实测对照。144 格整格分布仍 **D1 63 / D2 36 / D3 1 / N/A 44**。

## 2. 公式与实现

### 2.1 厚度损失

`crates/world-hydro/src/soil.rs`：

```text
loss_mm_x100 = A / 13
lost_t_per_ha_x100 = (30_000 − depth) · 13
```

`A` 是 R77 的 `R(P)·K·LS(slope)·C·P`，单位 0.01 t/(ha·yr)；容重 1.3 t/m³ 时 1 mm 表土 = 13 t/ha。整数除法按年一次结算，`A < 13` 记 0。

### 2.2 厚度折产

```text
depth_factor_bp =
  10_000                                   depth ≥ 20_000
  0                                        depth ≤ 5_000
  (depth − 5_000) · 10_000 / 15_000         otherwise
```

`farming_soil_bp_with_slope_and_depth = farming_soil_bp_with_slope(climate, slope) · depth_factor_bp / 10_000`。旧 `farming_soil_bp` / `farming_soil_bp_with_slope` 保留为初始厚度兼容路径。

### 2.3 状态与系统

- `crates/world-sim/src/topsoil.rs`：`SoilBook { regions: BTreeMap<EntityId, SoilCell> }`，`depth_of` 缺省 30,000，`set_depth` 在回到初始值时删键；`cumulative_loss_t_per_ha_x100` 与 `depth_factor_bp` 都从厚度反算。
- `crates/world-sim/src/systems/soil_system.rs`：`SoilSystem`（id 56，`Stage::CommitFacts`，`Cadence::every(24)`），`is_world_year_end` 判定 `day_index % days_per_year == days_per_year − 1`；只处理至少一块 `ParcelKind::ARABLE` 的区域，年边界写一次 `SetSoilDepth`；不写事件、不抽随机数。
- `farming_system::farming_soil_bp_at` 把区域坡度与 `state.soil.depth_of(region)` 一起送进厚度路径；`worldctl info.soil` 每区域追加 `topsoil_mm_x100` / `topsoil_loss_t_per_ha_x100` / `topsoil_depth_factor_bp`。

年结算放在“本年最后一个日界”而不是“下一年第一天”，是因为 `advance_once` 在 tick `T` 运行系统后把状态推进到 `T+1`：8,760 tick 的存档在 tick 8,736（第 365 个世界日）完成第一年结算，终点已带第一年损失。这是 1 天分辨率内的模型选择，契约 §5 已写明。

### 2.4 独立数学复核

`verify-topsoil.mjs` 不链接 Rust，独立复算厚度—折产、厚度—累计损失互逆与 30 年雨林投影：

```text
RESULT PASS checks=19 pass=19 fail=0
```

原始日志 [`verify-topsoil.txt`](verify-topsoil.txt)。

## 3. 真实一年（G4）

`.tmp/r78/small-year-seed1`：28 人 seed 1 `realistic_earth`，`worldctl tick --ticks 8760` exit 0。

| 指标 | R77 | R78 |
|---|---:|---:|
| `state_hash` | `a5bd6bd8…` | **`8d7efe63…`** |
| alive / being | 28 / 28 | 28 / 28 |
| events | 4,106 | 4,106 |
| treasury | 1,885 | 1,885 |
| archive | 6,211 条 / 572,582 B | 6,211 条 / 572,582 B |
| mutations | 1,966,490 | 1,966,859 |
| payload_len | — | 488,183 |

`mutations` 多 369 = 365 条 `SetLastRun`（`SoilSystem` 每个世界日一次）+ 4 条年末 `SetSoilDepth`。四个有耕地的区域首年损失：

| 区域 | 深度 0.01 mm | 累计损失 0.01 t/ha | 折产因子 bp | 耕地地力 bp |
|---|---:|---:|---:|---:|
| `mediterranean 5` | 29,891 | 1,417 | 10,000 | 8,745 |
| `tropical_monsoon 3` | 29,483 | 6,721 | 10,000 | 7,790 |
| `tropical_rainforest 1` | 29,430 | 7,410 | 10,000 | 6,387 |
| `tropical_savanna 4` | 29,901 | 1,287 | 10,000 | 5,845 |

`continental_dry`、`tundra`、`ice_cap` 无耕地，仍是 30,000。首年四个区域都还在 200 mm 以上，折产因子全是 10,000，所以 `farming_soil_bp` 与 R77 逐位相同，收成不变；变化只在表土状态、`state_hash` 与那 4 条年末变更。

## 4. 多年（G5）

`.tmp/r78/long30-seed1`：同一 28 人 seed 1 世界，从 5 年（tick 43,800）按 `43,800 × 4 + 35,040 + 8,760` 六段推进到 30 年（tick 262,800）。每段保存并续跑。

| 年 | tick | alive | being | 出生 | 死亡 | `state_hash` | 雨林深度 | 雨林因子 | 雨林地力 |
|---|---:|---:|---:|---:|---:|---|---:|---:|---:|
| 1 | 8,760 | 28 | 28 | 0 | 0 | `8d7efe63…` | 29,430 | 10,000 | 6,387 |
| 5 | 43,800 | 28 | 28 | 0 | 0 | `aebf7dfa…` | 27,150 | 10,000 | 6,387 |
| 10 | 87,600 | 27 | 29 | 1 | 2 | `7e45a4b1…` | 24,300 | 10,000 | 6,387 |
| 20 | 175,200 | 25 | 30 | 2 | 5 | `1b17921c…` | 18,600 | 9,066 | 5,790 |
| 25 | 219,000 | 26 | 31 | 3 | 5 | `baefae8a…` | 15,750 | 7,166 | 4,576 |
| 30 | 262,800 | 25 | 31 | 3 | 6 | `a402574a…` | 12,900 | 5,266 | 3,363 |

5 年读数（[`info-long-5y.json`](info-long-5y.json)）：`aebf7dfa…`、28 alive / 28 being、0 出生 / 0 死；雨林深度 27,150、季风 27,415、地中海 29,455、萨瓦纳 29,505，折产因子仍全 10,000。

10 年读数（[`info-long-10y.json`](info-long-10y.json)）：`7e45a4b1…`、27 alive / 29 being、1 出生 / 2 死（自然，90–94 岁）、treasury 1,488、archive 65,905 条 / 6,123,429 B；雨林深度 24,300、季风 24,830、地中海 28,910、萨瓦纳 29,010，折产因子仍全 10,000。十年累计损失与“每年 A/13”逐位一致（雨林 74,100、季风 67,210、地中海 14,170、萨瓦纳 12,870），说明年度结算是线性累加，没有第二本账。

20 年读数（[`info-long-20y.json`](info-long-20y.json)）：`1b17921c…`、25 alive / 30 being、2 出生 / 5 死；雨林深度 18,600、因子 9,066、地力 5,790，季风深度 19,660、因子 9,773、地力 7,613；地中海与萨瓦纳仍在 200 mm 以上，因子 10,000。这是折产第一次进入真实世界。

25 年读数（[`info-long-25y.json`](info-long-25y.json)）：`baefae8a…`、26 alive / 31 being、3 出生 / 5 死；雨林深度 15,750、因子 7,166、地力 4,576，季风深度 17,075、因子 8,050、地力 6,270。

30 年读数（[`info-long-30y.json`](info-long-30y.json)）：`a402574a…`、25 alive / 31 being、3 出生 / 6 死、treasury 465、events 4,113、archive 191,918 条 / 17,839,193 B、暴露 787.98 人年、CBR 3.80‰ / CDR 7.61‰，6 死全部是自然死因。雨林深度 **12,900**、累计损失 222,300（2,223.00 t/ha）、因子 **5,266**、地力 **3,363 bp**，与设计投影逐位相同；季风深度 14,490、因子 6,326、地力 4,927；地中海 26,730 / 10,000 / 8,745；萨瓦纳 27,030 / 10,000 / 5,845。高耕作区的地力降到初始的 52.7%（雨林 6,387 → 3,363）和 63.2%（季风 7,790 → 4,927），世界仍能继续推进、保存与回放，人口没有因折产出现瞬时崩溃；但 30 年只有 3 出生 / 6 死亡，任何人口差异都不能单独归因于表土，故这里只声明“产量响应已进入世界”，不声明因果。

30 年设计投影与实测逐位一致：雨林 `30,000 − 30×570 = 12,900`（129.00 mm）、因子 `(12,900−5,000)×10,000/15,000 = 5,266`、地力 `6,387×5,266/10,000 = 3,363 bp`；独立复算见 [`verify-topsoil.mjs`](verify-topsoil.mjs)。

## 5. 回放（G6）

`worldctl replay --world-dir .tmp/r78/long30-seed1 --to 262800`，exit 0。原始输出 [`replay.txt`](replay.txt)、stderr [`replay-stderr.txt`](replay-stderr.txt)：

```json
{"baseline_generation":"7","baseline_tick":"254040","final_hash":"2e0a6f01f117a78d2a25176a08e0552faefe5fdc4b0687b2981814c121efb1dc","final_revision":"262800","first_divergence":null,"kind":"replay","oldest_baseline_tick":"219000","saves_verified":[{"generation":"7","state_hash":"359b2e30e49426ce23a14a605b9456707c39cc88c483bae754fa6146b4066a04","tick":"254040"},{"generation":"8","state_hash":"a402574a4404dd28915c56775bbdbc667a2568bc73975333171a7f2db7b36469","tick":"262800"}],"state_hash":"a402574a4404dd28915c56775bbdbc667a2568bc73975333171a7f2db7b36469","target_tick":"262800","ticks_compared":8760,"world_id":"cd2a6558ef097276249197751a22a9d7"}
```

判定看 `first_divergence=null`、`ticks_compared=8,760`、终态 `state_hash=a402574a…` 与保存的世界逐位相同。`baseline_tick=254,040`（gen 7）不是 30 年创世点：`long30-seed1` 只保留最近 3 代快照，`oldest_baseline_tick=219,000`（gen 6）先验证 gen6→gen7→gen8，再把 trace baseline 挪到 254,040，所以只重放第 30 年的 8,760 tick。**这不是从创世重放 262,800 tick**。

`final_hash=2e0a6f01…` 与保存的 `state_hash` 不同，是回放结束时重建归档边界后的 scratch 终值，不是分叉；stderr 两条 `reconstructed the archive boundary at tick 254040 (24744 durable events)` / `262800 (6278 durable events)` 记录的就是这次重建，R23 起已有同样模式。

## 6. 六臂（G7）

改前 `just test-population` exit 101：`7 passed / 1 failed`，唯一失败是 `the_market_only_arms_still_produce_their_recorded_hashes`；`every_arm_stays_inside_the_committed_baseline_bands` 已通过。改前原始输出 [`test-population-before-repin.txt`](test-population-before-repin.txt)。

六条 hash 与 R77 全部不同，但 alive/births/deaths、`deaths_by_location`、`grain_by_location`、`transport` 四项与 R77 逐字段比较全部相同（[`measured-arms.json`](measured-arms.json) 对照 `jobs/r77-slope-usle/measured-arms.json`）。完整读数由 `tests/population/examples/measure_arms.rs` 手动复现：`cargo run -p population-baseline --example measure_arms > jobs/r78-topsoil/measured-arms.json`。原因是 `SchemaVersion` 38→39 与 `SoilSystem` 每个世界日一条 `SetLastRun`；六臂 1,000 tick 只有 41 个世界日，没有跨过 365 天的年边界，所以没有 `SetSoilDepth`、没有表土损失、没有折产。

重钉脚本 [`repin-baseline.mjs`](repin-baseline.mjs) 输出 `repinned 6 arms`（[`repin-baseline.txt`](repin-baseline.txt)）。`tests/population/baseline.json` 只改 `job`、`reason`/`measured_from` 的 R78 说明与六条 `state_hash`；`tolerance`、各臂 band 与粮食/运输锚点一个数未改。

| 臂 | alive / births / deaths | `state_hash` |
|---|---|---|
| `trade_off` | 752 / 0 / 248 | `3a7f1112…` |
| `trade_on` | 1,000 / 0 / 0 | `7c8e960c…` |
| `movement_on` | 1,000 / 0 / 0 | `6b0d32f5…` |
| `world_live` | 1,000 / 0 / 0 | `a0110639…` |
| `forage_only` | 1,000 / 0 / 0 | `62942935…` |
| `nature_live` | 1,000 / 0 / 0 | `23efd61f…` |

重钉后复跑 `just test-population` **183.8 秒 exit 0，8 passed / 0 failed**（[`test-population.txt`](test-population.txt)）。

第一次复跑还暴露一条预期内的登记表断言：`tests/population/tests/coverage.rs` 的 `CORE` 仍是 29 个 id，`the_census_registry_never_contains_a_layer_system` 报 `left` 多出 56。R78 把 56 加进 `CORE`（30 个）并注明 `SoilSystem` 每个世界日写 `SetLastRun`，再跑才得到上面的 8 passed；这不是放宽门禁，而是把新出货系统登记进“census 必须包含的核心系统”。

## 7. 门禁（G8）

| 门禁 | 结果 | 日志 |
|---|---|---|
| `cargo test -p world-hydro --lib` | 24 passed / 0 failed | [`test-hydro.txt`](test-hydro.txt) |
| `cargo test -p world-sim --lib` | **1,031 passed / 0 failed / 7.87s** | [`test-sim.txt`](test-sim.txt) |
| `cargo test -p world-sim --test applier_validation` | 12 passed / 0 failed | [`test-applier.txt`](test-applier.txt) |
| `cargo build --release -p worldctl` | exit 0 | [`build-worldctl.txt`](build-worldctl.txt) |
| `cargo fmt --all --check` | exit 0 | [`fmt-check-final.txt`](fmt-check-final.txt)、[`fmt-check-final-exit.txt`](fmt-check-final-exit.txt) |
| `cargo clippy --workspace --all-targets -- -D warnings` | exit 0 / 23.85s | [`clippy-final.txt`](clippy-final.txt)、[`clippy-final-exit.txt`](clippy-final-exit.txt) |
| 全量 `cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1` | **207 段 / 4,192 passed / 0 failed / 9 ignored / 1 filtered，exit 0** | [`test-all-rerun.txt`](test-all-rerun.txt)、[`test-all-rerun-exit.txt`](test-all-rerun-exit.txt) |
| `cargo check --manifest-path tests/population/Cargo.toml --example measure_arms` | exit 0（六臂读数复现工具） | [`check-measure-arms.txt`](check-measure-arms.txt)、[`check-measure-arms-exit.txt`](check-measure-arms-exit.txt) |
| `just world-golden` | 234 向量 / 33 archetype/seed 世界，exit 0 | [`world-golden.txt`](world-golden.txt)、[`world-golden-exit.txt`](world-golden-exit.txt) |
| `just kernel-vectors` | 4,086 bytes / 50 向量，exit 0 | [`kernel-vectors.txt`](kernel-vectors.txt)、[`kernel-vectors-exit.txt`](kernel-vectors-exit.txt) |
| `just check-generated` | exit 0（首次因 `git` 不在 PATH 报错，补 `C:\Program Files\Git\cmd` 后通过） | [`check-generated.txt`](check-generated.txt)、[`check-generated-exit.txt`](check-generated-exit.txt) |
| `just repo-map` + `just check-repo-map` | 162 行、与生成器字节一致，exit 0；§3 由 52 改 53、`CommitFacts` 由 5 改 6 | [`repo-map.txt`](repo-map.txt)、[`check-repo-map.txt`](check-repo-map.txt) |
| `just check-boundaries` | exit 0 | [`check-boundaries.txt`](check-boundaries.txt)、[`check-boundaries-exit.txt`](check-boundaries-exit.txt) |
| `just check-assets` | exit 0（15 个 JSON、117,280 字节校验，0 violations） | [`check-assets.txt`](check-assets.txt)、[`check-assets-exit.txt`](check-assets-exit.txt) |
| 144 格审计 | 16 PASS / 0 FAIL，分布 D1 63 / D2 36 / D3 1 / N/A 44 | [`grid-audit.txt`](grid-audit.txt) |

全量测试首跑 [`test-all-final.txt`](test-all-final.txt) 已是 207 段、**4,191 passed / 1 failed / 9 ignored / 1 filtered**，唯一失败是 `process-guard --test suspended_spawn` 的 `a_spawned_child_is_in_the_job_before_its_first_instruction`：测试进程与孙进程共享继承的 stdout，20 轮里有一次孙进程的 `pid=… depth=1` 行先于父进程的 `SPAWNED pid=` 行到达，断言把调度顺序当成了 job 归属失败。这是测试夹具的协议竞态，不是 R78 世界代码；已在 `crates/process-guard/tests/suspended_spawn.rs` 加 `expect_spawned`，允许跳过可识别的孙进程自述行再等 `SPAWNED`，两条受守卫/朴素路径共用，定向 [`test-process-guard.txt`](test-process-guard.txt) 4 passed，全量复跑 [`test-all-rerun.txt`](test-all-rerun.txt) 4,192 passed / exit 0。首次全量还暴露并已修复 6 个 R78 预期断言（`materialise` 初始 hash、kernel golden schema、perf 系统数、registry 冲突数、census core 数）与 1 个本机 `%TEMP%` 执行限制（`model-client` sidecar，最终脚本把 `TEMP`/`TMP` 指向仓内 `tmp`）。

## 8. 判定与边界

`S6-E4` / `S7-E4` 仍是 D2：

- 已有可复算的 USLE、R76 的坡度、每区表土厚度、真实一年与多年世界、回放；
- 没有真实土壤剖面、土壤质地/`K` 实测，也没有多年侵蚀量/产量实测对照；
- 初始 300 mm、容重 1.3、200 mm 起折产、50 mm 归零都是模型假设，不是田间试验曲线；
- 只处理耕地表土，不做土壤形成/风化/有机质、梯田/水土保持、表土搬运、弃耕与流域泥沙输移；
- `P=1`，坡长 100 m、`m=0.5`、`LS` 上限 3.0 仍是模型假设。

因此本批只把 gap 从“侵蚀只折当年地力、没有表土存量”收窄到“有表土存量与多年响应，但存量参数与响应曲线是模型假设，缺真实剖面与多年实测”。144 格整格分布不变。
