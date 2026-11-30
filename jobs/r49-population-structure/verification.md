# R49 验收：S6-E5、S7-E5 种群年龄结构与生态演替升 D2

## 1. 结论

`passed`（R49 范围）。`S6-E5` / `S7-E5` 从 D1 升 D2，144 格变为
**D1 69 / D2 30 / D3 1 / N/A 44**。

做成了什么：`Ecology` 末尾追加两张表（`SchemaVersion` 35→36）——`cohorts`（每个物种的幼/成/老
三档）与 `succession`（每个区域的演替成熟度）。**`biomass` 仍是唯一权威总量**，`cohorts` 只是最近
一次生命通路写下的细分；没登记时读作「全是成体」，所以 R48 及以前的世界行为等价。三条行为：
捕食优先吃幼体（单次最多取走幼体的 60%）、只有成体能繁殖、每次通路老化一次（幼→成、成→老、
老体自然死亡离开账本）。演替成熟度换算成系数乘在 `producer_capacity` 上，退化立刻压回、安静下来
按 10 bp/日爬升。真实 28 人一年、1000 人 1,000 tick 两档都跑完并 replay 无分叉，六臂重钉且
band 一条未改。

没做成什么：个体仍只是生物量的纯投影（`CAP-032` 明确「个体永不回写种群」），生境斑块判定按
契约不做，没有食物网（仍是三级线性链），三条日率与演替速度是作者设定不是真实种群统计（真实率
归在 `CAP-050` 的 `E7a`），演替不进税收/地租/林业牧业产出/生态服务估值。四条都写进 `docs/15`
的 `gap`、`crates/world-sim/CALIBRATION.md` §3.7。

## 2. 代码

| 文件 | 改动 |
|---|---|
| `crates/world-sim/src/state.rs` | `Ecology` 末尾追加 `cohorts: BTreeMap<EntityId, Cohorts>` 与 `succession: BTreeMap<EntityId, Succession>`；`Cohorts{juvenile,adult,elder}`（`all_adult`/`total`/`rescaled`，`rescaled` 把余数给成体、三项和精确等于目标）；`Succession{maturity_bp}` 的 `Default` 是 `10_000`。`Cohorts` **不能** derive `Default`——`Grams` 没有实现 |
| `crates/world-domain/src/version.rs` | `CURRENT` 35→36 |
| `crates/world-sim/src/change.rs` | 新增 `SetCohorts{species, juvenile, adult, elder}` 与 `SetSuccession{region, maturity_bp}`；五处 match 全补：`name`、`aggregate_kind`（`"ecology"` / `"region"`）、`subject`、`field`（`"cohorts"` / `"succession"`）、`ordinal`（62 / 63）、`after_text` |
| `crates/world-sim/src/applier.rs` | validate 两个分支 + land 两个分支。**关键坑**：validate 看的是 pre-tick 状态，`SetCohorts` 对同批 `AddSpecies` 刚出生的物种必须用 `(0..planned.species).any(\|k\| species_id_after(state, k) == *species)` 放行，否则 4 条 nature 集成测试全红；`SetSuccession` 校验区域存在且 `0..=10_000` |
| `crates/world-sim/src/nature/ecology.rs` | 6 个常量（`RECRUIT_PER_DAY_BP=300`、`SENESCE_PER_DAY_BP=40`、`ELDER_MORTALITY_PER_DAY_BP=120`、`JUVENILE_TAKE_BP=6_000`、`SUCCESSION_PER_DAY_BP=10`、`SUCCESSION_FLOOR_BP=2_000`）+ 7 个函数（`cohorts_of`、`succession_of`、`succession_coefficient_bp`、`next_maturity`、`aging_step`、`take_from_cohorts`、`drain_from_cohorts`，后三个共用私有 `take_with_juvenile_cap`）+ `can_reproduce_cohorts`；`producer_capacity` 追加一次 `scale_grams` 乘演替系数；10 条单测 |
| `crates/world-sim/src/systems/nature_life_system.rs` | `day_share_bp = 10_000 × 通路时长 / 日长`；`cohorts` 账本；捕食改 `take_from_cohorts`（捕食者吃到的按实际取到的量记为成体）；出生改 `can_reproduce_cohorts` + `drain_from_cohorts` + `rescaled(kept)`；杂交双方同样按龄级扣减；新增演替段（遍历 region 推 `SetSuccession`）与老化段（`aging_step` + 账本减 `died` + 累加 `elder_deaths`）；冲刷时写 `SetCohorts`；守恒断言改成 `before_total == after_total + added + elder_deaths` |
| `crates/app-api/src/state_view/ecology.rs` | `SpeciesRow` 追加 `juvenile_g`/`adult_g`/`elder_g`；`EcologyView` 追加 `succession: Vec<SuccessionRow>`，`SuccessionRow{region, maturity_bp, coefficient_bp}` |
| `crates/app-api/src/materialise.rs` | 初始 hash 常量换成 `51f7f29c…`，注释补「R49 第十九次重钉」 |
| `tools/dev/worldctl/src/commands.rs` | 新增 `ecology_wire(state)`，`info` 里 `"ecology"` 放在 `"soil"` 之后 |
| `crates/world-store/src/snapshot.rs` | `SUPPORTED_SCHEMA_VERSIONS` `&[35]`→`&[36]`；6 处 `assert_eq!(supported, vec![35])`→`vec![36]`；`unknown_schema_version_is_version_unsupported` 挑的「不支持版本」从 36 挪到 37 |
| `tests/kernel-vectors/golden/kernel-vectors.txt` | `cargo run -p kernel-vectors -- --write` 重写，diff 只有 4 行（两个 `schema_version` 35→36 + 两个 blake3） |
| `packages/contracts/src/generated/` | `just generate` 重生成（`EcologyView`/`SpeciesRow` DTO 变了） |

**为什么 `biomass` 仍是唯一权威**：契约 §3 定的是**弱不变量**——`cohorts` 允许滞后一次通路。
把它做成强不变量（每一项通路都精确等于 `biomass` 的三段拆分）意味着每个写 `biomass` 的地方都
必须同时写三档，包括诊断路径与旧快照迁移；收益只是少一次 `rescaled`，代价是每一处都不能漏。
三种缺省读法（全成体、顶极）让 R48 及以前的世界在语义上完全等价，这也是六臂计数能逐位不变的
原因。

## 3. 单测（已实测）

新增 10 条 `ecology` 单测，全部随全量门禁跑过（`jobs/r49-population-structure/test-all-final.txt`）：

| 测试 | 守什么 |
|---|---|
| `an_unregistered_species_reads_as_all_adults` | 没有 `cohorts` 登记时读成 `all_adult(biomass)`，总数等于 `biomass` |
| `aging_moves_mass_from_juvenile_to_adult_to_elder` | 三档搬运的方向与总量：一次通路后总和不变（除老体死亡） |
| `an_all_adult_species_never_loses_mass_to_old_age_in_its_first_pass` | 刚出生/刚登记为全成体的物种，第一次通路不会凭空掉质量 |
| `predation_prefers_juveniles_but_caps_at_sixty_percent` | 幼体充足时只取 60%，而且要多少取多少 |
| `a_capped_juvenile_bite_falls_through_to_elders_when_adults_are_gone` | 幼体被吃满 60% 且成体为 0 时，缺口继续向老体要（不是静默少取） |
| `a_drain_has_no_juvenile_cap` | 繁殖出资走 `drain_from_cohorts`，不受 60% 上限约束（否则物种永远无法把幼体转成成体） |
| `succession_coefficient_runs_from_the_floor_to_full` | `maturity=0` → 2000 bp，`10_000` → 10_000 bp，中间线性 |
| `degradation_collapses_maturity_immediately_and_recovery_is_daily` | 退化立刻压回（不是缓慢下降），恢复按 10 bp/日且封顶 |
| `rescaling_keeps_the_target_total_and_the_shape` | `rescaled` 三项和**精确**等于目标（余数给成体，不靠浮点） |
| `an_empty_split_rescales_to_all_adults` | 三项全 0 时 `rescaled` 给全成体，不产生 NaN/负数 |

`crates/world-sim/tests/nature.rs` 的 11 条集成测试在真实状态上跑通路，守恒断言已含
`elder_deaths`——这是本批唯一改到既有断言的地方，改的理由是老体死亡是**新的质量出口**，
不承认它就会把「老体正常死亡」误判成质量泄漏。

## 4. 六臂重钉（已实测）

`just test-population` **238.5 秒 exit 0**（`test-population-after.txt`）。重钉前只有
`the_market_only_arms_still_produce_their_recorded_hashes` 一条红（记录在
`test-population-before-repin.txt`，符合 R5b 先例：先记录红、再重钉）。

| 臂 | R49 hash（新） |
|---|---|
| `trade_off` | `28d909ae…` |
| `trade_on` | `13ab5416…` |
| `movement_on` | `5a27f120…` |
| `world_live` | `3e34e822…` |
| `forage_only` | `ac9abdc1…` |
| `nature_live` | `27cd35d3…` |

（R48 的六条旧 hash 原文见 `jobs/r48-soil-erosion/census-six-arms.json` 与
`tests/population/baseline.json` 的 `reason` 段；本表只列本次新值。）

**为什么只有 hash 变**：六臂都只跑 1,000 tick = 83 次生命通路 ≈ 41 个世界日。老化在 41 天里
最多把 41 × 300 bp ≈ 12% 的幼体推成成体、把 41 × 40 bp ≈ 1.6% 的成体推成老体，还不足以让
「只有成体繁殖」「捕食优先吃幼体」改变任何一次实际结算。alive/births/deaths 与 R48 **逐位
相同**（`trade_off` 746/0/254，其余五臂 988/0/12），`grain_by_location`、transport、
deaths_by_location 全部相同。**band 宽度一条未改**，只把六条锚点移到这次运行产生的位置。

## 5. 真实世界（已实测）

### 5.1 28 人 seed 1（`info-year1.json`）

- 初始 `51f7f29c6b63502962d0b777514a92985e8de959a456eee3925e56dad5d84323`——**变了**：
  `Ecology` 多了两张空表，长度前缀进了字节流。
- 一年 8,760 tick `d21fb3d11b268aa2c04b8f736f9c003c4c8b4408e47508126724e6295755fd51`：
  28 alive / 28 being / events 4,106 / mutations 1,965,781 / treasury 1758 / 归档 6,212 条
  572,669 字节 / 25.5 秒。
- 生态读数：`species_count=128`、`cohorts_registered=128`（每个物种都有三档）、
  `succession_registered=7`（7 个区域都有成熟度）、`lowest_maturity_bp=9085`。

### 5.2 1000 人 seed 20261129（`info-1000.json`）

- 初始 `7a1ab5bead0fa008c15ab4b67bc7d1c5b14d5054c1d819fc186117997f72aa7c`。
- 1,000 tick `1fd45014f2375e35375666b1c60b3d8b23c28060d0d415cfd7f51e01a36f4bc3`：
  986 alive / 1,001 being / 41 活跃病例 / 98 免疫 / treasury 2655 / 6.4 秒。
- 生态读数：`succession_registered=6`、`lowest_maturity_bp=9295`。

### 5.3 replay

两档都 `first_divergence=null`：`replay-year1.txt`（8,760 tick，41.8 秒）、
`replay-1000.txt`（1,000 tick，13.1 秒）。

## 6. 真实入口（已实测）

`worldctl info` 新增 `ecology` 字段（在 `soil` 之后）：

```json
{"species_count":128,"roster":[...],"biomass_total_g":...,"biomass_by_trophic":[...],
 "cohorts_registered":128,"succession_registered":7,"lowest_maturity_bp":9085}
```

`world_overview` 视图的 `EcologyView` 里，`species[]` 每行多了 `juvenile_g`/`adult_g`/`elder_g`，
视图多了 `succession[]`（`region` / `maturity_bp` / `coefficient_bp`）。
`just generate` 已重生成 `packages/contracts/src/generated`，Studio 编译通过。

## 7. 偏差（必须读）

1. **一年档归档从 8,674 条降到 6,212 条（−28.4%）、字节 789,080 → 572,669**，而 events 从
   4,069 **升到** 4,106。原因：老体死亡让部分物种种群更早跌破阈值、折叠后的事件组合变少，
   而通路里多了一次「老化」段带来的 mutation 增加。两者方向不同不矛盾——归档是折叠后的记录
   条数，events 是提交的事实条数。
2. **三条日率与演替速度是作者设定**（SEEDED），不是真实种群统计。稳态形状
   幼 9.1% / 成 68.2% / 老 22.7% 是这组日率的**解析解**，不是实测数据。真实年龄结构归在
   `CAP-050` 的 `E7a`（多年多 seed 回放），本批不动。
3. **老体自然死亡不写事件**，只写 mutation，观测走 `info.ecology` 与 `EcologyView`。
   理由：它是每通路都发生的连续过程（一天最多几百条），写事件会把事件流冲垮；代价是不能在
   `event_feed` 里直接看到「这头老兽今天死了」。若验收认为不可观测，需要补一条日门聚合事件。
4. **`SetCohorts` 的 validate 要看「本批计划中的物种」**。这是把 `AddSpecies` 与 `SetCohorts`
   放在同一 change set 里的直接后果：validate 阶段新物种还不在 `state.ecology.species` 里。
   放行条件是 `species_id_after(state, k) == *species` 对任意 `k < planned.species` 成立，
   不能只查 `state`。

## 8. 未验证

- 28 人档只跑到一年。老体死亡与演替恢复在十年尺度上的形状**没有**实测（`E7a` 的范围）。
- 退化立刻压回只在单测里用合成 `output_modifier_bp` 验证过；真实世界里 R49 这一年没有触发
  足够强的退化事件，`lowest_maturity_bp=9085` 说明最低的区域只退了 9.15%。
- Studio 只验证到「契约重生成 + 编译通过」，**没有**打开真实窗口看「三档比例」的渲染
  （R45 的 CDP 配方可用，但本批没有必须看的 UI 变更）。
- 1000 人档只跑 1,000 tick（41 个世界日），老化还看不出行为差异——这是六臂与 1000 人档
  计数逐位不变的原因，不是「老化没生效」。

## 9. 剩余风险

- **弱不变量的滞后**：如果某个消费者读 `cohorts` 却在两次通路之间读，会看到上一通路的三档。
  当前没有这样的消费者（`EcologyView` 与 `worldctl info` 都在通路之后读），但这是设计上留的
  口子，新增读取者必须知道。
- **`Cohorts` 不能 `Default`**：`Grams` 没实现 `Default`，所以 `Ecology` 的 `Default` 要手写。
  以后给 `Ecology` 加字段时要记得同步，否则会退化成「默认全 0」。
- **演替系数乘在承载能力上**，不是乘在 `output_bp` 上。如果同时有「气候折减」与「演替折减」，
  两者是相乘关系（R48 的 `output_bp` 与 R49 的演替系数各乘一次）；数量级上这意味着顶极群落的
  承载能力是最差退化状态的 5 倍，没有真实数据校准这个比值。
- **老体死亡不进事件流**，见 §7 第 3 条。

## 10. 复现

```powershell
$env:PATH = "C:\Windows\System32;C:\Windows;D:\Dev\Git\cmd;D:\Dev\cargo\bin;$env:PATH"
$env:TMP  = Join-Path $env:LOCALAPPDATA 'wc-test-temp'
$env:TEMP = $env:TMP
New-Item -ItemType Directory -Path $env:TMP -Force | Out-Null
Set-Location 'E:\GitHub\我的项目\WorldCreation-main'

# 全量门禁（349 秒）
cargo test --workspace --all-targets --no-fail-fast --jobs 2 -- `
  --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2 `
  | Out-File -FilePath jobs\r49-population-structure\test-all-final.txt -Encoding utf8

# 28 人一年
cargo build --release -p worldctl --bins
target\release\worldctl.exe new --world-dir .tmp\r49-world28 --seed 1 --archetype realistic_earth --beings 28
target\release\worldctl.exe tick --world-dir .tmp\r49-world28 --ticks 8760
target\release\worldctl.exe info --world-dir .tmp\r49-world28
target\release\worldctl.exe replay --world-dir .tmp\r49-world28 --to 8760

# 1000 人 1,000 tick
target\release\worldctl.exe new --world-dir .tmp\r49-world1000 --seed 20261129 --archetype realistic_earth --beings 1000
target\release\worldctl.exe tick --world-dir .tmp\r49-world1000 --ticks 1000
target\release\worldctl.exe info --world-dir .tmp\r49-world1000
target\release\worldctl.exe replay --world-dir .tmp\r49-world1000 --to 1000

# 六臂（repin-baseline.mjs 会重写 tests/population/baseline.json，只在确认要重钉时跑）
node jobs\r49-population-structure\repin-baseline.mjs
& "C:\Users\MSUser\AppData\Local\Microsoft\WinGet\Packages\Casey.Just_Microsoft.Winget.Source_8wekyb3d8bbwe\just.exe" test-population

# 144 格
node jobs\r49-population-structure\update-grid.mjs
```
